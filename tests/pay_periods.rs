//! Pay periods and their close through the real router and a real database
//! (ADR 0032).
//!
//! The ribbon of periods and the arithmetic are unit-tested in `pay::period`
//! and `pay::accrual`. These hold what only the HTTP surface and the schema
//! can: that a closed period's money stops moving whatever arrives late, that
//! the money's histories refuse a date in it, that periods close in order and
//! only once ended, that only the last close reopens and the history keeps
//! both, who may do any of it, and that the database will not rewrite a close.

mod support;

use axum::http::StatusCode;
use chrono::{Datelike, Duration, NaiveDate, Utc};
use serde_json::{Value, json};
use support::TestServer;

const ADMIN: (&str, &str) = ("admin@example.test", "admin-password");
const EMPLOYEE: (&str, &str) = ("employee@example.test", "employee-password");

async fn admin_and_employee(server: &TestServer) -> (String, String) {
    server.add_admin(ADMIN.0, ADMIN.1).await;
    // An administrator who also keeps the pay: the role reads the audit log,
    // the privilege the money (ADR 0033).
    server.grant_finance(ADMIN.0).await;
    let (status, cookie, _) = server.login(ADMIN.0, ADMIN.1).await;
    assert_eq!(status, StatusCode::OK, "the administrator should sign in");
    let employee: String = sqlx::query_scalar("SELECT id::text FROM users WHERE lower(email) = lower($1)")
        .bind(EMPLOYEE.0)
        .fetch_one(&server.pool)
        .await
        .expect("the seeded employee exists");
    (cookie.expect("a successful login sets a cookie"), employee)
}

async fn employee_cookie(server: &TestServer) -> String {
    server.set_password(EMPLOYEE.0, EMPLOYEE.1).await;
    let (status, cookie, _) = server.login(EMPLOYEE.0, EMPLOYEE.1).await;
    assert_eq!(status, StatusCode::OK, "the employee should sign in");
    cookie.expect("a successful login sets a cookie")
}

/// Eight hours on `date`, in UTC.
fn day(date: &str) -> Value {
    json!({
        "date": date,
        "started_at": format!("{date}T09:00:00+00:00"),
        "ended_at": format!("{date}T17:00:00+00:00"),
        "pauses": [],
        "tasks": [],
        "tasks_are_complete": true
    })
}

async fn post(server: &TestServer, cookie: &str, path: &str, body: Value) -> (StatusCode, Value) {
    let (status, _, body) = server.post_with_cookie(path, Some(cookie), body).await;
    (status, body)
}

async fn schedule(server: &TestServer, cookie: &str, kind: &str, from: &str) -> (StatusCode, Value) {
    let (status, _, body) = server
        .put_with_cookie("/api/v1/pay-periods/schedule", Some(cookie), json!({ "kind": kind, "from": from }))
        .await;
    (status, body)
}

async fn close(server: &TestServer, cookie: &str, from: &str, to: &str) -> (StatusCode, Value) {
    post(server, cookie, "/api/v1/pay-periods/close", json!({ "starts_on": from, "ends_on": to })).await
}

fn total(accruals: &Value) -> &str {
    accruals["totals"][0]["amount"].as_str().unwrap_or("none")
}

