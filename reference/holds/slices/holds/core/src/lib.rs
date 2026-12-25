//! Credit holds: the pure domain core.
//!
//! `step` is `Apply` from `tla/Spec.tla`. Verus proves it equal to `step_spec`
//! for every `u64`. Kani checks the compiled code. The conformance gate replays
//! every transition TLC reaches.
#![forbid(unsafe_code)]

#[allow(
    clippy::arithmetic_side_effects,
    reason = "Verus and Flux prove no operation here can overflow"
)]
pub mod guards;
#[cfg(kani)]
mod proofs;

use guards::{give, take};
use vstd::prelude::*;

/// An account whose three balances always sum to at most `u64::MAX`.
#[verus_verify]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Account {
    available: u64,
    pending: u64,
    posted: u64,
}

/// What a customer can ask for. The amount is in the smallest currency unit.
#[verus_verify]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Reserve(u64),
    Post(u64),
    Void(u64),
}

#[verus_verify]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Applied,
    ZeroAmount,
    Insufficient,
}

verus! {

/// The type invariant. Fields are private, so only this module can break it.
pub closed spec fn legal(s: Account) -> bool {
    s.available + s.pending + s.posted <= u64::MAX
}

pub closed spec fn total(s: Account) -> int {
    s.available + s.pending + s.posted
}

pub closed spec fn posted(s: Account) -> int {
    s.posted as int
}

pub closed spec fn reserve_spec(s: Account, n: u64) -> (Account, Outcome) {
    if n <= s.available {
        (
            Account { available: (s.available - n) as u64, pending: (s.pending + n) as u64, ..s },
            Outcome::Applied,
        )
    } else {
        (s, Outcome::Insufficient)
    }
}

pub closed spec fn post_spec(s: Account, n: u64) -> (Account, Outcome) {
    if n <= s.pending {
        (
            Account { pending: (s.pending - n) as u64, posted: (s.posted + n) as u64, ..s },
            Outcome::Applied,
        )
    } else {
        (s, Outcome::Insufficient)
    }
}

pub closed spec fn void_spec(s: Account, n: u64) -> (Account, Outcome) {
    if n <= s.pending {
        (
            Account { pending: (s.pending - n) as u64, available: (s.available + n) as u64, ..s },
            Outcome::Applied,
        )
    } else {
        (s, Outcome::Insufficient)
    }
}

/// `Apply` from the TLA+ spec, branch for branch.
pub closed spec fn step_spec(s: Account, c: Command) -> (Account, Outcome) {
    match c {
        Command::Reserve(n) => if n == 0 { (s, Outcome::ZeroAmount) } else { reserve_spec(s, n) },
        Command::Post(n) => if n == 0 { (s, Outcome::ZeroAmount) } else { post_spec(s, n) },
        Command::Void(n) => if n == 0 { (s, Outcome::ZeroAmount) } else { void_spec(s, n) },
    }
}

} // verus!

#[verus_verify]
impl Account {
    /// A new account holding `total`, all of it available.
    #[verus_spec(r => ensures legal(r), total(r) == amount)]
    pub fn open(amount: u64) -> Self {
        Self {
            available: amount,
            pending: 0,
            posted: 0,
        }
    }

    /// Rebuild an account from storage. Refuses balances that no account can have.
    #[verus_spec(r => ensures r matches Some(s) ==> legal(s))]
    pub fn from_parts(available: u64, pending: u64, posted: u64) -> Option<Self> {
        let held = give(available, pending)?;
        let _total = give(held, posted)?;
        Some(Self {
            available,
            pending,
            posted,
        })
    }

    pub fn available(&self) -> u64 {
        self.available
    }

    pub fn pending(&self) -> u64 {
        self.pending
    }

    pub fn posted(&self) -> u64 {
        self.posted
    }
}

/// Decide one command. Pure and total.
#[verus_spec(r =>
    requires legal(s),
    ensures
        r == step_spec(s, c),
        legal(r.0),
        total(r.0) == total(s),
        posted(r.0) >= posted(s),
        r.1 != Outcome::Applied ==> r.0 == s,
)]
pub fn step(s: Account, c: Command) -> (Account, Outcome) {
    match c {
        Command::Reserve(0) | Command::Post(0) | Command::Void(0) => (s, Outcome::ZeroAmount),
        Command::Reserve(n) => match (take(s.available, n), give(s.pending, n)) {
            (Some(available), Some(pending)) => (
                Account {
                    available,
                    pending,
                    posted: s.posted,
                },
                Outcome::Applied,
            ),
            _ => (s, Outcome::Insufficient),
        },
        Command::Post(n) => match (take(s.pending, n), give(s.posted, n)) {
            (Some(pending), Some(posted)) => (
                Account {
                    available: s.available,
                    pending,
                    posted,
                },
                Outcome::Applied,
            ),
            _ => (s, Outcome::Insufficient),
        },
        Command::Void(n) => match (take(s.pending, n), give(s.available, n)) {
            (Some(pending), Some(available)) => (
                Account {
                    available,
                    pending,
                    posted: s.posted,
                },
                Outcome::Applied,
            ),
            _ => (s, Outcome::Insufficient),
        },
    }
}
