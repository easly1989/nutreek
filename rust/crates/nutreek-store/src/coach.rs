//! Who coaches whom, and the plan a coach gives a client.

use jiff::Timestamp;
use nutreek_domain::coach::refuse_client;
use nutreek_domain::id::UserId;
use rusqlite::Connection;

use crate::error::found;
use crate::row::{all, exec, first, time};
use crate::{Error, Result, What, Write, users};

#[derive(Clone, Debug)]
pub struct Client {
    pub id: i64,
    pub email: String,
    pub display_name: String,
    pub created_at: Timestamp,
    pub assigned_at: Timestamp,
    /// The plan and its name.
    pub plan: Option<(i64, String)>,
}

/// The side of the client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assignment {
    pub coach: i64,
    pub coach_name: String,
    pub plan: Option<i64>,
}

/// A client has one coach: `Taken` when there is one already.
pub fn add_client(tx: &Write<'_>, coach: UserId, client: UserId) -> Result<()> {
    let sql = "INSERT INTO coach_clients (coach_id, client_id) VALUES (?, ?)";
    exec(tx, sql, [coach.get(), client.get()]).map_err(|e| e.taken(What::CoachClient))?;
    Ok(())
}

/// Takes the user with this address as a client; `Some` is the key of why not.
pub fn add_client_by_email(
    tx: &Write<'_>,
    coach: UserId,
    email: &str,
) -> Result<Option<&'static str>> {
    let client = match users::by_email(tx, email) {
        Ok(user) => UserId::new(user.id),
        Err(Error::NotFound(_)) => None,
        Err(e) => return Err(e),
    };
    let has_coach = match client {
        Some(client) => assignment(tx, client)?.is_some(),
        None => false,
    };
    let refused = refuse_client(email, client.map(UserId::get), coach.get(), has_coach);
    if let (None, Some(client)) = (refused, client) {
        add_client(tx, coach, client)?;
    }
    Ok(refused)
}

pub fn remove_client(tx: &Write<'_>, coach: UserId, client: UserId) -> Result<()> {
    let sql = "DELETE FROM coach_clients WHERE coach_id = ? AND client_id = ?";
    found(
        exec(tx, sql, [coach.get(), client.get()])?,
        What::CoachClient,
    )
}

pub fn clients(c: &Connection, coach: UserId) -> Result<Vec<Client>> {
    all(
        c,
        "SELECT u.id, u.email, u.display_name, u.created_at, cc.assigned_at, np.id, np.name
         FROM coach_clients cc
         JOIN users u ON u.id = cc.client_id
         LEFT JOIN nutritionist_plans np ON np.id = cc.assigned_plan_id
         WHERE cc.coach_id = ? ORDER BY u.display_name, u.id",
        [coach.get()],
        |r| {
            Ok(Client {
                id: r.get(0)?,
                email: r.get(1)?,
                display_name: r.get(2)?,
                created_at: time(r, 3)?,
                assigned_at: time(r, 4)?,
                plan: r.get::<_, Option<i64>>(5)?.zip(r.get(6)?),
            })
        },
    )
}

/// Gives a client one of the coach's own plans.
pub fn assign_plan(tx: &Write<'_>, coach: UserId, client: UserId, plan: i64) -> Result<()> {
    let sql = "UPDATE coach_clients SET assigned_plan_id = ?1, assigned_at = CURRENT_TIMESTAMP
               WHERE coach_id = ?2 AND client_id = ?3
                 AND EXISTS (SELECT 1 FROM nutritionist_plans WHERE id = ?1 AND user_id = ?2)";
    found(
        exec(tx, sql, [plan, coach.get(), client.get()])?,
        What::CoachClient,
    )
}

/// The client goes back to their own plan.
pub fn unassign_plan(tx: &Write<'_>, coach: UserId, client: UserId) -> Result<()> {
    let sql =
        "UPDATE coach_clients SET assigned_plan_id = NULL WHERE coach_id = ? AND client_id = ?";
    found(
        exec(tx, sql, [coach.get(), client.get()])?,
        What::CoachClient,
    )
}

pub fn assignment(c: &Connection, client: UserId) -> Result<Option<Assignment>> {
    let sql = "SELECT cc.coach_id, u.display_name, cc.assigned_plan_id
               FROM coach_clients cc JOIN users u ON u.id = cc.coach_id WHERE cc.client_id = ?";
    first(c, sql, [client.get()], |r| {
        Ok(Assignment {
            coach: r.get(0)?,
            coach_name: r.get(1)?,
            plan: r.get(2)?,
        })
    })
}
