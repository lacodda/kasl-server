//! The finance privilege through the real router and a real database
//! (ADR 0033).
//!
//! The pay's own tests hold what the money does; these hold who reaches it.
//! The privilege is apart from the role in both directions - an administrator
//! without it reads no money, an employee with it reads everybody's - and it
//! changes hands by its holders' say, with the administrator's one way in kept
//! for an installation where nobody active holds it.

mod support;

use axum::http::StatusCode;
use serde_json::{Value, json};
use support::{TestDb, TestServer};

const ADMIN: (&str, &str) = ("admin@example.test", "admin-password");
const EMPLOYEE: &str = "employee@example.test";
const BOOKKEEPER: (&str, &str) = ("books@example.test", "books-password");
const PASSWORD: &str = "correct horse";

async fn id_of(server: &TestServer, email: &str) -> String {
    sqlx::query_scalar("SELECT id::text FROM users WHERE lower(email) = lower($1)")
        .bind(email)
        .fetch_one(&server.pool)
        .await
        .unwrap_or_else(|_| panic!("{email} exists"))
}

async fn signed_in(server: &TestServer, email: &str, password: &str) -> String {
    let (status, cookie, body) = server.login(email, password).await;
    assert_eq!(status, StatusCode::OK, "{email} should sign in: {body}");
    cookie.expect("a successful login sets a cookie")
}

/// An administrator, signed in, holding nothing but the role.
async fn admin(server: &TestServer) -> String {
    server.add_admin(ADMIN.0, ADMIN.1).await;
    signed_in(server, ADMIN.0, ADMIN.1).await
}

/// Another account of role employee with a password, as an administrator
/// would create it.
async fn employee_account(server: &TestServer, admin: &str, email: &str, password: &str) -> String {
    let (status, _, body) = server
        .post_with_cookie("/api/v1/users", Some(admin), json!({ "email": email, "password": password }))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["id"].as_str().unwrap().to_string()
}

async fn set_finance(server: &TestServer, cookie: &str, user: &str, finance: bool) -> (StatusCode, Value) {
    let (status, _, body) = server
        .put_with_cookie(&format!("/api/v1/users/{user}/finance"), Some(cookie), json!({ "finance": finance }))
        .await;
    (status, body)
}

