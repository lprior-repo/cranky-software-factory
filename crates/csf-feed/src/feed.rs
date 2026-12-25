//! The loop. Each step saves what it is about to do, does it, then saves what happened.
//! A restart takes the same path as normal progress.

use crate::{
    config::Config,
    core::{
        claimed, hold, progress, scan, Catalog, Claim, Current, End, Graph, Holder, Progress,
        Record, Scan, Stage, State, View,
    },
    world::{replace, World},
};
use std::{
    fs::{self, File, TryLockError},
    path::PathBuf,
    thread,
    time::Duration,
};

pub struct Feed<'a> {
    config: &'a Config,
    world: World<'a>,
    state: State,
    /// Held for the life of the process.
    _lock: File,
}

#[derive(PartialEq, Eq)]
enum Pace {
    Next,
    Wait,
}

fn file(config: &Config) -> PathBuf {
    config.state.join("state.json")
}

/// A state file that cannot be read is an error. Starting afresh could double a run.
pub fn load(config: &Config) -> Result<State, String> {
    let path = file(config);
    if !path.exists() {
        return Ok(State::default());
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn lock(config: &Config) -> Result<Option<File>, String> {
    fs::create_dir_all(&config.state).map_err(|e| e.to_string())?;
    let file = File::create(config.state.join("lock")).map_err(|e| e.to_string())?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e.to_string()),
    }
}

pub fn alive(config: &Config) -> bool {
    config.state.exists() && lock(config).is_ok_and(|held| held.is_none())
}

fn survey(config: &Config, world: &World, base: &str, state: &State) -> Result<Scan, String> {
    let (owned, kept) = (world.owned()?, world.kept()?);
    let graph = Graph::new(world.blocked()?);
    let view = View {
        base,
        prefix: &config.prefix,
        tries: config.tries,
        records: &state.records,
        owned: &owned,
        kept: &kept,
        first: &config.first,
        graph: &graph,
    };
    Ok(scan(world.ready()?, &view, world.now()))
}

/// What the feeder would do now. Changes nothing anywhere.
pub fn plan(config: &Config) -> Result<String, String> {
    let (world, state) = (World(config), load(config)?);
    let base = world.tip()?;
    let found = survey(config, &world, &base, &state)?;
    let mut out = vec![format!("base     {base}")];
    let held = hold(
        world.stopped(),
        world.free()?,
        config.min_free_gb * 1_000_000_000,
    );
    out.push(format!("hold     {}", held.as_deref().unwrap_or("none")));
    out.push(format!(
        "missing  {}",
        config.missing().as_deref().unwrap_or("nothing")
    ));
    out.push(match world.catalog(&base)? {
        Catalog::Fresh => "catalog  fresh".to_owned(),
        Catalog::Stale => "catalog  stale, will be rebuilt before the next claim".to_owned(),
        Catalog::Unknown => {
            "catalog  built from another commit, compared at the next refresh".to_owned()
        }
    });
    if let Some(next) = found.waiting.first() {
        out.push(format!(
            "command  fabro {}",
            config.arguments(&next.bead.id, "KEY").join(" ")
        ));
    }
    out.push(format!(
        "next     {}",
        found
            .waiting
            .first()
            .map_or("nothing eligible", |w| w.bead.id.as_str())
    ));
    out.extend(found.waiting.iter().map(|w| {
        format!(
            "  eligible {} [{} P{}, unblocks {}] {}",
            w.bead.id, w.bead.kind, w.bead.priority, w.unblocks, w.bead.title
        )
    }));
    out.extend(
        found
            .skipped
            .iter()
            .map(|(id, why)| format!("  skipped  {id}: {why}")),
    );
    Ok(out.join("\n"))
}

impl<'a> Feed<'a> {
    pub fn open(config: &'a Config) -> Result<Self, String> {
        // `status` holds the lock for an instant, so one refusal proves nothing.
        for _ in 0..20 {
            if let Some(held) = lock(config)? {
                return Ok(Self {
                    config,
                    world: World(config),
                    state: load(config)?,
                    _lock: held,
                });
            }
            thread::sleep(Duration::from_millis(100));
        }
        Err("another feeder is running".to_owned())
    }

