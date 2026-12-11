//! The finance privilege: who reads and writes other people's money
//! (ADR 0033).
//!
//! `PUT /api/v1/users/{id}/finance` gives or withdraws it, and
//! `GET /api/v1/finance/people` lists everybody the money is about, with who
//! holds it - the list a holder works from, who may run no department and see
//! nobody's days.
//!
//! A flag beside the role, not a role of its own. A bookkeeper need not run a
//! department or the installation, and a department's manager who also keeps
//! the payroll must not lose the department to get it. It reaches the whole
//! installation: a pay period closes for everybody at once, and a privilege
//! narrower than that could not close one.
//!
//! No role implies it, the administrator's included: running the
//! installation and reading everybody's pay are different duties. Three rules
//! keep them apart without stranding the money:
//!
//! * **Those who hold it give it**, and withdraw it.
//! * **An administrator gives it only when nobody active holds it** - the
//!   first setup of an installation, and the day its last holder left. The
//!   money then always has a way back to somebody, through the same route,
//!   without a command on the host.
//! * **The last active holder keeps it.** Withdrawing it would leave the money
//!   to the rule above, which is a recovery, not a handover. Deactivating
//!   them is never refused: access ends on the day somebody leaves
//!   (ADR 0007), and the rule above is what follows.
//!
//! Everybody is told when the list of active holders changes, however it came
//! to (ADR 0034): see [`tell`].

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    app::AppState,
    audit,
    error::ApiError,
    login::CurrentUser,
    model::UserRole,
    notifications::{self, PayAccessChange, PayAccessFact},
    privacy,
};

/// The privilege being set.
#[derive(Debug, Deserialize)]
pub struct Grant {
    pub finance: bool,
}

/// A person as the holders of the privilege list them.
///
/// Who they are, where they belong and whether they hold the privilege - no
/// agents, no last-seen time, nothing of their days: those are read with a
/// manager's or an administrator's eyes, and the privilege gives neither.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct Person {
    pub id: Uuid,
    pub email: String,
    pub display_name: String,
    pub role: UserRole,
    pub active: bool,
    pub finance: bool,
    pub department: Option<String>,
}

/// Whether someone may give or withdraw the privilege: they hold it, or they
/// administer an installation where nobody active does.
///
/// A pure function, so the rule is held by a unit test as well as by the
/// route that asks it.
pub fn may_change(caller_holds: bool, caller_role: UserRole, anybody_holds: bool) -> bool {
    caller_holds || (caller_role == UserRole::Admin && !anybody_holds)
}

/// Whether this person may give or withdraw the privilege now: the rule of
/// [`may_change`], asked of the database. What the web UI shows the access
/// screen by, so it never offers a change the route would refuse.
pub async fn may_give(pool: &sqlx::PgPool, user: &CurrentUser) -> Result<bool, ApiError> {
    // Only an administrator without the privilege depends on anybody else.
    if user.finance || user.role != UserRole::Admin {
        return Ok(may_change(user.finance, user.role, true));
    }
    let anybody_holds: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE finance AND active)")
        .fetch_one(pool)
        .await?;
    Ok(may_change(false, user.role, anybody_holds))
}

/// An active holder of the privilege, as everybody else is told of them.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Holder {
    pub id: Uuid,
    pub display_name: String,
    pub role: UserRole,
}

/// The active holders now, by name.
pub async fn holders(conn: &mut PgConnection) -> Result<Vec<Holder>, sqlx::Error> {
    sqlx::query_as("SELECT id, display_name, role FROM users WHERE finance AND active ORDER BY display_name, email")
        .fetch_all(conn)
        .await
}

/// Tells everybody what changed in who can read their pay since `before`.
///
/// Called by every writer that can change the list, inside its transaction:
/// the route that gives and withdraws the privilege, the switch that
/// deactivates an account or brings one back, and the two provisioning paths
/// that activate one. Read from the list rather than from what the caller
/// meant to do, so a change nobody intended is told like any other - and a
/// write that changed nobody's access says nothing.
pub async fn tell(conn: &mut PgConnection, before: &[Holder]) -> Result<(), sqlx::Error> {
    let after = holders(conn).await?;
    let names: Vec<String> = after.iter().map(|holder| privacy::pay_reader(&holder.display_name, holder.role)).collect();
    for (holder, change) in changes(before, &after) {
        let fact = PayAccessFact {
            id: holder.id,
            name: holder.display_name.clone(),
            change,
            holders: names.clone(),
            yours: false,
        };
        notifications::pay_access_changed(conn, &fact).await?;
    }
    Ok(())
}

