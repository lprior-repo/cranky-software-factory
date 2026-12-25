//! The real server: TCP, threads and a file. Fail-stop on any storage error.

use crate::{
    machine::Machine,
    node::{Canary, Node, Request},
    row::{self, Row},
    storage::FileStorage,
    Rng,
};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

pub const LOG_NAME: &str = "commands.wal";
const MAX_CONNECTIONS: usize = 64;
const IDLE: Duration = Duration::from_secs(30);

type Shared<M> = Arc<Mutex<Node<M, FileStorage>>>;

/// `0` asks for the state. Anything else is `client seq cmd...`.
fn answer<M: Machine>(node: &Shared<M>, line: &str) -> Option<Row> {
    let fields = row::parse(line)?;
    // A poisoned lock means a thread died mid-update. Recover from the log instead.
    let Ok(mut node) = node.lock() else {
        std::process::exit(70)
    };
    if fields == [0] {
        return Some(M::encode_state(node.state()));
    }
    let (head, cmd) = fields.split_at_checked(2)?;
    let [client, seq] = head.try_into().ok()?;
    let request = Request {
        client: u32::try_from(client).ok()?,
        seq: u64::try_from(seq).ok()?,
        cmd: cmd.to_vec(),
    };
    match node.handle(&request) {
        Ok(reply) => reply.map(|r| vec![i128::from(r.client), i128::from(r.seq), r.outcome]),
        Err(error) => {
            eprintln!("stopping: {error}");
            std::process::exit(70)
        }
    }
}

fn serve_one<M: Machine>(node: &Shared<M>, stream: TcpStream) -> io::Result<()> {
    stream.set_read_timeout(Some(IDLE))?;
    stream.set_write_timeout(Some(IDLE))?;
    stream.set_nodelay(true)?;
    let mut writer = stream.try_clone()?;
    let mut reader = BufReader::new(stream);
    loop {
        let mut line = String::new();
        let limit = row::MAX_LINE as u64 + 1;
        let read = reader.by_ref().take(limit).read_line(&mut line)?;
        if read == 0 || !line.ends_with('\n') {
            return Ok(());
        }
        // Bad input closes the connection. It never reaches the log.
        let Some(reply) = answer(node, line.trim_end()) else {
            return Ok(());
        };
        writer.write_all(format!("{}\n", row::print(&reply)).as_bytes())?;
    }
}

/// Serve until killed. Prints `listening PORT` once ready.
pub fn serve<M: Machine>(dir: &Path, port: u16, seed: u64) -> io::Result<()>
where
    M::State: Send,
{
    std::fs::create_dir_all(dir)?;
    let storage = FileStorage::open(&dir.join(LOG_NAME))?;
    let genesis = M::genesis(&mut Rng::new(seed));
    let node = Node::<M, _>::open(storage, &genesis, Canary::None).map_err(io::Error::other)?;
    let node: Shared<M> = Arc::new(Mutex::new(node));
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    println!("listening {}", listener.local_addr()?.port());
    io::stdout().flush()?;
    let live = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        if live.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            live.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let (node, live) = (Arc::clone(&node), Arc::clone(&live));
        thread::spawn(move || {
            // A broken connection is the client's problem: it reconnects and retries.
            let _closed = serve_one::<M>(&node, stream);
            live.fetch_sub(1, Ordering::SeqCst);
        });
    }
    Ok(())
}