/// An hourly employee at 10 EUR with a day on Monday 2026-10-05, and a
/// monthly schedule from October.
async fn october(server: &TestServer) -> (String, String) {
    let (admin, employee) = admin_and_employee(server).await;
    let (status, body) = server.post_day(&server.token, day("2026-10-05")).await;
    assert!(status.is_success(), "{body}");
    let (status, body) = post(
        server,
        &admin,
        &format!("/api/v1/users/{employee}/pay-terms"),
        json!({ "effective_from": "2026-01-01", "basis": "hourly", "rate": "10", "currency": "EUR" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, body) = schedule(server, &admin, "month", "2026-10-01").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({ "kind": "month", "from": "2026-10-01", "closed_through": null }));
    (admin, employee)
}

#[tokio::test]
async fn a_closed_periods_money_stays_whatever_arrives_late() {
    let Some(server) = TestServer::start().await else { return };
    let (admin, employee) = october(&server).await;
    let accruals = format!("/api/v1/users/{employee}/accruals?from=2026-10-01&to=2026-10-31");

    let (status, closed) = close(&server, &admin, "2026-10-01", "2026-10-31").await;
    assert_eq!(status, StatusCode::CREATED, "{closed}");
    let close_id = closed["id"].as_i64().unwrap();
    assert_eq!(closed["people"].as_array().unwrap().len(), 1, "{closed}");
    assert_eq!(closed["people"][0]["frozen"]["totals"][0]["amount"], "80.00");
    assert_eq!(closed["people"][0]["changed"], false);

    // A day the agent sends late is taken - the ingest contract does not
    // know about pay periods - and does not move the closed month.
    let (status, body) = server.post_day(&server.token, day("2026-10-06")).await;
    assert!(status.is_success(), "{body}");
    let (status, month) = server.get_with_cookie(&accruals, Some(&admin)).await;
    assert_eq!(status, StatusCode::OK, "{month}");
    assert_eq!(total(&month), "80.00", "the closed month is what was frozen: {month}");
    assert_eq!(month["days"].as_array().unwrap().len(), 1, "the late day is not in the frozen month");
    assert_eq!(month["closed_periods"][0]["id"], close_id);

    // The close says what changed since, beside what it froze.
    let (status, detail) = server.get_with_cookie(&format!("/api/v1/pay-periods/{close_id}"), Some(&admin)).await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    let person = &detail["people"][0];
    assert_eq!(person["frozen"]["totals"][0]["amount"], "80.00");
    assert_eq!(person["now"]["totals"][0]["amount"], "160.00");
    assert_eq!(person["changed"], true);

    // A range across the close: October from the close, November derived.
    let (status, body) = server.post_day(&server.token, day("2026-11-02")).await;
    assert!(status.is_success(), "{body}");
    let (_, both) = server
        .get_with_cookie(&format!("/api/v1/users/{employee}/accruals?from=2026-10-01&to=2026-11-30"), Some(&admin))
        .await;
    assert_eq!(total(&both), "160.00", "80 frozen and 80 open: {both}");
    let dates: Vec<&str> = both["days"].as_array().unwrap().iter().map(|day| day["date"].as_str().unwrap()).collect();
    assert_eq!(dates, ["2026-10-05", "2026-11-02"]);

    // The person reads the same: their own money is the frozen one too.
    let cookie = employee_cookie(&server).await;
    let (_, mine) = server.get_with_cookie("/api/v1/me/accruals?from=2026-10-01&to=2026-10-31", Some(&cookie)).await;
    assert_eq!(total(&mine), "80.00", "{mine}");
    assert_eq!(mine["closed_periods"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn the_moneys_histories_refuse_a_date_in_a_closed_period() {
    let Some(server) = TestServer::start().await else { return };
    let (admin, employee) = october(&server).await;
    let (status, body) = close(&server, &admin, "2026-10-01", "2026-10-31").await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let terms = format!("/api/v1/users/{employee}/pay-terms");
    let (status, body) = post(
        &server,
        &admin,
        &terms,
        json!({ "effective_from": "2026-10-15", "basis": "hourly", "rate": "12", "currency": "EUR" }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "a raise back-dated into a closed month: {body}");
    assert!(body["error"].as_str().unwrap().contains("closed through 2026-10-31"), "{body}");
    let (status, body) = post(
        &server,
        &admin,
        &terms,
        json!({ "effective_from": "2026-11-01", "basis": "hourly", "rate": "12", "currency": "EUR" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "from the first open date: {body}");

    let rates = format!("/api/v1/users/{employee}/piece-rates");
    let (status, _) = post(
        &server,
        &admin,
        &rates,
        json!({ "unit": "page", "effective_from": "2026-10-20", "rate": "5", "currency": "EUR" }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, body) = post(
        &server,
        &admin,
        &rates,
        json!({ "unit": "page", "effective_from": "2026-11-01", "rate": "5", "currency": "EUR" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let work = format!("/api/v1/users/{employee}/piece-work");
    let (status, _) = post(&server, &admin, &work, json!({ "date": "2026-10-05", "unit": "page", "quantity": "3" })).await;
    assert_eq!(status, StatusCode::CONFLICT, "a unit dated in a closed month would count in no period at all");

    let adjustments = format!("/api/v1/users/{employee}/adjustments");
    let (status, _) = post(
        &server,
        &admin,
        &adjustments,
        json!({ "date": "2026-10-31", "kind": "bonus", "amount": "50", "currency": "EUR", "note": "October" }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, november) = post(
        &server,
        &admin,
        &adjustments,
        json!({ "date": "2026-11-02", "kind": "bonus", "amount": "50", "currency": "EUR", "note": "October, settled in November" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{november}");

    // Employment is the norm, not money: a leaving date learnt late is still
    // recorded, and the closed money does not move with it.
    let (status, body) = post(
        &server,
        &admin,
        &format!("/api/v1/users/{employee}/employment"),
        json!({ "effective_from": "2026-10-20", "work_rate": 0.5 }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (_, month) = server
        .get_with_cookie(&format!("/api/v1/users/{employee}/accruals?from=2026-10-01&to=2026-10-31"), Some(&admin))
        .await;
    assert_eq!(total(&month), "80.00");
    assert_eq!(server.count("piece_work").await, 0);
}

#[tokio::test]
async fn a_correction_of_an_entry_in_a_closed_period_is_refused() {
    let Some(server) = TestServer::start().await else { return };
    let (admin, employee) = october(&server).await;
    let adjustments = format!("/api/v1/users/{employee}/adjustments");
    let (status, bonus) = post(
        &server,
        &admin,
        &adjustments,
        json!({ "date": "2026-10-20", "kind": "bonus", "amount": "50", "currency": "EUR", "note": "Release" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{bonus}");
    let (status, body) = close(&server, &admin, "2026-10-01", "2026-10-31").await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["people"][0]["frozen"]["totals"][0]["bonus_amount"], "50.00");

    // Moving it to November would take it out of a closed month.
    let (status, body) = post(
        &server,
        &admin,
        &adjustments,
        json!({ "date": "2026-11-03", "kind": "bonus", "amount": "50", "currency": "EUR", "note": "moved", "corrects": bonus["id"] }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body["error"].as_str().unwrap().contains("2026-10-20"), "names the closed date: {body}");
}

#[tokio::test]
async fn periods_close_in_order_once_ended_and_only_the_last_reopens() {
    let Some(server) = TestServer::start().await else { return };
    let (admin, employee) = october(&server).await;

    let (status, body) = close(&server, &admin, "2026-11-01", "2026-11-30").await;
    assert_eq!(status, StatusCode::CONFLICT, "November before October: {body}");
    assert!(body["error"].as_str().unwrap().contains("2026-10-01 to 2026-10-31"), "{body}");
    let (status, october) = close(&server, &admin, "2026-10-01", "2026-10-31").await;
    assert_eq!(status, StatusCode::CREATED, "{october}");
    let (status, _) = close(&server, &admin, "2026-10-01", "2026-10-31").await;
    assert_eq!(status, StatusCode::CONFLICT, "closed once");
    let (status, november) = close(&server, &admin, "2026-11-01", "2026-11-30").await;
    assert_eq!(status, StatusCode::CREATED, "{november}");

    // The first date of the schedule is where the closed periods begin; the
    // kind of the periods still open can change.
    let (status, _) = schedule(&server, &admin, "month", "2026-09-01").await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, body) = schedule(&server, &admin, "two_weeks", "2026-10-01").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["closed_through"], "2026-11-30");

    let (status, ribbon) = server.get_with_cookie("/api/v1/pay-periods?from=2026-10-01&to=2026-12-31", Some(&admin)).await;
    assert_eq!(status, StatusCode::OK, "{ribbon}");
    let spans: Vec<(&str, &str, &str)> = ribbon["periods"]
        .as_array()
        .unwrap()
        .iter()
        .take(4)
        .map(|period| {
            (
                period["starts_on"].as_str().unwrap(),
                period["ends_on"].as_str().unwrap(),
                period["state"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(spans[0], ("2026-10-01", "2026-10-31", "closed"));
    assert_eq!(spans[1], ("2026-11-01", "2026-11-30", "closed"));
    assert_eq!((spans[2].0, spans[2].1), ("2026-12-01", "2026-12-14"), "two weeks from the first open date");
    assert_eq!(ribbon["next_to_close"]["starts_on"], "2026-12-01");

    // Only the last close reopens, and only with a reason.
    let reopen = |id: &Value| format!("/api/v1/pay-periods/{id}/reopen");
    let (status, _) = post(&server, &admin, &reopen(&october["id"]), json!({ "reason": "typo" })).await;
    assert_eq!(status, StatusCode::CONFLICT, "October is not the last close");
    let (status, _) = post(&server, &admin, &reopen(&november["id"]), json!({ "reason": "  " })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, reopened) = post(
        &server,
        &admin,
        &reopen(&november["id"]),
        json!({ "reason": "Closed before the last days came in" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reopened}");
    assert_eq!(reopened["reopened"]["reason"], "Closed before the last days came in");
    let (status, _) = post(&server, &admin, &reopen(&november["id"]), json!({ "reason": "again" })).await;
    assert_eq!(status, StatusCode::CONFLICT, "reopened once");

    // November is open again: a version from inside it is taken, and the
    // next close freezes it anew, under the kind the schedule has now.
    let (status, body) = post(
        &server,
        &admin,
        &format!("/api/v1/users/{employee}/pay-terms"),
        json!({ "effective_from": "2026-11-10", "basis": "hourly", "rate": "11", "currency": "EUR" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, body) = close(&server, &admin, "2026-12-01", "2026-12-14").await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body["error"].as_str().unwrap().contains("2026-11-01 to 2026-11-14"), "{body}");
    let (status, body) = close(&server, &admin, "2026-11-01", "2026-11-14").await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let (_, ribbon) = server.get_with_cookie("/api/v1/pay-periods?from=2026-10-01&to=2026-11-30", Some(&admin)).await;
    assert_eq!(
        ribbon["reopened"].as_array().unwrap().len(),
        1,
        "the history keeps what was frozen first: {ribbon}"
    );
    assert_eq!(ribbon["reopened"][0]["id"], november["id"]);
    let (status, first) = server.get_with_cookie(&format!("/api/v1/pay-periods/{}", november["id"]), Some(&admin)).await;
    assert_eq!(status, StatusCode::OK, "a reopened close stays readable: {first}");
    assert!(first["reopened"]["at"].is_string());

    let (_, log) = server.get_with_cookie("/api/v1/audit", Some(&admin)).await;
    let actions: Vec<&str> = log
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["action"].as_str())
        .filter(|action| action.starts_with("pay_period") || action.starts_with("pay_schedule"))
        .collect();
    for action in ["pay_schedule.changed", "pay_period.closed", "pay_period.reopened", "pay_period.viewed"] {
        assert!(actions.contains(&action), "{action} is not in the log: {actions:?}");
    }
    let closed = log.as_array().unwrap().iter().find(|entry| entry["action"] == "pay_period.closed").unwrap();
    assert!(closed["details"]["people"].is_number(), "{closed}");
    assert!(!closed.to_string().contains("80.00"), "no amount in the log: {closed}");
}

#[tokio::test]
async fn a_period_that_has_not_ended_cannot_be_closed() {
    let Some(server) = TestServer::start().await else { return };
    let (admin, _) = admin_and_employee(&server).await;
    let (status, body) = close(&server, &admin, "2026-10-01", "2026-10-31").await;
    assert_eq!(status, StatusCode::CONFLICT, "no schedule yet: {body}");

    let today = Utc::now().date_naive();
    let first = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap();
    let (status, body) = schedule(&server, &admin, "month", &first.to_string()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, ribbon) = server
        .get_with_cookie(&format!("/api/v1/pay-periods?from={first}&to={}", first + Duration::days(40)), Some(&admin))
        .await;
    assert_eq!(ribbon["periods"][0]["state"], "current", "{ribbon}");
    assert_eq!(ribbon["periods"][1]["state"], "upcoming", "{ribbon}");
    assert_eq!(ribbon["next_to_close"]["closable"], false);
    let ends = ribbon["next_to_close"]["ends_on"].as_str().unwrap().to_string();
    let (status, body) = close(&server, &admin, &first.to_string(), &ends).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body["error"].as_str().unwrap().contains("can be closed from"), "{body}");
    assert_eq!(server.count("pay_period_closes").await, 0);
}

#[tokio::test]
async fn pay_periods_are_the_finance_privilege_s() {
    let Some(server) = TestServer::start().await else { return };
    let (admin, _) = october(&server).await;
    let (status, closed) = close(&server, &admin, "2026-10-01", "2026-10-31").await;
    assert_eq!(status, StatusCode::CREATED, "{closed}");

    let cookie = employee_cookie(&server).await;
    for path in [
        "/api/v1/pay-periods/schedule".to_string(),
        "/api/v1/pay-periods?from=2026-10-01&to=2026-10-31".to_string(),
        format!("/api/v1/pay-periods/{}", closed["id"]),
    ] {
        let (status, _) = server.get_with_cookie(&path, Some(&cookie)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }
    let (status, _) = schedule(&server, &cookie, "week", "2026-10-01").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = close(&server, &cookie, "2026-11-01", "2026-11-30").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = post(
        &server,
        &cookie,
        &format!("/api/v1/pay-periods/{}/reopen", closed["id"]),
        json!({ "reason": "mine" }),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_close_is_history_the_database_will_not_rewrite() {
    let Some(server) = TestServer::start().await else { return };
    let (admin, _) = october(&server).await;
    let (status, body) = close(&server, &admin, "2026-10-01", "2026-10-31").await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    for statement in [
        "UPDATE pay_period_figures SET figures = '{}'",
        "DELETE FROM pay_period_figures",
        "UPDATE pay_period_closes SET ends_on = '2026-10-30'",
        "DELETE FROM pay_period_closes",
    ] {
        let error = sqlx::query(statement).execute(&server.pool).await.expect_err(statement).to_string();
        assert!(error.contains("frozen") || error.contains("history"), "{statement}: {error}");
    }
    // Two closes in effect over one date are refused by the schema itself.
    let error = sqlx::query(
        "INSERT INTO pay_period_closes (starts_on, ends_on, closed_by)
         SELECT '2026-10-15', '2026-11-15', id FROM users WHERE role = 'admin' LIMIT 1",
    )
    .execute(&server.pool)
    .await
    .expect_err("an overlap")
    .to_string();
    assert!(error.contains("pay_period_closes_never_overlap"), "{error}");
}
