//! Kani harnesses: the compiled code, every `u64`, no loops to unwind.

use crate::{step, Account, Command, Outcome};

fn any_account() -> Account {
    let account = Account::from_parts(kani::any(), kani::any(), kani::any());
    kani::assume(account.is_some());
    match account {
        Some(account) => account,
        None => Account::open(0),
    }
}

fn any_command() -> Command {
    let amount = kani::any();
    match kani::any::<u8>() % 3 {
        0 => Command::Reserve(amount),
        1 => Command::Post(amount),
        _ => Command::Void(amount),
    }
}

fn total(s: &Account) -> u128 {
    u128::from(s.available()) + u128::from(s.pending()) + u128::from(s.posted())
}

/// R1
#[kani::proof]
fn funds_are_conserved() {
    let before = any_account();
    let (after, outcome) = step(before, any_command());
    kani::cover!(outcome == Outcome::Applied, "funds move");
    assert_eq!(total(&before), total(&after));
}

/// R6
#[kani::proof]
fn refusal_changes_nothing() {
    let before = any_account();
    let (after, outcome) = step(before, any_command());
    kani::cover!(outcome == Outcome::Applied, "some command applies");
    kani::cover!(outcome == Outcome::Insufficient, "some command is refused");
    if outcome != Outcome::Applied {
        assert_eq!(before, after);
    }
}

/// R7
#[kani::proof]
fn posted_is_final() {
    let before = any_account();
    let (after, _) = step(before, any_command());
    kani::cover!(after.posted() > before.posted(), "some funds are posted");
    assert!(after.posted() >= before.posted());
}

/// R5
#[kani::proof]
fn zero_is_refused() {
    let before = any_account();
    kani::cover!(before.pending() > 0, "there are funds to move");
    for command in [Command::Reserve(0), Command::Post(0), Command::Void(0)] {
        assert_eq!(step(before, command), (before, Outcome::ZeroAmount));
    }
}
