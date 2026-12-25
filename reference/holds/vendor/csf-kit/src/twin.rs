//! End to end: the real server process, real TCP, a real file and real SIGKILL,
//! checked step by step against an in-memory digital twin.

use crate::{
    machine::Machine,
    node::{audit, Reply},
    row::{self, Row},
    tcp::LOG_NAME,
    Rng,
};
use std::{
    collections::BTreeMap,
    io::{self, BufRead, BufReader, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU16, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};

const ATTEMPTS: u32 = 400;
const PAUSE: Duration = Duration::from_millis(10);
const REPLY_WITHIN: Duration = Duration::from_millis(1000);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TwinReport {
    pub lockstep: u64,
    pub concurrent: u64,
    pub kills: u64,
    pub duplicates: u64,
    pub hangups: u64,
}

struct Server {
    dir: PathBuf,
    seed: u64,
    child: Option<Child>,
    port: Arc<AtomicU16>,
}

impl Server {
    fn start(&mut self) -> io::Result<()> {
        let mut child = Command::new(std::env::current_exe()?)
            .args([
                "serve",
                "--port",
                "0",
                "--seed",
                &self.seed.to_string(),
                "--dir",
            ])
            .arg(&self.dir)
            .stdout(Stdio::piped())
            .spawn()?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("no stdout"))?;
        let mut line = String::new();
        BufReader::new(stdout).read_line(&mut line)?;
        self.child = Some(child);
        let port = line
            .trim()
            .strip_prefix("listening ")
            .and_then(|p| p.parse().ok())
            .ok_or_else(|| io::Error::other("server did not start"))?;
        self.port.store(port, Ordering::SeqCst);
        Ok(())
    }

    /// `Child::kill` sends SIGKILL, so the server gets no chance to tidy up.
    fn kill(&mut self) -> io::Result<()> {
        if let Some(mut child) = self.child.take() {
            child.kill()?;
            child.wait()?;
        }
        Ok(())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _best_effort = self.kill();
    }
}

fn ask(port: u16, line: &str, copies: u64, hang_up: bool) -> io::Result<Row> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(REPLY_WITHIN))?;
    stream.set_write_timeout(Some(REPLY_WITHIN))?;
    for _ in 0..copies {
        stream.write_all(format!("{line}\n").as_bytes())?;
    }
    if hang_up {
        return Err(io::Error::other("hung up on purpose"));
    }
    let mut reader = BufReader::new(stream);
    let mut replies = Vec::new();
    for _ in 0..copies {
        let mut reply = String::new();
        reader.read_line(&mut reply)?;
        replies.push(row::parse(reply.trim_end()).filter(|r| !r.is_empty()));
    }
    match replies.split_first() {
        Some((Some(first), rest)) if rest.iter().all(|r| r.as_ref() == Some(first)) => {
            Ok(first.clone())
        }
        _ => Err(io::Error::other("missing or inconsistent replies")),
    }
}

/// Retry until answered. The server may be dead or restarting.
fn ask_until(port: &AtomicU16, line: &str) -> Result<Row, String> {
    let mut last = String::new();
    for _ in 0..ATTEMPTS {
        match ask(port.load(Ordering::SeqCst), line, 1, false) {
            Ok(reply) => return Ok(reply),
            Err(error) => last = error.to_string(),
        }
        thread::sleep(PAUSE);
    }
    Err(format!("no answer to `{line}`: {last}"))
}

fn request_line(client: u32, seq: u64, cmd: &[i128]) -> String {
    format!("{client} {seq} {}", row::print(cmd))
}

fn to_reply(row: &[i128]) -> Result<Reply, String> {
    let [client, seq, outcome] = row.try_into().map_err(|_| "malformed reply".to_owned())?;
    Ok(Reply {
        client: u32::try_from(client).map_err(|e| e.to_string())?,
        seq: u64::try_from(seq).map_err(|e| e.to_string())?,
        outcome,
    })
}

