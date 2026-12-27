use crate::{rng::Rng, row::Row};
use std::fmt::Debug;

pub trait Machine: 'static {
    type State: Clone + PartialEq + Debug;
    type Cmd: Clone + PartialEq + Debug;

    const NAME: &'static str;

    fn genesis(rng: &mut Rng) -> Self::State;

    fn encode_state(state: &Self::State) -> Row;
    fn decode_state(row: &[i128]) -> Option<Self::State>;

    fn encode_cmd(cmd: &Self::Cmd) -> Row;
    fn decode_cmd(row: &[i128]) -> Option<Self::Cmd>;

    fn step(state: &Self::State, cmd: &Self::Cmd) -> (Self::State, i128);

    fn invariant(genesis: &Self::State, state: &Self::State) -> Result<(), &'static str>;

    fn generate(rng: &mut Rng, state: &Self::State) -> Self::Cmd;
}

#[must_use]
pub fn step_row<M: Machine>(state: &[i128], cmd: &[i128]) -> Option<Row> {
    let state = M::decode_state(state)?;
    let cmd = M::decode_cmd(cmd)?;
    let (next, outcome) = M::step(&state, &cmd);
    let mut row = M::encode_state(&next);
    row.push(outcome);
    Some(row)
}
