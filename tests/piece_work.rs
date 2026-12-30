//! Piecework through the real router and a real database (ADR 0031).
//!
//! The pricing is unit-tested in `pay::piece`. These hold what only the HTTP
//! surface and the schema can: that a unit is priced at the rate in force on
//! its date and lands in the accruals and their totals, that a correction
//! takes an entry's place and a withdrawal takes it away, that the task an
//! entry names is the person's own and its name follows the privacy level,
//! who reads and who writes, and that nothing is rewritten.

mod support;

use axum::http::StatusCode;
use serde_json::{Value, json};
use support::TestServer;

const ADMIN: (&str, &str) = ("admin@example.test", "admin-password");
const EMPLOYEE: (&str, &str) = ("employee@example.test", "employee-password");

/// The task chain the employee's agent sends on the Monday.
const TASK: i64 = 41;
const TASK_NAME: &str = "Translate the user manual";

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

/// Monday 2026-10-05, eight hours, with the task the units are done under.
fn monday() -> Value {
    json!({
        "date": "2026-10-05",
        "started_at": "2026-10-05T09:00:00+00:00",
        "ended_at": "2026-10-05T17:00:00+00:00",
        "pauses": [],
        "tasks": [{
            "agent_task_id": 7,
            "agent_group_id": TASK,
            "recorded_at": "2026-10-05T16:50:00+00:00",
            "name": TASK_NAME,
            "completeness": 100
        }],
        "tasks_are_complete": true
    })
}

async fn rate(server: &TestServer, cookie: &str, user: &str, body: Value) -> (StatusCode, Value) {
    let (status, _, body) = server.post_with_cookie(&format!("/api/v1/users/{user}/piece-rates"), Some(cookie), body).await;
    (status, body)
}

async fn entry(server: &TestServer, cookie: &str, user: &str, body: Value) -> (StatusCode, Value) {
    let (status, _, body) = server.post_with_cookie(&format!("/api/v1/users/{user}/piece-work"), Some(cookie), body).await;
    (status, body)
}

