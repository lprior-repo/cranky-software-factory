//! The kit's own evidence: the simulator is deterministic, exercises every
//! fault, and catches every planted bug.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use csf_kit::{
    node::{Canary, Node, Request},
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
fn healthy_node_survives_every_fault() {
    let mut faults = sim::Faults::default();
    for seed in 0..1_500 {
        let report = sim::run_seed::<Counter>(seed, Canary::None)
            .unwrap_or_else(|why| panic!("seed {seed}: {why}"));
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
fn log_recovers_the_longest_valid_prefix() {
    let (first, sum) = wal::encode(wal::SEED, &[1, 2, 3]).unwrap();
    let (second, _) = wal::encode(sum, &[4, 5]).unwrap();
    let whole = [first.clone(), second.clone()].concat();
    assert_eq!(
        wal::recover(&whole, true).records,
        vec![vec![1, 2, 3], vec![4, 5]]
    );
    for cut in first.len()..whole.len() {
        assert_eq!(wal::recover(&whole[..cut], true).valid_len, first.len());
    }
    // A record is only valid after the one it was written behind.
    assert!(wal::recover(&second, true).records.is_empty());
}

#[test]
fn every_single_bit_flip_is_rejected() {
    let (bytes, _) = wal::encode(wal::SEED, &[7, 8, 9]).unwrap();
    for at in 0..bytes.len() * 8 {
        let mut bad = bytes.clone();
        bad[at / 8] ^= 1 << (at % 8);
        assert!(
            wal::recover(&bad, true).records.is_empty(),
            "bit {at} went unnoticed"
        );
    }
}

#[test]
fn out_of_order_requests_are_dropped() {
    let genesis = (0, 10);
    let mut node = Node::<Counter, _>::open(SimDisk::default(), &genesis, Canary::None).unwrap();
    let ask = |seq| Request {
        client: 1,
        seq,
        cmd: vec![1],
    };
    assert!(node.handle(&ask(0)).unwrap().is_none());
    assert!(node.handle(&ask(2)).unwrap().is_none());
    assert!(node.handle(&ask(1)).unwrap().is_some());
    assert!(node.handle(&ask(2)).unwrap().is_some());
    assert!(node.handle(&ask(1)).unwrap().is_none());
    assert_eq!(node.state(), &(2, 10));
    assert_eq!(node.commits(), 2);
}

#[test]
fn reopening_a_log_that_lies_is_an_error() {
    let mut disk = SimDisk::default();
    let (first, sum) = wal::encode(wal::SEED, &[0, 10]).unwrap();
    // Adding 1 is accepted, but this record claims it was refused.
    let (second, _) = wal::encode(sum, &[1, 1, 1, 1]).unwrap();
    disk.append(&[first, second].concat()).unwrap();
    assert!(Node::<Counter, _>::open(disk, &(0, 10), Canary::None).is_err());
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
