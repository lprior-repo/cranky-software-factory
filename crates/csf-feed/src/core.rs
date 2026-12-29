use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

const KINDS: [&str; 3] = ["task", "bug", "feature"];
const RESERVED: [&str; 2] = ["Independent review", "Release decision"];
const HISTORY: usize = 1000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bead {
    pub id: String,
    pub title: String,
    #[serde(rename = "issue_type")]
    pub kind: String,
    pub status: String,
    #[serde(default)]
    pub assignee: Option<String>,
    #[serde(default = "least")]
    pub priority: u8,
}

fn least() -> u8 {
    4
}

#[derive(Clone, Debug, Deserialize)]
pub struct Blocked {
    pub id: String,
    pub status: String,
    pub blocked_by: Vec<String>,
}

pub struct Graph {
    waiters: BTreeMap<String, Vec<String>>,
    open: BTreeSet<String>,
}

impl Graph {
    pub fn new(blocked: Vec<Blocked>) -> Self {
        let mut graph = Self {
            waiters: BTreeMap::new(),
            open: BTreeSet::new(),
        };
        for row in blocked {
            for blocker in row.blocked_by {
                graph
                    .waiters
                    .entry(blocker)
                    .or_default()
                    .push(row.id.clone());
            }
            if matches!(row.status.as_str(), "open" | "in_progress") {
                graph.open.insert(row.id);
            }
        }
        graph
    }

