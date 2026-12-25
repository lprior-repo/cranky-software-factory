//! Translates between rows of integers and the domain. No decisions live here.
#![forbid(unsafe_code)]

use csf_kit::{Machine, Rng, Row};
use holds_core::{step, Account, Command, Outcome};

pub struct Holds;

impl Machine for Holds {
    type State = Account;
    type Cmd = Command;
    const NAME: &'static str = "holds";

    fn genesis(rng: &mut Rng) -> Account {
        let near = rng.below(1_000);
        Account::open(rng.edge(near))
    }

    fn encode_state(s: &Account) -> Row {
        vec![s.available().into(), s.pending().into(), s.posted().into()]
    }

    fn decode_state(row: &[i128]) -> Option<Account> {
        let [available, pending, posted] = row.try_into().ok()?;
        Account::from_parts(
            u64::try_from(available).ok()?,
            u64::try_from(pending).ok()?,
            u64::try_from(posted).ok()?,
        )
    }

    fn encode_cmd(cmd: &Command) -> Row {
        match *cmd {
            Command::Reserve(n) => vec![0, n.into()],
            Command::Post(n) => vec![1, n.into()],
            Command::Void(n) => vec![2, n.into()],
        }
    }

    fn decode_cmd(row: &[i128]) -> Option<Command> {
        let [op, amount] = row.try_into().ok()?;
        let amount = u64::try_from(amount).ok()?;
        match op {
            0 => Some(Command::Reserve(amount)),
            1 => Some(Command::Post(amount)),
            2 => Some(Command::Void(amount)),
            _ => None,
        }
    }

    fn step(state: &Account, cmd: &Command) -> (Account, i128) {
        let (next, outcome) = step(*state, *cmd);
        let index = match outcome {
            Outcome::Applied => 0,
            Outcome::ZeroAmount => 1,
            Outcome::Insufficient => 2,
        };
        (next, index)
    }

    fn invariant(genesis: &Account, s: &Account) -> Result<(), &'static str> {
        let total = |a: &Account| {
            [a.available(), a.pending(), a.posted()]
                .map(u128::from)
                .iter()
                .sum::<u128>()
        };
        (total(genesis) == total(s))
            .then_some(())
            .ok_or("funds were created or destroyed")
    }

    fn generate(rng: &mut Rng, s: &Account) -> Command {
        match rng.below(3) {
            0 => Command::Reserve(rng.edge(s.available())),
            1 => Command::Post(rng.edge(s.pending())),
            _ => Command::Void(rng.edge(s.pending())),
        }
    }
}
