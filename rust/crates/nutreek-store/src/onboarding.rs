//! The steps of a new account. Every step can be left empty and a wrong field stops nobody: it counts
//! as empty. The last one is [`crate::users::set_onboarded`].

use jiff::civil::Date;
use nutreek_domain::id::UserId;
use nutreek_domain::profile::{self, Form};
use nutreek_domain::text::required;

use crate::{Error, Result, Write, planning, templates, users, weeks};

/// The body and the activity. The targets stay.
pub fn body(tx: &Write<'_>, user: UserId, form: &Form<'_>, today: Date) -> Result<()> {
    let Some(mut new) = profile::lenient_body(form, today.year().into()) else {
        return Ok(());
    };
    new.targets = users::get(tx, user)?.profile.targets;
    users::save_profile(tx, user, &new)
}

/// The targets. The body stays.
pub fn targets(tx: &Write<'_>, user: UserId, form: &Form<'_>) -> Result<()> {
    let Some(targets) = profile::lenient_targets(form) else {
        return Ok(());
    };
    let mut saved = users::get(tx, user)?.profile;
    saved.targets = targets;
    users::update_profile(tx, user, &saved, None)
}

/// A first template, when it has a name.
pub fn template(tx: &Write<'_>, user: UserId, name: &str) -> Result<Option<i64>> {
    let name = required(name, 200);
    name.map(|name| templates::create(tx, user, name))
        .transpose()
}

/// Fills the current week with a template. One with meals stays as it is.
pub fn first_week(tx: &Write<'_>, user: UserId, template: i64, today: Date) -> Result<()> {
    match templates::own(tx, user, template) {
        Err(Error::NotFound(_) | Error::Forbidden(_)) => return Ok(()),
        other => other?,
    }
    match planning::open_empty(tx, user, today) {
        Err(Error::NotEmpty) => Ok(()),
        week => weeks::apply_template(tx, user, week?.id, template),
    }
}
