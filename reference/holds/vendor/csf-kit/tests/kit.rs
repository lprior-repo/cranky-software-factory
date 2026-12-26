//! The kit's own evidence: the simulator is deterministic, exercises every
//! fault, and catches every planted bug.

use csf_kit::{
    node::{Canary, Node, NodeError, Request},
    row, sim,
    storage::{SimDisk, Storage},
    wal, Machine, Rng, Row,
};

/// A counter that refuses to pass its limit. Order-sensitive on purpose.
struct Counter;

impl Machine for Counter {
    type State = (u64, u64);
    type Cmd = u64;
    const NAME: &'static str = "counter";

    fn genesis(rng: &mut Rng) -> Self::State {
        (0, 1_000 + rng.below(1_000_000))
    }
    fn encode_state(s: &Self::State) -> Row {
        vec![s.0.into(), s.1.into()]
    }
    fn decode_state(row: &[i128]) -> Option<Self::State> {
        let [value, limit] = row.try_into().ok()?;
        let state = (u64::try_from(value).ok()?, u64::try_from(limit).ok()?);
        (state.0 <= state.1).then_some(state)
    }
    fn encode_cmd(cmd: &u64) -> Row {
        vec![(*cmd).into()]
    }
    fn decode_cmd(row: &[i128]) -> Option<u64> {
        let [n] = row.try_into().ok()?;
        u64::try_from(n).ok()
    }
    fn step(s: &Self::State, n: &u64) -> (Self::State, i128) {
        match s.0.checked_add(*n).filter(|v| *v <= s.1) {
            Some(v) => ((v, s.1), 0),
            None => (*s, 1),
        }
    }
    fn invariant(_: &Self::State, s: &Self::State) -> Result<(), &'static str> {
        (s.0 <= s.1).then_some(()).ok_or("over the limit")
    }
    fn generate(rng: &mut Rng, s: &Self::State) -> u64 {
        if rng.chance(20) {
            rng.edge(s.1 - s.0)
        } else {
            rng.below(100)
        }
    }
}

#[test]
fn healthy_node_survives_every_fault() -> Result<(), String> {
    let mut faults = sim::Faults::default();
    for seed in 0..1_500 {
        let report = sim::run_seed::<Counter>(seed, Canary::None)
            .map_err(|why| format!("seed {seed}: {why}"))?;
        faults.add(&report.faults);
    }
    for (name, count) in [
        ("dropped", faults.dropped),
        ("duplicated", faults.duplicated),
        ("reordered", faults.reordered),
        ("crashes", faults.crashes),
        ("torn", faults.torn),
        ("corrupted", faults.corrupted),
        ("failed_syncs", faults.failed_syncs),
        ("retries", faults.retries),
    ] {
        assert!(count > 0, "the simulator never exercised {name}");
    }
    Ok(())
}

#[test]
fn same_seed_same_trace() {
    for seed in 0..50 {
        assert_eq!(
            sim::run_seed::<Counter>(seed, Canary::None),
            sim::run_seed::<Counter>(seed, Canary::None)
        );
    }
}

#[test]
fn simulator_catches_every_planted_bug() {
    for (name, bug) in Canary::BUGS {
        let caught = (0..3_000).find(|seed| sim::run_seed::<Counter>(*seed, bug).is_err());
        assert!(caught.is_some(), "nobody noticed `{name}`");
    }
}

#[test]
fn log_recovers_the_longest_valid_prefix() -> Result<(), &'static str> {
    let (first, sum) = wal::encode(wal::SEED, &[1, 2, 3]).ok_or("invalid WAL test record")?;
    let (second, _) = wal::encode(sum, &[4, 5]).ok_or("invalid WAL test record")?;
    let whole = [first.clone(), second.clone()].concat();
    assert_eq!(
        wal::recover(&whole, true).records,
        vec![vec![1, 2, 3], vec![4, 5]]
    );
    for cut in first.len()..whole.len() {
        let prefix = whole.get(..cut).ok_or("cut outside log")?;
        assert_eq!(wal::recover(prefix, true).valid_len, first.len());
    }
    // A record is only valid after the one it was written behind.
    assert!(wal::recover(&second, true).records.is_empty());
    Ok(())
}

#[test]
fn every_single_bit_flip_is_rejected() -> Result<(), &'static str> {
    let (bytes, _) = wal::encode(wal::SEED, &[7, 8, 9]).ok_or("invalid WAL test record")?;
    for at in 0..bytes.len() * 8 {
        let mut bad = bytes.clone();
        *bad.get_mut(at / 8).ok_or("bit outside record")? ^= 1 << (at % 8);
        assert!(
            wal::recover(&bad, true).records.is_empty(),
            "bit {at} went unnoticed"
        );
    }
    Ok(())
}

#[test]
fn out_of_order_requests_are_dropped() -> Result<(), NodeError> {
    let genesis = (0, 10);
    let mut node = Node::<Counter, _>::open(SimDisk::default(), &genesis, Canary::None)?;
    let ask = |seq| Request {
        client: 1,
        seq,
        cmd: vec![1],
    };
    assert!(node.handle(&ask(0))?.is_none());
    assert!(node.handle(&ask(2))?.is_none());
    assert!(node.handle(&ask(1))?.is_some());
    assert!(node.handle(&ask(2))?.is_some());
    assert!(node.handle(&ask(1))?.is_none());
    assert_eq!(node.state(), &(2, 10));
    assert_eq!(node.commits(), 2);
    Ok(())
}

#[test]
fn reopening_a_log_that_lies_is_an_error() -> Result<(), Box<dyn std::error::Error>> {
    let mut disk = SimDisk::default();
    let (first, sum) = wal::encode(wal::SEED, &[0, 10]).ok_or("invalid WAL test record")?;
    // Adding 1 is accepted, but this record claims it was refused.
    let (second, _) = wal::encode(sum, &[1, 1, 1, 1]).ok_or("invalid WAL test record")?;
    disk.append(&[first, second].concat())?;
    assert!(Node::<Counter, _>::open(disk, &(0, 10), Canary::None).is_err());
    Ok(())
}

#[test]
fn rows_have_limits() {
    assert_eq!(row::parse("1 -2 3"), Some(vec![1, -2, 3]));
    assert_eq!(row::parse("1 x"), None);
    assert_eq!(
        row::parse(&"1 ".repeat(row::MAX_FIELDS)).map(|r| r.len()),
        Some(row::MAX_FIELDS)
    );
    assert_eq!(row::parse(&"1 ".repeat(row::MAX_FIELDS + 1)), None);
    assert_eq!(row::parse(&"1".repeat(row::MAX_LINE + 1)), None);
}
