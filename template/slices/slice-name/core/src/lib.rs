//! The pure domain core.
//!
//! `step` must equal `Apply` from `tla/Spec.tla`. State that as a Verus contract
//! on `step`, covering every input. The types below are placeholders.
#![forbid(unsafe_code)]

pub mod guards;
#[cfg(kani)]
mod proofs;

use vstd::prelude::*;

/// Keep fields private, so that only this module can break the type invariant.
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
    /// Rebuild a state from storage. Must refuse any state that `step` cannot reach.
    pub fn from_parts(value: u64) -> Option<Self> {
        Some(Self { value })
    }

    pub fn value(&self) -> u64 {
        self.value
    }
}

/// Decide one command. Pure and total.
///
/// The contract fails on purpose. Replace it with one that equates `step` to its
/// specification and states each requirement.
#[verus_spec(r => ensures false)]
pub fn step(state: State, command: Command) -> (State, Outcome) {
    todo!("decide {command:?} in {state:?}")
}
