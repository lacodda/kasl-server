//! A person's own earnings through the real router and a real database
//! (ADR 0037).
//!
//! The arithmetic of a month, of its forecast and of the take-home is
//! unit-tested in `pay::earnings`. These hold what only the HTTP surface and
//! the schema can: that a month comes to what the accruals come to, that a
//! closed one says so, that the share somebody takes home is answered to them
//! and to nobody else, and that a token of scope `earnings` reads its owner's
//! pay and nothing besides.

mod support;

use axum::http::StatusCode;
use chrono::{Datelike, Days, NaiveDate, Weekday};
use serde_json::{Value, json};
use support::TestServer;

const ADMIN: (&str, &str) = ("admin@example.test", "admin-password");
const EMPLOYEE: (&str, &str) = ("employee@example.test", "employee-password");

struct Cast {
    /// Keeps the pay, and runs the installation.
    books: String,
    /// The one everything here is about.
    employee: String,
    employee_id: String,
}

async fn cast(server: &TestServer) -> Cast {
    server.add_admin(ADMIN.0, ADMIN.1).await;
    server.grant_finance(ADMIN.0).await;
    server.set_password(EMPLOYEE.0, EMPLOYEE.1).await;
    let (status, books, _) = server.login(ADMIN.0, ADMIN.1).await;
    assert_eq!(status, StatusCode::OK);
    let (status, employee, _) = server.login(EMPLOYEE.0, EMPLOYEE.1).await;
    assert_eq!(status, StatusCode::OK);
    Cast {
        books: books.unwrap(),
        employee: employee.unwrap(),
        employee_id: sqlx::query_scalar("SELECT id::text FROM users WHERE lower(email) = lower($1)")
            .bind(EMPLOYEE.0)
            .fetch_one(&server.pool)
            .await
            .unwrap(),
    }
}

/// Nine to five on a date, with nothing in between.
fn eight_hours(date: NaiveDate) -> Value {
    json!({
        "date": date,
        "started_at": format!("{date}T09:00:00+00:00"),
        "ended_at": format!("{date}T17:00:00+00:00"),
        "pauses": [],
        "tasks": []
    })
}

async fn work(server: &TestServer, date: NaiveDate) {
    let (status, body) = server.post_day(&server.token, eight_hours(date)).await;
    assert!(status.is_success(), "{body}");
}

fn date(text: &str) -> NaiveDate {
    text.parse().unwrap()
}

