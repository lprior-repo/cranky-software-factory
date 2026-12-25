//! Runs tools. Output goes to a log file, because agents need to read it later.

use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const HEARTBEAT: Duration = Duration::from_secs(30);

pub struct Tool<'a> {
    pub logs: &'a Path,
    pub log: &'a str,
    pub cwd: &'a Path,
    pub limit: Duration,
}

pub struct Output {
    pub ok: bool,
    pub text: String,
    pub log: PathBuf,
}

impl Tool<'_> {
    /// Run to completion or to the time limit. A missing program is an error, not a skip.
    /// `timeout` owns the child, so grandchildren such as solvers die with it.
    /// `setpriv` ends `timeout` when `csf` itself is killed, so no orphan keeps running.
    pub fn run(&self, argv: &[&str], input: Option<&Path>) -> Result<Output, String> {
        let name = argv.first().copied().unwrap_or_default();
        fs::create_dir_all(self.logs).map_err(|e| e.to_string())?;
        let log = self.logs.join(format!("{}.log", self.log));
        let file = File::options()
            .create(true)
            .truncate(true)
            .read(true)
            .write(true)
            .open(&log)
            .map_err(|e| e.to_string())?;
        let twin = file.try_clone().map_err(|e| e.to_string())?;
        let stdin = input.map_or(Ok(Stdio::null()), |path| File::open(path).map(Stdio::from));
        let mut child = Command::new("setpriv")
            .args(["--pdeathsig", "TERM", "timeout", "--kill-after=10"])
            .arg(self.limit.as_secs().to_string())
            .args(argv)
            .current_dir(self.cwd)
            .stdin(stdin.map_err(|e| e.to_string())?)
            .stdout(file.try_clone().map_err(|e| e.to_string())?)
            .stderr(twin)
            .spawn()
            .map_err(|e| format!("cannot start `setpriv` for `{name}`: {e}"))?;
        let started = Instant::now();
        let mut beat = HEARTBEAT;
        let status = loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                break status;
            }
            if started.elapsed() >= beat {
                println!("  .. {name} still running after {}s", beat.as_secs());
                beat += HEARTBEAT;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        match status.code() {
            Some(124 | 137) => Err(format!("`{name}` hit its {}s limit", self.limit.as_secs())),
            Some(126 | 127) => Err(format!("`{name}` is not installed")),
            _ => Ok(Output {
                ok: status.success(),
                text: read(file)?,
                log,
            }),
        }
    }
}

fn read(mut file: File) -> Result<String, String> {
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use std::{process::Command, thread::sleep, time::Duration};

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
