//! Checked arithmetic. Verus and Flux each prove these same functions.

#[cfg(not(flux))]
use vstd::prelude::*;

/// `a - b`, or `None` when there is not enough.
#[cfg_attr(flux, flux_rs::sig(fn(a: u64, b: u64) -> Option<u64[a - b]>[b <= a]))]
#[cfg_attr(not(flux), verus_spec(r =>
    ensures r == (if b <= a { Some((a - b) as u64) } else { None::<u64> })
))]
pub fn take(a: u64, b: u64) -> Option<u64> {
    if b <= a {
        Some(a - b)
    } else {
        None
    }
}

/// `a + b`, or `None` on overflow.
#[cfg_attr(flux, flux_rs::sig(fn(a: u64, b: u64{b <= u64::MAX}) -> Option<u64[a + b]>[a + b <= u64::MAX]))]
#[cfg_attr(not(flux), verus_spec(r =>
    ensures r == (if a + b <= u64::MAX { Some((a + b) as u64) } else { None::<u64> })
))]
pub fn give(a: u64, b: u64) -> Option<u64> {
    if a <= u64::MAX - b {
        Some(a + b)
    } else {
        None
    }
}