/// One client in lockstep with the twin. Every reply and state is compared.
fn lockstep<M: Machine>(
    server: &mut Server,
    rng: &mut Rng,
    twin: &mut M::State,
    steps: u64,
    report: &mut TwinReport,
) -> Result<(), String> {
    let show = |e: io::Error| e.to_string();
    for seq in 1..=steps {
        let cmd = M::generate(rng, twin);
        let line = request_line(1, seq, &M::encode_cmd(&cmd));
        let port = server.port.load(Ordering::SeqCst);
        match rng.below(10) {
            0 => {
                let _unanswered = ask(port, &line, 1, true);
                report.hangups += 1;
            }
            1 => {
                let _unanswered = ask(port, &line, 1, true);
                server.kill().map_err(show)?;
                report.kills += 1;
                server.start().map_err(show)?;
            }
            2 => {
                ask(port, &line, 3, false).map_err(|e| format!("duplicates: {e}"))?;
                report.duplicates += 2;
            }
            _ => {}
        }
        let reply = to_reply(&ask_until(&server.port, &line)?)?;
        let (next, outcome) = M::step(twin, &cmd);
        *twin = next;
        if reply
            != (Reply {
                client: 1,
                seq,
                outcome,
            })
        {
            return Err(format!(
                "step {seq}: server said {reply:?}, twin says {outcome}"
            ));
        }
        let state = ask_until(&server.port, "0")?;
        if state != M::encode_state(twin) {
            return Err(format!("step {seq}: server state {state:?}, twin {twin:?}"));
        }
        report.lockstep += 1;
    }
    Ok(())
}

type Acked = Vec<(Row, Reply)>;

/// Four unsynchronised clients while the server is being killed.
fn concurrent<M: Machine>(
    server: &mut Server,
    rng: &mut Rng,
    twin: &M::State,
    steps: u64,
    report: &mut TwinReport,
) -> Result<Acked, String> {
    let workers: Vec<_> = (2..=5u32)
        .map(|client| {
            let port = Arc::clone(&server.port);
            let cmds: Vec<Row> = (0..steps)
                .map(|_| M::encode_cmd(&M::generate(rng, twin)))
                .collect();
            thread::spawn(move || -> Result<Acked, String> {
                cmds.into_iter()
                    .zip(1u64..)
                    .map(|(cmd, seq)| {
                        let row = ask_until(&port, &request_line(client, seq, &cmd))?;
                        Ok((cmd, to_reply(&row)?))
                    })
                    .collect()
            })
        })
        .collect();
    while workers.iter().any(|w| !w.is_finished()) {
        thread::sleep(Duration::from_millis(15 + rng.below(60)));
        server.kill().map_err(|e| e.to_string())?;
        report.kills += 1;
        server.start().map_err(|e| e.to_string())?;
    }
    let mut acked = Vec::new();
    for worker in workers {
        acked.extend(
            worker
                .join()
                .map_err(|_| "client thread died".to_owned())??,
        );
    }
    report.concurrent += acked.len() as u64;
    Ok(acked)
}

fn audit_log<M: Machine>(dir: &Path, acked: &Acked, live: &Row) -> Result<(), String> {
    let bytes = std::fs::read(dir.join(LOG_NAME)).map_err(|e| e.to_string())?;
    let (genesis, entries) = audit::<M>(&bytes).map_err(|e| e.to_string())?;
    let mut state = genesis;
    let mut seen = BTreeMap::new();
    for entry in &entries {
        let cmd = M::decode_cmd(&entry.cmd).ok_or("undecodable command in the log")?;
        let (next, outcome) = M::step(&state, &cmd);
        if outcome != entry.outcome {
            return Err("logged outcome differs from the pure step".to_owned());
        }
        if seen.insert((entry.client, entry.seq), entry).is_some() {
            return Err("a command was committed twice".to_owned());
        }
        state = next;
    }
    if &M::encode_state(&state) != live {
        return Err("live state differs from the log".to_owned());
    }
    for (cmd, reply) in acked {
        match seen.get(&(reply.client, reply.seq)) {
            Some(entry) if &entry.cmd == cmd && entry.outcome == reply.outcome => {}
            Some(_) => return Err("log and acknowledgement disagree".to_owned()),
            None => return Err("an acknowledged command was lost".to_owned()),
        }
    }
    Ok(())
}

pub fn run<M: Machine>(dir: &Path, seed: u64, steps: u64) -> Result<TwinReport, String> {
    if dir.join(LOG_NAME).exists() {
        return Err(format!("{} already holds a log", dir.display()));
    }
    let mut report = TwinReport::default();
    let mut rng = Rng::new(seed ^ 0x7477_696e);
    let mut twin = M::genesis(&mut Rng::new(seed));
    let mut server = Server {
        dir: dir.to_path_buf(),
        seed,
        child: None,
        port: Arc::new(AtomicU16::new(0)),
    };
    server.start().map_err(|e| e.to_string())?;
    lockstep::<M>(&mut server, &mut rng, &mut twin, steps, &mut report)?;
    let acked = concurrent::<M>(&mut server, &mut rng, &twin, steps, &mut report)?;
    let live = ask_until(&server.port, "0")?;
    server.kill().map_err(|e| e.to_string())?;
    audit_log::<M>(dir, &acked, &live)?;
    Ok(report)
}