async fn audit(server: &TestServer, admin: &str, action: &str) -> Vec<Value> {
    let (status, body) = server.get_with_cookie(&format!("/api/v1/audit?action={action}"), Some(admin)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body.as_array().expect("the log answers a list").clone()
}

async fn holds(server: &TestServer, email: &str) -> bool {
    sqlx::query_scalar("SELECT finance FROM users WHERE lower(email) = lower($1)")
        .bind(email)
        .fetch_one(&server.pool)
        .await
        .unwrap()
}

/// The privacy manifest as a signed-in person reads it.
async fn manifest(server: &TestServer, cookie: &str) -> Value {
    let (status, body) = server.get_with_cookie("/api/v1/privacy", Some(cookie)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

/// Every route that reads or writes somebody else's money, with a body each
/// write would accept: a refusal has to come from the privilege, not from a
/// malformed request answered before it.
fn money_routes(person: &str) -> Vec<(&'static str, String, Option<Value>)> {
    let range = "from=2026-10-01&to=2026-10-31";
    vec![
        ("GET", format!("/api/v1/users/{person}/pay-terms"), None),
        (
            "POST",
            format!("/api/v1/users/{person}/pay-terms"),
            Some(json!({ "effective_from": "2026-01-01", "basis": "hourly", "rate": "20", "currency": "USD" })),
        ),
        ("GET", format!("/api/v1/users/{person}/accruals?{range}"), None),
        ("GET", format!("/api/v1/users/{person}/piece-rates"), None),
        (
            "POST",
            format!("/api/v1/users/{person}/piece-rates"),
            Some(json!({ "unit": "page", "effective_from": "2026-01-01", "rate": "5", "currency": "USD" })),
        ),
        ("GET", format!("/api/v1/users/{person}/piece-work?{range}"), None),
        (
            "POST",
            format!("/api/v1/users/{person}/piece-work"),
            Some(json!({ "date": "2026-10-06", "unit": "page", "quantity": "3" })),
        ),
        ("GET", format!("/api/v1/users/{person}/adjustments?{range}"), None),
        (
            "POST",
            format!("/api/v1/users/{person}/adjustments"),
            Some(json!({ "date": "2026-10-06", "kind": "bonus", "amount": "10", "currency": "USD", "note": "Release" })),
        ),
        ("GET", "/api/v1/pay-periods/schedule".to_string(), None),
        (
            "PUT",
            "/api/v1/pay-periods/schedule".to_string(),
            Some(json!({ "kind": "month", "from": "2026-01-01" })),
        ),
        ("GET", format!("/api/v1/pay-periods?{range}"), None),
        (
            "POST",
            "/api/v1/pay-periods/close".to_string(),
            Some(json!({ "starts_on": "2026-01-01", "ends_on": "2026-01-31" })),
        ),
        ("GET", "/api/v1/finance/people".to_string(), None),
        ("GET", format!("/api/v1/finance/overview?{range}"), None),
        ("GET", "/api/v1/finance/currencies".to_string(), None),
        (
            "PUT",
            "/api/v1/finance/currencies/USDT".to_string(),
            Some(json!({ "name": "Tether", "places": 2 })),
        ),
        ("DELETE", "/api/v1/finance/currencies/USDT".to_string(), None),
        ("PUT", "/api/v1/finance/base-currency".to_string(), Some(json!({ "currency": "USD" }))),
        ("GET", "/api/v1/finance/rates".to_string(), None),
        (
            "POST",
            "/api/v1/finance/rates".to_string(),
            Some(json!({ "currency": "EUR", "quote": "USD", "rate": "1.25", "effective_from": "2026-10-01" })),
        ),
        (
            "POST",
            "/api/v1/finance/pay-terms".to_string(),
            Some(json!({ "people": [person], "effective_from": "2026-02-01", "change": { "percent": "5" } })),
        ),
        (
            "POST",
            "/api/v1/finance/adjustments".to_string(),
            Some(json!({ "people": [person], "date": "2026-10-07", "kind": "bonus", "amount": "10", "currency": "USD", "note": "Release" })),
        ),
    ]
}

async fn send(server: &TestServer, method: &str, path: &str, cookie: &str, body: Option<Value>) -> (StatusCode, Value) {
    match method {
        "GET" => server.get_with_cookie(path, Some(cookie)).await,
        "POST" => {
            let (status, _, body) = server.post_with_cookie(path, Some(cookie), body.unwrap_or(Value::Null)).await;
            (status, body)
        }
        "PUT" => {
            let (status, _, body) = server.put_with_cookie(path, Some(cookie), body.unwrap_or(Value::Null)).await;
            (status, body)
        }
        "DELETE" => {
            let (status, _, body) = server.delete_with_cookie(path, Some(cookie)).await;
            (status, body)
        }
        other => unreachable!("no {other} among the money routes"),
    }
}

#[tokio::test]
async fn an_administrator_without_the_privilege_reaches_no_money_and_still_reads_the_log() {
    let Some(server) = TestServer::start().await else { return };
    let admin = admin(&server).await;
    let employee = id_of(&server, EMPLOYEE).await;

    for (method, path, body) in money_routes(&employee) {
        let (status, answer) = send(&server, method, &path, &admin, body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}: the role is not the privilege: {answer}");
        assert_eq!(answer["error"], "not allowed", "{method} {path}");
    }
    assert_eq!(server.count("pay_terms").await, 0, "nothing was written through a refusal");
    assert_eq!(server.count("pay_period_closes").await, 0);

    // A holder reads the employee's pay; the administrator learns that it
    // happened, from the log they still read - and not what it said.
    let bookkeeper = employee_account(&server, &admin, BOOKKEEPER.0, BOOKKEEPER.1).await;
    server.grant_finance(BOOKKEEPER.0).await;
    let books = signed_in(&server, BOOKKEEPER.0, BOOKKEEPER.1).await;
    let (status, _, body) = server
        .post_with_cookie(
            &format!("/api/v1/users/{employee}/pay-terms"),
            Some(&books),
            json!({ "effective_from": "2026-01-01", "basis": "hourly", "rate": "31.75", "currency": "USD" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, _) = server.get_with_cookie(&format!("/api/v1/users/{employee}/pay-terms"), Some(&books)).await;
    assert_eq!(status, StatusCode::OK);

    let viewed = audit(&server, &admin, "pay_terms.viewed").await;
    assert_eq!(viewed.len(), 1, "{viewed:?}");
    assert_eq!(viewed[0]["actor_id"], bookkeeper.as_str());
    assert_eq!(viewed[0]["target_id"], employee.as_str());
    let log = serde_json::to_string(&audit(&server, &admin, "pay_terms.recorded").await).unwrap();
    assert!(!log.contains("31.75"), "the log names no rate: {log}");
}

#[tokio::test]
async fn an_employee_holding_it_keeps_everybody_s_pay_and_sees_nobody_s_days() {
    let Some(server) = TestServer::start().await else { return };
    let admin = admin(&server).await;
    let employee = id_of(&server, EMPLOYEE).await;
    let bookkeeper = employee_account(&server, &admin, BOOKKEEPER.0, BOOKKEEPER.1).await;
    server.grant_finance(BOOKKEEPER.0).await;
    let books = signed_in(&server, BOOKKEEPER.0, BOOKKEEPER.1).await;

    // Every money route answers her - none with the refusal the
    // administrator met. Some answers are other refusals of the input (no
    // rate for the unit yet, a period not ended): what matters is that the
    // privilege let her through to them.
    for (method, path, body) in money_routes(&employee) {
        let (status, answer) = send(&server, method, &path, &books, body).await;
        assert_ne!(status, StatusCode::FORBIDDEN, "{method} {path}: {answer}");
        assert!(!status.is_server_error(), "{method} {path}: {answer}");
    }
    let (status, terms) = server.get_with_cookie(&format!("/api/v1/users/{employee}/pay-terms"), Some(&books)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(terms["versions"][1]["rate"], "20.00", "her write went in: {terms}");
    assert_eq!(terms["versions"][0]["rate"], "21.00", "and so did the raise made for several: {terms}");
    assert_eq!(terms["versions"][0]["recorded_by"]["id"], bookkeeper.as_str(), "and is recorded as hers");

    // Her people: everybody, the deactivated too, and who holds the privilege.
    let (status, _, body) = server
        .patch_with_cookie(&format!("/api/v1/users/{employee}"), Some(&admin), json!({ "active": false }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (status, people) = server.get_with_cookie("/api/v1/finance/people", Some(&books)).await;
    assert_eq!(status, StatusCode::OK, "{people}");
    let people = people.as_array().unwrap();
    assert_eq!(people.len(), 3, "the administrator, the employee and herself: {people:?}");
    let find = |id: &str| people.iter().find(|person| person["id"] == id).unwrap_or_else(|| panic!("{id} is listed"));
    assert_eq!(find(&employee)["active"], false, "a leaver is still paid for their last month");
    assert_eq!(find(&bookkeeper)["finance"], true);
    for person in people {
        assert!(
            person.get("last_seen_at").is_none() && person.get("agents").is_none(),
            "nothing of the days: {person}"
        );
    }

    // The privilege is the money and nothing else: the days are a manager's
    // or an administrator's, and the team is not hers to manage.
    for path in [
        "/api/v1/team/days?from=2026-10-01&to=2026-10-31".to_string(),
        format!("/api/v1/users/{employee}/days?from=2026-10-01&to=2026-10-31"),
        "/api/v1/users".to_string(),
        "/api/v1/audit".to_string(),
    ] {
        let (status, body) = server.get_with_cookie(&path, Some(&books)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {body}");
    }
}

#[tokio::test]
async fn a_manager_holding_it_reads_the_pay_beyond_their_department() {
    let Some(server) = TestServer::start().await else { return };
    let admin = admin(&server).await;
    let employee = id_of(&server, EMPLOYEE).await;
    let lead = employee_account(&server, &admin, "lead@example.test", PASSWORD).await;
    let (status, _, body) = server
        .patch_with_cookie(&format!("/api/v1/users/{lead}"), Some(&admin), json!({ "role": "manager" }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let manager = signed_in(&server, "lead@example.test", PASSWORD).await;
    let path = format!("/api/v1/users/{employee}/pay-terms");

    // The employee is in no department of theirs: no days, and - without the
    // privilege - no money.
    let (status, _) = server.get_with_cookie(&path, Some(&manager)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // With it, the money of the whole installation; the days stay where the
    // departments put them.
    server.grant_finance("lead@example.test").await;
    let (status, body) = server.get_with_cookie(&path, Some(&manager)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, _) = server
        .get_with_cookie(&format!("/api/v1/users/{employee}/days?from=2026-10-01&to=2026-10-31"), Some(&manager))
        .await;
    // Answered as for anybody outside their departments: not found, so ids
    // cannot be probed - and the privilege changes nothing of it.
    assert_eq!(status, StatusCode::NOT_FOUND, "the privilege widens the money, not the days");
}

#[tokio::test]
async fn holders_hand_it_on_and_an_administrator_only_starts_it() {
    let Some(server) = TestServer::start().await else { return };
    let admin = admin(&server).await;
    let admin_id = id_of(&server, ADMIN.0).await;
    let employee = id_of(&server, EMPLOYEE).await;
    let bookkeeper = employee_account(&server, &admin, BOOKKEEPER.0, BOOKKEEPER.1).await;
    let books = signed_in(&server, BOOKKEEPER.0, BOOKKEEPER.1).await;

    // Nobody holds it: an employee may not start it, an administrator may.
    let (status, body) = set_finance(&server, &books, &bookkeeper, true).await;
    assert_eq!((status, body["error"].as_str()), (StatusCode::FORBIDDEN, Some("not allowed")));
    let (status, body) = set_finance(&server, &admin, &bookkeeper, true).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert!(holds(&server, BOOKKEEPER.0).await);

    // Now somebody does, and the administrator's way in is shut - for
    // themselves too, the one case the rule is there for.
    let (status, body) = set_finance(&server, &admin, &admin_id, true).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"], "access to pay is given by the people who hold it");
    assert!(!holds(&server, ADMIN.0).await);

    // The holder gives it on, and takes it back.
    let (status, body) = set_finance(&server, &books, &admin_id, true).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (status, _) = server.get_with_cookie(&format!("/api/v1/users/{employee}/pay-terms"), Some(&admin)).await;
    assert_eq!(status, StatusCode::OK, "given, it works on the next request without a new sign-in");
    let (status, body) = set_finance(&server, &books, &admin_id, false).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (status, _) = server.get_with_cookie(&format!("/api/v1/users/{employee}/pay-terms"), Some(&admin)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "withdrawn, the same session loses it at once");

    // Asking for what already stands changes nothing and records nothing.
    let before = audit(&server, &admin, "finance.granted").await.len();
    let (status, _) = set_finance(&server, &books, &bookkeeper, true).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(audit(&server, &admin, "finance.granted").await.len(), before);

    // The log: who gave it to whom, and which time an administrator did it
    // because nobody held it.
    let granted = audit(&server, &admin, "finance.granted").await;
    assert_eq!(granted.len(), 2, "{granted:?}");
    let (to_admin, to_books) = (&granted[0], &granted[1]);
    assert_eq!(
        (to_admin["actor_id"].as_str(), to_admin["target_id"].as_str()),
        (Some(bookkeeper.as_str()), Some(admin_id.as_str()))
    );
    assert_eq!(to_admin["details"]["recovery"], false);
    assert_eq!(
        (to_books["actor_id"].as_str(), to_books["target_id"].as_str()),
        (Some(admin_id.as_str()), Some(bookkeeper.as_str()))
    );
    assert_eq!(to_books["details"]["recovery"], true);
    assert_eq!(to_books["target_label"], BOOKKEEPER.0);
    let withdrawn = audit(&server, &admin, "finance.withdrawn").await;
    assert_eq!(withdrawn.len(), 1, "{withdrawn:?}");
    assert_eq!(withdrawn[0]["target_id"], admin_id.as_str());

    // Nobody without it may hand it on, even to someone who holds it.
    let employee_cookie = {
        server.set_password(EMPLOYEE, PASSWORD).await;
        signed_in(&server, EMPLOYEE, PASSWORD).await
    };
    let (status, _) = set_finance(&server, &employee_cookie, &employee, true).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = set_finance(&server, &employee_cookie, &bookkeeper, false).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(holds(&server, BOOKKEEPER.0).await);

    let (status, _) = set_finance(&server, &books, "00000000-0000-0000-0000-000000000000", true).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_money_is_never_left_to_nobody_but_a_leaver_is_never_kept() {
    let Some(server) = TestServer::start().await else { return };
    let admin = admin(&server).await;
    let employee = id_of(&server, EMPLOYEE).await;
    let bookkeeper = employee_account(&server, &admin, BOOKKEEPER.0, BOOKKEEPER.1).await;
    server.grant_finance(BOOKKEEPER.0).await;
    let books = signed_in(&server, BOOKKEEPER.0, BOOKKEEPER.1).await;

    // The last holder cannot give it up.
    let (status, body) = set_finance(&server, &books, &bookkeeper, false).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "this is the only person with access to pay; give it to someone else first");
    assert!(holds(&server, BOOKKEEPER.0).await);

    // It is not given to an account that cannot sign in.
    let (status, _, _) = server
        .patch_with_cookie(&format!("/api/v1/users/{employee}"), Some(&admin), json!({ "active": false }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = set_finance(&server, &books, &employee, true).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "that account is deactivated");

    // But the last holder leaving is never refused: access ends the day
    // somebody goes. Nobody active holds it then, and the administrator's
    // way in opens.
    let (status, _, body) = server
        .patch_with_cookie(&format!("/api/v1/users/{bookkeeper}"), Some(&admin), json!({ "active": false }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let admin_id = id_of(&server, ADMIN.0).await;
    let (status, body) = set_finance(&server, &admin, &admin_id, true).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    // And may tidy the leaver's flag, so a return does not bring it back by
    // itself: withdrawing it from somebody inactive strands nobody.
    let (status, body) = set_finance(&server, &admin, &bookkeeper, false).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert!(!holds(&server, BOOKKEEPER.0).await);
}

#[tokio::test]
async fn the_people_hear_who_reads_their_pay() {
    let Some(server) = TestServer::start().await else { return };
    let admin = admin(&server).await;

    // Nobody yet: said as an empty list, not left out.
    let body = manifest(&server, &admin).await;
    assert_eq!(body["pay_visible_to"], json!([]), "{body}");

    let bookkeeper = employee_account(&server, &admin, BOOKKEEPER.0, BOOKKEEPER.1).await;
    let (status, _, _) = server
        .patch_with_cookie(&format!("/api/v1/users/{bookkeeper}"), Some(&admin), json!({ "display_name": "Ana Lindqvist" }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    server.grant_finance(BOOKKEEPER.0).await;
    server.grant_finance(ADMIN.0).await;
    let (status, _, _) = server
        .patch_with_cookie(
            &format!("/api/v1/users/{}", id_of(&server, ADMIN.0).await),
            Some(&admin),
            json!({ "display_name": "Sam Whitfield" }),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let body = manifest(&server, &admin).await;
    assert_eq!(body["pay_visible_to"], json!(["Ana Lindqvist", "Sam Whitfield, an administrator"]), "{body}");
    let terms = body["stored"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["what"] == "pay terms")
        .expect("the pay terms are named");
    assert!(
        terms["detail"]
            .as_str()
            .unwrap()
            .contains("not by an administrator or the manager of your department"),
        "{terms}"
    );

    // The agent's copy says the same, so kasl can show it where the employee
    // already is.
    let (status, body) = server.get_with_header("/api/v1/privacy/agent", Some(&format!("Bearer {}", server.token))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["pay_visible_to"].as_array().map(Vec::len), Some(2), "{body}");

    // A holder who has left reads nothing, so is not named.
    let (status, _, _) = server
        .patch_with_cookie(&format!("/api/v1/users/{bookkeeper}"), Some(&admin), json!({ "active": false }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let body = manifest(&server, &admin).await;
    assert_eq!(body["pay_visible_to"], json!(["Sam Whitfield, an administrator"]), "{body}");
}

#[tokio::test]
async fn whoever_signs_in_is_told_whether_they_hold_it() {
    let Some(server) = TestServer::start().await else { return };
    let admin = admin(&server).await;
    let (status, me) = server.get_with_cookie("/api/v1/auth/me", Some(&admin)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!((me["role"].as_str(), me["finance"].as_bool()), (Some("admin"), Some(false)), "{me}");

    server.grant_finance(ADMIN.0).await;
    let (_, me) = server.get_with_cookie("/api/v1/auth/me", Some(&admin)).await;
    assert_eq!(me["finance"], true, "{me}");

    // And the administrators' list of people says who holds it.
    let (status, users) = server.get_with_cookie("/api/v1/users", Some(&admin)).await;
    assert_eq!(status, StatusCode::OK);
    let rows = users.as_array().unwrap();
    let flag = |email: &str| rows.iter().find(|row| row["email"] == email).map(|row| row["finance"].clone());
    assert_eq!(flag(ADMIN.0), Some(json!(true)));
    assert_eq!(flag(EMPLOYEE), Some(json!(false)));
}

/// The migration that brought the privilege, against an installation that
/// already had people.
const FINANCE_MIGRATION: i64 = 20261208000001;

#[tokio::test]
async fn the_upgrade_changes_nobody_s_access_and_says_where_it_came_from() {
    let Some(db) = TestDb::create_before(FINANCE_MIGRATION).await else { return };
    for (email, role, active) in [
        ("boss@example.test", "admin", true),
        ("gone@example.test", "admin", false),
        ("lead@example.test", "manager", true),
        ("staff@example.test", "employee", true),
    ] {
        sqlx::query("INSERT INTO users (email, display_name, role, active) VALUES ($1, $1, $2::user_role, $3)")
            .bind(email)
            .bind(role)
            .bind(active)
            .execute(&db.pool)
            .await
            .expect("a pre-0.36 account");
    }

    db.upgrade().await;

    let holders: Vec<String> = sqlx::query_scalar("SELECT email FROM users WHERE finance ORDER BY email")
        .fetch_all(&db.pool)
        .await
        .unwrap();
    assert_eq!(
        holders,
        ["boss@example.test"],
        "who could read the money before reads it after: the active administrators, and only them"
    );

    let entries: Vec<(Option<uuid::Uuid>, String, Option<String>, Value)> =
        sqlx::query_as("SELECT actor_id, action, target_label, details FROM audit_log ORDER BY id")
            .fetch_all(&db.pool)
            .await
            .unwrap();
    assert_eq!(entries.len(), 1, "{entries:?}");
    let (actor, action, label, details) = &entries[0];
    assert!(actor.is_none(), "the server acted on its own");
    assert_eq!(action, "finance.granted");
    assert_eq!(label.as_deref(), Some("boss@example.test"));
    assert!(details["reason"].as_str().unwrap().contains("administrator"), "{details}");

    db.drop().await;
}

/// What one person was told about who reads their pay, oldest first, as
/// (title, body, whether it is about them).
async fn told(server: &TestServer, cookie: &str) -> Vec<(String, String, bool)> {
    let (status, inbox) = server.get_with_cookie("/api/v1/me/notifications", Some(cookie)).await;
    assert_eq!(status, StatusCode::OK, "{inbox}");
    let mut notices: Vec<(String, String, bool)> = inbox["notifications"]
        .as_array()
        .expect("the inbox lists notices")
        .iter()
        .filter(|notice| notice["kind"] == "pay_access.changed")
        .map(|notice| {
            (
                notice["title"].as_str().unwrap().to_string(),
                notice["body"].as_str().unwrap().to_string(),
                notice["pay_access"]["yours"].as_bool().unwrap(),
            )
        })
        .collect();
    notices.reverse();
    notices
}

#[tokio::test]
async fn everybody_is_told_when_the_readers_of_their_pay_change() {
    let Some(server) = TestServer::start().await else { return };
    let admin = admin(&server).await;
    let bookkeeper = employee_account(&server, &admin, BOOKKEEPER.0, BOOKKEEPER.1).await;
    let books = signed_in(&server, BOOKKEEPER.0, BOOKKEEPER.1).await;
    server.set_password(EMPLOYEE, PASSWORD).await;
    let employee = signed_in(&server, EMPLOYEE, PASSWORD).await;
    let admin_id = id_of(&server, ADMIN.0).await;

    // Given by the administrator: the employee reads a name, the bookkeeper
    // reads that it is theirs.
    let (status, body) = set_finance(&server, &admin, &bookkeeper, true).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (title, words, yours) = told(&server, &employee).await.remove(0);
    assert_eq!((title.as_str(), yours), ("books can now read your pay", false));
    assert!(words.ends_with("Who can now: books."), "{words}");
    let (title, _, yours) = told(&server, &books).await.remove(0);
    assert_eq!((title.as_str(), yours), ("You can now read and record everybody's pay", true));

    // Asking for what stands already tells nobody; neither does a change to
    // the account that leaves the list as it was.
    let (status, _) = set_finance(&server, &books, &bookkeeper, true).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, _) = server
        .patch_with_cookie(&format!("/api/v1/users/{bookkeeper}"), Some(&admin), json!({ "display_name": "Ana Lindqvist" }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(told(&server, &employee).await.len(), 1);

    // Handed on and taken back.
    for finance in [true, false] {
        let (status, body) = set_finance(&server, &books, &admin_id, finance).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    }
    let notices = told(&server, &employee).await;
    assert_eq!(notices.len(), 3, "{notices:?}");
    assert!(
        notices[1].1.contains("Ana Lindqvist; admin@example.test, an administrator"),
        "both holders, each with what they are: {notices:?}"
    );
    assert_eq!(notices[2].0, "admin@example.test can no longer read your pay");
    assert_eq!(notices[2].1, "Who still can: Ana Lindqvist.");

    // A holder who leaves stops reading it, and one brought back starts
    // again: the switch on the account tells as the route does.
    for (active, title) in [
        (false, "Ana Lindqvist can no longer read your pay"),
        (true, "Ana Lindqvist can now read your pay"),
    ] {
        let (status, _, body) = server
            .patch_with_cookie(&format!("/api/v1/users/{bookkeeper}"), Some(&admin), json!({ "active": active }))
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        assert_eq!(told(&server, &employee).await.last().unwrap().0, title);
    }
    assert_eq!(told(&server, &employee).await[3].1, "Nobody else here can, until somebody is given access.");

    // And so does a seed in the environment that activates the account.
    server.execute("UPDATE users SET active = false WHERE email = 'books@example.test'").await;
    server.add_agent(BOOKKEEPER.0, "books-laptop-token-0123456789").await;
    let notices = told(&server, &employee).await;
    assert_eq!(notices.len(), 6, "{notices:?}");
    assert_eq!(notices[5].0, "Ana Lindqvist can now read your pay");

    // A machine is told in the same words.
    let (status, queue) = server
        .get_with_header("/api/v1/agent/notifications", Some(&format!("Bearer {}", server.token)))
        .await;
    assert_eq!(status, StatusCode::OK, "{queue}");
    assert!(
        queue["notifications"]
            .as_array()
            .unwrap()
            .iter()
            .any(|notice| notice["kind"] == "pay_access.changed" && notice["title"] == "books can now read your pay"),
        "{queue}"
    );
}

#[tokio::test]
async fn the_ui_is_told_whether_the_access_is_theirs_to_give() {
    let Some(server) = TestServer::start().await else { return };
    let admin = admin(&server).await;
    let bookkeeper = employee_account(&server, &admin, BOOKKEEPER.0, BOOKKEEPER.1).await;
    let books = signed_in(&server, BOOKKEEPER.0, BOOKKEEPER.1).await;
    let may_give = async |cookie: &str| {
        let (status, me) = server.get_with_cookie("/api/v1/auth/me", Some(cookie)).await;
        assert_eq!(status, StatusCode::OK, "{me}");
        (me["finance"].as_bool().unwrap(), me["may_give_finance"].as_bool().unwrap())
    };

    assert_eq!(may_give(&admin).await, (false, true), "nobody holds it: an administrator starts it");
    assert_eq!(may_give(&books).await, (false, false));
    let (status, _) = set_finance(&server, &admin, &bookkeeper, true).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(may_give(&admin).await, (false, false), "somebody does, and it is theirs to give");
    assert_eq!(may_give(&books).await, (true, true));
}
