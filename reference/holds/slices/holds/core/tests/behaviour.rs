//! One example per requirement, including the exact edges.

use holds_core::{guards, step, Account, Command, Outcome};

fn account(available: u64, pending: u64, posted: u64) -> Account {
    match Account::from_parts(available, pending, posted) {
        Some(account) => account,
        None => unreachable!("test balances are legal"),
    }
}

/// R2, R6
#[test]
fn reserve_moves_available_to_pending() {
    assert_eq!(
        step(account(5, 1, 2), Command::Reserve(5)),
        (account(0, 6, 2), Outcome::Applied)
    );
    assert_eq!(
        step(account(5, 1, 2), Command::Reserve(6)),
        (account(5, 1, 2), Outcome::Insufficient)
    );
}

/// R3, R6
#[test]
fn post_moves_pending_to_posted() {
    assert_eq!(
        step(account(5, 4, 2), Command::Post(4)),
        (account(5, 0, 6), Outcome::Applied)
    );
    assert_eq!(
        step(account(5, 4, 2), Command::Post(5)),
        (account(5, 4, 2), Outcome::Insufficient)
    );
}

/// R4, R6
#[test]
fn void_moves_pending_to_available() {
    assert_eq!(
        step(account(5, 4, 2), Command::Void(4)),
        (account(9, 0, 2), Outcome::Applied)
    );
    assert_eq!(
        step(account(5, 4, 2), Command::Void(5)),
        (account(5, 4, 2), Outcome::Insufficient)
    );
}

/// R5
#[test]
fn zero_is_refused_even_when_funds_exist() {
    for command in [Command::Reserve(0), Command::Post(0), Command::Void(0)] {
        assert_eq!(
            step(account(1, 1, 1), command),
            (account(1, 1, 1), Outcome::ZeroAmount)
        );
    }
}

#[test]
fn accounts_that_overflow_cannot_exist() {
    assert!(Account::from_parts(u64::MAX, 0, 0).is_some());
    assert!(Account::from_parts(u64::MAX, 1, 0).is_none());
    assert!(Account::from_parts(u64::MAX, 0, 1).is_none());
    assert!(Account::from_parts(u64::MAX - 1, 1, 1).is_none());
}

#[test]
fn open_puts_everything_in_available() {
    let opened = Account::open(7);
    assert_eq!(
        (opened.available(), opened.pending(), opened.posted()),
        (7, 0, 0)
    );
    let mixed = account(1, 2, 3);
    assert_eq!(
        (mixed.available(), mixed.pending(), mixed.posted()),
        (1, 2, 3)
    );
}

#[test]
fn guards_hold_at_the_edges() {
    assert_eq!(guards::take(3, 3), Some(0));
    assert_eq!(guards::take(3, 4), None);
    assert_eq!(guards::give(u64::MAX, 0), Some(u64::MAX));
    assert_eq!(guards::give(u64::MAX, 1), None);
    assert_eq!(guards::give(2, 3), Some(5));
}
