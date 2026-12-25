//! Flux checks the production `guards.rs`, not a copy.
#![forbid(unsafe_code)]

#[flux_rs::extern_spec]
#[flux_rs::refined_by(is_some: bool)]
enum Option<T> {
    #[flux_rs::variant(Option<T>[false])]
    None,
    #[flux_rs::variant((T) -> Option<T>[true])]
    Some(T),
}

#[flux_rs::extern_spec]
impl<T> Option<T> {
    #[flux_rs::sig(fn(&Option<T>[@some]) -> bool[some])]
    const fn is_some(&self) -> bool;
}

#[path = "../../core/src/guards.rs"]
pub mod guards;

#[flux_rs::sig(fn(bool[true]))]
fn must_hold(_: bool) {}

/// Accepted: 5 covers 3.
pub fn enough_is_enough() {
    must_hold(guards::take(5, 3).is_some());
}

/// Rejected: if Flux ever accepts this, its contract on `take` has gone soft.
#[flux_rs::should_fail]
pub fn cannot_take_too_much() {
    must_hold(guards::take(3, 5).is_some());
}

/// Rejected: the sum does not fit.
#[flux_rs::should_fail]
pub fn cannot_overflow() {
    must_hold(guards::give(u64::MAX, 1).is_some());
}
