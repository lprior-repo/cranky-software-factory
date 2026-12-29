use crate::{
    config::Config,
    core::{catalog, Bead, Blocked, Catalog, Current, Stage, State},
};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

const QUICK: u64 = 120;
const NETWORK: u64 = 3600;
const NO_PUSH: &str = "no-push";
const HERE: &str = "csf-base";
const CATALOG: &str = "aws-api.catalog";
const UNBORN: &str = "0000000000000000000000000000000000000000";

pub struct World<'a>(pub &'a Config);

struct Ran {
    code: i32,
    out: String,
    err: String,
}

impl Ran {
    fn good(self, what: &str) -> Result<String, String> {
        if self.code == 0 {
            Ok(self.out)
        } else {
            let text = if self.err.trim().is_empty() {
                self.out
            } else {
                self.err
            };
            let brief: String = text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(300)
                .collect();
            Err(format!("{what} exited {}: {brief}", self.code))
        }
    }
}

fn run<S: AsRef<OsStr>>(
    cwd: &Path,
    seconds: u64,
    program: &str,
    args: &[S],
) -> Result<Ran, String> {
    let output = Command::new("timeout")
        .args(["--kill-after=10", &seconds.to_string(), program])
        .args(args)
        .current_dir(cwd)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot start {program} in {}: {e}", cwd.display()))?;
    match output.status.code() {
        Some(124 | 137) | None => Err(format!("{program} hit its {seconds}s limit or was killed")),
        Some(126 | 127) => Err(format!("{program} is not installed")),
        Some(code) => Ok(Ran {
            code,
            out: String::from_utf8_lossy(&output.stdout).into_owned(),
            err: String::from_utf8_lossy(&output.stderr).into_owned(),
        }),
    }
}

fn json(text: &str, what: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|e| format!("{what} printed bad JSON: {e}"))
}

fn text(value: &Value, pointer: &str) -> Option<String> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn sha(text: &str) -> Result<String, String> {
    let sha = text.split_whitespace().next().unwrap_or_default();
    if sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(sha.to_owned())
    } else {
        Err(format!("not a commit id: `{sha}`"))
    }
}

pub struct Run {
    pub id: String,
    pub kind: String,
    pub reason: String,
    pub key: String,
    pub commit: Option<String>,
    pub workspace: Option<PathBuf>,
}

impl Run {
    fn read(value: &Value) -> Result<Self, String> {
        Ok(Self {
            id: text(value, "/run_id").ok_or("fabro reported a run without an id")?,
            kind: text(value, "/status/kind").ok_or("fabro reported a run without a status")?,
            reason: text(value, "/status/reason").unwrap_or_default(),
            key: text(value, "/labels/csf-feed").unwrap_or_default(),
            commit: text(value, "/conclusion/final_git_commit_sha"),
            workspace: text(value, "/sandbox/instance/runtime/working_directory")
                .map(PathBuf::from),
        })
    }

    pub fn terminal(&self) -> bool {
        matches!(self.kind.as_str(), "succeeded" | "failed" | "dead")
    }
}

