//! Employment through the real router and a real database (ADR 0030).
//!
//! The rule is unit-tested in `employment`, where a history is a vector. These
//! hold what only the HTTP surface and the schema can: that every norm on
//! every screen reads the share of each date, that deactivating somebody stops
//! their norm on the day they went, who reads and who writes the history, that
//! the database refuses a rewrite, and that an upgrade carries every share and
//! every departure the old columns held.

mod support;

use axum::http::StatusCode;
use serde_json::{Value, json};
use support::{TestDb, TestServer};
use uuid::Uuid;

const ADMIN: (&str, &str) = ("admin@example.test", "admin-password");
const EMPLOYEE: (&str, &str) = ("employee@example.test", "employee-password");

const FULL_DAY: i64 = 8 * 3600;

/// The migration that introduced the history.
const EMPLOYMENT: i64 = 20261130000001;

async fn admin_cookie(server: &TestServer) -> String {
    server.add_admin(ADMIN.0, ADMIN.1).await;
    let (status, cookie, _) = server.login(ADMIN.0, ADMIN.1).await;
    assert_eq!(status, StatusCode::OK, "the administrator should sign in");
    cookie.expect("a successful login sets a cookie")
}

async fn employee_cookie(server: &TestServer) -> String {
    server.set_password(EMPLOYEE.0, EMPLOYEE.1).await;
    let (status, cookie, _) = server.login(EMPLOYEE.0, EMPLOYEE.1).await;
    assert_eq!(status, StatusCode::OK, "the employee should sign in");
    cookie.expect("a successful login sets a cookie")
}

async fn id_of(server: &TestServer, email: &str) -> String {
    sqlx::query_scalar("SELECT id::text FROM users WHERE lower(email) = lower($1)")
        .bind(email)
        .fetch_one(&server.pool)
        .await
        .expect("the account exists")
}

async fn today(server: &TestServer) -> chrono::NaiveDate {
    sqlx::query_scalar("SELECT current_date").fetch_one(&server.pool).await.unwrap()
}

async fn record(server: &TestServer, cookie: &str, user: &str, version: Value) -> (StatusCode, Value) {
    let (status, _, body) = server
        .post_with_cookie(&format!("/api/v1/users/{user}/employment"), Some(cookie), version)
        .await;
    (status, body)
}

/// A finished eight-hour day.
fn day(date: &str) -> Value {
    json!({
        "date": date,
        "started_at": format!("{date}T09:00:00+00:00"),
        "ended_at": format!("{date}T17:00:00+00:00"),
        "pauses": [],
        "tasks": []
    })
}

/// The weekdays from `from` to `to`, both included.
fn weekdays(from: chrono::NaiveDate, to: chrono::NaiveDate) -> i64 {
    from.iter_days()
        .take_while(|date| *date <= to)
        .filter(|date| !kasl_server::calendar::is_weekend(*date))
        .count() as i64
}