    fn save(&mut self, message: impl Into<String>) -> Result<(), String> {
        let message = message.into();
        if message != self.state.message {
            println!("{message}");
        }
        self.state.message = message;
        self.state.updated = self.world.now();
        let text = serde_json::to_string_pretty(&self.state).map_err(|e| e.to_string())?;
        replace(&file(self.config), &text)
    }

    fn hold(&self) -> Result<Option<String>, String> {
        Ok(hold(
            self.world.stopped(),
            self.world.free()?,
            self.config.min_free_gb * 1_000_000_000,
        ))
    }

    /// Run until told otherwise. With `once`, end after one item or when there is none.
    pub fn run(&mut self, once: bool) -> Result<(), String> {
        loop {
            let busy = self.state.current.is_some();
            let pace = match self.step() {
                Ok(pace) => pace,
                Err(why) if once && self.state.current.is_none() => return Err(why),
                Err(why) => {
                    self.save(format!("will retry: {why}"))?;
                    Pace::Wait
                }
            };
            if once && self.state.current.is_none() && (busy || pace == Pace::Wait) {
                return match self.state.records.last() {
                    Some(Record {
                        end: End::Kept { .. },
                        ..
                    }) if busy => Ok(()),
                    Some(last) if busy => Err(format!("{} was not kept, see status", last.id)),
                    _ => Ok(()),
                };
            }
            if pace == Pace::Wait {
                let live = self.state.current.is_some();
                let seconds = if live {
                    self.config.watch_seconds
                } else {
                    self.config.poll_seconds
                };
                thread::sleep(Duration::from_secs(seconds));
            }
        }
    }

    fn step(&mut self) -> Result<Pace, String> {
        let Some(current) = self.state.current.clone() else {
            return self.pick();
        };
        match current.stage.clone() {
            Stage::Claiming => self.claim(current),
            Stage::Launching => self.launch(current),
            Stage::Running { run } => self.watch(current, run),
            Stage::Settling { run, end } => self.settle(current, run, end),
        }
    }

    fn enter(
        &mut self,
        mut current: Current,
        stage: Stage,
        message: String,
    ) -> Result<Pace, String> {
        current.stage = stage;
        self.state.current = Some(current);
        self.save(message).map(|()| Pace::Next)
    }

    fn pick(&mut self) -> Result<Pace, String> {
        if let Some(why) = self.hold()? {
            return self.save(why).map(|()| Pace::Wait);
        }
        if let Some(why) = self.config.missing() {
            return Err(why);
        }
        // Also shows that Fabro answers before anything is claimed.
        if let Some(run) = self.world.stray()? {
            return self
                .save(format!(
                    "waiting for run {run}, which this state does not know"
                ))
                .map(|()| Pace::Wait);
        }
        let base = self.world.refresh()?;
        self.state.scan = survey(self.config, &self.world, &base, &self.state)?;
        if self.state.scan.waiting.is_empty() {
            return self
                .save("nothing eligible, will look again")
                .map(|()| Pace::Wait);
        }
        if self.world.catalog(&base)? != Catalog::Fresh {
            self.save(format!("rebuilding the catalog for {base}"))?;
            self.world.build_catalog(&base)?;
            // Time has passed, so look at everything again before claiming.
            return self.save("catalog rebuilt").map(|()| Pace::Next);
        }
        let bead = self.state.scan.waiting.remove(0).bead;
        let since = self.world.now();
        // The count keeps two tries within one second apart. A shared key would reattach to the old run.
        let key = format!("{}-{since}-{}", bead.id, self.state.records.len());
        let message = format!("claiming {}", bead.id);
        let current = Current {
            id: bead.id,
            title: bead.title,
            base,
            key,
            since,
            stage: Stage::Claiming,
        };
        self.enter(current, Stage::Claiming, message)
    }

    fn claim(&mut self, current: Current) -> Result<Pace, String> {
        let me = &self.config.actor;
        let mut holder = self.world.show(&current.id)?.holder(me);
        let mut error = None;
        if holder == Holder::Nobody {
            error = self.world.claim(&current.id).err();
            holder = self.world.show(&current.id)?.holder(me);
        }
        match claimed(&holder, error.as_deref()) {
            Claim::Won => {
                let message = format!("claimed {}", current.id);
                self.enter(current, Stage::Launching, message)
            }
            Claim::Drop(reason) => self.close(current, None, End::Withdrawn { reason }),
        }
    }

