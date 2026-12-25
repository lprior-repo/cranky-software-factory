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

#[cfg_attr(flux, flux_rs::sig(fn() -> i32[1]))]
fn csf_canary_accepts() -> i32 {
    1
}

#[cfg_attr(flux, flux_rs::sig(fn() -> i32[2]))]
#[flux_rs::should_fail]
fn csf_canary_rejects() -> i32 {
    1
}

#[flux_rs::sig(fn(Option<u64[2]>[true]))]
fn must_be_two(_: Option<u64>) {}

#[flux_rs::sig(fn(Option<u64[8]>[true]))]
fn must_be_eight(_: Option<u64>) {}

/// Accepted only while the contracts state the value, not just that there is one.
pub fn exact_values() {
    must_be_two(guards::take(5, 3));
    must_be_eight(guards::give(5, 3));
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
