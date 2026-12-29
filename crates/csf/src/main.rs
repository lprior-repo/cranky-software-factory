mod base;
mod comments;
mod gates;
mod lean;
mod lock;
mod new;
mod parse;
mod pressure;
mod proc;
mod repo;
mod rules;
mod sources;

use gates::{Gate, Slice, FUZZ, GATES, SPEC};
use repo::Change;
use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    time::Instant,
};

const USAGE: &str = "usage: csf <command> <slice> [gate...]

  list                    show every gate and what it proves
  new SLICE               scaffold slices/SLICE here, never overwriting a file
  spec SLICE              gates that judge the specification alone
  freeze SLICE            lock the approved specification
  gate SLICE NAME...      run the named gates
  verify SLICE            run every exact gate
  certify SLICE           frozen spec, every exact gate, then fuzzing

  sources DIR             clone the pinned source of every tool
  repo spec|freeze|verify|certify ID
                          the same for a change to an existing repository,
                          compared with the commit in CSF_BASE
  repo gate ID NAME...    run the named gates on that change
  CSF_REPO_PROFILE        full (default), streamlined, or remap (scoped reserve workflow only)

SLICE names a directory below ./slices. Logs go to .csf/logs/SLICE/.";

fn slice(name: &str) -> Result<Slice, String> {
    let plain = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !plain {
        return Err(format!("bad slice name `{name}`"));
    }
    let root = PathBuf::from(".");
    let dir = root.join("slices").join(name);
    dir.join("slice.md")
        .is_file()
        .then(|| Slice {
            name: name.to_owned(),
            root,
            dir,
        })
        .ok_or_else(|| format!("no slices/{name}/slice.md here"))
}

fn named(name: &str) -> Result<&'static Gate<Slice>, String> {
    GATES
        .iter()
        .chain([&FUZZ])
        .find(|g| g.name == name)
        .ok_or_else(|| format!("unknown gate `{name}`"))
}

const LOCKED: Gate<Slice> = Gate {
    name: "locked",
    proves: "the specification is the approved one",
    run: gates::locked,
};

fn run<T>(name: &str, subject: &T, chosen: &[&Gate<T>]) -> Result<(), String> {
    evaluate(name, subject, chosen, false)
}

fn evaluate<T>(
    name: &str,
    subject: &T,
    chosen: &[&Gate<T>],
    stop_on_failure: bool,
) -> Result<(), String> {
    let mut failed = Vec::new();
    for gate in chosen {
        let started = Instant::now();
        let verdict = (gate.run)(subject);
        let seconds = started.elapsed().as_secs_f32();
        match verdict {
            Ok(proof) => println!("PASS {:<9} {seconds:>6.1}s  {proof}", gate.name),
            Err(why) => {
                println!("FAIL {:<9} {seconds:>6.1}s  {why}", gate.name);
                failed.push(gate.name);
                if stop_on_failure {
                    break;
                }
            }
        }
    }
    if failed.is_empty() && !chosen.is_empty() {
        println!("ACCEPTED {} by {} gates", name, chosen.len());
        Ok(())
    } else {
        Err(format!("REJECTED {}: {}", name, failed.join(", ")))
    }
}

fn check_stage(stage: &str, args: &[&str]) -> Result<(), String> {
    let permitted = match (stage, args) {
        ("diagnostic", ["repo", "spec", _]) => true,
        ("diagnostic", ["repo", "gate", _, gates @ ..]) => {
            gates.iter().all(|g| !matches!(*g, "test" | "mutants"))
        }
        ("freeze" | "verify" | "certify", ["repo", action, _]) => stage == *action,
        _ => false,
    };
    if permitted {
        Ok(())
    } else {
        Err(format!("REJECTED: CSF_REPO_STAGE={stage} does not permit this command; use targeted tests and leave full gates to the workflow"))
    }
}

