//! Flux checks the production `guards.rs`, not a copy.
//!
//! For each guard add one call that Flux must accept and one that it must reject,
//! marked with Flux's expected-failure attribute. Make the accepted call depend on
//! the exact result, so that a signature which stops stating it no longer passes.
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

/// Call this with a fact that Flux has to prove.
#[flux_rs::sig(fn(bool[true]))]
pub fn must_hold(_: bool) {}

#[cfg_attr(flux, flux_rs::sig(fn() -> i32[1]))]
fn csf_canary_accepts() -> i32 {
    1
}

#[cfg_attr(flux, flux_rs::sig(fn() -> i32[2]))]
#[flux_rs::should_fail]
fn csf_canary_rejects() -> i32 {
    1
}
