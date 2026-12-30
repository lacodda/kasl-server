//! Bonuses and deductions through the real router and a real database
//! (ADR 0032).
//!
//! The arithmetic is unit-tested in `pay::adjustment` and `pay::accrual`.
//! These hold what only the HTTP surface and the schema can: that an entry
//! lands in the accruals and their totals, that every entry says why, that a
//! correction takes an entry's place and a withdrawal takes it away, who reads
//! and who writes, that the log names no amount, and that nothing is
//! rewritten.

mod support;

use axum::http::StatusCode;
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

async fn adjust(server: &TestServer, cookie: &str, user: &str, body: Value) -> (StatusCode, Value) {
    let (status, _, body) = server.post_with_cookie(&format!("/api/v1/users/{user}/adjustments"), Some(cookie), body).await;
    (status, body)
}

/// Monday 2026-10-05, eight hours.
fn monday() -> Value {
    json!({
        "date": "2026-10-05",
        "started_at": "2026-10-05T09:00:00+00:00",
        "ended_at": "2026-10-05T17:00:00+00:00",
        "pauses": [],
        "tasks": [],
        "tasks_are_complete": true
    })
}

#[tokio::test]
async fn a_bonus_adds_and_a_deduction_takes_away_in_their_own_currency() {
    let Some(server) = TestServer::start().await else { return };
    let (admin, employee) = admin_and_employee(&server).await;
    let (status, body) = server.post_day(&server.token, monday()).await;
    assert!(status.is_success(), "{body}");
    let (status, _, body) = server
        .post_with_cookie(
            &format!("/api/v1/users/{employee}/pay-terms"),
            Some(&admin),
            json!({ "effective_from": "2026-01-01", "basis": "hourly", "rate": "10", "currency": "EUR" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let (status, bonus) = adjust(
        &server,
        &admin,
        &employee,
        json!({ "date": "2026-10-06", "kind": "bonus", "amount": "150", "currency": "eur", "note": " Release " }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{bonus}");
    assert_eq!(bonus["amount"], "150.00", "written to the currency's minor unit");
    assert_eq!(bonus["currency"], "EUR");
    assert_eq!(bonus["note"], "Release");
    assert_eq!(bonus["counted"], true);
    let (status, body) = adjust(
        &server,
        &admin,
        &employee,
        json!({ "date": "2026-10-07", "kind": "deduction", "amount": "30.50", "currency": "EUR", "note": "Advance" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, body) = adjust(
        &server,
        &admin,
        &employee,
        json!({ "date": "2026-10-07", "kind": "bonus", "amount": "5000", "currency": "JPY", "note": "Trip" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let cookie = employee_cookie(&server).await;
    let (status, week) = server.get_with_cookie("/api/v1/me/accruals?from=2026-10-05&to=2026-10-11", Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK, "{week}");
    let kinds: Vec<(&str, &str)> = week["adjustments"]
        .as_array()
        .expect("the accruals list the adjustments")
        .iter()
        .map(|entry| (entry["kind"].as_str().unwrap(), entry["amount"].as_str().unwrap()))
        .collect();
    assert_eq!(kinds, [("bonus", "150.00"), ("deduction", "30.50"), ("bonus", "5000")]);
    assert_eq!(week["adjustments"][1]["note"], "Advance", "the person reads why");
    assert_eq!(
        week["totals"],
        json!([
            {
                "currency": "EUR", "amount": "199.50", "basis_amount": "80.00", "overtime_amount": "0.00", "piece_amount": "0.00",
                "bonus_amount": "150.00",
                "deduction_amount": "30.50", "worked_seconds": 28800, "overtime_seconds": 0
            },
            {
                "currency": "JPY", "amount": "5000", "basis_amount": "0", "overtime_amount": "0", "piece_amount": "0",
                "bonus_amount": "5000",
                "deduction_amount": "0", "worked_seconds": 0, "overtime_seconds": 0
            }
        ]),
        "80 for the day, plus 150, less 30.50 - and yen apart"
    );

    let (status, mine) = server
        .get_with_cookie("/api/v1/me/adjustments?from=2026-10-01&to=2026-10-31", Some(&cookie))
        .await;
    assert_eq!(status, StatusCode::OK, "{mine}");
    assert_eq!(mine["entries"].as_array().unwrap().len(), 3);
    assert_eq!(mine["entries"][0]["recorded_by"]["name"], "admin@example.test");
}

#[tokio::test]
async fn every_entry_says_why_and_is_money_the_currency_can_pay() {
    let Some(server) = TestServer::start().await else { return };
    let (admin, employee) = admin_and_employee(&server).await;
    for (body, why) in [
        (json!({ "date": "2026-10-06", "kind": "bonus", "amount": "150", "currency": "EUR" }), "no note"),
        (
            json!({ "date": "2026-10-06", "kind": "bonus", "amount": "150", "currency": "EUR", "note": "  " }),
            "a blank note",
        ),
        (
            json!({ "date": "2026-10-06", "kind": "bonus", "amount": "150.005", "currency": "EUR", "note": "x" }),
            "a tenth of a cent",
        ),
        (
            json!({ "date": "2026-10-06", "kind": "bonus", "amount": "10.5", "currency": "JPY", "note": "x" }),
            "half a yen",
        ),
        (
            json!({ "date": "2026-10-06", "kind": "bonus", "amount": "-10", "currency": "EUR", "note": "x" }),
            "a sign instead of a kind",
        ),
        (
            json!({ "date": "2026-10-06", "kind": "bonus", "amount": 10, "currency": "EUR", "note": "x" }),
            "a JSON number",
        ),
        (
            json!({ "date": "2026-10-06", "kind": "bonus", "amount": "0", "currency": "EUR", "note": "x" }),
            "nothing, not a withdrawal",
        ),
        (
            json!({ "date": "2026-10-06", "kind": "tip", "amount": "10", "currency": "EUR", "note": "x" }),
            "an unknown kind",
        ),
        (
            json!({ "date": "2026-10-06", "kind": "bonus", "amount": "10", "currency": "XAU", "note": "x" }),
            "gold",
        ),
    ] {
        let (status, body) = adjust(&server, &admin, &employee, body).await;
        assert!(status.is_client_error(), "{why}: {status} {body}");
    }
    assert_eq!(server.count("adjustments").await, 0, "a refusal leaves no row");
}

#[tokio::test]
async fn a_correction_takes_an_entrys_place_and_a_withdrawal_takes_it_away() {
    let Some(server) = TestServer::start().await else { return };
    let (admin, employee) = admin_and_employee(&server).await;
    let (_, typo) = adjust(
        &server,
        &admin,
        &employee,
        json!({ "date": "2026-10-06", "kind": "bonus", "amount": "25", "currency": "USD", "note": "Release" }),
    )
    .await;
    let typo = typo["id"].as_i64().unwrap();
    let (status, fixed) = adjust(
        &server,
        &admin,
        &employee,
        json!({ "date": "2026-10-06", "kind": "bonus", "amount": "250", "currency": "USD", "note": "250, not 25", "corrects": typo }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{fixed}");
    let (status, body) = adjust(
        &server,
        &admin,
        &employee,
        json!({ "date": "2026-10-06", "kind": "bonus", "amount": "2500", "currency": "USD", "note": "again", "corrects": typo }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "corrected once; correct the correction: {body}");
    assert!(body["error"].as_str().unwrap_or_default().contains(&fixed["id"].to_string()), "{body}");

    let (_, deduction) = adjust(
        &server,
        &admin,
        &employee,
        json!({ "date": "2026-10-08", "kind": "deduction", "amount": "40", "currency": "USD", "note": "Advance" }),
    )
    .await;
    let (status, body) = adjust(
        &server,
        &admin,
        &employee,
        json!({ "date": "2026-10-08", "kind": "deduction", "amount": "0", "currency": "USD", "note": "Not owed after all", "corrects": deduction["id"] }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let (status, accruals) = server
        .get_with_cookie(&format!("/api/v1/users/{employee}/accruals?from=2026-10-01&to=2026-10-31"), Some(&admin))
        .await;
    assert_eq!(status, StatusCode::OK, "{accruals}");
    let counted: Vec<i64> = accruals["adjustments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["id"].as_i64().unwrap())
        .collect();
    assert_eq!(
        counted,
        [fixed["id"].as_i64().unwrap()],
        "only the correction counts; the withdrawal takes the deduction away"
    );
    assert_eq!(accruals["totals"][0]["amount"], "250.00");

    let (_, history) = server
        .get_with_cookie(&format!("/api/v1/users/{employee}/adjustments?from=2026-10-01&to=2026-10-31"), Some(&admin))
        .await;
    let rows: Vec<(bool, Value)> = history["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| (entry["counted"].as_bool().unwrap(), entry["corrected_by"].clone()))
        .collect();
    assert_eq!(rows.len(), 4, "the history keeps every entry: {history}");
    assert_eq!(rows[0], (false, fixed["id"].clone()), "the typo names what replaced it");

    // Somebody else's entry cannot be corrected through this person.
    server.add_admin("other@example.test", "other-password").await;
    let other: String = sqlx::query_scalar("SELECT id::text FROM users WHERE email = 'other@example.test'")
        .fetch_one(&server.pool)
        .await
        .unwrap();
    let (status, _) = adjust(
        &server,
        &admin,
        &other,
        json!({ "date": "2026-10-06", "kind": "bonus", "amount": "1", "currency": "USD", "note": "x", "corrects": fixed["id"] }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn adjustments_are_read_by_the_person_and_the_finance_privilege_and_the_log_names_no_amount() {
    let Some(server) = TestServer::start().await else { return };
    let (admin, employee) = admin_and_employee(&server).await;
    let (status, _) = adjust(
        &server,
        &admin,
        &employee,
        json!({ "date": "2026-10-06", "kind": "bonus", "amount": "777", "currency": "EUR", "note": "Release" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let cookie = employee_cookie(&server).await;
    let path = format!("/api/v1/users/{employee}/adjustments?from=2026-10-01&to=2026-10-31");
    let (status, _) = server.get_with_cookie(&path, Some(&cookie)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "somebody's money is the finance privilege's");
    let (status, _) = adjust(
        &server,
        &cookie,
        &employee,
        json!({ "date": "2026-10-06", "kind": "bonus", "amount": "1000000", "currency": "EUR", "note": "deserved" }),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "nobody gives themselves a bonus");

    let (status, _) = server.get_with_cookie(&path, Some(&admin)).await;
    assert_eq!(status, StatusCode::OK);
    let (_, log) = server.get_with_cookie("/api/v1/audit", Some(&admin)).await;
    let entries: Vec<&Value> = log
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["action"].as_str().unwrap_or_default().starts_with("adjustment"))
        .collect();
    let actions: std::collections::BTreeSet<&str> = entries.iter().map(|entry| entry["action"].as_str().unwrap()).collect();
    assert_eq!(actions, ["adjustment.recorded", "adjustments.viewed"].into_iter().collect());
    for entry in &entries {
        let text = entry.to_string();
        assert!(!text.contains("777"), "no amount in the log: {text}");
    }
    let recorded = entries.iter().find(|entry| entry["action"] == "adjustment.recorded").unwrap();
    assert_eq!(recorded["details"]["kind"], "bonus");
    assert_eq!(recorded["details"]["currency"], "EUR");
}

#[tokio::test]
async fn an_adjustment_is_history_the_database_will_not_rewrite() {
    let Some(server) = TestServer::start().await else { return };
    let (admin, employee) = admin_and_employee(&server).await;
    let (status, _) = adjust(
        &server,
        &admin,
        &employee,
        json!({ "date": "2026-10-06", "kind": "bonus", "amount": "100", "currency": "EUR", "note": "Release" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    for statement in ["UPDATE adjustments SET amount = 1000", "DELETE FROM adjustments"] {
        let error = sqlx::query(statement).execute(&server.pool).await.expect_err(statement).to_string();
        assert!(error.contains("adjustments are history"), "{statement}: {error}");
    }
    let error = sqlx::query(
        "INSERT INTO adjustments (user_id, date, kind, amount, currency, note, recorded_by)
         SELECT id, '2026-10-06', 'bonus', 10, 'EUR', '   ', id FROM users LIMIT 1",
    )
    .execute(&server.pool)
    .await
    .expect_err("a blank note")
    .to_string();
    assert!(error.contains("check"), "{error}");
}