/// Who gained the privilege and who lost it between two lists, the lost first.
/// By account: a holder renamed or promoted is the same holder.
fn changes<'a>(before: &'a [Holder], after: &'a [Holder]) -> Vec<(&'a Holder, PayAccessChange)> {
    let missing_from = |list: &'a [Holder], other: &'a [Holder], change: PayAccessChange| {
        list.iter()
            .filter(move |holder| !other.iter().any(|same| same.id == holder.id))
            .map(move |holder| (holder, change))
    };
    missing_from(before, after, PayAccessChange::Withdrawn)
        .chain(missing_from(after, before, PayAccessChange::Granted))
        .collect()
}

/// What a change of the privilege comes to.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing to change: the person already stands as asked.
    Unchanged,
    Granted,
    Withdrawn,
}

/// Why a change is refused once the caller may make changes at all.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The privilege of a deactivated account would wait for a sign-in that
    /// cannot happen; giving it is refused rather than stored for later.
    Deactivated,
    /// The only active holder: withdrawing it would leave the money to the
    /// recovery rule.
    LastHolder,
}

/// The decision for one person, given who holds the privilege now.
///
/// `holders` are the active holders, the target among them if they are one;
/// `holds` and `active` describe the target.
pub fn decide(target: Uuid, holds: bool, active: bool, finance: bool, holders: &[Uuid]) -> Result<Outcome, Refusal> {
    if holds == finance {
        return Ok(Outcome::Unchanged);
    }
    if finance {
        return if active { Ok(Outcome::Granted) } else { Err(Refusal::Deactivated) };
    }
    if active && holders == [target] {
        return Err(Refusal::LastHolder);
    }
    Ok(Outcome::Withdrawn)
}

/// Gives or withdraws the privilege.
///
/// Answers `204` whether or not anything changed, and records only a change:
/// an entry saying access was given when it already stood would muddy the
/// one question the log is asked about it - since when, and by whom.
pub async fn set(State(state): State<AppState>, user: CurrentUser, Path(target): Path<Uuid>, Json(grant): Json<Grant>) -> Result<impl IntoResponse, ApiError> {
    // The holders are locked for the length of the change, so two holders
    // withdrawing each other at the same moment cannot both pass the
    // last-holder rule: the second waits, and reads one holder fewer.
    let mut tx = state.pool.begin().await?;
    let holders: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM users WHERE finance AND active ORDER BY id FOR UPDATE")
        .fetch_all(&mut *tx)
        .await?;
    // Read from the locked set rather than the session: a privilege
    // withdrawn a moment ago does not get to make one more change.
    let caller_holds = holders.contains(&user.user_id);
    if !may_change(caller_holds, user.role, !holders.is_empty()) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            // An administrator is told why, because the route is theirs in
            // one case and they will look for it; anyone else is told what
            // every refusal says.
            if user.role == UserRole::Admin {
                "access to pay is given by the people who hold it"
            } else {
                "not allowed"
            },
        ));
    }

    let row: Option<(String, bool, bool)> = sqlx::query_as("SELECT email, active, finance FROM users WHERE id = $1 FOR UPDATE")
        .bind(target)
        .fetch_optional(&mut *tx)
        .await?;
    let Some((email, active, holds)) = row else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "no such user"));
    };

    let outcome = decide(target, holds, active, grant.finance, &holders).map_err(|refusal| match refusal {
        Refusal::Deactivated => ApiError::new(StatusCode::CONFLICT, "that account is deactivated"),
        Refusal::LastHolder => ApiError::new(
            StatusCode::CONFLICT,
            "this is the only person with access to pay; give it to someone else first",
        ),
    })?;
    let action = match outcome {
        Outcome::Unchanged => return Ok(StatusCode::NO_CONTENT),
        Outcome::Granted => audit::action::FINANCE_GRANTED,
        Outcome::Withdrawn => audit::action::FINANCE_WITHDRAWN,
    };

    let before = self::holders(&mut tx).await?;
    sqlx::query("UPDATE users SET finance = $2 WHERE id = $1")
        .bind(target)
        .bind(grant.finance)
        .execute(&mut *tx)
        .await?;
    tell(&mut tx, &before).await?;
    tx.commit().await?;

    tracing::info!(%target, finance = grant.finance, by = %user.user_id, "changed the finance privilege");
    audit::Entry::new(action)
        .by(user.user_id)
        .by_email(&user.email)
        .on(target)
        .labelled(email)
        // Said when an administrator used the recovery rule rather than a
        // holder's own say: the one change of this privilege made by
        // somebody who did not hold it.
        .with(serde_json::json!({ "recovery": !caller_holds }))
        .record(&state.pool)
        .await;

    Ok(StatusCode::NO_CONTENT)
}

