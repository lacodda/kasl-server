//! A leaving recorded ahead, carried out on its day (ADR 0038).
//!
//! Through the real router and a real database: that the account signs in and
//! sends days until its last day is over and not after, that a leaving taken
//! back or moved closes nothing on its old date, that it is carried out once,
//! and that the only administrator is never locked out.

mod support;

use axum::http::StatusCode;
use chrono::{DateTime, Days, NaiveDate, TimeDelta, Utc};
use kasl_server::leaving::{Closed, close_accounts};
use serde_json::{Value, json};
use support::TestServer;
use uuid::Uuid;

const ADMIN: (&str, &str) = ("admin@example.test", "admin-password");
const LEAVER: (&str, &str) = ("leaver@example.test", "leaver-password");
const TOKEN: &str = "leaver-token";

/// An installation with an administrator, and somebody about to leave it.
struct Office {
    server: TestServer,
    admin: String,
    leaver: Uuid,
    /// The first date they are not employed on: two weeks from now.
    date: NaiveDate,
}

impl Office {
    async fn open() -> Option<Self> {
        let server = TestServer::start().await?;
        server.add_admin(ADMIN.0, ADMIN.1).await;
        let (status, admin, _) = server.login(ADMIN.0, ADMIN.1).await;
        assert_eq!(status, StatusCode::OK);
        server.add_agent(LEAVER.0, TOKEN).await;
        server.set_password(LEAVER.0, LEAVER.1).await;
        let leaver = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
            .bind(LEAVER.0)
            .fetch_one(&server.pool)
            .await
            .unwrap();
        let today: NaiveDate = sqlx::query_scalar("SELECT current_date").fetch_one(&server.pool).await.unwrap();
        Some(Self {
            server,
            admin: admin.expect("a session"),
            leaver,
            date: today + Days::new(14),
        })
    }

    async fn record(&self, user: Uuid, version: Value) -> (StatusCode, Value) {
        let (status, _, body) = self
            .server
            .post_with_cookie(&format!("/api/v1/users/{user}/employment"), Some(&self.admin), version)
            .await;
        (status, body)
    }

    /// The pass, as it runs at noon UTC on `date`.
    async fn pass_on(&self, date: NaiveDate) -> Closed {
        self.pass_at(noon(date)).await
    }

    async fn pass_at(&self, moment: DateTime<Utc>) -> Closed {
        close_accounts(&self.server.pool, moment).await.expect("the pass runs")
    }

    async fn signs_in(&self) -> bool {
        self.server.login(LEAVER.0, LEAVER.1).await.0 == StatusCode::OK
    }

    async fn sends_a_day(&self) -> bool {
        let day = json!({
            "date": "2026-10-01",
            "started_at": "2026-10-01T09:00:00Z",
            "ended_at": "2026-10-01T17:00:00Z",
            "pauses": [],
            "tasks": []
        });
        self.server.post_day(TOKEN, day).await.0.is_success()
    }

    async fn switch(&self, active: bool) {
        let (status, _, body) = self
            .server
            .patch_with_cookie(&format!("/api/v1/users/{}", self.leaver), Some(&self.admin), json!({ "active": active }))
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    }
}

fn noon(date: NaiveDate) -> DateTime<Utc> {
    date.and_hms_opt(12, 0, 0).expect("noon").and_utc()
}

#[tokio::test]
async fn an_account_works_through_the_last_day_and_is_switched_off_after_it() {
    let Some(office) = Office::open().await else { return };
    let (status, body) = office
        .record(office.leaver, json!({ "effective_from": office.date, "employed": false, "note": "Left" }))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["versions"][0]["close_account"], true, "said before it happens: {body}");
    assert_eq!(body["versions"][0]["account_closed_at"], Value::Null);
    let (_, session, _) = office.server.login(LEAVER.0, LEAVER.1).await;

    // It is already the 20th at the server, and still the evening of the last
    // day west of it.
    let closed = office.pass_at(noon(office.date) - TimeDelta::seconds(1)).await;
    assert_eq!(closed, Closed::default());
    assert!(office.signs_in().await && office.sends_a_day().await, "the last day is still going somewhere");

    let closed = office.pass_on(office.date).await;
    assert_eq!(closed.accounts, [office.leaver]);
    assert!(!office.signs_in().await);
    assert!(!office.sends_a_day().await, "their agents stop with them");
    let (status, _) = office.server.get_with_cookie("/api/v1/auth/me", session.as_deref()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "a browser left signed in stops too");
    let sessions: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions WHERE user_id = $1")
        .bind(office.leaver)
        .fetch_one(&office.server.pool)
        .await
        .unwrap();
    assert_eq!(sessions, 0);

    // On the record, as the server's own act.
    let (status, entries) = office.server.get_with_cookie("/api/v1/audit?action=user.left", Some(&office.admin)).await;
    assert_eq!(status, StatusCode::OK, "{entries}");
    assert_eq!(entries.as_array().map(Vec::len), Some(1), "{entries}");
    assert_eq!(entries[0]["actor_id"], Value::Null);
    assert_eq!(entries[0]["target_label"], LEAVER.0);
    let (_, history) = office
        .server
        .get_with_cookie(&format!("/api/v1/users/{}/employment", office.leaver), Some(&office.admin))
        .await;
    assert_eq!(history["versions"].as_array().map(Vec::len), Some(1), "leaving was recorded already: {history}");
    assert_eq!(entries[0]["details"]["employment_version"], history["versions"][0]["id"]);
    assert!(history["versions"][0]["account_closed_at"].is_string(), "{history}");

    office.server.close().await;
}

