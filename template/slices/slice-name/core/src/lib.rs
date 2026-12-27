#![forbid(unsafe_code)]

pub mod guards;
#[cfg(kani)]
mod proofs;

use vstd::prelude::*;

#[verus_verify]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    value: u64,
}

#[verus_verify]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Change(u64),
}

#[verus_verify]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Applied,
    Refused,
}

impl State {
    pub fn from_parts(value: u64) -> Option<Self> {
        Some(Self { value })
    }

    pub fn value(&self) -> u64 {
        self.value
    }
}

#[verus_spec(r => ensures false)]
pub fn step(state: State, command: Command) -> (State, Outcome) {
    todo!("decide {command:?} in {state:?}")
}