    pub fn unblocks(&self, id: &str) -> usize {
        let (mut seen, mut next) = (BTreeSet::from([id]), vec![id]);
        while let Some(at) = next.pop() {
            for waiter in self.waiters.get(at).into_iter().flatten() {
                if seen.insert(waiter) {
                    next.push(waiter);
                }
            }
        }
        seen.into_iter()
            .filter(|found| *found != id && self.open.contains(*found))
            .count()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiting {
    #[serde(flatten)]
    pub bead: Bead,
    #[serde(default)]
    pub unblocks: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Holder {
    Me,
    Nobody,
    Other(String),
}

impl Bead {
    pub fn holder(&self, me: &str) -> Holder {
        let who = self.assignee.as_deref().unwrap_or_default();
        match (self.status.as_str(), who) {
            ("open", "") => Holder::Nobody,
            ("in_progress", who) if who == me => Holder::Me,
            (status, "") => Holder::Other(format!("nobody, status {status}")),
            (status, who) => Holder::Other(format!("{who}, status {status}")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "end", rename_all = "snake_case")]
pub enum End {
    Kept {
        branch: String,
        commit: String,
        note: String,
    },
    Failed {
        reason: String,
    },
    Withdrawn {
        reason: String,
    },
    NeedsHuman {
        reason: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    pub base: String,
    pub run: Option<String>,
    pub at: u64,
    #[serde(flatten)]
    pub end: End,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub enum Stage {
    Claiming,
    Launching,
    Running { run: String },
    Settling { run: Option<String>, end: End },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GpuPair {
    Normal,
    Reverse,
}

impl GpuPair {
    pub fn input(self) -> &'static str {
        match self {
            Self::Normal => "gpu_pair=normal",
            Self::Reverse => "gpu_pair=reverse",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Current {
    pub id: String,
    pub title: String,
    pub base: String,
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_pair: Option<GpuPair>,
    pub since: u64,
    #[serde(flatten)]
    pub stage: Stage,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scan {
    pub at: u64,
    pub base: String,
    pub waiting: Vec<Waiting>,
    pub skipped: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub updated: u64,
    pub message: String,
    pub current: Option<Current>,
    #[serde(default)]
    pub parallel: Vec<Current>,
    #[serde(default)]
    pub notices: BTreeMap<String, String>,
    pub scan: Scan,
    pub records: Vec<Record>,
}

impl State {
    pub fn next_pair(&self, balance: bool) -> Option<GpuPair> {
        if !balance {
            return None;
        }
        let reverse = self
            .active()
            .filter(|job| job.gpu_pair == Some(GpuPair::Reverse))
            .count();
        let normal = self.active().count() - reverse;
        Some(
            if normal > reverse || (normal == reverse && self.records.len() % 2 == 1) {
                GpuPair::Reverse
            } else {
                GpuPair::Normal
            },
        )
    }

    pub fn active(&self) -> impl Iterator<Item = &Current> {
        self.current.iter().chain(&self.parallel)
    }

    pub fn validate(&self) -> Result<(), String> {
        let mut ids = BTreeSet::new();
        let mut keys = BTreeSet::new();
        let mut runs = BTreeSet::new();
        if self.current.is_none() && !self.parallel.is_empty() {
            return Err("parallel jobs without a current job".into());
        }
        for job in self.active() {
            if !ids.insert(&job.id) || !keys.insert(&job.key) {
                return Err(format!("duplicate active job or key for {}", job.id));
            }
            if let Stage::Running { run } | Stage::Settling { run: Some(run), .. } = &job.stage {
                if !runs.insert(run) {
                    return Err(format!("duplicate active run {run}"));
                }
            }
        }
        Ok(())
    }

    pub fn put(&mut self, job: Current) {
        self.notices.remove(&job.id);
        if let Some(old) = self
            .current
            .iter_mut()
            .chain(&mut self.parallel)
            .find(|c| c.id == job.id)
        {
            *old = job;
        } else if self.current.is_none() {
            self.current = Some(job);
        } else {
            self.parallel.push(job);
        }
    }

    pub fn settle(&mut self, record: Record) {
        self.notices.remove(&record.id);
        if self.current.as_ref().is_some_and(|job| job.id == record.id) {
            self.current = self.parallel.pop();
        } else {
            self.parallel.retain(|job| job.id != record.id);
        }
        self.records.push(record);
        let excess = self.records.len().saturating_sub(HISTORY);
        self.records.drain(..excess);
    }
}

pub struct View<'a> {
    pub base: &'a str,
    pub prefix: &'a str,
    pub tries: usize,
    pub records: &'a [Record],
    pub owned: &'a BTreeSet<String>,
    pub kept: &'a BTreeSet<String>,
    pub first: &'a [String],
    pub graph: &'a Graph,
}

pub(crate) fn overdue(since: u64, now: u64, max_run_seconds: u64) -> bool {
    now.saturating_sub(since) >= max_run_seconds
}

fn plain(id: &str) -> bool {
    id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id.ends_with(|c: char| c.is_ascii_alphanumeric())
        && !id.contains("..")
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn owner<'a>(short: &str, owned: &'a BTreeSet<String>) -> Option<&'a String> {
    owned.iter().find(|name| {
        name.strip_prefix(short)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['-', '.']))
    })
}

fn objection(bead: &Bead, view: &View) -> Option<String> {
    let Some(short) = bead.id.strip_prefix(view.prefix) else {
        return Some("wrong tracker prefix".to_owned());
    };
    let failures = view
        .records
        .iter()
        .filter(|r| r.id == bead.id && r.base == view.base && matches!(r.end, End::Failed { .. }))
        .count();
    let needs_human = view.records.iter().find(|r| {
        r.id == bead.id && r.base == view.base && matches!(r.end, End::NeedsHuman { .. })
    });
    if !plain(&bead.id) || short.is_empty() {
        Some("unusable id".to_owned())
    } else if !KINDS.contains(&bead.kind.as_str()) {
        Some(format!("type {}", bead.kind))
    } else if RESERVED.iter().any(|start| bead.title.starts_with(start)) {
        Some("reserved for a person".to_owned())
    } else if bead.holder("") != Holder::Nobody {
        Some("already held".to_owned())
    } else if let Some(name) = owner(short, view.owned) {
        Some(format!("owned by the campaign as {name}"))
    } else if let Some(record) = needs_human {
        match &record.end {
            End::NeedsHuman { reason } => Some(format!("needs human review: {reason}")),
            _ => unreachable!(),
        }
    } else if view.kept.contains(short) {
        Some("result branch waits for review".to_owned())
    } else if failures >= view.tries {
        Some(format!("failed {failures} times on this base"))
    } else {
        None
    }
}

pub fn scan(ready: Vec<Bead>, view: &View, at: u64) -> Scan {
    let mut found = Scan {
        at,
        base: view.base.to_owned(),
        ..Scan::default()
    };
    for bead in ready {
        match objection(&bead, view) {
            None => {
                let unblocks = view.graph.unblocks(&bead.id);
                found.waiting.push(Waiting { bead, unblocks });
            }
            Some(_) if bead.kind == "epic" => {}
            Some(why) => found.skipped.push((bead.id, why)),
        }
    }
    found.waiting.sort_by_cached_key(|w| {
        let short = w.bead.id.strip_prefix(view.prefix).unwrap_or(&w.bead.id);
        let place = view
            .first
            .iter()
            .position(|f| f == short || *f == w.bead.id);
        (
            place.unwrap_or(usize::MAX),
            Reverse(w.unblocks),
            w.bead.priority,
            w.bead.id.clone(),
        )
    });
    found
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Catalog {
    Fresh,
    Stale,
    Unknown,
}

pub fn catalog(built: Option<&str>, base: &str, changed: Option<bool>) -> Catalog {
    match (built, changed) {
        (None, _) => Catalog::Stale,
        (Some(built), _) if built == base => Catalog::Fresh,
        (Some(_), Some(false)) => Catalog::Fresh,
        (Some(_), Some(true)) => Catalog::Stale,
        (Some(_), None) => Catalog::Unknown,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Claim {
    Won,
    Drop(String),
}

pub fn claimed(holder: &Holder, error: Option<&str>) -> Claim {
    match holder {
        Holder::Me => Claim::Won,
        Holder::Other(who) => Claim::Drop(format!("contention: held by {who}")),
        Holder::Nobody => Claim::Drop(format!(
            "claim did not take: {}",
            error.unwrap_or("no error")
        )),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    Unstarted,
    Live(String),
    Succeeded,
    Failed(String),
}

pub fn progress(kind: &str, reason: &str) -> Progress {
    match (kind, reason) {
        ("submitted", _) => Progress::Unstarted,
        ("succeeded", "completed") => Progress::Succeeded,
        ("succeeded" | "failed" | "dead", _) => {
            Progress::Failed(format!("run ended {kind} ({reason})"))
        }
        ("blocked" | "paused" | "pending", _) => Progress::Live(format!("{kind}, needs a person")),
        _ => Progress::Live(kind.to_owned()),
    }
}

pub fn hold(stop: bool, free: u64, floor: u64) -> Option<String> {
    if stop {
        Some("stop file present, taking no new work".to_owned())
    } else if free < floor {
        Some(format!(
            "paused: {} GB free, need {} GB",
            free / 1_000_000_000,
            floor / 1_000_000_000
        ))
    } else {
        None
    }
}

fn ago(now: u64, then: u64) -> String {
    let seconds = now.saturating_sub(then);
    match seconds {
        0..=119 => format!("{seconds}s"),
        120..=7199 => format!("{}m", seconds / 60),
        _ => format!("{}h", seconds / 3600),
    }
}

pub fn report(state: &State, alive: bool, now: u64) -> String {
    let mut out = vec![format!(
        "feeder   {}, {} ago: {}",
        if alive { "running" } else { "not running" },
        ago(now, state.updated),
        state.message
    )];
    if state.current.is_none() {
        out.push("current  none".to_owned());
    }
    for c in state.active() {
        let stage = match &c.stage {
            Stage::Claiming => "claiming".to_owned(),
            Stage::Launching => "launching".to_owned(),
            Stage::Running { run } => format!("run {run}"),
            Stage::Settling { .. } => "settling".to_owned(),
        };
        out.push(format!(
            "current  {} {stage}, {} so far: {}",
            c.id,
            ago(now, c.since),
            c.title
        ));
        if let Some(note) = state.notices.get(&c.id) {
            out.push(format!("  {note}"));
        }
        if let Some(pair) = c.gpu_pair {
            let route = match pair {
                GpuPair::Normal => "5090 primary, 3090 review",
                GpuPair::Reverse => "3090 primary, 5090 review",
            };
            out.push(format!("  GPU {route}"));
        }
    }
    out.push(format!(
        "waiting  {} at scan {} ago",
        state.scan.waiting.len(),
        ago(now, state.scan.at)
    ));
    out.extend(
        state
            .scan
            .waiting
            .iter()
            .map(|w| format!("  {} unblocks {}: {}", w.bead.id, w.unblocks, w.bead.title)),
    );
    out.push(format!("skipped  {}", state.scan.skipped.len()));
    out.extend(
        state
            .scan
            .skipped
            .iter()
            .map(|(id, why)| format!("  {id}: {why}")),
    );
    out.push("results  newest first".to_owned());
    out.extend(state.records.iter().rev().take(10).map(|r| {
        let end = match &r.end {
            End::Kept {
                branch,
                commit,
                note,
            } => format!("kept {commit} on {branch} {note}"),
            End::Failed { reason } => format!("failed: {reason}"),
            End::Withdrawn { reason } => format!("withdrawn: {reason}"),
            End::NeedsHuman { reason } => format!("needs human review: {reason}"),
        };
        format!(
            "  {} {} ago, run {}: {}",
            r.id,
            ago(now, r.at),
            r.run.as_deref().unwrap_or("none"),
            end.trim_end()
        )
    }));
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bead(id: &str, kind: &str, title: &str) -> Bead {
        Bead {
            id: id.into(),
            title: title.into(),
            kind: kind.into(),
            status: "open".into(),
            assignee: None,
            priority: 2,
        }
    }

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    fn failed(id: &str, base: &str) -> Record {
        let end = End::Failed { reason: "x".into() };
        Record {
            id: id.into(),
            base: base.into(),
            run: None,
            at: 0,
            end,
        }
    }

    fn waiting(ready: Vec<Bead>, records: &[Record], owned: &[&str], kept: &[&str]) -> Vec<String> {
        let (owned, kept) = (set(owned), set(kept));
        let graph = Graph::new(Vec::new());
        let view = View {
            base: "b1",
            prefix: "p-",
            tries: 2,
            records,
            owned: &owned,
            kept: &kept,
            first: &[],
            graph: &graph,
        };
        scan(ready, &view, 0)
            .waiting
            .into_iter()
            .map(|w| w.bead.id)
            .collect()
    }

    #[test]
    fn takes_only_unheld_work_items() {
        let held = Bead {
            assignee: Some("someone".into()),
            ..bead("p-held", "task", "t")
        };
        let ready = vec![
            bead("p-epic", "epic", "t"),
            bead("p-rev", "task", "Independent review: x"),
            bead("p-rel", "task", "Release decision: x"),
            held,
            bead("--help", "task", "t"),
            bead("other-a", "task", "t"),
            bead("p-z", "bug", "t"),
            bead("p-a", "feature", "t"),
            bead("p-m", "task", "t"),
            bead("p-d", "decision", "t"),
        ];
        assert_eq!(waiting(ready, &[], &[], &[]), ["p-a", "p-m", "p-z"]);
    }

    fn blocked(id: &str, status: &str, by: &[&str]) -> Blocked {
        Blocked {
            id: id.into(),
            status: status.into(),
            blocked_by: by.iter().map(|b| (*b).to_owned()).collect(),
        }
    }

    #[test]
    fn ranks_by_unblocked_work_then_priority_then_id() {
        let graph = Graph::new(vec![
            blocked("p-b", "open", &["p-a"]),
            blocked("p-c", "open", &["p-a"]),
            blocked("p-d", "open", &["p-b", "p-c"]),
            blocked("p-e", "deferred", &["p-d"]),
            blocked("p-f", "open", &["p-e"]),
            blocked("p-x", "open", &["p-y", "p-m"]),
            blocked("p-y", "open", &["p-x"]),
        ]);
        assert_eq!(
            ["p-a", "p-m", "p-x", "p-none"].map(|id| graph.unblocks(id)),
            [4, 2, 1, 0]
        );
        let urgent = Bead {
            priority: 0,
            ..bead("p-u", "task", "t")
        };
        let ready = || {
            ["p-t", "p-s", "p-m", "p-a"]
                .map(|id| bead(id, "task", "t"))
                .into_iter()
                .chain([urgent.clone()])
        };
        let none = BTreeSet::new();
        let order = |first: &[&str]| -> Vec<String> {
            let first: Vec<String> = first.iter().map(|f| (*f).to_owned()).collect();
            let view = View {
                base: "b",
                prefix: "p-",
                tries: 2,
                records: &[],
                owned: &none,
                kept: &none,
                first: &first,
                graph: &graph,
            };
            scan(ready().collect(), &view, 0)
                .waiting
                .into_iter()
                .map(|w| w.bead.id)
                .collect()
        };
        assert_eq!(order(&[]), ["p-a", "p-m", "p-u", "p-s", "p-t"]);
        assert_eq!(
            order(&["t", "absent", "p-m"]),
            ["p-t", "p-m", "p-a", "p-u", "p-s"]
        );
    }

    #[test]
    fn campaign_names_match_whole_ids_only() {
        let ready =
            ["aib1", "aib13", "aib2", "aib3", "aib4"].map(|n| bead(&format!("p-{n}"), "task", "t"));
        let left = waiting(
            ready.to_vec(),
            &[],
            &["aib13", "aib2.recover", "aib3-proof"],
            &["aib4"],
        );
        assert_eq!(left, ["p-aib1"]);
    }

    #[test]
    fn two_failures_block_an_item_until_the_base_moves() {
        let ready = || vec![bead("p-a", "task", "t")];
        let old = [
            failed("p-a", "b0"),
            failed("p-a", "b0"),
            failed("p-a", "b1"),
        ];
        assert_eq!(waiting(ready(), &old, &[], &[]), ["p-a"]);
        assert!(waiting(
            ready(),
            &[failed("p-a", "b1"), failed("p-a", "b1")],
            &[],
            &[]
        )
        .is_empty());
        let end = End::Withdrawn { reason: "x".into() };
        let free = Record {
            end,
            ..failed("p-a", "b1")
        };
        assert_eq!(
            waiting(ready(), &[free.clone(), free.clone(), free], &[], &[]),
            ["p-a"]
        );
    }

    #[test]
    fn only_a_fresh_read_naming_us_wins_a_claim() {
        let mut item = bead("p-a", "task", "t");
        assert_eq!(item.holder("me"), Holder::Nobody);
        assert!(matches!(
            claimed(&item.holder("me"), Some("locked")),
            Claim::Drop(_)
        ));
        item.status = "in_progress".into();
        item.assignee = Some("me".into());
        assert_eq!(claimed(&item.holder("me"), Some("timeout")), Claim::Won);
        item.assignee = Some("you".into());
        assert!(matches!(claimed(&item.holder("me"), None), Claim::Drop(_)));
        item.status = "closed".into();
        item.assignee = Some("me".into());
        assert!(matches!(item.holder("me"), Holder::Other(_)));
    }

    #[test]
    fn legacy_state_keeps_its_job_when_peers_join_and_leave() -> Result<(), String> {
        let mut state: State = serde_json::from_str(
            r#"{
            "updated":1,"message":"running","records":[],
            "scan":{"at":0,"base":"abc","waiting":[],"skipped":[]},
            "current":{"id":"p-a","title":"First","base":"abc","key":"a",
                "since":1,"stage":"running","run":"R1"}
        }"#,
        )
        .map_err(|e| e.to_string())?;
        state.validate()?;
        let original = state.current.clone().ok_or("missing job")?;
        let peer = Current {
            id: "p-b".into(),
            key: "b".into(),
            stage: Stage::Running { run: "R2".into() },
            ..original.clone()
        };
        state.put(peer.clone());
        state.validate()?;
        for duplicate in [
            Current {
                id: original.id.clone(),
                ..peer.clone()
            },
            Current {
                key: original.key.clone(),
                ..peer.clone()
            },
            Current {
                stage: original.stage.clone(),
                ..peer.clone()
            },
        ] {
            state.parallel = vec![duplicate];
            assert!(state.validate().is_err());
        }
        state.parallel = vec![peer.clone()];
        state.settle(failed("p-a", "abc"));
        assert_eq!(state.current, Some(peer));
        assert!(state.parallel.is_empty());
        state.validate()
    }

    #[test]
    fn only_a_completed_run_succeeds() {
        assert_eq!(progress("succeeded", "completed"), Progress::Succeeded);
        for (kind, reason) in [
            ("succeeded", "partial_success"),
            ("failed", "cancelled"),
            ("dead", ""),
        ] {
            assert!(
                matches!(progress(kind, reason), Progress::Failed(_)),
                "{kind}"
            );
        }
        for kind in [
            "running", "runnable", "starting", "blocked", "paused", "removing", "new-kind",
        ] {
            assert!(matches!(progress(kind, ""), Progress::Live(_)), "{kind}");
        }
    }

    #[test]
    fn a_catalog_is_fresh_only_while_its_inputs_are_the_same() {
        assert_eq!(catalog(Some("b"), "b", None), Catalog::Fresh);
        assert_eq!(catalog(Some("a"), "b", Some(false)), Catalog::Fresh);
        assert_eq!(catalog(Some("a"), "b", Some(true)), Catalog::Stale);
        assert_eq!(catalog(Some("a"), "b", None), Catalog::Unknown);
        assert_eq!(catalog(None, "b", Some(false)), Catalog::Stale);
    }

    #[test]
    fn next_pair_alternates_with_no_history() {
        let mut state = State::default();
        assert_eq!(state.next_pair(false), None);
        assert_eq!(state.next_pair(true), Some(GpuPair::Normal));
        state.parallel.push(Current {
            id: "a".into(),
            title: "a".into(),
            base: "b".into(),
            key: "a".into(),
            gpu_pair: Some(GpuPair::Normal),
            since: 0,
            stage: Stage::Claiming,
        });
        assert_eq!(state.next_pair(true), Some(GpuPair::Reverse));
        state.parallel.push(Current {
            id: "b".into(),
            title: "b".into(),
            base: "b".into(),
            key: "b".into(),
            gpu_pair: Some(GpuPair::Reverse),
            since: 0,
            stage: Stage::Claiming,
        });
        assert_eq!(state.next_pair(true), Some(GpuPair::Normal));
    }

    #[test]
    fn overdue_is_exactly_the_elapsed_cap() {
        assert!(overdue(100, 100 + 14400, 14400));
        assert!(!overdue(100, 100 + 14399, 14400));
        assert!(!overdue(200, 100, 14400));
        assert!(overdue(100, 100 + 14401, 14400));
        assert!(!overdue(0, 0, 14400));
    }

    #[test]
    fn needs_human_blocks_an_item_until_the_base_moves() {
        let ready = || vec![bead("p-a", "task", "t")];
        let human = Record {
            end: End::NeedsHuman {
                reason: "run exceeded 14400 seconds".into(),
            },
            ..failed("p-a", "b1")
        };
        assert!(waiting(ready(), std::slice::from_ref(&human), &[], &[]).is_empty());
        let stale = Record {
            end: End::NeedsHuman {
                reason: "run exceeded 14400 seconds".into(),
            },
            ..failed("p-a", "b0")
        };
        assert_eq!(waiting(ready(), &[stale], &[], &[]), ["p-a"]);
        let view_records = [human.clone()];
        let none = BTreeSet::new();
        let graph = Graph::new(Vec::new());
        let view = View {
            base: "b1",
            prefix: "p-",
            tries: 2,
            records: &view_records,
            owned: &none,
            kept: &none,
            first: &[],
            graph: &graph,
        };
        assert_eq!(
            objection(&bead("p-a", "task", "t"), &view).as_deref(),
            Some("needs human review: run exceeded 14400 seconds")
        );
    }

    #[test]
    fn stop_and_low_disk_hold_new_work() {
        assert!(hold(true, 9, 1).is_some());
        assert!(hold(false, 1, 9).is_some());
        assert_eq!(hold(false, 9, 9), None);
    }
}
