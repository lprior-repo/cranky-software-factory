//! The contract a slice implements. Everything here must be pure.

use crate::{rng::Rng, row::Row};
use std::fmt::Debug;

pub trait Machine: 'static {
    type State: Clone + PartialEq + Debug;
    type Cmd: Clone + PartialEq + Debug;

    /// Short name used in reports.
    const NAME: &'static str;

    /// A legal starting state. Must be deterministic in `rng`.
    fn genesis(rng: &mut Rng) -> Self::State;

    /// Field order must match `encoding.state` in `contract.toml`.
    fn encode_state(state: &Self::State) -> Row;
    /// Must reject rows that break the state invariant.
    fn decode_state(row: &[i128]) -> Option<Self::State>;

    /// Field order must match `encoding.cmd` in `contract.toml`.
    fn encode_cmd(cmd: &Self::Cmd) -> Row;
    fn decode_cmd(row: &[i128]) -> Option<Self::Cmd>;

    /// The verified transition. Returns the new state and the outcome's index
    /// in `encoding.outcome`.
    fn step(state: &Self::State, cmd: &Self::Cmd) -> (Self::State, i128);

    /// Safety property checked after every step. `Err` names what broke.
    fn invariant(genesis: &Self::State, state: &Self::State) -> Result<(), &'static str>;

    /// A command worth trying in `state`. Include illegal ones.
    fn generate(rng: &mut Rng, state: &Self::State) -> Self::Cmd;
}

/// Decode, step, encode. `None` when the input is not a legal state and command.
#[must_use]
pub fn step_row<M: Machine>(state: &[i128], cmd: &[i128]) -> Option<Row> {
    let state = M::decode_state(state)?;
    let cmd = M::decode_cmd(cmd)?;
    let (next, outcome) = M::step(&state, &cmd);
    let mut row = M::encode_state(&next);
    row.push(outcome);
    Some(row)
}