impl World<'_> {
    pub fn now(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    }

    pub fn stopped(&self) -> bool {
        self.0.state.join("stop").exists()
    }

    pub fn free(&self) -> Result<u64, String> {
        let mut least = u64::MAX;
        for disk in &self.0.disks {
            let place = disk
                .ancestors()
                .find(|p| p.exists())
                .ok_or("no such disk")?;
            let args = [
                OsStr::new("--output=avail"),
                OsStr::new("-B1"),
                place.as_os_str(),
            ];
            let out = run(Path::new("/"), QUICK, "df", &args)?.good("df")?;
            let free = out
                .lines()
                .last()
                .and_then(|l| l.trim().parse().ok())
                .ok_or("df printed no number")?;
            least = least.min(free);
        }
        Ok(least)
    }

    fn bd(&self, id: &str, args: &[&str]) -> Result<Ran, String> {
        run(self.0.tracker_for(id)?, QUICK, &self.0.bd, args)
    }

    pub fn check_tracker(&self) -> Result<(), String> {
        self.check_source(&self.0.prefix)
    }

    pub fn check_source(&self, id: &str) -> Result<(), String> {
        let root = self.0.tracker_for(id)?;
        let expected = if self.0.is_reserve(id) {
            &self.0.reserve_prefix
        } else {
            &self.0.prefix
        };
        let beads = root.join(".beads");
        let metadata = beads.join("metadata.json");
        if root.is_symlink()
            || beads.is_symlink()
            || metadata.is_symlink()
            || beads.join("redirect").symlink_metadata().is_ok()
        {
            return Err(format!("tracker {} must not redirect", root.display()));
        }
        if !metadata.is_file() {
            return Err(format!("waiting for tracker at {}", metadata.display()));
        }
        let out = self
            .bd(id, &["--readonly", "where", "--json"])?
            .good("bd where")?;
        let found = json(&out, "bd where")?;
        let prefix = text(&found, "/prefix").ok_or("tracker has no prefix")?;
        let path = text(&found, "/path").ok_or("tracker has no path")?;
        if Path::new(&path) != beads || format!("{prefix}-") != *expected {
            return Err(format!(
                "wrong tracker: got {path} ({prefix}-), expected {} ({})",
                beads.display(),
                expected
            ));
        }
        Ok(())
    }

    pub fn ready(&self, prefix: &str) -> Result<Vec<Bead>, String> {
        let out = self
            .bd(
                prefix,
                &["--readonly", "ready", "--json", "--limit", "0", "--brief"],
            )?
            .good("bd ready")?;
        serde_json::from_str(&out).map_err(|e| format!("bd ready printed bad JSON: {e}"))
    }

    pub fn blocked(&self, prefix: &str) -> Result<Vec<Blocked>, String> {
        let out = self
            .bd(prefix, &["--readonly", "blocked", "--json"])?
            .good("bd blocked")?;
        serde_json::from_str(&out).map_err(|e| format!("bd blocked printed bad JSON: {e}"))
    }

    pub fn show(&self, id: &str) -> Result<Bead, String> {
        let out = self
            .bd(id, &["--readonly", "show", id, "--json"])?
            .good("bd show")?;
        let found: Vec<Bead> =
            serde_json::from_str(&out).map_err(|e| format!("bd show printed bad JSON: {e}"))?;
        found
            .into_iter()
            .find(|b| b.id == id)
            .ok_or_else(|| format!("bd show did not return {id}"))
    }

    pub fn claim(&self, id: &str) -> Result<(), String> {
        self.bd(
            id,
            &[
                "--sandbox",
                "--actor",
                &self.0.actor,
                "update",
                id,
                "--claim",
            ],
        )?
        .good("bd claim")
        .map(drop)
    }

    pub fn heartbeat(&self, id: &str) -> Result<(), String> {
        self.check_source(id)?;
        self.bd(
            id,
            &["--sandbox", "--actor", &self.0.actor, "heartbeat", id],
        )?
        .good("bd heartbeat")
        .map(drop)
    }

    pub fn release(&self, id: &str) -> Result<(), String> {
        self.check_source(id)?;
        let actor = self.0.actor.as_str();
        let ran = self.bd(
            id,
            &[
                "--sandbox",
                "--actor",
                actor,
                "update",
                id,
                "--status",
                "open",
                "--assignee",
                "",
                "--if-assignee",
                actor,
                "--if-status",
                "in_progress",
            ],
        )?;
        if ran.code == 13 {
            Ok(())
        } else {
            ran.good("bd release").map(drop)
        }
    }

    pub fn owned(&self) -> Result<BTreeSet<String>, String> {
        let root = &self.0.campaign;
        let mut names = BTreeSet::new();
        if root.as_os_str().is_empty() {
            return Ok(names);
        }
        let fail = |path: &Path, e: std::io::Error| format!("campaign {}: {e}", path.display());
        for part in ["cand", "refs/campaign"] {
            let dir = root.join(part);
            for entry in fs::read_dir(&dir).map_err(|e| fail(&dir, e))? {
                let name = entry
                    .map_err(|e| fail(&dir, e))?
                    .file_name()
                    .to_string_lossy()
                    .into_owned();
                names.insert(name.strip_suffix(".json").unwrap_or(&name).to_owned());
            }
        }
        let landed = root.join("landed.tsv");
        let lines = fs::read_to_string(&landed).map_err(|e| fail(&landed, e))?;
        names.extend(
            lines
                .lines()
                .filter_map(|l| l.split('\t').next())
                .map(str::to_owned),
        );
        let owners = root.join("owners.json");
        let listed = fs::read_to_string(&owners).map_err(|e| fail(&owners, e))?;
        names.extend(
            json(&listed, "owners.json")?
                .as_object()
                .into_iter()
                .flat_map(|o| o.keys().cloned()),
        );
        let args = [
            "for-each-ref",
            "--format=%(refname:lstrip=2)",
            "refs/campaign",
        ];
        let refs = run(&self.0.tracker, QUICK, &self.0.git, &args)?.good("git for-each-ref")?;
        names.extend(refs.lines().map(str::to_owned));
        names.remove("");
        Ok(names)
    }

    fn git(&self, seconds: u64, args: &[&str]) -> Result<Ran, String> {
        run(&self.0.base, seconds, &self.0.git, args)
    }

    pub fn refresh(&self) -> Result<String, String> {
        let (base, branch) = (&self.0.base, &self.0.branch);
        if !base.exists() {
            let parent = base.parent().ok_or("bad base path")?;
            let partial = base.with_extension("partial");
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            if partial.exists() {
                fs::remove_dir_all(&partial).map_err(|e| e.to_string())?;
            }
            let target = partial.to_string_lossy();
            let args = [
                "clone",
                "--quiet",
                "--no-tags",
                "--single-branch",
                "--branch",
                branch,
                &self.0.remote,
                &target,
            ];
            run(parent, NETWORK, &self.0.git, &args)?.good("git clone")?;
            fs::rename(&partial, base).map_err(|e| e.to_string())?;
        }
        if !base.join(".git").is_dir() {
            return Err(format!("{} is not a clone of its own", base.display()));
        }
        let origin = self
            .git(QUICK, &["config", "--get", "remote.origin.url"])?
            .good("git config")?;
        if origin.trim() != self.0.remote {
            return Err(format!(
                "the base clone follows {}, not {}",
                origin.trim(),
                self.0.remote
            ));
        }
        let spec = format!("+refs/heads/{branch}:refs/remotes/origin/{branch}");
        self.git(NETWORK, &["fetch", "--quiet", "--no-tags", "origin", &spec])?
            .good("git fetch")?;
        let tip = self.git(
            QUICK,
            &[
                "rev-parse",
                "--verify",
                &format!("refs/remotes/origin/{branch}^{{commit}}"),
            ],
        )?;
        let tip = sha(&tip.good("git rev-parse")?)?;
        self.rebase(&tip)?;
        Ok(tip)
    }

    fn seal(&self) -> Result<(), String> {
        self.git(QUICK, &["remote", "set-url", "--push", "origin", NO_PUSH])?
            .good("git remote set-url")?;
        let urls = self
            .git(QUICK, &["remote", "get-url", "--push", "--all", "origin"])?
            .good("git remote get-url")?;
        let remotes = self.git(QUICK, &["remote"])?.good("git remote")?;
        if urls.trim() == NO_PUSH && remotes.trim() == "origin" {
            Ok(())
        } else {
            Err(format!(
                "the base clone could push to {} through {}",
                urls.trim(),
                remotes.trim()
            ))
        }
    }

    fn rebase(&self, commit: &str) -> Result<(), String> {
        self.seal()?;
        self.git(
            QUICK * 5,
            &["checkout", "--quiet", "--force", "-B", HERE, commit],
        )?
        .good("git checkout")?;
        self.git(QUICK * 5, &["clean", "-ffdxq"])?
            .good("git clean")
            .map(drop)
    }

    fn marker(&self) -> PathBuf {
        self.0.catalog.with_extension("commit")
    }

    pub fn catalog(&self, base: &str) -> Result<Catalog, String> {
        let whole = fs::metadata(self.0.catalog.join(CATALOG)).is_ok_and(|m| m.len() > 0);
        let built = fs::read_to_string(self.marker())
            .ok()
            .and_then(|t| sha(&t).ok())
            .filter(|_| whole);
        let changed = match &built {
            Some(built) if built != base && self.0.base.exists() => {
                let mut args = vec!["diff", "--quiet", built, base, "--"];
                args.extend(self.0.catalog_inputs.iter().map(String::as_str));
                match self.git(QUICK, &args)?.code {
                    0 => Some(false),
                    1 => Some(true),
                    _ => None,
                }
            }
            _ => None,
        };
        Ok(catalog(built.as_deref(), base, changed))
    }

    pub fn build_catalog(&self, base: &str) -> Result<(), String> {
        let (place, marker) = (&self.0.catalog, self.marker());
        let [partial, old] = ["partial", "old"].map(|end| place.with_extension(end));
        if place.exists() && !place.join(CATALOG).is_file() {
            return Err(format!(
                "{} is not a catalog, so it is not replaced",
                place.display()
            ));
        }
        for line in &self.0.catalog_build {
            let words: Vec<&str> = line.split_whitespace().collect();
            let (program, args) = words
                .split_first()
                .ok_or("catalog_build has an empty command")?;
            run(&self.0.base, NETWORK, program, args)?.good(line)?;
        }
        let made = self.0.base.join("catalog");
        if !fs::metadata(made.join(CATALOG)).is_ok_and(|m| m.len() > 0) {
            return Err(format!("catalog_build wrote no catalog/{CATALOG}"));
        }
        fs::create_dir_all(place.parent().ok_or("bad catalog path")?).map_err(|e| e.to_string())?;
        for stale in [&partial, &old] {
            if stale.exists() {
                fs::remove_dir_all(stale).map_err(|e| e.to_string())?;
            }
        }
        let args = [
            OsStr::new("-a"),
            OsStr::new("--reflink=auto"),
            made.as_os_str(),
            partial.as_os_str(),
        ];
        run(&self.0.base, QUICK * 5, "cp", &args)?.good("cp")?;
        if marker.exists() {
            fs::remove_file(&marker).map_err(|e| e.to_string())?;
        }
        if place.exists() {
            fs::rename(place, &old).map_err(|e| e.to_string())?;
        }
        fs::rename(&partial, place).map_err(|e| e.to_string())?;
        replace(&marker, &format!("{base}\n"))?;
        if old.exists() {
            fs::remove_dir_all(&old).map_err(|e| e.to_string())?;
        }
        self.rebase(base)
    }

    pub fn tip(&self) -> Result<String, String> {
        let name = format!("refs/heads/{}", self.0.branch);
        sha(&run(
            Path::new("/"),
            QUICK,
            &self.0.git,
            &["ls-remote", &self.0.remote, &name],
        )?
        .good("git ls-remote")?)
    }

    pub fn kept(&self) -> Result<BTreeSet<String>, String> {
        if !self.0.base.exists() {
            return Ok(BTreeSet::new());
        }
        let args = [
            "for-each-ref",
            "--format=%(refname:lstrip=3)",
            "refs/heads/factory",
        ];
        Ok(self
            .git(QUICK, &args)?
            .good("git for-each-ref")?
            .lines()
            .map(str::to_owned)
            .collect())
    }

    pub fn keep(&self, id: &str, base: &str, run: &Run) -> Result<(String, String), String> {
        let commit = sha(run
            .commit
            .as_deref()
            .ok_or("the run has no result commit")?)?;
        let workspace = run
            .workspace
            .as_ref()
            .ok_or("the run has no workspace")?
            .to_string_lossy();
        self.git(
            QUICK * 5,
            &["fetch", "--quiet", "--no-tags", &workspace, &commit],
        )?
        .good("git fetch of the result")?;
        self.git(QUICK, &["merge-base", "--is-ancestor", base, &commit])?
            .good("the result does not build on its base, git merge-base")?;
        match self.git(QUICK, &["diff", "--quiet", base, &commit])? {
            Ran { code: 0, .. } => return Err("the result changes no files".to_owned()),
            Ran { code: 1, .. } => {}
            other => return other.good("git diff").and(Err("git diff".to_owned())),
        }
        let branch = format!("factory/{}", self.0.short(id));
        let name = format!("refs/heads/{branch}");
        let old = self.git(QUICK, &["rev-parse", "--verify", "--quiet", &name])?;
        if old.code != 0 {
            self.git(QUICK, &["update-ref", &name, &commit, UNBORN])?
                .good("git update-ref")?;
        } else if old.out.trim() != commit {
            return Err(format!("{branch} already holds {}", old.out.trim()));
        }
        Ok((branch, commit))
    }

    fn fabro(&self, args: &[&str]) -> Result<Ran, String> {
        run(&self.0.base, QUICK * 5, &self.0.fabro, args)
    }

    fn runs(&self, label: &str) -> Result<Vec<Run>, String> {
        let args = ["--json", "ps", "--all", "--label", label];
        let out = run(&self.0.state, QUICK, &self.0.fabro, &args)?.good("fabro ps")?;
        let list = json(&out, "fabro ps")?;
        list.as_array()
            .ok_or("fabro ps printed no list")?
            .iter()
            .map(Run::read)
            .collect()
    }

    pub fn stray(&self, state: &State) -> Result<Option<String>, String> {
        Ok(self
            .runs("csf=feed")?
            .into_iter()
            .find(|r| {
                !r.terminal() && !state.active().any(|job| {
                matches!(&job.stage, Stage::Running { run } if *run == r.id && job.key == r.key)
            })
            })
            .map(|r| r.id))
    }

    pub fn find(&self, key: &str) -> Result<Option<Run>, String> {
        Ok(self
            .runs(&format!("csf-feed={key}"))?
            .into_iter()
            .find(|r| r.key == key))
    }

    pub fn launch(&self, current: &Current) -> Result<String, String> {
        self.rebase(&current.base)?;
        let args = self
            .0
            .arguments(&current.id, &current.key, current.gpu_pair);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let out = self.fabro(&args)?.good("fabro run")?;
        text(&json(&out, "fabro run")?, "/run_id")
            .ok_or_else(|| "fabro run printed no run id".to_owned())
    }

    pub fn start(&self, run: &str) -> Result<(), String> {
        self.fabro(&["--json", "start", run])?
            .good("fabro start")
            .map(drop)
    }

    pub fn kill(&self, run: &str) -> Result<(), String> {
        self.fabro(&["--json", "rm", "--force", run])?
            .good("fabro rm")
            .map(drop)
    }

    pub fn inspect(&self, run: &str) -> Result<Run, String> {
        let list = json(
            &self
                .fabro(&["--json", "inspect", run])?
                .good("fabro inspect")?,
            "fabro inspect",
        )?;
        let found = list
            .as_array()
            .and_then(|l| l.first())
            .ok_or("fabro inspect printed no run")?;
        let found = Run::read(found)?;
        if found.id == run {
            Ok(found)
        } else {
            Err(format!("fabro inspect returned {}", found.id))
        }
    }
}

pub fn replace(path: &Path, text: &str) -> Result<(), String> {
    let twin = path.with_extension("new");
    let mut file = File::create(&twin).map_err(|e| e.to_string())?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|e| e.to_string())?;
    fs::rename(&twin, path).map_err(|e| e.to_string())
}