/// Everybody the money is about, by name.
pub async fn everybody(pool: &sqlx::PgPool) -> Result<Vec<Person>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT u.id, u.email, u.display_name, u.role, u.active, u.finance, d.name AS department
         FROM users u
         LEFT JOIN departments d ON d.id = u.department_id
         ORDER BY u.display_name, u.email",
    )
    .fetch_all(pool)
    .await?)
}

/// Everybody the money is about, deactivated people included - a leaver is
/// still paid for their last month.
pub async fn people(State(state): State<AppState>, user: CurrentUser) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    Ok(Json(everybody(&state.pool).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_holder_changes_it_and_an_administrator_only_when_nobody_does() {
        for role in [UserRole::Admin, UserRole::Manager, UserRole::Employee] {
            assert!(may_change(true, role, true), "a holder of any role, {role:?}");
        }
        assert!(!may_change(false, UserRole::Admin, true), "an administrator while somebody holds it");
        assert!(may_change(false, UserRole::Admin, false), "an administrator when nobody does");
        assert!(!may_change(false, UserRole::Manager, false), "a manager never gets the recovery");
        assert!(!may_change(false, UserRole::Employee, false), "nor an employee");
    }

    #[test]
    fn a_change_is_read_from_the_two_lists() {
        let holder = |id: u128, name: &str| Holder {
            id: Uuid::from_u128(id),
            display_name: name.to_string(),
            role: UserRole::Employee,
        };
        let (ana, mark) = (holder(1, "Ana"), holder(2, "Mark"));

        assert_eq!(changes(&[], std::slice::from_ref(&ana)), [(&ana, PayAccessChange::Granted)]);
        assert_eq!(
            changes(&[ana.clone(), mark.clone()], std::slice::from_ref(&ana)),
            [(&mark, PayAccessChange::Withdrawn)]
        );
        assert_eq!(
            changes(std::slice::from_ref(&ana), std::slice::from_ref(&mark)),
            [(&ana, PayAccessChange::Withdrawn), (&mark, PayAccessChange::Granted)]
        );
        // The same account under another name and role is not news.
        let renamed = Holder {
            role: UserRole::Manager,
            ..holder(1, "Ana L.")
        };
        assert_eq!(changes(&[ana], &[renamed]), []);
    }

    #[test]
    fn the_last_active_holder_keeps_it() {
        let (last, other) = (Uuid::new_v4(), Uuid::new_v4());
        assert_eq!(decide(last, true, true, false, &[last]), Err(Refusal::LastHolder));
        assert_eq!(decide(last, true, true, false, &[last, other]), Ok(Outcome::Withdrawn), "with somebody left");
        // A deactivated holder is not among the active ones, so taking it
        // from them strands nobody.
        assert_eq!(decide(last, true, false, false, &[other]), Ok(Outcome::Withdrawn));
        assert_eq!(decide(last, true, false, false, &[]), Ok(Outcome::Withdrawn));
    }

    #[test]
    fn it_is_given_to_active_people_only() {
        let person = Uuid::new_v4();
        assert_eq!(decide(person, false, true, true, &[]), Ok(Outcome::Granted));
        assert_eq!(decide(person, false, false, true, &[]), Err(Refusal::Deactivated));
    }

    #[test]
    fn asking_for_what_already_stands_changes_nothing() {
        let (person, other) = (Uuid::new_v4(), Uuid::new_v4());
        // The last holder asking to keep it: not a withdrawal, so not refused.
        assert_eq!(decide(person, true, true, true, &[person]), Ok(Outcome::Unchanged));
        assert_eq!(decide(person, false, true, false, &[other]), Ok(Outcome::Unchanged));
        // Nor is withdrawing it from a deactivated account that never held it.
        assert_eq!(decide(person, false, false, false, &[]), Ok(Outcome::Unchanged));
    }
}
