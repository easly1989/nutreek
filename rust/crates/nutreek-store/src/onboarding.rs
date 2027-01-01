//! The steps of a new account. Every step can be left empty and a wrong field stops nobody: what was
//! saved stays. The last one is [`crate::users::set_onboarded`].

use jiff::civil::Date;
use nutreek_domain::id::UserId;
use nutreek_domain::profile::{self, Form};
use nutreek_domain::text::required;

use crate::{Error, Result, What, Write, planning, templates, users};

/// The body and the activity. The targets stay.
pub fn body(tx: &Write<'_>, user: UserId, form: &Form<'_>, today: Date) -> Result<()> {
    let saved = users::get(tx, user)?.profile.as_read();
    match profile::setup_body(form, saved, today.year().into()) {
        Some(new) => users::save_profile(tx, user, &new),
        None => Ok(()),
    }
}

/// The targets. The body stays.
pub fn targets(tx: &Write<'_>, user: UserId, form: &Form<'_>) -> Result<()> {
    let mut saved = users::get(tx, user)?.profile;
    let Some(targets) = profile::setup_targets(form, saved.targets) else {
        return Ok(());
    };
    saved.targets = targets;
    users::update_profile(tx, user, &saved, None)
}

/// A first template, when it has a name and the account has room for it.
pub fn template(tx: &Write<'_>, user: UserId, name: &str) -> Result<Option<i64>> {
    let Some(name) = required(name, 200) else {
        return Ok(None);
    };
    match templates::create(tx, user, name) {
        Err(Error::TooMany(_)) => Ok(None),
        made => made.map(Some),
    }
}

/// Fills the current week with a template. One with meals stays as it is.
pub fn first_week(tx: &Write<'_>, user: UserId, template: i64, today: Date) -> Result<()> {
    match planning::from_template(tx, user, today, template) {
        Err(Error::NotFound(What::Template) | Error::NotEmpty) => Ok(()),
        done => done.map(drop),
    }
}