async fn pages(server: &TestServer, admin: &str, user: &str) {
    for body in [
        json!({ "unit": " Page ", "effective_from": "2026-01-01", "rate": "4.50", "currency": "eur", "note": "agreed" }),
        json!({ "unit": "page", "effective_from": "2026-10-07", "rate": "5", "currency": "EUR" }),
    ] {
        let (status, body) = rate(server, admin, user, body).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
}

#[tokio::test]
async fn a_unit_is_priced_at_the_rate_in_force_on_its_date_and_lands_in_the_totals() {
    let Some(server) = TestServer::start().await else { return };
    let (admin, employee) = admin_and_employee(&server).await;
    let (status, body) = server.post_day(&server.token, monday()).await;
    assert!(status.is_success(), "{body}");
    pages(&server, &admin, &employee).await;

    let (status, body) = server.get_with_cookie(&format!("/api/v1/users/{employee}/piece-rates"), Some(&admin)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["units"][0]["unit"], "page", "one kind, whatever its case: {body}");
    let states: Vec<&str> = body["units"][0]["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|version| version["state"].as_str().unwrap())
        .collect();
    assert_eq!(states, ["current", "ended"]);
    assert_eq!(body["units"][0]["versions"][1]["rate"], "4.50");

    let (status, body) = entry(
        &server,
        &admin,
        &employee,
        json!({ "date": "2026-10-05", "unit": "page", "quantity": "12", "task": TASK }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["task"], json!({ "group": TASK, "name": TASK_NAME }));
    assert_eq!(body["counted"], true);
    let (status, body) = entry(&server, &admin, &employee, json!({ "date": "2026-10-08", "unit": "PAGE", "quantity": "2.5" })).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let cookie = employee_cookie(&server).await;
    let (status, week) = server.get_with_cookie("/api/v1/me/accruals?from=2026-10-05&to=2026-10-11", Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK, "{week}");
    let pieces = week["pieces"].as_array().expect("the accruals list the pieces");
    let priced: Vec<(&str, &str, &str)> = pieces
        .iter()
        .map(|piece| {
            (
                piece["quantity"].as_str().unwrap(),
                piece["rate"].as_str().unwrap(),
                piece["amount"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        priced,
        [("12", "4.50", "54.00"), ("2.5", "5.00", "12.50")],
        "the raise from the 7th prices only what came after it"
    );
    assert_eq!(pieces[0]["task"]["name"], TASK_NAME);
    // No terms for the hours: the day is said as such, and the pieces are
    // money all the same - a layer is not conditional on the basis.
    assert_eq!(week["days"][0]["status"], "no_terms");
    assert_eq!(
        week["totals"],
        json!([{
            "currency": "EUR", "amount": "66.50", "basis_amount": "0.00", "overtime_amount": "0.00", "piece_amount": "66.50", "bonus_amount": "0.00", "deduction_amount": "0.00",
            "worked_seconds": 0, "overtime_seconds": 0
        }])
    );

    // A piece adds to the currency of its rate, beside the basis.
    let (status, _, body) = server
        .post_with_cookie(
            &format!("/api/v1/users/{employee}/pay-terms"),
            Some(&admin),
            json!({ "effective_from": "2026-01-01", "basis": "hourly", "rate": "10", "currency": "EUR" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (_, week) = server.get_with_cookie("/api/v1/me/accruals?from=2026-10-05&to=2026-10-11", Some(&cookie)).await;
    assert_eq!(week["totals"][0]["amount"], "146.50", "eighty for the hours and the pieces on top: {week}");
    assert_eq!(week["totals"][0]["piece_amount"], "66.50");

    server.close().await;
}

#[tokio::test]
async fn a_correction_takes_an_entrys_place_and_a_withdrawal_takes_it_away() {
    let Some(server) = TestServer::start().await else { return };
    let (admin, employee) = admin_and_employee(&server).await;
    pages(&server, &admin, &employee).await;

    let (_, typo) = entry(&server, &admin, &employee, json!({ "date": "2026-10-05", "unit": "page", "quantity": "30" })).await;
    let typo = typo["id"].as_i64().unwrap();
    let (status, fixed) = entry(
        &server,
        &admin,
        &employee,
        json!({ "date": "2026-10-05", "unit": "page", "quantity": "3", "corrects": typo, "note": "three, not thirty" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{fixed}");
    let fixed = fixed["id"].as_i64().unwrap();

    let (status, body) = entry(
        &server,
        &admin,
        &employee,
        json!({ "date": "2026-10-05", "unit": "page", "quantity": "4", "corrects": typo }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "an entry is corrected once - the correction is what to correct: {body}"
    );
    assert!(body["error"].as_str().unwrap_or_default().contains(&fixed.to_string()), "{body}");

    let (status, work) = server
        .get_with_cookie(&format!("/api/v1/users/{employee}/piece-work?from=2026-10-01&to=2026-10-31"), Some(&admin))
        .await;
    assert_eq!(status, StatusCode::OK, "{work}");
    let entries = work["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2, "the mistake stays readable");
    assert_eq!(
        (entries[0]["counted"].clone(), entries[0]["corrected_by"].clone()),
        (json!(false), json!(fixed))
    );
    assert_eq!((entries[1]["counted"].clone(), entries[1]["corrects"].clone()), (json!(true), json!(typo)));

    let (_, week) = server
        .get_with_cookie(&format!("/api/v1/users/{employee}/accruals?from=2026-10-05&to=2026-10-11"), Some(&admin))
        .await;
    assert_eq!(week["pieces"].as_array().unwrap().len(), 1);
    assert_eq!(week["pieces"][0]["amount"], "13.50");

    // Withdrawn: a correction to nothing.
    let (status, body) = entry(
        &server,
        &admin,
        &employee,
        json!({ "date": "2026-10-05", "unit": "page", "quantity": "0", "corrects": fixed }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["counted"], false, "a withdrawal counts for nothing itself");
    let (_, week) = server
        .get_with_cookie(&format!("/api/v1/users/{employee}/accruals?from=2026-10-05&to=2026-10-11"), Some(&admin))
        .await;
    assert_eq!(week["pieces"], json!([]));

    // Nobody else's entry can be corrected through this person.
    server.add_agent("other@example.test", "other-token").await;
    let other: String = sqlx::query_scalar("SELECT id::text FROM users WHERE email = 'other@example.test'")
        .fetch_one(&server.pool)
        .await
        .unwrap();
    let (status, _) = rate(
        &server,
        &admin,
        &other,
        json!({ "unit": "page", "effective_from": "2026-01-01", "rate": "1", "currency": "EUR" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, body) = entry(
        &server,
        &admin,
        &other,
        json!({ "date": "2026-10-05", "unit": "page", "quantity": "1", "corrects": typo }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    // And nothing is rewritten underneath.
    assert!(sqlx::query("UPDATE piece_work SET quantity = 1").execute(&server.pool).await.is_err());
    assert!(sqlx::query("DELETE FROM piece_rates").execute(&server.pool).await.is_err());

    server.close().await;
}

#[tokio::test]
async fn what_cannot_be_priced_is_refused_or_said() {
    let Some(server) = TestServer::start().await else { return };
    let (admin, employee) = admin_and_employee(&server).await;

    let (status, body) = entry(&server, &admin, &employee, json!({ "date": "2026-10-05", "unit": "page", "quantity": "1" })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "a unit nobody priced is a typo: {body}");

    pages(&server, &admin, &employee).await;
    for (body, why) in [
        (
            json!({ "date": "2026-10-05", "unit": "pages", "quantity": "1" }),
            "a kind with no rate, named in the answer",
        ),
        (
            json!({ "date": "2026-10-05", "unit": "page", "quantity": "1", "task": 999 }),
            "a task that is not the person's",
        ),
        (
            json!({ "date": "2026-10-05", "unit": "page", "quantity": "0" }),
            "nothing, outside a correction",
        ),
        (json!({ "date": "2026-10-05", "unit": "page", "quantity": "-2" }), "a negative"),
        (json!({ "date": "2026-10-05", "unit": "page", "quantity": "1.23456" }), "a fifth decimal place"),
    ] {
        let (status, answer) = entry(&server, &admin, &employee, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{why}: {answer}");
    }
    let (status, body) = rate(
        &server,
        &admin,
        &employee,
        json!({ "unit": "page", "effective_from": "2026-01-01", "rate": "4.12345", "currency": "EUR" }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(server.count("piece_work").await, 0, "nothing refused was written");

    // A unit dated before any rate of its kind starts is not priced at zero.
    let (status, body) = entry(&server, &admin, &employee, json!({ "date": "2025-12-15", "unit": "page", "quantity": "2" })).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (_, month) = server
        .get_with_cookie(&format!("/api/v1/users/{employee}/accruals?from=2025-12-01&to=2025-12-31"), Some(&admin))
        .await;
    assert_eq!(month["pieces"][0]["status"], "no_rate", "{month}");
    assert_eq!(month["pieces"][0]["amount"], Value::Null);
    assert_eq!(month["not_accrued"]["no_rate_pieces"], 1);
    assert_eq!(month["totals"], json!([]));

    server.close().await;
}

#[tokio::test]
async fn the_name_of_a_task_is_read_from_the_task_and_follows_the_privacy_level() {
    let Some(server) = TestServer::start().await else { return };
    let (admin, employee) = admin_and_employee(&server).await;
    let (status, body) = server.post_day(&server.token, monday()).await;
    assert!(status.is_success(), "{body}");
    pages(&server, &admin, &employee).await;
    let (status, _) = entry(
        &server,
        &admin,
        &employee,
        json!({ "date": "2026-10-05", "unit": "page", "quantity": "1", "task": TASK }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    // Narrowed to hours: the day sent again keeps no tasks, and the entry
    // keeps the chain's number with no name to read beside it.
    let (status, _, body) = server.put_with_cookie("/api/v1/privacy", Some(&admin), json!({ "level": "coarse" })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = server.post_day(&server.token, monday()).await;
    assert!(status.is_success(), "{body}");
    let (_, work) = server
        .get_with_cookie(&format!("/api/v1/users/{employee}/piece-work?from=2026-10-05&to=2026-10-05"), Some(&admin))
        .await;
    assert_eq!(work["entries"][0]["task"], json!({ "group": TASK, "name": null }), "{work}");

    server.close().await;
}

#[tokio::test]
async fn piecework_is_read_by_the_person_and_the_finance_privilege_and_the_log_names_no_amount() {
    let Some(server) = TestServer::start().await else { return };
    let (admin, employee) = admin_and_employee(&server).await;
    pages(&server, &admin, &employee).await;
    let (status, _) = entry(&server, &admin, &employee, json!({ "date": "2026-10-05", "unit": "page", "quantity": "12" })).await;
    assert_eq!(status, StatusCode::CREATED);

    let cookie = employee_cookie(&server).await;
    let (status, body) = server.get_with_cookie("/api/v1/me/piece-rates", Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["units"][0]["versions"][0]["note"], Value::Null);
    let (status, body) = server
        .get_with_cookie("/api/v1/me/piece-work?from=2026-10-01&to=2026-10-31", Some(&cookie))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["entries"].as_array().unwrap().len(), 1);

    for path in [
        format!("/api/v1/users/{employee}/piece-rates"),
        format!("/api/v1/users/{employee}/piece-work?from=2026-10-01&to=2026-10-31"),
    ] {
        let (status, _) = server.get_with_cookie(&path, Some(&cookie)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: the money is the finance privilege's and the person's");
    }
    let (status, _) = entry(&server, &cookie, &employee, json!({ "date": "2026-10-05", "unit": "page", "quantity": "100" })).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "nobody enters their own units");

    // The administrator reading them is recorded, with no amount anywhere.
    for path in [
        format!("/api/v1/users/{employee}/piece-rates"),
        format!("/api/v1/users/{employee}/piece-work?from=2026-10-01&to=2026-10-31"),
    ] {
        let (status, _) = server.get_with_cookie(&path, Some(&admin)).await;
        assert_eq!(status, StatusCode::OK, "{path}");
    }
    let (_, log) = server.get_with_cookie("/api/v1/audit", Some(&admin)).await;
    let entries: Vec<&Value> = log
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["action"].as_str().unwrap_or_default().starts_with("piece_"))
        .collect();
    let actions: std::collections::BTreeSet<&str> = entries.iter().map(|entry| entry["action"].as_str().unwrap()).collect();
    assert_eq!(
        actions,
        ["piece_rate.recorded", "piece_rates.viewed", "piece_work.recorded", "piece_work.viewed"]
            .into_iter()
            .collect()
    );
    for entry in entries {
        let text = entry.to_string();
        assert!(!text.contains("\"rate\"") && !text.contains("quantity"), "no amount in the log: {text}");
    }

    server.close().await;
}
