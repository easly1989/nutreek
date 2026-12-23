//! Pure rules of Nutreek: no I/O, no clock and no random numbers. What the Today page shows (P04a),
//! what the golden vectors of oracle/gen compute (P04b) and what the other crates stand on (P05):
//! numbers, dates, translations, sealed secrets and the address guard.
//!
//! Every float expression keeps the order of the Go code (specs/macros.md): no `mul_add`, no
//! `sum()`.
#![forbid(unsafe_code)]

mod accept_language;
pub mod address;
pub mod body;
pub mod date;
mod float;
pub mod format;
mod go_rand;
mod go_rand_table;
pub mod household;
pub mod i18n;
pub mod id;
mod language_codes;
pub mod number;
pub mod nutrition;
pub mod off;
pub mod planner;
pub mod progress;
pub mod replacement;
pub mod sealed;
pub mod tdee;
pub mod workout;
pub mod zone;
