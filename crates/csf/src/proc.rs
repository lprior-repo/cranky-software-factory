//! Runs tools. Output goes to a log file, because agents need to read it later.

use crate::parse::silent;
use std::{
    cell::Cell,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const HEARTBEAT: Duration = Duration::from_secs(30);

/// Names one run inside this process. Gates can run at the same time in one
/// process as well as in separate ones, and the log name must be unique either way.
static RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn unique_run() -> u64 {
    RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub struct Tool<'a> {
    pub logs: &'a Path,
    pub log: &'a str,
    pub cwd: &'a Path,
    pub limit: Duration,
    /// Read-only commands must not refresh the index, so concurrent gates
    /// never wait on each other's optional locks. Git-only: the env var is
    /// read by no other tool we run.
    pub no_optional_locks: bool,
}

pub struct Output {
    pub ok: bool,
    pub text: String,
    log: RunLog,
}

/// Exit zero alone is not a pass. Keep the original until the gate has
/// finished judging the output, even if another run replaces the stable log.
struct RunLog {
    path: PathBuf,
    keep: Cell<bool>,
}

impl Output {
    pub fn failure_log(&self) -> &Path {
        self.log.keep.set(true);
        &self.log.path
    }
}

impl Drop for RunLog {
    fn drop(&mut self) {
        if !self.keep.get() {
            let _best_effort = fs::remove_file(&self.path);
        }
    }
}

impl Tool<'_> {
    /// Run to completion or to the time limit. A missing program is an error, not a skip.
    /// `timeout` owns the child, so grandchildren such as solvers die with it.
    /// `setpriv` ends `timeout` when `csf` itself is killed, so no orphan keeps running.
    pub fn run(&self, argv: &[&str], input: Option<&Path>) -> Result<Output, String> {
        let name = argv.first().copied().ok_or("no program to run")?;
        fs::create_dir_all(self.logs).map_err(|e| e.to_string())?;
        // A process id and a run number keep two gates launched together from
        // clobbering each other's evidence: `git` is one name, and its log held
        // both failures.
        let log = self.logs.join(format!(
            "{}.{}-{}.log",
            self.log,
            std::process::id(),
            unique_run()
        ));
        let file = File::options()
            .create(true)
            .truncate(true)
            .read(true)
            .write(true)
            .open(&log)
            .map_err(|e| e.to_string())?;
        let twin = file.try_clone().map_err(|e| e.to_string())?;
        let stdin = input.map_or(Ok(Stdio::null()), |path| File::open(path).map(Stdio::from));
        let mut command = Command::new("setpriv");
        command
            .args(["--pdeathsig", "TERM", "timeout", "--kill-after=10"])
            .arg(self.limit.as_secs().to_string())
            .args(argv)
            .current_dir(self.cwd)
            .stdin(stdin.map_err(|e| e.to_string())?)
            .stdout(file.try_clone().map_err(|e| e.to_string())?)
            .stderr(twin);
        if self.no_optional_locks {
            command.env("GIT_OPTIONAL_LOCKS", "0");
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("cannot start `setpriv` for `{name}`: {e}"))?;
        let started = Instant::now();
        let mut beat = HEARTBEAT;
        let status = loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                break status;
            }
            if started.elapsed() >= beat {
                let quiet = match fs::read(&log) {
                    Ok(bytes) => silent(&String::from_utf8_lossy(&bytes)),
                    Err(_) => true,
                };
                println!("{}", beat_line(name, beat.as_secs(), quiet));
                beat += HEARTBEAT;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let ok = status.success();
        let text = read(file)?;
        // Mirror the finished log to the stable name readers expect. The pid
        // file stays authoritative, so a concurrent gate with the same log name
        // never truncates a run in flight. A failure keeps its own file, because
        // that is the one the verdict names; a pass leaves only the stable copy.
        let stable = self.logs.join(format!("{}.log", self.log));
        let published = publish(&log, &stable);
        match status.code() {
            // The log still holds the partial output, so name it.
            Some(124 | 137) => {
                let seconds = self.limit.as_secs();
                Err(match silent(&text) {
                    // Proof tools queue for a machine-wide seat, and a busy
                    // machine can spend the whole limit before the seat
                    // arrives. Saying so keeps that apart from a proof that
                    // ran and did not finish.
                    true => format!(
                        "`{name}` printed nothing in {seconds}s, so it may have \
                         waited the whole limit for a proof-queue seat, see {}",
                        log.display()
                    ),
                    false => format!("`{name}` hit its {seconds}s limit, see {}", log.display()),
                })
            }
            Some(126 | 127) => Err(format!("`{name}` is not installed")),
            _ => Ok(Output {
                ok,
                text,
                log: RunLog {
                    path: log,
                    keep: Cell::new(!ok || !published),
                },
            }),
        }
    }
}

