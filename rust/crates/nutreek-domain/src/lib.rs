//! Pure rules of Nutreek: no I/O and no clock. What the Today page shows (P04a) and
//! what the golden vectors of oracle/gen compute (P04b).
//!
//! Every float expression keeps the order of the Go code (specs/macros.md): no `mul_add`, no
//! `sum()`.
#![forbid(unsafe_code)]

pub mod body;
mod float;
pub mod format;
mod go_rand;
mod go_rand_table;
pub mod household;
pub mod nutrition;
pub mod off;
pub mod planner;
pub mod progress;
pub mod replacement;
pub mod tdee;
pub mod workout;
pub mod zone;
