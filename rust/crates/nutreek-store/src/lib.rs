//! The SQLite database: connections, migrations, backup and the queries of every table.
//!
//! Open it with [`Db::open`] and run the functions of the modules in [`Db::read`] and [`Db::write`].
//! Reads take a connection and writes a [`Write`]: what one call of `write` runs is one transaction,
//! undone when it fails.
#![forbid(unsafe_code)]

pub mod api_tokens;
pub mod backup;
pub mod categories;
pub mod coach;
mod error;
pub mod export;
pub mod features;
pub mod household;
pub mod identities;
pub mod ingredients;
pub mod instance;
pub mod login_failures;
pub mod meal_times;
mod migrate;
pub mod notifications;
pub mod nutrition_plans;
pub mod off;
pub mod onboarding;
pub mod passkeys;
pub mod password_resets;
pub mod planning;
mod pool;
pub mod recipes;
pub mod report;
mod row;
mod secret;
pub mod sessions;
pub mod shopping;
pub mod shopping_plan;
mod skeleton;
pub mod stores;
pub mod subscriptions;
pub mod templates;
pub mod two_factor;
pub mod users;
pub mod water;
pub mod weeks;
pub mod weight;
pub mod workout;

pub use error::{Constraint, Error, Result, What};
pub use migrate::Manifest;
pub use pool::{Db, Options, Synchronous, Write};
pub use rusqlite::Connection;
pub use skeleton::{Store, User, Week, Workout, week_page};

/// What a row of a meal or of a nutrition plan holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoodId {
    Recipe(i64),
    Ingredient(i64),
}

impl FoodId {
    pub(crate) fn recipe(self) -> Option<i64> {
        match self {
            Self::Recipe(id) => Some(id),
            Self::Ingredient(_) => None,
        }
    }

    pub(crate) fn ingredient(self) -> Option<i64> {
        match self {
            Self::Ingredient(id) => Some(id),
            Self::Recipe(_) => None,
        }
    }
}