/// Put one finished log at the stable name readers follow. A rename is atomic,
/// so a reader never sees a half-copied file, and a losing race leaves the
/// winner's whole log in place.
fn publish(from: &Path, to: &Path) -> bool {
    // Both parts of the name matter: the run number separates gates inside one
    // process, and the process id separates two `csf` processes on one worktree.
    let temp = to.with_extension(format!("{}-{}.tmp", std::process::id(), unique_run()));
    if fs::copy(from, &temp)
        .and_then(|_| fs::rename(&temp, to))
        .is_ok()
    {
        return true;
    }
    let _best_effort = fs::remove_file(&temp);
    false
}

fn read(mut file: File) -> Result<String, String> {
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The periodic line for a run in progress. A tool that has printed nothing is
/// usually queued for a machine-wide proof seat rather than working, and saying
/// so stops a reader from taking the silence for a slow proof.
fn beat_line(name: &str, seconds: u64, quiet: bool) -> String {
    match quiet {
        true => format!(
            "  .. {name} still running after {seconds}s, with nothing printed yet, \
             so it may be waiting for a proof-queue seat"
        ),
        false => format!("  .. {name} still running after {seconds}s"),
    }
}

#[cfg(test)]
mod tests {
    use super::Tool;
    use std::{fs, path::PathBuf, process::Command, thread::sleep, time::Duration};

    /// A fresh repo with a submodule whose index is dirty, so `git diff`
    /// tries to take the submodule's optional `index.lock`.
    fn repo_with_dirty_submodule() -> Result<(PathBuf, PathBuf), String> {
        let scratch = std::env::temp_dir().join(format!("csf-proc-{}-", std::process::id()));
        let _ = fs::remove_dir_all(&scratch);
        let sub = scratch.join("sub");
        let main = scratch.join("main");
        let git = |cwd: &PathBuf, args: &[&str]| -> Result<(), String> {
            Command::new("git")
                .arg("-C")
                .arg(cwd)
                .args(args)
                .output()
                .map_err(|e| e.to_string())
                .and_then(|out| {
                    out.status
                        .success()
                        .then_some(())
                        .ok_or_else(|| String::from_utf8_lossy(&out.stderr).into_owned())
                })
        };
        fs::create_dir_all(&sub).map_err(|e| e.to_string())?;
        fs::write(sub.join("f.txt"), "base\n").map_err(|e| e.to_string())?;
        git(&sub, &["init", "-q"])?;
        git(&sub, &["add", "."])?;
        git(&sub, &["commit", "-qm", "base"])?;
        fs::create_dir_all(&main).map_err(|e| e.to_string())?;
        git(&main, &["init", "-q"])?;
        fs::write(main.join("f.txt"), "base\n").map_err(|e| e.to_string())?;
        git(&main, &["add", "."])?;
        git(&main, &["commit", "-qm", "base"])?;
        git(
            &main,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                "-q",
                &sub.to_string_lossy(),
                "sub",
            ],
        )?;
        git(&main, &["commit", "-qm", "submodule"])?;
        let base = Command::new("git")
            .arg("-C")
            .arg(&main)
            .args(["rev-parse", "HEAD"])
            .output()
            .map_err(|e| e.to_string())?;
        let base = String::from_utf8_lossy(&base.stdout).trim().to_owned();
        fs::write(main.join("sub/x.txt"), "dirty\n").map_err(|e| e.to_string())?;
        Ok((main, PathBuf::from(base)))
    }

    #[test]
    fn diff_skips_the_optional_submodule_lock() -> Result<(), String> {
        let (main, base) = repo_with_dirty_submodule()?;
        let base = base.to_string_lossy().into_owned();
        let lock = main.join(".git/modules/sub/index.lock");
        let index = main.join(".git/modules/sub/index");
        let index_before = fs::read(&index).map_err(|e| e.to_string())?;
        fs::write(&lock, "").map_err(|e| e.to_string())?;
        let logs = main.join("logs");
        let out = Tool {
            logs: &logs,
            log: "git",
            cwd: &main,
            limit: Duration::from_secs(300),
            no_optional_locks: true,
        }
        .run(
            &[
                "git",
                "diff",
                "--no-ext-diff",
                "--no-renames",
                "--unified=0",
                &base,
            ],
            None,
        )?;
        // The refresh that takes the optional lock must not have run at all.
        let index_after = fs::read(&index).map_err(|e| e.to_string())?;
        assert_eq!(
            index_after, index_before,
            "the submodule index was refreshed despite no_optional_locks"
        );
        let _ = fs::remove_dir_all(&main);
        assert!(
            out.ok,
            "diff with a held optional lock failed: {}",
            out.text
        );
        assert!(
            out.log
                .path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("git.")),
            "the log is not process-unique: {}",
            out.log.path.display()
        );
        Ok(())
    }

    /// A reader follows `NAME.log`. A pass must leave that copy and no pid file;
    /// a failure must keep its own file, because the verdict names it.
    #[test]
    fn a_pass_leaves_only_the_stable_log() -> Result<(), String> {
        let scratch = std::env::temp_dir().join(format!("csf-mirror-{}-logs", std::process::id()));
        let _ = fs::remove_dir_all(&scratch);
        let cwd = std::env::temp_dir();
        // Two runs share the log name `git`, as simultaneous gates would.
        let passing = Tool {
            logs: &scratch,
            log: "git",
            cwd: &cwd,
            limit: Duration::from_secs(300),
            no_optional_locks: false,
        }
        .run(&["sh", "-c", "echo passed"], None)?;
        let stable = scratch.join("git.log");
        let kept = fs::read_to_string(&stable).map_err(|e| e.to_string())?;
        assert!(passing.ok, "the passing run failed: {}", passing.text);
        assert!(kept.contains("passed"), "the stable log lacks the pass");
        let path = passing.log.path.clone();
        drop(passing);
        assert!(
            !path.exists(),
            "a pass left a pid log behind: {}",
            path.display()
        );
        let failing = Tool {
            logs: &scratch,
            log: "git",
            cwd: &cwd,
            limit: Duration::from_secs(300),
            no_optional_locks: false,
        }
        .run(&["sh", "-c", "echo broken; exit 1"], None)?;
        assert!(!failing.ok, "the failing run was accepted");
        let path = failing.log.path.clone();
        drop(failing);
        assert!(
            path.exists(),
            "a failure lost the log the verdict names: {}",
            path.display()
        );
        let kept = fs::read_to_string(&stable).map_err(|e| e.to_string())?;
        assert!(kept.contains("broken"), "the stable log lacks the failure");
        let _ = fs::remove_dir_all(&scratch);
        Ok(())
    }

    /// A killed run still holds partial output, so the error must name it.
    #[test]
    fn a_timeout_names_its_log() -> Result<(), String> {
        let scratch = std::env::temp_dir().join(format!("csf-timeout-{}-logs", std::process::id()));
        let _ = fs::remove_dir_all(&scratch);
        let cwd = std::env::temp_dir();
        let err = Tool {
            logs: &scratch,
            log: "tla",
            cwd: &cwd,
            limit: Duration::from_secs(1),
            no_optional_locks: false,
        }
        .run(&["sh", "-c", "echo partial; sleep 30"], None)
        .err()
        .ok_or("a run past its limit was accepted")?;
        assert!(err.contains("1s limit"), "the limit is unnamed: {err}");
        let (_, path) = err.rsplit_once(", see ").ok_or("missing timeout log")?;
        let kept = fs::read_to_string(scratch.join("tla.log")).map_err(|e| e.to_string())?;
        assert!(kept.contains("partial"), "the partial log was lost");
        fs::write(scratch.join("tla.log"), "new run").map_err(|e| e.to_string())?;
        assert_eq!(fs::read_to_string(path).map_err(|e| e.to_string())?, kept);
        let _ = fs::remove_dir_all(&scratch);
        Ok(())
    }

    /// A run that printed nothing may have spent its whole limit queued.
    #[test]
    fn a_silent_timeout_names_the_proof_queue() -> Result<(), String> {
        let scratch = std::env::temp_dir().join(format!("csf-silent-{}-logs", std::process::id()));
        let _ = fs::remove_dir_all(&scratch);
        let cwd = std::env::temp_dir();
        let err = Tool {
            logs: &scratch,
            log: "verus",
            cwd: &cwd,
            limit: Duration::from_secs(1),
            no_optional_locks: false,
        }
        .run(&["sleep", "30"], None)
        .err()
        .ok_or("a silent run past its limit was accepted")?;
        // verus3 and kani3 both died this way: the whole limit went on
        // waiting for a seat, so the verdict must not read like a failed proof.
        assert!(err.contains("printed nothing in 1s"), "{err}");
        assert!(err.contains("proof-queue seat"), "{err}");
        let (_, path) = err.rsplit_once(", see ").ok_or("missing timeout log")?;
        assert_ne!(PathBuf::from(path), scratch.join("verus.log"));
        assert_eq!(fs::read_to_string(path).map_err(|e| e.to_string())?, "");
        let _ = fs::remove_dir_all(&scratch);
        Ok(())
    }

    /// target-reaper prints a scratch banner before the tool starts, so a gate
    /// queued for a seat has a log that is not empty. That is still silence.
    #[test]
    fn a_wrapper_banner_is_not_output() -> Result<(), String> {
        assert!(super::silent(""));
        assert!(super::silent("Scratch evidence: /tmp/run-abc\n"));
        assert!(!super::silent(
            "Scratch evidence: /tmp/run-abc\nVerifying 51 functions\n"
        ));

        let scratch = std::env::temp_dir().join(format!("csf-banner-{}-logs", std::process::id()));
        let _ = fs::remove_dir_all(&scratch);
        let cwd = std::env::temp_dir();
        let err = Tool {
            logs: &scratch,
            log: "kani",
            cwd: &cwd,
            limit: Duration::from_secs(1),
            no_optional_locks: false,
        }
        .run(
            &[
                "sh",
                "-c",
                "echo 'Scratch evidence: /tmp/run-abc'; sleep 30",
            ],
            None,
        )
        .err()
        .ok_or("a run holding only a banner past its limit was accepted")?;
        assert!(err.contains("printed nothing in 1s"), "{err}");
        let _ = fs::remove_dir_all(&scratch);
        Ok(())
    }

    #[test]
    fn a_quiet_run_is_reported_as_possibly_queued() {
        let quiet = super::beat_line("verus", 30, true);
        assert!(quiet.contains("nothing printed yet"), "{quiet}");
        assert!(quiet.contains("proof-queue seat"), "{quiet}");
        // A run that is printing must not be described as waiting for a seat.
        let busy = super::beat_line("kani", 60, false);
        assert_eq!(busy, "  .. kani still running after 60s");
    }

    /// Two gates can run the same tool name at once. Each failure must keep its
    /// own log, and neither may truncate the other.
    #[test]
    fn simultaneous_runs_keep_their_own_evidence() -> Result<(), String> {
        let scratch = std::env::temp_dir().join(format!("csf-race-{}-logs", std::process::id()));
        let _ = fs::remove_dir_all(&scratch);
        let cwd = std::env::temp_dir();
        let first = std::thread::scope(|scope| {
            let slow = scope.spawn(|| {
                Tool {
                    logs: &scratch,
                    log: "git",
                    cwd: &cwd,
                    limit: Duration::from_secs(300),
                    no_optional_locks: false,
                }
                .run(&["sh", "-c", "echo slow-evidence; sleep 1; exit 1"], None)
            });
            let fast = Tool {
                logs: &scratch,
                log: "git",
                cwd: &cwd,
                limit: Duration::from_secs(300),
                no_optional_locks: false,
            }
            .run(&["sh", "-c", "echo fast-evidence; exit 1"], None);
            (slow.join(), fast)
        });
        let (slow, fast) = first;
        let slow = slow.map_err(|e| format!("{e:?}"))??;
        let fast = fast?;
        assert!(
            slow.log.path != fast.log.path,
            "two runs shared one log: {}",
            slow.log.path.display()
        );
        assert!(
            slow.text.contains("slow-evidence"),
            "the slow run lost its evidence"
        );
        assert!(
            fast.text.contains("fast-evidence"),
            "the fast run lost its evidence"
        );
        let kept = fs::read_to_string(&slow.log.path).map_err(|e| e.to_string())?;
        assert!(
            kept.contains("slow-evidence"),
            "the slow run's file was overwritten: {kept}"
        );
        let _ = fs::remove_dir_all(&scratch);
        Ok(())
    }

    /// The same chain as `run`, under a parent that gets killed.
    #[test]
    fn nothing_outlives_a_killed_parent() -> Result<(), String> {
        let nap = "86399.25";
        let chain = format!("setpriv --pdeathsig TERM timeout 9 sleep {nap} & wait");
        let mut parent = Command::new("sh")
            .args(["-c", &chain])
            .spawn()
            .map_err(|e| e.to_string())?;
        let running = || {
            Command::new("pgrep")
                .args(["-fx", &format!("sleep {nap}")])
                .output()
                .map(|found| found.status.success())
                .map_err(|e| e.to_string())
        };
        sleep(Duration::from_millis(500));
        assert!(running()?, "the child never started");
        parent.kill().map_err(|e| e.to_string())?;
        parent.wait().map_err(|e| e.to_string())?;
        sleep(Duration::from_millis(500));
        assert!(!running()?, "the child outlived its parent");
        Ok(())
    }
}
