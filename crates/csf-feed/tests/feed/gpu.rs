use super::{kill, Error, Outcome, World};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct Job {
    run: String,
    gpu_pair: String,
}

#[derive(Deserialize)]
struct Saved {
    current: Job,
    parallel: Vec<Job>,
}

fn fill(w: &World, last: &str) -> Outcome {
    let daemon = w.daemon()?;
    let result = w.until(last);
    kill(daemon)?;
    result
}

fn routes(w: &World) -> Result<BTreeMap<String, String>, Box<dyn Error>> {
    let state: Saved = serde_json::from_str(&w.read("state/state.json"))?;
    let mut routes = BTreeMap::new();
    for Job { run, gpu_pair } in std::iter::once(state.current).chain(state.parallel) {
        assert!(matches!(gpu_pair.as_str(), "normal" | "reverse"));
        let args = w.read(&format!("runs/{run}/args"));
        let input = format!("gpu_pair={gpu_pair}");
        assert_eq!(args.matches("gpu_pair").count(), 1, "{run}: {args}");
        assert!(
            args.lines()
                .collect::<Vec<_>>()
                .windows(2)
                .any(|pair| pair == ["-I", input.as_str()]),
            "{run}: {args}"
        );
        assert!(routes.insert(run, gpu_pair).is_none());
    }
    Ok(routes)
}

#[test]
fn eight_dispatches_split_evenly_and_refill_the_minority_after_restart() -> Outcome {
    let w = World::new("gpu-refill")?;
    w.put(
        "feed.toml",
        &format!("balance_gpus=true\nmax_parallel=8\n{}", w.read("feed.toml")),
    )?;
    w.put("outcome", "running\n")?;
    for letter in 'b'..='j' {
        w.put(&format!("items/p-{letter}"), "open||task|Ready\n")?;
    }
    fill(&w, "current  p-h run R8,")?;
    assert_eq!(w.launches(), 8);
    let mut expected = routes(&w)?;
    assert_eq!(expected.len(), 8);
    assert_eq!(
        expected.values().filter(|pair| *pair == "reverse").count(),
        4
    );
    let finished: Vec<_> = expected
        .iter()
        .filter(|(_, pair)| *pair == "normal")
        .take(2)
        .map(|(run, _)| run.clone())
        .collect();
    for run in finished {
        w.put(&format!("runs/{run}/outcome"), "succeeded completed\n")?;
        expected.remove(&run);
    }
    fill(&w, "current  p-j run R10,")?;
    assert_eq!(w.launches(), 10);
    for run in ["R9", "R10"] {
        expected.insert(run.to_owned(), "normal".to_owned());
    }
    assert_eq!(routes(&w)?, expected);
    Ok(())
}

#[test]
fn a_legacy_job_without_a_pair_counts_as_normal_on_restart() -> Outcome {
    let w = World::new("gpu-legacy")?;
    w.put("outcome", "running\n")?;
    fill(&w, "run R1 for p-a: running")?;
    let mut state: serde_json::Value = serde_json::from_str(&w.read("state/state.json"))?;
    state
        .get_mut("current")
        .and_then(serde_json::Value::as_object_mut)
        .ok_or("missing current job")?
        .remove("gpu_pair");
    w.put("state/state.json", &state.to_string())?;
    w.put(
        "feed.toml",
        &format!("balance_gpus=true\nmax_parallel=2\n{}", w.read("feed.toml")),
    )?;
    w.put("items/p-b", "open||task|Ready\n")?;
    fill(&w, "current  p-b run R2,")?;
    assert_eq!(w.launches(), 2);
    assert!(w.read("runs/R2/args").contains("-I\ngpu_pair=reverse\n"));
    Ok(())
}
