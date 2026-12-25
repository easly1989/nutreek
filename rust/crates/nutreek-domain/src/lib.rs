//! Pure rules of Nutreek: no I/O, no clock and no random numbers. The business rules R-01 to R-39 of
//! docs/porting-plan/specs, and what the other crates stand on: numbers, dates, translations, sealed
//! secrets and the address guard.
//!
//! Every float expression keeps the order of the Go code (specs/macros.md): no `mul_add`, no
//! `sum()`.
#![forbid(unsafe_code)]

mod accept_language;
pub mod address;
pub mod body;
pub mod coach;
pub mod csv;
pub mod date;
pub mod demo;
mod float;
pub mod format;
mod go_rand;
mod go_rand_table;
pub mod household;
pub mod html;
pub mod i18n;
pub mod id;
pub mod ingredient;
pub mod json;
mod language_codes;
pub mod mail;
pub mod mfa;
pub mod number;
pub mod nutrition;
pub mod off;
pub mod off_sync;
pub mod password;
pub mod photo;
pub mod planner;
pub mod premium;
pub mod profile;
pub mod progress;
pub mod recipe_page;
pub mod reminders;
pub mod replacement;
pub mod sealed;
pub mod shopping;
pub mod stats;
pub mod stores;
pub mod tdee;
pub mod text;
mod url;
pub mod version;
pub mod workout;
pub mod zone;
