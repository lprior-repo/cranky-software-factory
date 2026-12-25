//! Deterministic shell for verified slices.
//!
//! A slice supplies one pure [`Machine`]. This crate supplies everything impure
//! around it: write-ahead log, at-most-once sessions, a deterministic simulator,
//! a real TCP server and an end-to-end twin that kills that server.

pub mod cli;
pub mod fuzz;
pub mod machine;
pub mod node;
pub mod rng;
pub mod row;
pub mod sim;
pub mod storage;
pub mod tcp;
pub mod twin;
pub mod wal;

pub use cli::run;
pub use machine::Machine;
pub use rng::Rng;
pub use row::Row;
