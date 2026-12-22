//! Pure rules of Nutreek: no I/O and no clock. Only what the Today page shows (P04a).
//!
//! Every float expression keeps the order of the Go code (specs/macros.md): no `mul_add`, no
//! `sum()`.
#![forbid(unsafe_code)]

pub mod format;
pub mod nutrition;
pub mod progress;
pub mod workout;
