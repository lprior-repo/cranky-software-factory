//! The command line every slice binary shares. Gates read its `key=value` output.

use crate::{
    machine::{step_row, Machine},
    node::Canary,
    row, sim, tcp, twin,
};
use std::{
    collections::BTreeMap,
    io::{self, BufRead, Write},
    path::PathBuf,
    process::ExitCode,
};

const USAGE: &str = "usage: replay STATE_LEN | sim --seeds N [--from S] [--canary NAME] \
| serve --dir D [--port P] [--seed S] | twin --dir D [--seed S] [--steps N]";

struct Args(BTreeMap<String, String>);

impl Args {
    fn parse(raw: &[String]) -> Result<Self, String> {
        raw.chunks(2)
            .map(|pair| match pair {
                [key, value] => key
                    .strip_prefix("--")
                    .map(|k| (k.to_owned(), value.clone()))
                    .ok_or_else(|| format!("unexpected `{key}`")),
                _ => Err("an option is missing its value".to_owned()),
            })
            .collect::<Result<_, _>>()
            .map(Self)
    }

    fn number(&self, key: &str, default: u64) -> Result<u64, String> {
        self.0.get(key).map_or(Ok(default), |v| {
            v.parse().map_err(|_| format!("bad --{key}"))
        })
    }

    fn dir(&self) -> Result<PathBuf, String> {
        self.0
            .get("dir")
            .map(PathBuf::from)
            .ok_or_else(|| "missing --dir".to_owned())
    }
}

/// Read `state... cmd...` lines, write `state... outcome` lines, or `-` if illegal.
/// Expected results never pass through here, so a slice cannot echo them back.
fn replay<M: Machine>(state_len: usize) -> Result<(), String> {
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        let result = row::parse(&line)
            .and_then(|fields| {
                let (state, cmd) = fields.split_at_checked(state_len)?;
                step_row::<M>(state, cmd)
            })
            .map_or_else(|| "-".to_owned(), |row| row::print(&row));
        writeln!(out, "{result}")
            .and_then(|()| out.flush())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn simulate<M: Machine>(args: &Args) -> Result<(), String> {
    let canary = match args.0.get("canary") {
        None => Canary::None,
        Some(name) => Canary::BUGS
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, bug)| *bug)
            .ok_or_else(|| format!("unknown canary `{name}`"))?,
    };
    let from = args.number("from", 0)?;
    let seeds = args.number("seeds", 1)?;
    let mut faults = sim::Faults::default();
    let mut outcomes = BTreeMap::new();
    let (mut commits, mut trace) = (0, crate::wal::SEED);
    for seed in from..from.saturating_add(seeds) {
        let report =
            sim::run_seed::<M>(seed, canary).map_err(|why| format!("seed {seed} failed: {why}"))?;
        faults.add(&report.faults);
        commits += report.commits;
        for (outcome, count) in report.outcomes {
            *outcomes.entry(outcome).or_insert(0u64) += count;
        }
        trace = crate::wal::fnv(trace, &report.trace.to_le_bytes());
    }
    println!(
        "sim machine={} from={from} seeds={seeds} trace={trace:016x} commits={commits}",
        M::NAME
    );
    println!(
        "faults dropped={} duplicated={} reordered={} crashes={} torn={} corrupted={} failed_syncs={} retries={}",
        faults.dropped, faults.duplicated, faults.reordered, faults.crashes, faults.torn,
        faults.corrupted, faults.failed_syncs, faults.retries
    );
    let counts: Vec<String> = outcomes.iter().map(|(k, v)| format!("{k}={v}")).collect();
    println!("outcomes {}", counts.join(" "));
    Ok(())
}

fn dispatch<M: Machine>(raw: &[String]) -> Result<(), String>
where
    M::State: Send,
{
    let (command, rest) = raw.split_first().ok_or(USAGE)?;
    if command == "replay" {
        let len = rest.first().and_then(|n| n.parse().ok()).ok_or(USAGE)?;
        return replay::<M>(len);
    }
    let args = Args::parse(rest)?;
    match command.as_str() {
        "sim" => simulate::<M>(&args),
        "serve" => {
            let port = u16::try_from(args.number("port", 0)?).map_err(|e| e.to_string())?;
            tcp::serve::<M>(&args.dir()?, port, args.number("seed", 1)?).map_err(|e| e.to_string())
        }
        "twin" => {
            let r = twin::run::<M>(
                &args.dir()?,
                args.number("seed", 1)?,
                args.number("steps", 150)?,
            )?;
            println!(
                "twin machine={} lockstep={} concurrent={} kills={} duplicates={} hangups={}",
                M::NAME,
                r.lockstep,
                r.concurrent,
                r.kills,
                r.duplicates,
                r.hangups
            );
            Ok(())
        }
        _ => Err(USAGE.to_owned()),
    }
}

/// Entry point for a slice binary: `fn main() -> ExitCode { csf_kit::run::<MySlice>() }`.
#[must_use]
pub fn run<M: Machine>() -> ExitCode
where
    M::State: Send,
{
    let raw: Vec<String> = std::env::args().skip(1).collect();
    match dispatch::<M>(&raw) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