#[tokio::test]
async fn a_leaving_is_carried_out_once() {
    let Some(office) = Office::open().await else { return };
    office.record(office.leaver, json!({ "effective_from": office.date, "employed": false })).await;
    assert_eq!(office.pass_on(office.date).await.accounts.len(), 1);

    // Let back in by hand on the host, which writes no history: the version in
    // force still says they left.
    office.server.execute("UPDATE users SET active = true").await;
    assert_eq!(office.pass_on(office.date + Days::new(1)).await, Closed::default());
    assert!(office.signs_in().await);

    office.server.close().await;
}

#[tokio::test]
async fn a_leaving_taken_back_or_moved_does_nothing_on_its_old_date() {
    let Some(office) = Office::open().await else { return };
    office.record(office.leaver, json!({ "effective_from": office.date, "employed": false })).await;
    // Staying a week longer: the old date is corrected, the new one recorded.
    let later = office.date + Days::new(7);
    office.record(office.leaver, json!({ "effective_from": office.date, "work_rate": 1 })).await;
    office.record(office.leaver, json!({ "effective_from": later, "employed": false })).await;

    for days in 0..7 {
        assert_eq!(office.pass_on(office.date + Days::new(days)).await, Closed::default());
    }
    assert!(office.signs_in().await && office.sends_a_day().await);
    assert_eq!(office.pass_on(later).await.accounts, [office.leaver]);

    office.server.close().await;
}

#[tokio::test]
async fn a_server_that_was_down_over_the_day_reads_what_is_in_force_now() {
    let Some(office) = Office::open().await else { return };
    office.record(office.leaver, json!({ "effective_from": office.date, "employed": false })).await;
    office
        .record(
            office.leaver,
            json!({ "effective_from": office.date + Days::new(5), "work_rate": 0.5, "note": "back, half time" }),
        )
        .await;
    assert_eq!(office.pass_on(office.date + Days::new(5)).await, Closed::default(), "they are back by now");
    assert!(office.signs_in().await);
    // And a week late is late, not never.
    assert_eq!(office.pass_on(office.date + Days::new(4)).await.accounts, [office.leaver]);

    office.server.close().await;
}

#[tokio::test]
async fn an_account_is_kept_on_when_that_is_what_was_said() {
    let Some(office) = Office::open().await else { return };
    let (status, body) = office
        .record(
            office.leaver,
            json!({ "effective_from": office.date, "employed": false, "close_account": false }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(office.pass_on(office.date).await, Closed::default(), "they read their last pay for a while");
    assert!(office.signs_in().await);

    // Recorded after the fact, the account is what the administrator made it.
    let yesterday = office.date - Days::new(15);
    office.record(office.leaver, json!({ "effective_from": yesterday, "employed": false })).await;
    assert_eq!(office.pass_on(office.date - Days::new(14)).await, Closed::default());
    assert!(office.signs_in().await);

    office.server.close().await;
}

#[tokio::test]
async fn an_account_switched_off_by_hand_before_its_day_is_not_switched_off_twice() {
    let Some(office) = Office::open().await else { return };
    office.record(office.leaver, json!({ "effective_from": office.date, "employed": false })).await;
    office.switch(false).await;
    assert_eq!(office.pass_on(office.date).await, Closed::default());
    assert_eq!(
        office.server.scalar::<i64>("SELECT count(*) FROM audit_log WHERE action = 'user.left'").await,
        0,
        "nothing happened to record"
    );
    // The leaving is spent all the same: brought back, they stay.
    office.switch(true).await;
    assert_eq!(office.pass_on(office.date + Days::new(1)).await, Closed::default());
    assert!(office.signs_in().await);

    office.server.close().await;
}

#[tokio::test]
async fn the_only_administrator_is_never_locked_out() {
    let Some(office) = Office::open().await else { return };
    let boss: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
        .bind(ADMIN.0)
        .fetch_one(&office.server.pool)
        .await
        .unwrap();
    let leaving = json!({ "effective_from": office.date, "employed": false });
    let (status, body) = office.record(boss, leaving.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "said while somebody is there to read it: {body}");
    assert_eq!(office.server.count("employment").await, 0);

    // With a second administrator it is recorded; and then the second one goes.
    office
        .server
        .execute("UPDATE users SET role = 'admin' WHERE email = 'leaver@example.test'")
        .await;
    let (status, body) = office.record(boss, leaving).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    office
        .server
        .execute("UPDATE users SET role = 'employee' WHERE email = 'leaver@example.test'")
        .await;
    let closed = office.pass_on(office.date).await;
    assert_eq!((closed.accounts.len(), closed.only_admin), (0, vec![boss]));
    assert_eq!(office.server.login(ADMIN.0, ADMIN.1).await.0, StatusCode::OK);

    // Carried out once somebody else can administer the installation.
    office
        .server
        .execute("UPDATE users SET role = 'admin' WHERE email = 'leaver@example.test'")
        .await;
    assert_eq!(office.pass_on(office.date + Days::new(3)).await.accounts, [boss]);

    office.server.close().await;
}