fn dispatch(args: &[&str]) -> Result<(), String> {
    if args.first() == Some(&"repo") {
        if let Some(stage) = std::env::var_os("CSF_REPO_STAGE") {
            check_stage(stage.to_str().ok_or("invalid CSF_REPO_STAGE")?, args)?;
        }
    }
    match args {
        ["list"] => {
            for gate in [&LOCKED].into_iter().chain(&GATES).chain([&FUZZ]) {
                println!("{:<10} {}", gate.name, gate.proves);
            }
            Ok(())
        }
        ["sources", dir] => sources::sync(&PathBuf::from(dir)),
        ["new", name] => new::slice(Path::new("."), name).map(|done| println!("{done}")),
        ["freeze", name] => gates::freeze(&slice(name)?).map(|done| println!("{done}")),
        ["spec", name] => {
            let chosen = SPEC
                .iter()
                .map(|g| named(g))
                .collect::<Result<Vec<_>, _>>()?;
            run(name, &slice(name)?, &chosen)
        }
        ["gate", name, wanted @ ..] => {
            let chosen = wanted
                .iter()
                .map(|g| named(g))
                .collect::<Result<Vec<_>, _>>()?;
            run(name, &slice(name)?, &chosen)
        }
        ["verify", name] => run(name, &slice(name)?, &GATES.iter().collect::<Vec<_>>()),
        ["certify", name] => {
            let chosen: Vec<&Gate<Slice>> =
                [&LOCKED].into_iter().chain(&GATES).chain([&FUZZ]).collect();
            run(name, &slice(name)?, &chosen)
        }
        ["repo", "gate", id, wanted @ ..] => {
            let change = Change::open(id)?;
            if change.profile == repo::Profile::Remap {
                return Err("remap requires the workflow's verify or certify stage".into());
            }
            let find = |name: &&str| {
                if !change.profile.includes(name) {
                    return Err(format!("{name} is not part of the streamlined profile"));
                }
                repo::GATES
                    .iter()
                    .chain([&repo::LOCKED])
                    .find(|g| g.name == *name)
                    .ok_or_else(|| format!("unknown gate `{name}`"))
            };
            let chosen = wanted.iter().map(find).collect::<Result<Vec<_>, _>>()?;
            run(id, &change, &chosen)
        }
        ["repo", action, id] => repository(action, id),
        _ => Err(USAGE.to_owned()),
    }
}

fn repository(action: &str, id: &str) -> Result<(), String> {
    let change = Change::open(id)?;
    let exact = || {
        repo::GATES
            .iter()
            .filter(|g| change.profile.includes(g.name))
    };
    let label = match change.profile {
        repo::Profile::Full => id.to_owned(),
        repo::Profile::Streamlined => format!("{id} [streamlined, not full certification]"),
        repo::Profile::Remap => {
            if !matches!(action, "verify" | "certify")
                || std::env::var("CSF_REPO_STAGE").as_deref() != Ok(action)
            {
                return Err("remap requires the workflow's verify or certify stage".into());
            }
            let tests = if action == "certify" {
                repo::GATES
                    .iter()
                    .find(|g| g.name == "test")
                    .ok_or("missing test gate")?
            } else {
                &repo::FOCUSED
            };
            return evaluate(
                &format!("{id} [offline remap {action}, not formal certification]"),
                &change,
                &exact().chain([tests]).collect::<Vec<_>>(),
                true,
            );
        }
    };
    let sealed = std::env::var_os("CSF_REPO_STAGE").is_some();
    match action {
        "spec" => run(
            &label,
            &change,
            &repo::SPEC
                .iter()
                .filter(|g| change.profile.includes(g.name))
                .collect::<Vec<_>>(),
        ),
        "freeze" => repo::freeze(&change).map(|done| println!("{done}")),
        "verify" => evaluate(&label, &change, &exact().collect::<Vec<_>>(), sealed),
        "certify" => evaluate(
            &label,
            &change,
            &[&repo::LOCKED]
                .into_iter()
                .chain(exact())
                .collect::<Vec<_>>(),
            sealed,
        ),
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