    fn launch(&mut self, current: Current) -> Result<Pace, String> {
        if let Some(run) = self.world.find(&current.key)? {
            let message = format!("reattached to run {} for {}", run.id, current.id);
            return self.enter(current, Stage::Running { run: run.id }, message);
        }
        if let Some(reason) = self.hold()? {
            let message = format!("releasing {}: {reason}", current.id);
            return self.enter(
                current,
                Stage::Settling {
                    run: None,
                    end: End::Withdrawn { reason },
                },
                message,
            );
        }
        match self.world.launch(&current.id, &current.base, &current.key) {
            Ok(run) => {
                let message = format!("started run {run} for {}", current.id);
                self.enter(current, Stage::Running { run }, message)
            }
            // The run may exist even so. The label decides.
            Err(why) => match self.world.find(&current.key)? {
                Some(run) => self.enter(
                    current,
                    Stage::Running { run: run.id },
                    format!("run exists despite: {why}"),
                ),
                None => self.fail(current, None, format!("could not start: {why}")),
            },
        }
    }

    fn fail(
        &mut self,
        current: Current,
        run: Option<String>,
        reason: String,
    ) -> Result<Pace, String> {
        let message = format!("{} failed: {reason}", current.id);
        self.enter(
            current,
            Stage::Settling {
                run,
                end: End::Failed { reason },
            },
            message,
        )
    }

    fn watch(&mut self, current: Current, id: String) -> Result<Pace, String> {
        let beat = self.world.heartbeat(&current.id).err();
        let run = match self.world.inspect(&id) {
            Ok(run) => run,
            Err(why) => {
                return match self.world.find(&current.key)? {
                    Some(_) => Err(why),
                    None => self.fail(current, Some(id), format!("the run is gone: {why}")),
                }
            }
        };
        let mut note = match progress(&run.kind, &run.reason) {
            Progress::Failed(reason) => return self.fail(current, Some(id), reason),
            Progress::Succeeded => {
                return match self.world.keep(&current.id, &current.base, &run) {
                    Ok((branch, commit)) => {
                        let message = format!("{} kept on {branch}", current.id);
                        let note = beat
                            .map(|why| format!("(claim not confirmed: {why})"))
                            .unwrap_or_default();
                        let end = End::Kept {
                            branch,
                            commit,
                            note,
                        };
                        self.enter(current, Stage::Settling { run: Some(id), end }, message)
                    }
                    Err(why) => self.fail(
                        current,
                        Some(id),
                        format!("run succeeded but was not kept: {why}"),
                    ),
                }
            }
            Progress::Unstarted => {
                self.world.start(&id)?;
                "starting".to_owned()
            }
            Progress::Live(note) => note,
        };
        if let Some(why) = beat {
            note = format!("{note}, claim not renewed: {why}");
        }
        self.save(format!("run {id} for {}: {note}", current.id))
            .map(|()| Pace::Wait)
    }

    fn settle(&mut self, current: Current, run: Option<String>, end: End) -> Result<Pace, String> {
        if !matches!(end, End::Kept { .. }) {
            self.world.release(&current.id)?;
        }
        self.close(current, run, end)
    }

    /// Only a kept result moves on at once. Anything else waits, so a fault cannot burn the backlog.
    fn close(&mut self, current: Current, run: Option<String>, end: End) -> Result<Pace, String> {
        let pace = if matches!(end, End::Kept { .. }) {
            Pace::Next
        } else {
            Pace::Wait
        };
        let message = match &end {
            End::Kept { branch, .. } => format!("{} done, result on {branch}", current.id),
            End::Failed { reason } => format!("{} failed and released: {reason}", current.id),
            End::Withdrawn { reason } => format!("{} withdrawn: {reason}", current.id),
        };
        self.state.settle(Record {
            id: current.id,
            base: current.base,
            run,
            at: self.world.now(),
            end,
        });
        self.save(message).map(|()| pace)
    }
}
