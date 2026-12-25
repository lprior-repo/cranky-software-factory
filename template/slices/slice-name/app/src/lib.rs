//! Translates between rows of integers and the domain. No decisions live here.
//! Field order and codes must match `tla/Export.tla`.
#![forbid(unsafe_code)]

use csf_kit::{Machine, Rng, Row};
use slice_name_core::{step, Command, Outcome, State};

pub struct Slice;

impl Machine for Slice {
    type State = State;
    type Cmd = Command;
    const NAME: &'static str = "slice-name";

    fn genesis(_rng: &mut Rng) -> State {
        todo!("choose a legal starting state")
    }

    fn encode_state(state: &State) -> Row {
        vec![state.value().into()]
    }

    fn decode_state(row: &[i128]) -> Option<State> {
        let [value] = row.try_into().ok()?;
        State::from_parts(u64::try_from(value).ok()?)
    }

    fn encode_cmd(cmd: &Command) -> Row {
        match *cmd {
            Command::Change(amount) => vec![0, amount.into()],
        }
    }

    fn decode_cmd(row: &[i128]) -> Option<Command> {
        let [op, amount] = row.try_into().ok()?;
        let amount = u64::try_from(amount).ok()?;
        match op {
            0 => Some(Command::Change(amount)),
            _ => None,
        }
    }

    fn step(state: &State, cmd: &Command) -> (State, i128) {
        let (next, outcome) = step(*state, *cmd);
        let index = match outcome {
            Outcome::Applied => 0,
            Outcome::Refused => 1,
        };
        (next, index)
    }

    fn invariant(_genesis: &State, _state: &State) -> Result<(), &'static str> {
        Err("no invariant is written yet")
    }

    /// Include commands that must be refused.
    fn generate(rng: &mut Rng, state: &State) -> Command {
        Command::Change(rng.edge(state.value()))
    }
}
