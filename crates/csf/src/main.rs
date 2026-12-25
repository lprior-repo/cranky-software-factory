//! `csf`: the gates that decide whether a slice is done.

mod gates;
mod lock;
mod parse;
mod proc;
mod rules;

use gates::{Gate, Slice, FUZZ, GATES, SPEC};
use std::{path::PathBuf, process::ExitCode, time::Instant};

const USAGE: &str = "usage: csf <command> <slice> [gate...]

  list                    show every gate and what it proves
  spec SLICE              gates that judge the specification alone
  freeze SLICE            lock the approved specification
  gate SLICE NAME...      run the named gates
  verify SLICE            run every exact gate
  certify SLICE           frozen spec, every exact gate, then fuzzing

SLICE names a directory below ./slices. Logs go to .csf/logs/SLICE/.";

fn slice(name: &str) -> Result<Slice, String> {
    let plain = !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !plain {
        return Err(format!("bad slice name `{name}`"));
    }
    let root = PathBuf::from(".");
    let dir = root.join("slices").join(name);
    dir.join("slice.md")
        .is_file()
        .then(|| Slice { name: name.to_owned(), root, dir })
        .ok_or_else(|| format!("no slices/{name}/slice.md here"))
}

fn named(name: &str) -> Result<&'static Gate, String> {
    GATES.iter().chain([&FUZZ]).find(|g| g.name == name).ok_or_else(|| format!("unknown gate `{name}`"))
}

const LOCKED: Gate =
    Gate { name: "locked", proves: "the specification is the approved one", run: gates::locked };

/// Run all of them even after a failure: one report beats one error per loop.
fn run(slice: &Slice, chosen: &[&Gate]) -> Result<(), String> {
    let mut failed = Vec::new();
    for gate in chosen {
        let started = Instant::now();
        let verdict = (gate.run)(slice);
        let seconds = started.elapsed().as_secs_f32();
        match verdict {
            Ok(proof) => println!("PASS {:<9} {seconds:>6.1}s  {proof}", gate.name),
            Err(why) => {
                println!("FAIL {:<9} {seconds:>6.1}s  {why}", gate.name);
                failed.push(gate.name);
            }
        }
    }
    if failed.is_empty() && !chosen.is_empty() {
        println!("ACCEPTED {} by {} gates", slice.name, chosen.len());
        Ok(())
    } else {
        Err(format!("REJECTED {}: {}", slice.name, failed.join(", ")))
    }
}

fn dispatch(args: &[&str]) -> Result<(), String> {
    match args {
        ["list"] => {
            for gate in [&LOCKED].into_iter().chain(&GATES).chain([&FUZZ]) {
                println!("{:<10} {}", gate.name, gate.proves);
            }
            Ok(())
        }
        ["freeze", name] => lock::freeze(&slice(name)?).map(|done| println!("{done}")),
        ["spec", name] => {
            let chosen = SPEC.iter().map(|g| named(g)).collect::<Result<Vec<_>, _>>()?;
            run(&slice(name)?, &chosen)
        }
        ["gate", name, wanted @ ..] => {
            let chosen = wanted.iter().map(|g| named(g)).collect::<Result<Vec<_>, _>>()?;
            run(&slice(name)?, &chosen)
        }
        ["verify", name] => run(&slice(name)?, &GATES.iter().collect::<Vec<_>>()),
        ["certify", name] => {
            let chosen: Vec<&Gate> = [&LOCKED].into_iter().chain(&GATES).chain([&FUZZ]).collect();
            run(&slice(name)?, &chosen)
        }
        _ => Err(USAGE.to_owned()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match dispatch(&args.iter().map(String::as_str).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