#[tokio::test]
async fn a_share_changed_from_a_date_leaves_the_weeks_before_it_alone() {
    let Some(server) = TestServer::start().await else { return };
    let admin = admin_cookie(&server).await;
    let employee = employee_cookie(&server).await;
    let id = id_of(&server, EMPLOYEE.0).await;

    // Half time from Monday the 21st of September. Nothing was said about the
    // weeks before it, and they owe what they always owed.
    let (status, body) = record(
        &server,
        &admin,
        &id,
        json!({ "effective_from": "2026-09-21", "work_rate": 0.5, "note": "moved to half time" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["versions"].as_array().unwrap().len(), 1);
    assert_eq!(body["versions"][0]["status"], "employed");
    assert_eq!(body["versions"][0]["note"], "moved to half time");
    assert_eq!(body["work_rate"], 0.5, "the share owed today");

    let week = |from: &'static str, to: &'static str| {
        let server = &server;
        let employee = employee.clone();
        async move {
            let (status, body) = server.get_with_cookie(&format!("/api/v1/me/days?from={from}&to={to}"), Some(&employee)).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            body
        }
    };
    let before = week("2026-09-14", "2026-09-20").await;
    assert_eq!(before["progress"]["norm_seconds"].as_i64().unwrap(), 5 * FULL_DAY, "{before}");
    assert_eq!(before["progress"]["work_rate"], 1.0);
    let after = week("2026-09-21", "2026-09-27").await;
    assert_eq!(after["progress"]["norm_seconds"].as_i64().unwrap(), 5 * FULL_DAY / 2, "{after}");
    assert_eq!(after["progress"]["work_rate"], 0.5);

    // And a week that straddles it owes each date its own share.
    let straddling = week("2026-09-17", "2026-09-23").await;
    assert_eq!(straddling["progress"]["norm_seconds"].as_i64().unwrap(), 2 * FULL_DAY + 3 * FULL_DAY / 2);

    server.close().await;
}

#[tokio::test]
async fn deactivating_somebody_stops_their_norm_on_the_day_they_went() {
    let Some(server) = TestServer::start().await else { return };
    let admin = admin_cookie(&server).await;
    let id = id_of(&server, EMPLOYEE.0).await;
    let today = today(&server).await;
    let (ahead_from, ahead_to) = (today, today + chrono::Duration::days(13));
    let (past_from, past_to) = (today - chrono::Duration::days(14), today - chrono::Duration::days(1));

    let norm = |from: chrono::NaiveDate, to: chrono::NaiveDate| {
        let (server, admin, id) = (&server, admin.clone(), id.clone());
        async move {
            let (status, body) = server
                .get_with_cookie(&format!("/api/v1/users/{id}/days?from={from}&to={to}"), Some(&admin))
                .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            body["progress"]["norm_seconds"].as_i64().unwrap()
        }
    };
    assert_eq!(norm(ahead_from, ahead_to).await, weekdays(ahead_from, ahead_to) * FULL_DAY);

    let (status, _, body) = server
        .patch_with_cookie(&format!("/api/v1/users/{id}"), Some(&admin), json!({ "active": false }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    assert_eq!(norm(ahead_from, ahead_to).await, 0, "nothing is owed from the day they left");
    assert_eq!(
        norm(past_from, past_to).await,
        weekdays(past_from, past_to) * FULL_DAY,
        "the days before it still are"
    );

    let (status, history) = server.get_with_cookie(&format!("/api/v1/users/{id}/employment"), Some(&admin)).await;
    assert_eq!(status, StatusCode::OK, "{history}");
    assert_eq!(history["employed"], false);
    assert_eq!(history["versions"][0]["status"], "not_employed");
    assert_eq!(history["versions"][0]["effective_from"], today.to_string());
    assert_eq!(history["versions"][0]["note"], "Account deactivated");

    // Back again: the norm returns, and the departure stays readable as the
    // version the return took the date over from.
    let (status, _, _) = server
        .patch_with_cookie(&format!("/api/v1/users/{id}"), Some(&admin), json!({ "active": true }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(norm(ahead_from, ahead_to).await, weekdays(ahead_from, ahead_to) * FULL_DAY);
    let (_, history) = server.get_with_cookie(&format!("/api/v1/users/{id}/employment"), Some(&admin)).await;
    let states: Vec<&str> = history["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|version| version["state"].as_str().unwrap())
        .collect();
    assert_eq!(states, ["current", "superseded"], "{history}");

    server.close().await;
}

#[tokio::test]
async fn a_leaving_date_recorded_first_stands_and_the_month_of_leaving_owes_only_its_days() {
    // The defect the history was asked for (4626): somebody who left on the
    // 1st of October owed the whole week of it on the team table.
    let Some(server) = TestServer::start().await else { return };
    let admin = admin_cookie(&server).await;
    let leaver_token = server.add_agent("leaver@example.test", "leaver-token").await;
    let leaver = id_of(&server, "leaver@example.test").await;
    let (status, body) = server.post_day(&leaver_token, day("2026-09-30")).await;
    assert!(status.is_success(), "{body}");

    let (status, body) = record(
        &server,
        &admin,
        &leaver,
        json!({ "effective_from": "2026-10-01", "employed": false, "note": "Left" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, _, _) = server
        .patch_with_cookie(&format!("/api/v1/users/{leaver}"), Some(&admin), json!({ "active": false }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let versions: i64 = sqlx::query_scalar("SELECT count(*) FROM employment WHERE user_id = $1::uuid")
        .bind(&leaver)
        .fetch_one(&server.pool)
        .await
        .unwrap();
    assert_eq!(versions, 1, "the switch adds nothing when the history already says they are gone");

    let (status, body) = server.get_with_cookie("/api/v1/team/days?from=2026-09-28&to=2026-10-04", Some(&admin)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let row = body["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|member| member["email"] == "leaver@example.test")
        .expect("somebody gone is listed in a week they have days in");
    assert_eq!(
        row["norm_seconds"].as_i64().unwrap(),
        3 * FULL_DAY,
        "Monday to Wednesday, not the whole week: {row}"
    );
    assert_eq!(row["work_rate"], 1.0, "described by the share they had, not by nothing");

    server.close().await;
}

#[tokio::test]
async fn a_hire_is_said_as_not_employed_from_the_start() {
    let Some(server) = TestServer::start().await else { return };
    let admin = admin_cookie(&server).await;
    let id = id_of(&server, EMPLOYEE.0).await;

    for version in [
        json!({ "effective_from": null, "employed": false, "note": "Not taken on yet" }),
        json!({ "effective_from": "2026-09-16", "work_rate": 1, "note": "Hired" }),
    ] {
        let (status, body) = record(&server, &admin, &id, version).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let (_, body) = server
        .get_with_cookie(&format!("/api/v1/users/{id}/days?from=2026-09-14&to=2026-09-20"), Some(&admin))
        .await;
    assert_eq!(body["progress"]["norm_seconds"].as_i64().unwrap(), 3 * FULL_DAY, "Wednesday to Friday: {body}");

    let (_, history) = server.get_with_cookie(&format!("/api/v1/users/{id}/employment"), Some(&admin)).await;
    assert_eq!(
        history["versions"][1]["effective_from"],
        Value::Null,
        "from the start is said as null, and sorts last"
    );

    server.close().await;
}

#[tokio::test]
async fn the_history_is_read_by_whoever_sees_the_days_and_written_by_an_administrator() {
    let Some(server) = TestServer::start().await else { return };
    let admin = admin_cookie(&server).await;
    let employee = employee_cookie(&server).await;
    let id = id_of(&server, EMPLOYEE.0).await;
    let admin_id = id_of(&server, ADMIN.0).await;

    let (status, body) = server.get_with_cookie("/api/v1/me/employment", Some(&employee)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["employed"], true, "nothing recorded is a full day: {body}");
    assert_eq!(body["work_rate"], 1.0);
    assert_eq!(body["versions"], json!([]));

    let (status, _) = record(&server, &employee, &id, json!({ "effective_from": null, "work_rate": 2 })).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "nobody sets their own share");
    let (status, _) = server.get_with_cookie(&format!("/api/v1/users/{admin_id}/employment"), Some(&employee)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    for (version, why) in [
        (
            json!({ "effective_from": "2026-12-01", "work_rate": 0.5, "employed": false }),
            "a share for somebody not employed",
        ),
        (json!({ "effective_from": "2026-12-01" }), "neither a share nor a departure"),
        (json!({ "effective_from": "2026-12-01", "work_rate": 0.3333 }), "a fourth decimal place"),
    ] {
        let (status, body) = record(&server, &admin, &id, version).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{why}: {body}");
    }
    for (version, why) in [
        (json!({ "work_rate": 0.5 }), "a forgotten date"),
        (
            json!({ "effective_from": "2026-12-01", "work_rate": 0.5, "left": true }),
            "a field the server does not know",
        ),
    ] {
        let (status, body) = record(&server, &admin, &id, version).await;
        assert!(status.is_client_error(), "{why}: {status} {body}");
    }
    assert_eq!(server.count("employment").await, 0, "nothing refused was written");

    server.close().await;
}

#[tokio::test]
async fn a_version_is_history_the_database_will_not_rewrite() {
    let Some(server) = TestServer::start().await else { return };
    let admin = admin_cookie(&server).await;
    let id = id_of(&server, EMPLOYEE.0).await;
    let (status, _) = record(&server, &admin, &id, json!({ "effective_from": null, "work_rate": 0.5 })).await;
    assert_eq!(status, StatusCode::CREATED);

    let update = sqlx::query("UPDATE employment SET work_rate = 1").execute(&server.pool).await;
    assert!(update.is_err(), "a version is never rewritten");
    let delete = sqlx::query("DELETE FROM employment").execute(&server.pool).await;
    assert!(delete.is_err(), "nor removed on its own");

    // Only with its account.
    sqlx::query("DELETE FROM users WHERE id = $1::uuid")
        .bind(&id)
        .execute(&server.pool)
        .await
        .unwrap();
    assert_eq!(server.count("employment").await, 0);

    server.close().await;
}

#[tokio::test]
async fn the_upgrade_carries_every_share_and_every_departure_over() {
    let Some(db) = TestDb::create_before(EMPLOYMENT).await else { return };
    let person = |email: &'static str, work_rate: &'static str, active: bool| {
        let pool = db.pool.clone();
        async move {
            let id: Uuid = sqlx::query_scalar("INSERT INTO users (email, display_name, work_rate, active) VALUES ($1, $1, $2::numeric, $3) RETURNING id")
                .bind(email)
                .bind(work_rate)
                .bind(active)
                .fetch_one(&pool)
                .await
                .unwrap();
            id
        }
    };
    let half = person("half@example.test", "0.5", true).await;
    let gone = person("gone@example.test", "1", false).await;
    let full = person("full@example.test", "1", true).await;
    for date in ["2026-09-14", "2026-09-15"] {
        sqlx::query("INSERT INTO workdays (user_id, date, started_at, ended_at) VALUES ($1, $2::date, $2::date + time '09:00', $2::date + time '17:00')")
            .bind(gone)
            .bind(date)
            .execute(&db.pool)
            .await
            .unwrap();
    }

    db.upgrade().await;

    let rows: Vec<(Uuid, Option<chrono::NaiveDate>, Option<rust_decimal::Decimal>)> =
        sqlx::query_as("SELECT user_id, effective_from, work_rate FROM employment ORDER BY id")
            .fetch_all(&db.pool)
            .await
            .unwrap();
    assert_eq!(
        rows,
        [
            (half, None, Some(rust_decimal::Decimal::new(5, 1))),
            (gone, Some("2026-09-16".parse().unwrap()), None),
        ],
        "a half share from the start, a departure the day after the last day, and nothing for a full day"
    );
    assert!(!rows.iter().any(|(user, _, _)| *user == full));
    let column: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'users' AND column_name = 'work_rate')")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert!(!column, "one truth for the share: the column is gone");

    db.drop().await;
}
