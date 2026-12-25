use std::fmt;

use rusqlite::{ErrorCode, ffi};

use crate::recipes::Hold;

/// What a call could not find, or found taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Activity,
    ApiToken,
    Barcode,
    Category,
    Cheat,
    CoachClient,
    Email,
    Identity,
    Ingredient,
    Item,
    List,
    Meal,
    MealType,
    Passkey,
    Person,
    Photo,
    Plan,
    Plugin,
    Product,
    Recipe,
    Reminder,
    Reset,
    Slot,
    Template,
    User,
    UserItem,
    Variation,
    WaterLog,
    WeightLog,
    WorkoutLog,
}

/// A rule of the schema that a write broke.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Constraint {
    Unique,
    ForeignKey,
    Check,
    NotNull,
    Other,
}

#[derive(Debug)]
pub enum Error {
    Db(rusqlite::Error),
    /// A constraint of the schema refused the write.
    Constraint(Constraint, rusqlite::Error),
    /// Another connection or process held the database for too long.
    Busy,
    /// It does not exist, or it is not the user's.
    NotFound(What),
    /// It is another user's, and the user may know that it exists.
    Forbidden(What),
    /// The name, code or link is already used.
    Taken(What),
    /// The value cannot be saved.
    Invalid(&'static str),
    /// The week to fill has meals already.
    NotEmpty,
    /// The week to copy has no meals.
    Empty,
    /// The user has no kcal target to make a week for.
    NoTarget,
    /// The plan the user follows has no food to make a week with.
    NothingToPick,
    /// The row has variations: they count, and not its quantity.
    Customized,
    /// The recipe has the same ingredients as this other one.
    Same(String),
    /// The recipe is a copy with nothing changed yet; still the same as this other one, if any.
    Draft(Option<String>),
    /// Meals eaten instead of the plan, or nutrition plans, hold the recipes to delete.
    Held(Vec<Hold>),
    /// A link was sent a moment ago, and it still works.
    TooSoon,
    /// The account has as many as it may.
    TooMany(What),
    /// A new order that does not hold exactly the rows there are.
    ReorderMismatch,
    /// The file cannot be opened by this program, or a migration breaks the rules.
    Refused(String),
    Io(std::io::Error),
    /// Data the walking skeleton does not show; Go would.
    NotInTheSkeleton(&'static str),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        let rusqlite::Error::SqliteFailure(code, _) = &e else {
            return Self::Db(e);
        };
        let which = match code.extended_code.get() {
            ffi::SQLITE_CONSTRAINT_UNIQUE | ffi::SQLITE_CONSTRAINT_PRIMARYKEY => Constraint::Unique,
            ffi::SQLITE_CONSTRAINT_FOREIGNKEY => Constraint::ForeignKey,
            ffi::SQLITE_CONSTRAINT_CHECK => Constraint::Check,
            ffi::SQLITE_CONSTRAINT_NOTNULL => Constraint::NotNull,
            _ => match code.code {
                ErrorCode::ConstraintViolation => Constraint::Other,
                ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked => return Self::Busy,
                _ => return Self::Db(e),
            },
        };
        Self::Constraint(which, e)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Db(e) | Self::Constraint(_, e) => write!(f, "database: {e}"),
            Self::Busy => f.write_str("database: busy"),
            Self::NotFound(what) => write!(f, "{what:?} not found"),
            Self::Forbidden(what) => write!(f, "{what:?} of another user"),
            Self::NotEmpty => f.write_str("the week has meals"),
            Self::Empty => f.write_str("the week has no meals"),
            Self::NoTarget => f.write_str("the user has no kcal target"),
            Self::NothingToPick => f.write_str("the plan has no food"),
            Self::Customized => f.write_str("the row has variations"),
            Self::Same(_) => f.write_str("another recipe has the same ingredients"),
            Self::Draft(_) => f.write_str("the recipe is a draft"),
            Self::Held(holds) => write!(f, "recipes held in {} places", holds.len()),
            Self::TooSoon => f.write_str("a link was sent a moment ago"),
            Self::TooMany(what) => write!(f, "too many of {what:?}"),
            Self::Taken(what) => write!(f, "{what:?} already used"),
            Self::Invalid(what) => write!(f, "invalid {what}"),
            Self::ReorderMismatch => f.write_str("the order does not match the rows"),
            Self::Refused(why) => f.write_str(why),
            Self::Io(e) => write!(f, "file: {e}"),
            Self::NotInTheSkeleton(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for Error {}

impl Error {
    /// A broken unique rule means that `what` is taken.
    pub(crate) fn taken(self, what: What) -> Self {
        match self {
            Self::Constraint(Constraint::Unique, _) => Self::Taken(what),
            e => e,
        }
    }
}

/// `n` rows were changed: none means that `what` is not there.
pub(crate) fn found(n: usize, what: What) -> Result<()> {
    if n == 0 {
        Err(Error::NotFound(what))
    } else {
        Ok(())
    }
}
