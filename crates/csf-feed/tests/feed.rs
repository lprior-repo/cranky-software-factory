use std::{
    error::Error,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

type Outcome = Result<(), Box<dyn Error>>;

const BD: &str = r#"#!/bin/sh
priority=4
if [ -d "$WORLD/reserve" ]; then
  case "$PWD" in
    "$WORLD/tracker") ;;
    "$WORLD/reserve") priority=0; WORLD=$PWD ;;
    *) exit 12 ;;
  esac
fi
cd "$WORLD" && echo "bd $*" >> log
me=nobody
while :; do case $1 in
  --readonly|--sandbox) shift ;;
  --actor) me=$2; shift 2 ;;
  *) break ;;
esac; done
row() { IFS='|' read -r status who kind title < "items/$1"
  printf '{"id":"%s","title":"%s","issue_type":"%s","status":"%s","assignee":"%s","priority":%s}' "$1" "$title" "$kind" "$status" "$who" "$priority"; }
put() { IFS='|' read -r _ _ kind title < "items/$1"; echo "$2|$3|$kind|$title" > "items/$1"; }
case $1 in
  where) cat identity ;;
  ready) sep='['; for f in items/*; do grep -q '^open' "$f" || continue; printf %s "$sep"; row "${f#items/}"; sep=,; done
    [ "$sep" = , ] || printf '['; echo ']' ;;
  blocked) if [ -e blocked ]; then cat blocked; else echo '[]'; fi ;;
  show) printf '['; row "$2"; echo ']' ;;
  heartbeat) grep -q "^in_progress|$me|" "items/$2" ;;
  update) case $3 in
    --claim) if [ -e rival ]; then put "$2" in_progress rival; exit 1; fi; put "$2" in_progress "$me" ;;
    --status) grep -q "^in_progress|$me|" "items/$2" || exit 13; put "$2" open "" ;;
    *) exit 9 ;;
  esac ;;
  *) exit 9 ;;
esac
"#;

const GIT: &str = r#"#!/bin/sh
echo "git $*" >> "$WORLD/log"
case " $* " in *" push "*) exit 99 ;; esac
exec git "$@"
"#;

const FABRO: &str = r#"#!/bin/sh
here=$PWD; cd "$WORLD" && echo "fabro $*" >> log
[ -e fabro-down ] && exit 1
row() { read -r key < "runs/$1/key"
  if [ -f "runs/$1/outcome" ]; then read -r kind reason < "runs/$1/outcome"; else read -r kind reason < outcome; fi
  printf '{"run_id":"%s","status":{"kind":"%s","reason":"%s"},"labels":{"csf-feed":"%s"},' "$1" "$kind" "$reason" "$key"
  printf '"conclusion":{"final_git_commit_sha":"%s"},' "$(git -C "runs/$1/work" rev-parse HEAD)"
  printf '"sandbox":{"instance":{"runtime":{"working_directory":"%s"}}}}' "$WORLD/runs/$1/work"; }
case $2 in
  ps) sep='['; for d in runs/*; do [ -e "$d/key" ] || continue; read -r key < "$d/key"
      case $5 in csf=feed|csf-feed="$key") printf %s "$sep"; row "${d#runs/}"; sep=, ;; esac; done
    [ "$sep" = , ] || printf '['; echo ']' ;;
  run) [ -e refuse ] && exit 1
    id=R$(($(ls runs | wc -l) + 1)); mkdir "runs/$id"
    printf '%s\n' "$@" > "runs/$id/args"
    for arg; do case $arg in csf-feed=*) echo "${arg#csf-feed=}" > "runs/$id/key" ;; esac; done
    git clone -q --depth 100 "file://$here" "runs/$id/work" && cd "runs/$id/work" || exit 1
    [ -e "$WORLD/idle" ] || echo done > work.txt
    git add . && git -c user.name=f -c user.email=f@f commit -q --allow-empty -m step
    [ -e "$WORLD/lie" ] && exit 1
    echo "{\"run_id\":\"$id\"}" ;;
  inspect) [ -d "runs/$3" ] || exit 1; printf '['; row "$3"; echo ']' ;;
  start) ;;
  *) exit 9 ;;
esac
"#;

struct World(PathBuf);

fn sh(cwd: &Path, script: &str) -> Result<String, Box<dyn Error>> {
    let out = Command::new("sh")
        .args(["-ec", script])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .current_dir(cwd)
        .output()?;
    if out.status.success() {
        Ok(String::from_utf8(out.stdout)?.trim().to_owned())
    } else {
        Err(format!("{script}: {}", String::from_utf8_lossy(&out.stderr)).into())
    }
}

impl World {
    fn new(name: &str) -> Result<Self, Box<dyn Error>> {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        if root.exists() {
            fs::remove_dir_all(&root)?;
        }
        for dir in [
            "items",
            "runs",
            "state",
            "tracker/.beads",
            "campaign/cand",
            "campaign/refs/campaign",
        ] {
            fs::create_dir_all(root.join(dir))?;
        }
        for (name, text) in [("bd", BD), ("git", GIT), ("fabro", FABRO)] {
            let path = root.join(name);
            fs::write(&path, text)?;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        }
        sh(&root, "git init -q tracker
            git init -q --bare -b main remote
            git init -q -b main seed; cd seed; echo one > a
            git add .; git -c user.name=t -c user.email=t@t commit -qm one; git push -q ../remote main")?;
        let world = Self(root);
        world.put("tracker/.beads/metadata.json", "{}")?;
        let tracker = world.0.join("tracker/.beads");
        world.put(
            "identity",
            &serde_json::json!({"path": tracker, "prefix": "p"}).to_string(),
        )?;
        world.put("campaign/landed.tsv", "")?;
        world.put("campaign/owners.json", "{}")?;
        world.put("workflow.toml", "")?;
        world.put("reference", "")?;
        world.put("make-catalog", "#!/bin/sh\necho make-catalog >> \"$WORLD/log\"\n[ -e \"$WORLD/no-catalog\" ] && exit 1\nmkdir catalog && cp a catalog/aws-api.catalog\n")?;
        fs::set_permissions(
            world.0.join("make-catalog"),
            fs::Permissions::from_mode(0o755),
        )?;
        world.put("outcome", "succeeded completed\n")?;
        world.put("items/p-a", "open||task|First\n")?;
        let at = |path: &str| world.0.join(path).display().to_string();
        world.put("feed.toml", &format!(
            "tracker='{}'\nbase='{}'\nremote='{}'\nprefix='p-'\ncampaign='{}'\nstate='{}'\nworkflow='{}'
verus='{}'
reference='{}'
catalog='{}'
catalog_inputs=['a']
catalog_build=['{}']
bd='{}'\ngit='{}'\nfabro='{}'\nactor='feeder'\npoll_seconds=1\nwatch_seconds=1\nmin_free_gb=0\ndisks=['{}']\n",
            at("tracker"), at("base"), at("remote"), at("campaign"), at("state"), at("workflow.toml"),
            at("verus"), at("reference"), at("catalog"), at("make-catalog"),
            at("bd"), at("git"), at("fabro"), at("state"),
        ))?;
        Ok(world)
    }

    fn put(&self, path: &str, text: &str) -> Outcome {
        Ok(fs::write(self.0.join(path), text)?)
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.0.join(path)).unwrap_or_default()
    }

    fn command(&self, name: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_csf-feed"));
        command
            .arg("--config")
            .arg(self.0.join("feed.toml"))
            .arg(name)
            .env("WORLD", &self.0)
            .env("GIT_CONFIG_GLOBAL", "/dev/null");
        command
    }

    fn feed(&self, name: &str) -> Result<Output, Box<dyn Error>> {
        Ok(self.command(name).output()?)
    }

    fn daemon(&self) -> Result<Child, Box<dyn Error>> {
        Ok(self.command("run").stdout(Stdio::null()).spawn()?)
    }

    fn status(&self) -> Result<String, Box<dyn Error>> {
        Ok(String::from_utf8(self.feed("status")?.stdout)?)
    }

    fn until(&self, text: &str) -> Outcome {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(30) {
            if self.status()?.contains(text) {
                return Ok(());
            }
            sleep(Duration::from_millis(100));
        }
        Err(format!("never saw `{text}` in:\n{}", self.status()?).into())
    }

    fn launches(&self) -> usize {
        self.read("log")
            .lines()
            .filter(|l| l.starts_with("fabro --json run "))
            .count()
    }
}

fn kill(mut child: Child) -> Outcome {
    child.kill()?;
    child.wait()?;
    Ok(())
}

#[test]
fn brief_exports_verus_only_for_legacy_calls() -> Outcome {
    let w = World::new("brief-env")?;
    w.put(
        "seed/bd",
        "#!/bin/sh\necho '[{\"id\":\"p-a\",\"description\":\"task\"}]'\n",
    )?;
    fs::set_permissions(w.0.join("seed/bd"), fs::Permissions::from_mode(0o755))?;
    let base = sh(&w.0, "git -C seed rev-parse HEAD")?;
    for (path, export) in [
        (Some("bin/my verus"), "export VERUS_BIN='bin/my verus'\n"),
        (None, ""),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_csf-contract"))
            .current_dir(w.0.join("seed"))
            .env("PATH", "./:/usr/bin:/bin")
            .args(["brief", "a", "../tracker"])
            .args(path)
            .output()?;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            w.read("seed/.csf/env"),
            format!("export CSF_BASE={base}\n{export}")
        );
    }
    Ok(())
}

#[test]
fn a_success_becomes_a_local_branch_and_nothing_is_pushed() -> Outcome {
    let w = World::new("success")?;
    let before = sh(&w.0, "git -C remote for-each-ref")?;
    let out = w.feed("once")?;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(sh(&w.0, "git -C base show factory/a:work.txt")?, "done");
    assert_eq!(
        sh(&w.0, "git -C base remote get-url --push origin")?,
        "no-push"
    );
    assert!(w.read("items/p-a").starts_with("in_progress|feeder|"));
    assert!(w.status()?.contains("on factory/a"));
    let at = |path: &str| w.0.join(path).display().to_string();
    let inputs = format!(
        "-I bead=a -I tracker={} -I reference={} -I catalog={} ",
        at("tracker"),
        at("reference"),
        at("catalog")
    );
    assert!(w.read("log").contains(&inputs));
    assert!(!w.read("runs/R1/args").contains("verus="));
    assert!(!w.read("runs/R1/args").contains("gpu_pair"));
    assert_eq!(sh(&w.0, "git -C remote for-each-ref")?, before);
    w.put("items/p-a", "open||task|First\n")?;
    assert!(w.feed("once")?.status.success());
    assert_eq!(w.launches(), 1);
    assert!(w.status()?.contains("result branch waits for review"));
    let log = w.read("log");
    assert!(!log.contains("git push") && !log.contains(" close ") && !log.contains("--force\n"));
    Ok(())
}

#[test]
fn failures_release_the_claim_and_stop_after_two_until_the_base_moves() -> Outcome {
    let w = World::new("failure")?;
    w.put("outcome", "failed workflow_error\n")?;
    for tries in [1, 2, 2] {
        w.feed("once")?;
        assert_eq!(w.launches(), tries);
        assert!(w.read("items/p-a").starts_with("open||"));
    }
    assert!(w.status()?.contains("failed 2 times on this base"));
    assert!(w.status()?.contains("run ended failed (workflow_error)"));
    sh(&w.0, "cd seed; echo two > a; git -c user.name=t -c user.email=t@t commit -qam two; git push -q ../remote main")?;
    w.feed("once")?;
    assert_eq!(w.launches(), 3);
    Ok(())
}

#[test]
fn a_success_without_changes_is_a_failure() -> Outcome {
    let w = World::new("empty")?;
    w.put("idle", "")?;
    assert!(!w.feed("once")?.status.success());
    assert!(w.status()?.contains("changes no files"));
    assert_eq!(sh(&w.0, "git -C base branch --list 'factory/*'")?, "");
    Ok(())
}

#[test]
fn a_restart_reattaches_instead_of_starting_again() -> Outcome {
    let w = World::new("restart")?;
    w.put("outcome", "running\n")?;
    let first = w.daemon()?;
    w.until("run R1 for p-a: running")?;
    assert!(w.status()?.starts_with("feeder   running"));
    assert!(
        !w.feed("once")?.status.success(),
        "a second feeder must be refused"
    );
    kill(first)?;
    assert!(w.status()?.starts_with("feeder   not running"));
    w.put("outcome", "succeeded completed\n")?;
    assert!(w.feed("once")?.status.success());
    assert_eq!(w.launches(), 1);
    Ok(())
}

#[test]
fn a_restart_finds_a_run_whose_id_was_never_saved() -> Outcome {
    let w = World::new("orphan")?;
    w.put("outcome", "running\n")?;
    let first = w.daemon()?;
    w.until("run R1 for p-a: running")?;
    kill(first)?;
    let saved = w.read("state/state.json");
    let earlier = saved.replace("\"stage\": \"running\"", "\"stage\": \"launching\"");
    assert_ne!(saved, earlier);
    w.put("state/state.json", &earlier)?;
    w.put("outcome", "succeeded completed\n")?;
    assert!(w.feed("once")?.status.success());
    assert_eq!(w.launches(), 1);
    Ok(())
}

#[test]
fn a_launch_that_reports_failure_but_created_a_run_is_followed() -> Outcome {
    let w = World::new("lie")?;
    w.put("lie", "")?;
    assert!(w.feed("once")?.status.success());
    assert_eq!(w.launches(), 1);
    Ok(())
}

#[test]
fn a_refused_launch_releases_the_claim() -> Outcome {
    let w = World::new("refuse")?;
    w.put("refuse", "")?;
    assert!(!w.feed("once")?.status.success());
    assert!(w.read("items/p-a").starts_with("open||"));
    assert!(w.status()?.contains("could not start"));
    Ok(())
}

#[test]
fn a_released_item_that_unblocks_the_most_goes_first() -> Outcome {
    let w = World::new("ranking")?;
    w.put("items/p-z", "in_progress|Lewis|task|Long chain\n")?;
    w.put(
        "blocked",
        r#"[{"id":"p-y","status":"open","blocked_by":["p-z"]}]"#,
    )?;
    let next = |w: &World| -> Result<String, Box<dyn Error>> {
        Ok(String::from_utf8(w.feed("plan")?.stdout)?)
    };
    assert!(next(&w)?.contains("next     p-a"));
    w.put("items/p-z", "open||task|Long chain\n")?;
    assert!(next(&w)?.contains("next     p-z"));
    let config = w.read("feed.toml");
    w.put("feed.toml", &format!("first=['a']\n{config}"))?;
    assert!(next(&w)?.contains("next     p-a"));
    w.put("feed.toml", &config)?;
    assert!(w.feed("once")?.status.success());
    assert!(w.read("items/p-z").starts_with("in_progress|feeder|"));
    assert!(w.read("items/p-a").starts_with("open||"));
    Ok(())
}

#[test]
fn the_catalog_is_rebuilt_only_when_its_inputs_change() -> Outcome {
    let w = World::new("catalog")?;
    let builds = |w: &World| {
        w.read("log")
            .lines()
            .filter(|l| *l == "make-catalog")
            .count()
    };
    let push = |w: &World, file: &str| {
        let script = format!(
            "cd seed; echo changed > {file}; git add .
            git -c user.name=t -c user.email=t@t commit -qm next; git push -q ../remote main"
        );
        sh(&w.0, &script)
    };
    assert!(w.feed("once")?.status.success());
    assert_eq!(
        (builds(&w), w.read("catalog/aws-api.catalog").as_str()),
        (1, "one\n")
    );
    push(&w, "unrelated")?;
    w.put("items/p-b", "open||task|Second\n")?;
    assert!(w.feed("once")?.status.success());
    assert_eq!(builds(&w), 1);
    push(&w, "a")?;
    w.put("no-catalog", "")?;
    w.put("items/p-c", "open||task|Third\n")?;
    assert!(
        !w.feed("once")?.status.success(),
        "no run may start on a stale catalog"
    );
    assert!(w.read("items/p-c").starts_with("open||"));
    assert_eq!(w.launches(), 2);
    fs::remove_file(w.0.join("no-catalog"))?;
    assert!(w.feed("once")?.status.success());
    assert_eq!(
        (w.launches(), w.read("catalog/aws-api.catalog").as_str()),
        (3, "changed\n")
    );
    assert_eq!(
        w.read("catalog.commit").trim(),
        sh(&w.0, "git -C remote rev-parse main")?
    );
    Ok(())
}

#[test]
fn contention_leaves_the_item_to_its_owner() -> Outcome {
    let w = World::new("contention")?;
    w.put("rival", "")?;
    assert!(!w.feed("once")?.status.success());
    assert_eq!(w.launches(), 0);
    assert!(w.read("items/p-a").starts_with("in_progress|rival|"));
    assert!(w.status()?.contains("contention: held by rival"));
    assert!(!w.read("log").contains("--status open"));
    Ok(())
}

#[test]
fn an_item_closed_during_its_run_is_not_reopened() -> Outcome {
    let w = World::new("closed")?;
    w.put("outcome", "running\n")?;
    let daemon = w.daemon()?;
    w.until("run R1 for p-a: running")?;
    w.put("items/p-a", "closed|feeder|task|First\n")?;
    w.put("outcome", "failed workflow_error\n")?;
    w.until("p-a failed and released")?;
    kill(daemon)?;
    assert!(w.read("items/p-a").starts_with("closed|"));
    Ok(())
}

#[test]
fn a_stop_file_ends_new_work_but_not_the_current_run() -> Outcome {
    let w = World::new("stop")?;
    w.put("items/p-b", "open||bug|Second\n")?;
    w.put("outcome", "running\n")?;
    let daemon = w.daemon()?;
    w.until("run R1 for p-a: running")?;
    w.put("state/stop", "")?;
    w.put("outcome", "succeeded completed\n")?;
    w.until("stop file present")?;
    assert_eq!(w.launches(), 1);
    assert!(w.status()?.contains("on factory/a"));
    fs::remove_file(w.0.join("state/stop"))?;
    w.until("on factory/b")?;
    w.until("nothing eligible")?;
    kill(daemon)
}

#[test]
fn low_disk_a_silent_fabro_and_a_missing_campaign_all_hold_work() -> Outcome {
    let w = World::new("hold")?;
    let config = w.read("feed.toml");
    w.put(
        "feed.toml",
        &config.replace("min_free_gb=0", "min_free_gb=9000000"),
    )?;
    w.feed("once")?;
    assert!(w.status()?.contains("paused:"));
    w.put("feed.toml", &config)?;
    w.put("fabro-down", "")?;
    assert!(!w.feed("once")?.status.success());
    fs::remove_file(w.0.join("fabro-down"))?;
    fs::remove_file(w.0.join("campaign/landed.tsv"))?;
    assert!(!w.feed("once")?.status.success());
    w.put("campaign/landed.tsv", "a\tsha\tsha\n")?;
    assert!(w.feed("once")?.status.success());
    assert!(w.status()?.contains("owned by the campaign as a"));
    assert!(!w.read("log").contains("--claim"));
    Ok(())
}

#[test]
fn a_live_run_missing_from_the_state_blocks_a_second_one() -> Outcome {
    let w = World::new("stray")?;
    w.put("outcome", "running\n")?;
    let daemon = w.daemon()?;
    w.until("run R1 for p-a: running")?;
    kill(daemon)?;
    fs::remove_file(w.0.join("state/state.json"))?;
    w.put("items/p-b", "open||task|Second\n")?;
    w.feed("once")?;
    assert_eq!(w.launches(), 1);
    assert!(w.status()?.contains("waiting for run R1"));
    w.put("state/state.json", "{broken")?;
    assert!(
        !w.feed("once")?.status.success(),
        "a damaged state must not start afresh"
    );
    Ok(())
}

#[test]
fn a_plan_changes_nothing() -> Outcome {
    let w = World::new("plan")?;
    let out = String::from_utf8(w.feed("plan")?.stdout)?;
    assert!(out.contains("next     p-a"), "{out}");
    assert!(!w.0.join("base").exists() && !w.0.join("state/state.json").exists());
    let log = w.read("log");
    assert!(!log.contains("update") && !log.contains("fabro"), "{log}");
    Ok(())
}

#[test]
fn a_wrong_or_redirected_tracker_never_refreshes_or_claims() -> Outcome {
    let w = World::new("wrong-tracker")?;
    let identity = w.read("identity");
    for wrong in [
        identity.replace("\"p\"", "\"other\""),
        identity.replace("tracker/", "other/"),
    ] {
        assert_ne!(wrong, identity);
        w.put("identity", &wrong)?;
        for action in ["plan", "once"] {
            let out = w.feed(action)?;
            assert!(!out.status.success());
            assert!(String::from_utf8(out.stderr)?.contains("tracker"));
        }
    }
    w.put("identity", &identity)?;
    w.put("tracker/.beads/redirect", "elsewhere")?;
    let before = w.read("log");
    assert!(!w.feed("once")?.status.success());
    assert_eq!(w.read("log"), before);
    assert!(!w.0.join("base").exists());
    assert!(!before.contains("--claim"));
    assert_eq!(w.launches(), 0);
    Ok(())
}

#[test]
fn run_waits_for_a_tracker_then_drains_in_order() -> Outcome {
    let w = World::new("recover-tracker")?;
    w.put("items/p-b", "open||task|Second\n")?;
    let metadata = "tracker/.beads/metadata.json";
    fs::remove_file(w.0.join(metadata))?;
    let daemon = w.daemon()?;
    let result = (|| -> Outcome {
        w.until("waiting for tracker")?;
        assert!(w.read("log").is_empty());
        w.put(metadata, "{}")?;
        w.until("nothing eligible")?;
        assert_eq!(w.launches(), 2);
        let log = w.read("log");
        let first = log
            .find("update p-a --claim")
            .ok_or("missing first claim")?;
        let second = log
            .find("update p-b --claim")
            .ok_or("missing second claim")?;
        assert!(first < second);
        Ok(())
    })();
    kill(daemon)?;
    result
}

#[path = "feed/gpu.rs"]
mod gpu;

#[path = "feed/parallel.rs"]
mod parallel;

#[path = "feed/reserve.rs"]
mod reserve;