async fn paid(server: &TestServer, cast: &Cast, basis: &str, rate: &str) {
    let (status, _, body) = server
        .post_with_cookie(
            &format!("/api/v1/users/{}/pay-terms", cast.employee_id),
            Some(&cast.books),
            json!({ "effective_from": "2026-01-01", "basis": basis, "rate": rate, "currency": "EUR" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

async fn adjust(server: &TestServer, cast: &Cast, date: &str, kind: &str, amount: &str, note: &str) {
    let (status, _, body) = server
        .post_with_cookie(
            &format!("/api/v1/users/{}/adjustments", cast.employee_id),
            Some(&cast.books),
            json!({ "date": date, "kind": kind, "amount": amount, "currency": "EUR", "note": note }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

async fn read(server: &TestServer, cookie: &str, path: &str) -> Value {
    let (status, body) = server.get_with_cookie(path, Some(cookie)).await;
    assert_eq!(status, StatusCode::OK, "{path}: {body}");
    body
}

/// Two days at 10 an hour, a bonus and a deduction, in October 2026.
async fn october(server: &TestServer, cast: &Cast) {
    paid(server, cast, "hourly", "10").await;
    work(server, date("2026-10-05")).await;
    work(server, date("2026-10-06")).await;
    adjust(server, cast, "2026-10-06", "bonus", "50", "Release").await;
    adjust(server, cast, "2026-10-07", "deduction", "10", "Advance").await;
}

#[tokio::test]
async fn a_month_comes_to_what_its_accruals_do() {
    let Some(server) = TestServer::start().await else { return };
    let cast = cast(&server).await;
    october(&server, &cast).await;

    let month = read(&server, &cast.employee, "/api/v1/me/earnings?month=2026-10").await;
    let accruals = read(&server, &cast.employee, "/api/v1/me/accruals?from=2026-10-01&to=2026-10-31").await;
    assert_eq!(month["earned"]["totals"], accruals["totals"], "one figure, whichever way it is read");
    let total = &month["earned"]["totals"][0];
    assert_eq!(total["amount"], "200.00");
    assert_eq!(total["basis_amount"], "160.00");
    assert_eq!(total["overtime_amount"], "0.00");

    assert_eq!(month["basis"].as_array().unwrap().len(), 1, "{month}");
    assert_eq!(month["basis"][0]["days"], 2);
    assert_eq!(month["basis"][0]["seconds"], 57_600);
    assert_eq!(month["basis"][0]["rate"], "10.00");
    let reasons: Vec<&str> = month["adjustments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["note"].as_str().unwrap())
        .collect();
    assert_eq!(reasons, ["Release", "Advance"], "each says why");
    assert_eq!(month["closed"], false);
    assert_eq!(month["forecast"], Value::Null, "October is over");

    // Closed, it says so, and a day that turns up later does not move it.
    let (status, _, body) = server
        .put_with_cookie(
            "/api/v1/pay-periods/schedule",
            Some(&cast.books),
            json!({ "kind": "month", "from": "2026-10-01" }),
        )
        .await;
    assert!(status.is_success(), "{body}");
    let (status, _, body) = server
        .post_with_cookie(
            "/api/v1/pay-periods/close",
            Some(&cast.books),
            json!({ "starts_on": "2026-10-01", "ends_on": "2026-10-31" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    work(&server, date("2026-10-08")).await;
    let month = read(&server, &cast.employee, "/api/v1/me/earnings?month=2026-10").await;
    assert_eq!(month["closed"], true);
    assert_eq!(month["earned"]["totals"][0]["amount"], "200.00");

    let months = read(&server, &cast.employee, "/api/v1/me/earnings/months?to=2026-11").await;
    let months = months["months"].as_array().unwrap();
    assert_eq!(months.len(), 12);
    assert_eq!(months[0]["month"], "2025-12");
    assert_eq!(months[10]["month"], "2026-10");
    assert_eq!(months[10]["closed"], true);
    assert_eq!(months[10]["totals"][0]["amount"], "200.00");
    assert_eq!(months[11]["totals"], json!([]), "a month with nothing in it is still a month");

    for bad in ["/api/v1/me/earnings?month=2026-13", "/api/v1/me/earnings/months?to=2026-10-31"] {
        let (status, body) = server.get_with_cookie(bad, Some(&cast.employee)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {body}");
    }
    server.close().await;
}

/// Runs on whatever day it is: the month is the one it is run in.
#[tokio::test]
async fn the_running_month_is_foreseen_to_its_end() {
    let Some(server) = TestServer::start().await else { return };
    let cast = cast(&server).await;
    let today: NaiveDate = server.scalar("SELECT current_date").await;
    // Eight hours on every weekday of the last five weeks, and of today's month
    // before today: the norm exactly.
    let first = today.with_day(1).unwrap();
    let from = first.min(today - Days::new(35));
    paid(&server, &cast, "monthly", "4000").await;
    for day in from.iter_days().take_while(|day| *day < today) {
        if !matches!(day.weekday(), Weekday::Sat | Weekday::Sun) {
            work(&server, day).await;
        }
    }

    let month = read(&server, &cast.employee, "/api/v1/me/earnings").await;
    assert_eq!(month["as_of"], today.to_string());
    let forecast = &month["forecast"];
    assert_eq!(forecast["pace"], "1", "{month}");
    assert_eq!(forecast["pace_days"], 20, "four whole weeks, whatever day it is");
    assert_eq!(forecast["totals"][0]["amount"], "4000.00", "a month worked at the norm is the whole salary");
    server.close().await;
}

#[tokio::test]
async fn the_share_taken_home_is_answered_to_its_owner_alone() {
    let Some(server) = TestServer::start().await else { return };
    let cast = cast(&server).await;
    october(&server, &cast).await;
    let path = "/api/v1/me/earnings?month=2026-10";
    assert_eq!(read(&server, &cast.employee, path).await["earned"]["take_home"], Value::Null, "not said yet");

    let set = async |body: Value| server.put_with_cookie("/api/v1/me/take-home", Some(&cast.employee), body).await;
    let (status, _, body) = set(json!({ "percent": "87.50" })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["percent"], "87.5");
    let take_home = read(&server, &cast.employee, path).await["earned"]["take_home"].clone();
    assert_eq!(take_home["percent"], "87.5");
    assert_eq!(take_home["totals"], json!([{ "currency": "EUR", "amount": "175.00" }]));

    for refused in [
        json!({ "percent": "0" }),
        json!({ "percent": "140" }),
        json!({ "percent": 87 }),
        json!({}),
        json!({ "percent": "87", "of": "somebody" }),
    ] {
        let (status, _, body) = set(refused.clone()).await;
        assert!(status.is_client_error(), "{refused}: {status} {body}");
    }

    // Whoever keeps the pay and runs the installation reads everything else.
    let of_them = format!("/api/v1/users/{}", cast.employee_id);
    for path in [
        format!("{of_them}/accruals?from=2026-10-01&to=2026-10-31"),
        format!("{of_them}/pay-terms"),
        "/api/v1/finance/overview?from=2026-10-01&to=2026-10-31".to_string(),
        "/api/v1/finance/people".to_string(),
        "/api/v1/users".to_string(),
        "/api/v1/audit".to_string(),
    ] {
        let body = read(&server, &cast.books, &path).await.to_string();
        assert!(!body.contains("take_home") && !body.contains("87.5"), "{path} tells it: {body}");
    }

    let (status, _, body) = set(json!({ "percent": null })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(read(&server, &cast.employee, path).await["earned"]["take_home"], Value::Null);
    server.close().await;
}

#[tokio::test]
async fn a_token_for_earnings_reads_its_owner_s_and_nothing_else() {
    let Some(server) = TestServer::start().await else { return };
    let cast = cast(&server).await;
    october(&server, &cast).await;
    let issue = async |cookie: &str, scope: &str| {
        server
            .post_with_cookie("/api/v1/read-tokens", Some(cookie), json!({ "name": "Home ledger", "scope": scope }))
            .await
    };
    let range = "from=2026-10-01&to=2026-10-31";

    // An employee may hold one, and only that one.
    let (status, _, body) = issue(&cast.employee, "hours").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, _, issued) = issue(&cast.employee, "earnings").await;
    assert_eq!(status, StatusCode::CREATED, "{issued}");
    let bearer = format!("Bearer {}", issued["token"].as_str().unwrap());

    let (status, rows) = server.get_with_header(&format!("/api/bi/v1/earnings?{range}"), Some(&bearer)).await;
    assert_eq!(status, StatusCode::OK, "{rows}");
    let told: Vec<(&str, &str)> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row["date"].as_str().unwrap(), row["amount"].as_str().unwrap()))
        .collect();
    assert_eq!(told, [("2026-10-05", "80.00"), ("2026-10-06", "130.00"), ("2026-10-07", "-10.00")], "{rows}");
    assert_eq!(rows[0]["closed_at"], Value::Null, "open, so it can still move");

    let (status, _, csv) = server.get_file_with_header(&format!("/api/bi/v1/earnings.csv?{range}"), Some(&bearer)).await;
    assert_eq!(status, StatusCode::OK);
    let csv = String::from_utf8(csv).unwrap();
    assert!(csv.contains("2026-10-07,EUR,-10.00,"), "a number, as a spreadsheet reads one: {csv}");

    // Not the team's hours, and not the server's health.
    for path in [format!("/api/bi/v1/days?{range}"), "/metrics".to_string()] {
        let (status, _, _) = server.get_file_with_header(&path, Some(&bearer)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }
    // Nor does whoever reads everybody's pay on the screens get it this way.
    let (status, _, issued) = issue(&cast.books, "earnings").await;
    assert_eq!(status, StatusCode::CREATED, "{issued}");
    let theirs = format!("Bearer {}", issued["token"].as_str().unwrap());
    let (status, rows) = server.get_with_header(&format!("/api/bi/v1/earnings?{range}"), Some(&theirs)).await;
    assert_eq!((status, rows), (StatusCode::OK, json!([])), "the bookkeeper earned nothing in October");
    // And a token of another scope does not read money.
    let (status, _, issued) = issue(&cast.books, "hours").await;
    assert_eq!(status, StatusCode::CREATED, "{issued}");
    let hours = format!("Bearer {}", issued["token"].as_str().unwrap());
    let (status, body) = server.get_with_header(&format!("/api/bi/v1/earnings?{range}"), Some(&hours)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    // Its owner sees it in their list, and takes it back.
    let listed = read(&server, &cast.employee, "/api/v1/read-tokens").await;
    assert_eq!(listed.as_array().unwrap().len(), 1, "their own and nobody else's: {listed}");
    let id = listed[0]["id"].as_str().unwrap();
    let (status, _, body) = server.delete_with_cookie(&format!("/api/v1/read-tokens/{id}"), Some(&cast.employee)).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (status, _) = server.get_with_header(&format!("/api/bi/v1/earnings?{range}"), Some(&bearer)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    server.close().await;
}
