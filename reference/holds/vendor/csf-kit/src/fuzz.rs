//! One fuzz entry point per slice. Panics are the failure signal here.
#![allow(clippy::panic)]

use crate::{
    machine::{step_row, Machine},
    node::{Canary, Node, Request},
    row,
    storage::{SimDisk, Storage},
    wal, Rng,
};

const MAX_STEPS: usize = 64;

/// The first byte picks a target: log bytes, wire text, or a command sequence.
pub fn one<M: Machine>(data: &[u8]) {
    let Some((mode, rest)) = data.split_first() else {
        return;
    };
    match mode % 3 {
        0 => log_bytes::<M>(rest),
        1 => wire_text::<M>(rest),
        _ => commands::<M>(rest),
    }
}

/// Arbitrary log bytes never panic, and recovery is stable.
fn log_bytes<M: Machine>(bytes: &[u8]) {
    let first = wal::recover(bytes, true);
    let again = wal::recover(bytes.get(..first.valid_len).unwrap_or_default(), true);
    assert_eq!(first, again, "recovery is not stable");
    let mut disk = SimDisk::default();
    let genesis = M::genesis(&mut Rng::new(0));
    if disk.append(bytes).is_ok() {
        let _rejected_or_opened = Node::<M, _>::open(disk, &genesis, Canary::None);
    }
}

/// Decoders accept only what they can print back, and `step` keeps rows legal.
fn wire_text<M: Machine>(bytes: &[u8]) {
    let Some(fields) = std::str::from_utf8(bytes).ok().and_then(row::parse) else {
        return;
    };
    if let Some(cmd) = M::decode_cmd(&fields) {
        assert_eq!(M::encode_cmd(&cmd), fields, "command round trip");
    }
    if let Some(state) = M::decode_state(&fields) {
        assert_eq!(M::encode_state(&state), fields, "state round trip");
    }
    for cut in 0..=fields.len() {
        if let Some((state, cmd)) = fields.split_at_checked(cut) {
            if let Some(mut out) = step_row::<M>(state, cmd) {
                out.pop();
                assert!(
                    M::decode_state(&out).is_some(),
                    "step left the legal states"
                );
            }
        }
    }
}

/// Command sequences keep the invariant, and a reopened node matches a live one.
fn commands<M: Machine>(bytes: &[u8]) {
    let mut seeds = bytes
        .chunks(8)
        .map(|chunk| chunk.iter().fold(0u64, |acc, b| (acc << 8) | u64::from(*b)));
    let genesis = M::genesis(&mut Rng::new(seeds.next().unwrap_or(0)));
    let Ok(mut node) = Node::<M, _>::open(SimDisk::default(), &genesis, Canary::None) else {
        panic!("a fresh node must open")
    };
    for (seed, seq) in seeds.take(MAX_STEPS).zip(1u64..) {
        let cmd = M::encode_cmd(&M::generate(&mut Rng::new(seed), node.state()));
        let request = Request {
            client: 1,
            seq,
            cmd,
        };
        let first = node.handle(&request).ok().flatten();
        assert!(first.is_some(), "a legal request must be answered");
        let state = node.state().clone();
        assert_eq!(
            first,
            node.handle(&request).ok().flatten(),
            "retry changed the answer"
        );
        assert_eq!(&state, node.state(), "retry changed the state");
        if let Err(broken) = M::invariant(&genesis, node.state()) {
            panic!("invariant broken: {broken}");
        }
    }
    let live = node.state().clone();
    match Node::<M, _>::open(node.into_storage(), &genesis, Canary::None) {
        Ok(reopened) => assert_eq!(&live, reopened.state(), "recovery lost state"),
        Err(error) => panic!("recovery failed: {error}"),
    }
}
