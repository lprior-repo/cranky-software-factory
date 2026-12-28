use super::{sleep, Child, Duration, Error, Instant, Outcome, World};
use serde::Deserialize;
use std::{collections::BTreeMap, fs};

#[derive(Deserialize)]
struct Job {
    id: String,
    run: String,
    stage: String,
}

#[derive(Deserialize)]
struct Saved {
    current: Job,
    parallel: Vec<Job>,
}

fn nine(name: &str) -> Result<World, Box<dyn Error>> {
    let w = World::new(name)?;
    w.put(
        "feed.toml",
        &format!("max_parallel = 8\n{}", w.read("feed.toml")),
    )?;
    w.put("outcome", "running\n")?;
    for letter in 'b'..='i' {
        w.put(&format!("items/p-{letter}"), "open||task|Ready\n")?;
    }
    Ok(w)
}

struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn during_run(w: &World, check: impl FnOnce() -> Outcome) -> Outcome {
    let _daemon = Daemon(w.daemon()?);
    check()
}

fn running(w: &World) -> Result<BTreeMap<String, String>, Box<dyn Error>> {
    let state: Saved = serde_json::from_str(&w.read("state/state.json"))?;
    assert_eq!(state.parallel.len(), 7);
    let status = w.status()?;
    assert_eq!(
        status
            .lines()
            .filter(|line| line.starts_with("current "))
            .count(),
        8
    );
    let mut jobs = BTreeMap::new();
    for job in std::iter::once(state.current).chain(state.parallel) {
        assert_eq!(job.stage, "running");
        assert!(
            status.contains(&format!("current  {} run {},", job.id, job.run)),
            "{status}"
        );
        assert!(w
            .read(&format!("items/{}", job.id))
            .starts_with("in_progress|feeder|"));
        assert!(jobs.insert(job.id, job.run).is_none());
    }
    Ok(jobs)
}

fn wait_for_inspections(w: &World) -> Outcome {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(30) {
        let log = w.read("log");
        if (1..=8).all(|n| log.matches(&format!("fabro --json inspect R{n}")).count() >= 2) {
            return Ok(());
        }
        sleep(Duration::from_millis(100));
    }
    Err(format!("missing repeated inspections: {}", w.status()?).into())
}

#[test]
fn eight_slots_resume_and_refill_one_after_stop_is_lifted() -> Outcome {
    let w = nine("parallel")?;
    during_run(&w, || wait_for_inspections(&w))?;
    let mut jobs = running(&w)?;
    assert_eq!(w.launches(), 8);
    let log = w.read("log");
    for (letter, n) in ('a'..='h').zip(1..=8) {
        assert_eq!(log.matches(&format!("-I bead={letter} ")).count(), 1);
        assert_eq!(jobs.get(&format!("p-{letter}")), Some(&format!("R{n}")));
    }
    assert!(w.read("items/p-i").starts_with("open||"));
    fs::rename(w.0.join("log"), w.0.join("first-log"))?;
    during_run(&w, || {
        wait_for_inspections(&w)?;
        assert_eq!(running(&w)?, jobs);
        assert_eq!(w.launches(), 0);
        w.put("state/stop", "")?;
        w.put("runs/R5/outcome", "succeeded completed\n")?;
        w.until("on factory/e")?;
        w.until("stop file present")?;
        assert_eq!(w.launches(), 0);
        assert!(w.read("items/p-i").starts_with("open||"));
        fs::remove_file(w.0.join("state/stop"))?;
        w.until("current  p-i run R9,")?;
        jobs.remove("p-e");
        jobs.insert("p-i".to_owned(), "R9".to_owned());
        assert_eq!(running(&w)?, jobs);
        assert_eq!(w.launches(), 1);
        assert!(w.read("log").contains("-I bead=i "));
        Ok(())
    })
}

#[test]
fn an_unknown_live_run_blocks_refill_beside_seven_known_runs() -> Outcome {
    let w = nine("parallel-stray")?;
    during_run(&w, || wait_for_inspections(&w))?;
    let mut state: serde_json::Value = serde_json::from_str(&w.read("state/state.json"))?;
    let stray = state
        .get_mut("parallel")
        .and_then(serde_json::Value::as_array_mut)
        .and_then(Vec::pop)
        .ok_or("missing parallel job")?;
    let run = stray
        .get("run")
        .and_then(serde_json::Value::as_str)
        .ok_or("missing run")?;
    w.put("state/state.json", &state.to_string())?;
    during_run(&w, || w.until(&format!("waiting for run {run}")))?;
    assert_eq!(w.launches(), 8);
    assert!(w.read("items/p-i").starts_with("open||"));
    Ok(())
}
