//! R-22 of specs/premium-coach.md: a coach, their clients and the plan a client follows.

/// The nutrition plan of a user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectivePlan {
    /// Given by the coach: read-only. It stays when the coach loses the role or the subscription.
    Assigned(i64),
    Own(i64),
    /// The user has none yet: an empty one is made.
    New,
}

pub fn effective_plan(assigned: Option<i64>, own: Option<i64>) -> EffectivePlan {
    match (assigned, own) {
        (Some(id), _) => EffectivePlan::Assigned(id),
        (None, Some(id)) => EffectivePlan::Own(id),
        (None, None) => EffectivePlan::New,
    }
}

/// The coach pages, given the feature `coach_mode`. For another role they do not exist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    NotFound,
    NoFeature,
    Granted,
}

pub fn access(role: &str, has_coach_mode: bool) -> Access {
    match (role, has_coach_mode) {
        ("coach", true) => Access::Granted,
        ("coach", false) => Access::NoFeature,
        _ => Access::NotFound,
    }
}

/// Why `coach` cannot take the user they typed the address of: the key of the message.
pub fn refuse_client(
    email: &str,
    user: Option<i64>,
    coach: i64,
    has_coach: bool,
) -> Option<&'static str> {
    if email.trim().is_empty() {
        return Some("coach.flash.email_required");
    }
    match user {
        None => Some("coach.flash.no_such_user"),
        Some(id) if id == coach => Some("coach.flash.self"),
        Some(_) if has_coach => Some("coach.flash.has_coach"),
        Some(_) => None,
    }
}

/// A coach gives only their own plans, and only to their own clients.
pub fn may_assign(coach: i64, coach_of_client: Option<i64>, owner_of_plan: i64) -> bool {
    coach_of_client == Some(coach) && owner_of_plan == coach
}

/// The plan in use stays: another one is made active first.
pub fn may_delete_plan(user: i64, owner_of_plan: i64, active: bool) -> bool {
    owner_of_plan == user && !active
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decision_tables() {
        assert_eq!(effective_plan(Some(1), Some(2)), EffectivePlan::Assigned(1));
        assert_eq!(effective_plan(Some(1), None), EffectivePlan::Assigned(1));
        assert_eq!(effective_plan(None, Some(2)), EffectivePlan::Own(2));
        assert_eq!(effective_plan(None, None), EffectivePlan::New);

        assert_eq!(access("coach", true), Access::Granted);
        assert_eq!(access("coach", false), Access::NoFeature);
        assert_eq!(
            (access("user", true), access("", false)),
            (Access::NotFound, Access::NotFound)
        );

        let refuse = |email, user, has| refuse_client(email, user, 7, has);
        assert_eq!(refuse(" ", None, false), Some("coach.flash.email_required"));
        assert_eq!(refuse("a", None, false), Some("coach.flash.no_such_user"));
        assert_eq!(refuse("a", Some(7), true), Some("coach.flash.self"));
        assert_eq!(refuse("a", Some(8), true), Some("coach.flash.has_coach"));
        assert_eq!(refuse("a", Some(8), false), None);

        for (client_of, owner, want) in [
            (Some(7), 7, true),
            (Some(8), 7, false),
            (None, 7, false),
            (Some(7), 8, false),
        ] {
            assert_eq!(
                may_assign(7, client_of, owner),
                want,
                "{client_of:?} {owner}"
            );
        }
        for (owner, active, want) in [
            (7, false, true),
            (7, true, false),
            (8, false, false),
            (8, true, false),
        ] {
            assert_eq!(may_delete_plan(7, owner, active), want, "{owner} {active}");
        }
    }
}
