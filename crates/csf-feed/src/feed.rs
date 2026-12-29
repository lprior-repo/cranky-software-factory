use crate::{
    config::Config,
    core::{
        claimed, hold, overdue, progress, scan, Bead, Catalog, Claim, Current, End, Graph, Holder,
        Progress, Record, Scan, Stage, State, View,
    },
    world::{replace, World},
};
use std::{
    collections::BTreeSet,
    fs::{self, File, TryLockError},
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

pub struct Feed<'a> {
    config: &'a Config,
    world: World<'a>,
    state: State,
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

pub fn load(config: &Config) -> Result<State, String> {
    let path = file(config);
    if !path.exists() {
        return Ok(State::default());
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let state: State =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    state.validate()?;
    Ok(state)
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
    let blocked = world.blocked(&config.prefix)?;
    let mut primary = world.ready(&config.prefix)?;
    let mut names = BTreeSet::new();
    if config.reserve_tracker.is_some() {
        for id in primary
            .iter()
            .map(|b| &b.id)
            .chain(blocked.iter().map(|b| &b.id))
        {
            names.insert(config.short(id).to_owned());
        }
    }
    let graph = Graph::new(blocked);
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
    let inactive = |bead: &Bead| {
        !state
            .active()
            .any(|job| config.short(&job.id) == config.short(&bead.id))
    };
    primary.retain(inactive);
    let mut found = scan(primary, &view, world.now());
    if config.reserve_tracker.is_some() {
        let prefix = &config.reserve_prefix;
        world.check_source(prefix)?;
        let mut reserve = world.ready(prefix)?;
        let blocked = world.blocked(prefix)?;
        for id in reserve
            .iter()
            .map(|b| &b.id)
            .chain(blocked.iter().map(|b| &b.id))
        {
            let short = config.short(id);
            if !id.starts_with(prefix)
                || !short.starts_with("rv")
                || !short
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            {
                return Err(format!("invalid reserve id: {id}"));
            }
            if names.contains(short) {
                return Err(format!("ambiguous tracker id: {short}"));
            }
        }
        reserve.retain(inactive);
        let graph = Graph::new(blocked);
        let extra = scan(
            reserve,
            &View {
                prefix,
                graph: &graph,
                ..view
            },
            found.at,
        );
        found.waiting.extend(extra.waiting);
        found.skipped.extend(extra.skipped);
    }
    Ok(found)
}

pub fn plan(config: &Config) -> Result<String, String> {
    let (world, state) = (World(config), load(config)?);
    world.check_tracker()?;
    let base = world.tip()?;
    let found = survey(config, &world, &base, &state)?;
    let mut out = vec![format!("base     {base}")];
    out.push(format!(
        "slots    {}/{}",
        state.active().count(),
        config.max_parallel
    ));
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
            config
                .arguments(&next.bead.id, "KEY", state.next_pair(config.balance_gpus))
                .join(" ")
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
        self.state.validate()?;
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

    pub fn run(&mut self, once: bool) -> Result<(), String> {
        if once {
            return self.once();
        }
        let mut poll = Instant::now();
        loop {
            let jobs: Vec<_> = self.state.active().map(|c| c.id.clone()).collect();
            let mut retry = false;
            for id in &jobs {
                if let Err(why) = self.advance(id) {
                    self.state.notices.insert(id.clone(), why.clone());
                    self.save(format!("will retry {id}: {why}"))?;
                    retry = true;
                } else if !self.state.active().any(|c| &c.id == id)
                    && self
                        .state
                        .records
                        .last()
                        .is_some_and(|record| !matches!(record.end, End::Kept { .. }))
                {
                    retry = true;
                }
            }
            let active = self.state.active().count();
            if !retry
                && active < self.config.max_parallel
                && (active < jobs.len() || Instant::now() >= poll)
            {
                if let Err(why) = self.fill(self.config.max_parallel - active, false) {
                    self.save(format!("will retry: {why}"))?;
                }
                poll = Instant::now()
                    .checked_add(Duration::from_secs(self.config.poll_seconds))
                    .ok_or("poll interval is too large")?;
            } else if !retry {
                self.save(format!(
                    "watching {active}/{} jobs",
                    self.config.max_parallel
                ))?;
            }
            let wait = if self.state.current.is_none() {
                self.config.poll_seconds
            } else {
                self.config.watch_seconds
            };
            thread::sleep(Duration::from_secs(wait));
        }
    }

    fn once(&mut self) -> Result<(), String> {
        if self.state.current.is_none() {
            self.fill(1, true)?;
        }
        let Some(id) = self.state.current.as_ref().map(|job| job.id.clone()) else {
            return Ok(());
        };
        loop {
            if let Err(why) = self.advance(&id) {
                self.save(format!("will retry: {why}"))?;
            }
            if !self.state.active().any(|job| job.id == id) {
                return match self.state.records.last() {
                    Some(Record {
                        end: End::Kept { .. },
                        ..
                    }) => Ok(()),
                    _ => Err(format!("{id} was not kept, see status")),
                };
            }
            thread::sleep(Duration::from_secs(self.config.watch_seconds));
        }
    }

    fn advance(&mut self, id: &str) -> Result<(), String> {
        loop {
            let Some(current) = self.state.active().find(|c| c.id == id).cloned() else {
                return Ok(());
            };
            let pace = match current.stage.clone() {
                Stage::Claiming => self.claim(current),
                Stage::Launching => self.launch(current),
                Stage::Running { run } => self.watch(current, run),
                Stage::Settling { run, end } => self.settle(current, run, end),
            }?;
            if pace == Pace::Wait {
                return Ok(());
            }
        }
    }

    fn enter(
        &mut self,
        mut current: Current,
        stage: Stage,
        message: String,
    ) -> Result<Pace, String> {
        current.stage = stage;
        self.state.put(current);
        self.save(message).map(|()| Pace::Next)
    }

    fn fill(&mut self, slots: usize, once: bool) -> Result<(), String> {
        if let Some(why) = self.hold()? {
            return self.save(why);
        }
        if let Some(why) = self.config.missing() {
            return Err(why);
        }
        self.world.check_tracker()?;
        if let Some(run) = self.world.stray(&self.state)? {
            return self.save(format!(
                "waiting for run {run}, which this state does not know"
            ));
        }
        let base = self.world.tip()?;
        self.state.scan = survey(self.config, &self.world, &base, &self.state)?;
        if self.state.scan.waiting.is_empty() {
            return self.save("nothing eligible, will look again");
        }
        if self.world.refresh()? != base {
            return self.save("base changed during scan, will look again");
        }
        if self.world.catalog(&base)? != Catalog::Fresh {
            self.save(format!("rebuilding the catalog for {base}"))?;
            self.world.build_catalog(&base)?;
            self.save("catalog rebuilt")?;
            self.state.scan = survey(self.config, &self.world, &base, &self.state)?;
        }
        for _ in 0..slots {
            if let Some(why) = self.hold()? {
                return self.save(why);
            }
            let Some(first) = self.state.scan.waiting.first() else {
                break;
            };
            let bead = first.bead.clone();
            let id = bead.id.clone();
            self.state.scan.waiting.retain(|w| w.bead.id != id);
            self.pick(bead, &base)?;
            if !once {
                self.advance(&id)?;
            }
        }
        Ok(())
    }

    fn pick(&mut self, bead: Bead, base: &str) -> Result<(), String> {
        let since = self.world.now();
        let key = format!("{}-{since}-{}", bead.id, self.state.records.len());
        let message = format!("claiming {}", bead.id);
        let current = Current {
            id: bead.id,
            title: bead.title,
            base: base.to_owned(),
            key,
            gpu_pair: self.state.next_pair(self.config.balance_gpus),
            since,
            stage: Stage::Claiming,
        };
        self.enter(current, Stage::Claiming, message).map(drop)
    }

    fn claim(&mut self, current: Current) -> Result<Pace, String> {
        self.world.check_source(&current.id)?;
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
        self.world.check_source(&current.id)?;
        match self.world.launch(&current) {
            Ok(run) => {
                let message = format!("started run {run} for {}", current.id);
                self.enter(current, Stage::Running { run }, message)
            }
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
                };
            }
        };
        if !run.terminal() && overdue(current.since, self.world.now(), self.config.max_run_seconds)
        {
            self.world.kill(&id)?;
            let reason = format!("run exceeded {} seconds", self.config.max_run_seconds);
            let message = format!("{} needs human review: {reason}", current.id);
            return self.enter(
                current,
                Stage::Settling {
                    run: Some(id),
                    end: End::NeedsHuman { reason },
                },
                message,
            );
        }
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
                };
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
        let message = format!("run {id} for {}: {note}", current.id);
        if self.state.notices.get(&current.id) != Some(&message) {
            self.state.notices.insert(current.id, message.clone());
            self.save(message)?;
        }
        Ok(Pace::Wait)
    }

    fn settle(&mut self, current: Current, run: Option<String>, end: End) -> Result<Pace, String> {
        if !matches!(end, End::Kept { .. }) {
            self.world.release(&current.id)?;
        }
        self.close(current, run, end)
    }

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
            End::NeedsHuman { reason } => {
                format!("{} needs human review: {reason}", current.id)
            }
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
