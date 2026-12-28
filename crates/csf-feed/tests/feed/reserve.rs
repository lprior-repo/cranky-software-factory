use super::{fs, kill, sh, Error, Outcome, World};

fn dual(name: &str) -> Result<World, Box<dyn Error>> {
    let w = World::new(name)?;
    sh(
        &w.0,
        "git init -q reserve; mkdir reserve/.beads reserve/items",
    )?;
    let reserve = w.0.join("reserve");
    w.put("reserve/.beads/metadata.json", "{}")?;
    w.put(
        "reserve/identity",
        &serde_json::json!({"path":reserve.join(".beads"),"prefix":"reserve"}).to_string(),
    )?;
    w.put("reserve/items/reserve-rv001", "open||task|Reserve\n")?;
    w.put(
        "feed.toml",
        &format!(
            "reserve_tracker='{}'\n{}",
            reserve.display(),
            w.read("feed.toml")
        ),
    )?;
    Ok(w)
}

fn no_claim(w: &World) {
    assert_eq!(w.launches(), 0);
    for file in ["log", "reserve/log"] {
        assert!(!w.read(file).contains("--claim"));
    }
}

#[test]
fn conflicting_short_ids_never_share_a_branch() -> Outcome {
    let w = dual("reserve-collision")?;
    fs::rename(w.0.join("items/p-a"), w.0.join("items/p-rv001"))?;
    w.feed("once")?;
    no_claim(&w);
    Ok(())
}

#[test]
fn missing_or_misdirected_reserve_blocks_dispatch() -> Outcome {
    let w = dual("reserve-identity")?;
    let identity = w.read("reserve/identity");
    for wrong in [
        identity.replace("\"reserve\"", "\"other\""),
        identity.replace("reserve/.beads", "tracker/.beads"),
    ] {
        assert_ne!(wrong, identity);
        w.put("reserve/identity", &wrong)?;
        assert!(!w.feed("once")?.status.success());
    }
    w.put("reserve/identity", &identity)?;
    fs::remove_file(w.0.join("reserve/.beads/metadata.json"))?;
    assert!(!w.feed("once")?.status.success());
    no_claim(&w);
    Ok(())
}

#[test]
fn start_must_pass_the_selected_tracker() -> Outcome {
    let w = dual("reserve-start")?;
    w.put(
        "feed.toml",
        &format!(
            "start=['run','--label','csf-feed={{key}}','-I','bead={{id}}']\n{}",
            w.read("feed.toml")
        ),
    )?;
    let output = w.feed("once")?;
    assert!(!output.status.success());
    assert!(String::from_utf8(output.stderr)?.contains("tracker"));
    no_claim(&w);
    Ok(())
}

#[test]
fn primary_precedes_higher_priority_reserve_and_restart_releases_in_place() -> Outcome {
    let w = dual("reserve-order")?;
    assert!(w.feed("once")?.status.success());
    assert_eq!(w.launches(), 1);
    assert!(w.read("items/p-a").starts_with("in_progress|feeder|"));
    assert!(w.read("reserve/items/reserve-rv001").starts_with("open||"));
    w.put("runs/R1/outcome", "succeeded completed\n")?;
    w.put("outcome", "running\n")?;
    let daemon = w.daemon()?;
    let running = w.until("run R2 for reserve-rv001: running");
    kill(daemon)?;
    running?;
    assert!(w
        .read("reserve/items/reserve-rv001")
        .starts_with("in_progress|feeder|"));
    let log = w.read("log");
    for (file, root, id, short) in [
        ("log", "tracker", "p-a", "a"),
        ("reserve/log", "reserve", "reserve-rv001", "rv001"),
    ] {
        let calls = w.read(file);
        assert!(calls.contains("ready --json --limit 0 --brief"));
        assert!(calls.contains(&format!("update {id} --claim")));
        let inputs = format!("-I bead={short} -I tracker={} ", w.0.join(root).display());
        assert!(
            log.lines()
                .any(|line| line.starts_with("fabro --json run ") && line.contains(&inputs)),
            "{log}"
        );
    }
    w.put("outcome", "failed workflow_error\n")?;
    assert!(!w.feed("once")?.status.success());
    assert_eq!(w.launches(), 2);
    assert!(w
        .read("reserve/log")
        .contains("update reserve-rv001 --status open"));
    assert!(w.read("reserve/items/reserve-rv001").starts_with("open||"));
    assert!(w.read("items/p-a").starts_with("in_progress|feeder|"));
    Ok(())
}
