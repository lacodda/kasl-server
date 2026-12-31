//! Switching an account off on the day its leaving was recorded for
//! (ADR 0038).
//!
//! Notice is given weeks ahead: "not employed from the 20th" is recorded on the
//! 6th. The norm stops on the 20th by itself, because every norm asks the
//! history ([`crate::employment`]). The account used not to: whether somebody
//! may sign in and send days is a switch, `users.active`, and it stayed on
//! until an administrator remembered. This pass throws it.
//!
//! It acts on one version: the one **in force**. A leaving taken back, or moved
//! to a later date, is no longer in force on its old day and nothing happens; a
//! server that was down over the day reads what is in force when it comes back.
//! And it acts **once**: the closure is kept, so an account let back in
//! afterwards stays in.

use std::collections::HashSet;

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    admin, audit,
    employment::Employment,
    error::ApiError,
    history,
    metrics::{Recorder, Task},
    pay::access,
    session,
};

/// How often the pass runs. The date it waits for changes once a day, and what
/// is late by a few minutes here is late by less than anybody waits for.
const INTERVAL: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// How far the last place on Earth is behind UTC.
const LAST_PLACE_BEHIND: TimeDelta = TimeDelta::hours(12);

/// The latest date that has begun everywhere.
///
/// The server keeps no time zone per person (ADR 0003), and a leaving is a date
/// in the person's own calendar. Taken by the server's midnight, somebody west
/// of it would be locked out in the evening of their last day, with that day's
/// hours still to be sent - and refused, because the account is off. By the
/// time a date has begun everywhere, the one before it is over everywhere.
pub fn begun_everywhere(now: DateTime<Utc>) -> NaiveDate {
    (now - LAST_PLACE_BEHIND).date_naive()
}

/// A leaving whose date has come, not yet acted on.
#[derive(Debug, sqlx::FromRow)]
struct Due {
    version: i64,
    user_id: Uuid,
}

/// What one pass did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Closed {
    /// The people whose accounts were switched off.
    pub accounts: Vec<Uuid>,
    /// The people who should have left and are the only administrator: switching
    /// them off would leave an installation nobody can administer.
    pub only_admin: Vec<Uuid>,
}

/// Switches off every account whose leaving, recorded ahead, has come.
pub async fn close_accounts(pool: &PgPool, now: DateTime<Utc>) -> Result<Closed, ApiError> {
    let today = begun_everywhere(now);
    let due: Vec<Due> = sqlx::query_as(
        "SELECT e.id AS version, e.user_id
         FROM employment e
         WHERE e.close_account AND e.effective_from <= $1
           AND NOT EXISTS (SELECT 1 FROM account_closures c WHERE c.version_id = e.id)
         ORDER BY e.effective_from, e.id",
    )
    .bind(today)
    .fetch_all(pool)
    .await?;

    let mut closed = Closed::default();
    for due in due {
        close(pool, &due, today, &mut closed).await?;
    }
    Ok(closed)
}

/// Carries out one leaving, if it is still the one in force.
async fn close(pool: &PgPool, due: &Due, today: NaiveDate, closed: &mut Closed) -> Result<(), ApiError> {
    let mut tx = pool.begin().await?;
    // The account is held from here to the commit. Recording employment refers
    // to it, so a leaving taken back at this very moment waits, or is read
    // below.
    let Some((email, active)): Option<(String, bool)> = sqlx::query_as("SELECT email, active FROM users WHERE id = $1 FOR UPDATE")
        .bind(due.user_id)
        .fetch_optional(&mut *tx)
        .await?
    else {
        return Ok(());
    };
    let employment = Employment::load(&mut *tx, due.user_id).await?;
    if history::in_force(employment.spans(), today).is_none_or(|version| version.id != due.version) {
        return Ok(());
    }
    if active && admin::is_last_admin(pool, due.user_id).await? {
        closed.only_admin.push(due.user_id);
        return Ok(());
    }

    // An account already off when the day comes was switched off by hand. The
    // leaving is carried out either way, and there is nothing to record.
    if active {
        let pay_readers = access::holders(&mut tx).await?;
        sqlx::query("UPDATE users SET active = false WHERE id = $1")
            .bind(due.user_id)
            .execute(&mut *tx)
            .await?;
        // As when an administrator throws the switch: a holder of the finance
        // privilege who leaves stops reading the pay, and everybody is told
        // (ADR 0034).
        access::tell(&mut tx, &pay_readers).await?;
    }
    sqlx::query("INSERT INTO account_closures (version_id) VALUES ($1) ON CONFLICT DO NOTHING")
        .bind(due.version)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    if !active {
        return Ok(());
    }

    // Refused already, since the account is off; this is what forgets them.
    session::revoke_all(pool, due.user_id).await?;
    tracing::info!(user = %due.user_id, version = due.version, "switched off an account on the day of its leaving");
    // No actor: the server did it. Who decided it is on the version.
    audit::Entry::new(audit::action::USER_LEFT)
        .on(due.user_id)
        .labelled(email)
        .with(serde_json::json!({"employment_version": due.version}))
        .record(pool)
        .await;
    closed.accounts.push(due.user_id);
    Ok(())
}

/// Runs the pass on a timer, for as long as the server runs.
///
/// A pass that fails is logged and the loop goes on: what it did not close is
/// still due at the next one.
pub fn run(pool: PgPool, recorder: std::sync::Arc<Recorder>) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // Said once for each, not every five minutes until somebody else is
        // made an administrator.
        let mut said = HashSet::new();
        loop {
            ticker.tick().await;
            let pass = close_accounts(&pool, Utc::now()).await;
            recorder.record_run(Task::AccountClosing, pass.is_ok());
            match pass {
                Ok(closed) => {
                    for user in closed.only_admin {
                        if said.insert(user) {
                            tracing::warn!(%user, "their leaving has come, and the account stays on: it is the only administrator; promote somebody else");
                        }
                    }
                }
                Err(error) => tracing::warn!(%error, "could not switch off the accounts of people who left; will try again"),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_has_begun_everywhere_at_noon_utc() {
        let on = |moment: &str| begun_everywhere(moment.parse().expect("a moment")).to_string();
        // Midnight in UTC is still the afternoon of the day before in Honolulu.
        assert_eq!(on("2026-11-20T00:00:00Z"), "2026-11-19");
        assert_eq!(on("2026-11-20T11:59:59Z"), "2026-11-19");
        assert_eq!(on("2026-11-20T12:00:00Z"), "2026-11-20");
    }
}
