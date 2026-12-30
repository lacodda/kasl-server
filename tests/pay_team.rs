//! The team's pay at once, through the real router and a real database
//! (ADR 0034): everybody's terms and totals in one read, and one change made
//! for several people - all of them or none, and never twice.

mod support;

use axum::http::StatusCode;
use serde_json::{Value, json};
use support::TestServer;

const BOOKS: (&str, &str) = ("books@example.test", "books-password");
const ADMIN: (&str, &str) = ("admin@example.test", "admin-password");
const PASSWORD: &str = "correct horse";

async fn post(server: &TestServer, cookie: &str, path: &str, body: Value) -> (StatusCode, Value) {
    let (status, _, body) = server.post_with_cookie(path, Some(cookie), body).await;
    (status, body)
}

async fn signed_in(server: &TestServer, email: &str, password: &str) -> String {
    let (status, cookie, body) = server.login(email, password).await;
    assert_eq!(status, StatusCode::OK, "{email} should sign in: {body}");
    cookie.expect("a successful login sets a cookie")
}

/// A team to pay: an administrator who only runs the installation, a
/// bookkeeper who only keeps the pay, the employee the fixtures report days
/// for, and two more.
struct Team {
    admin: String,
    books: String,
    employee: String,
    nora: String,
    omar: String,
}

impl Team {
    async fn of(server: &TestServer) -> Self {
        server.add_admin(ADMIN.0, ADMIN.1).await;
        let admin = signed_in(server, ADMIN.0, ADMIN.1).await;
        let mut ids = Vec::new();
        for (email, password) in [BOOKS, ("nora@example.test", PASSWORD), ("omar@example.test", PASSWORD)] {
            let (status, body) = post(server, &admin, "/api/v1/users", json!({ "email": email, "password": password })).await;
            assert_eq!(status, StatusCode::CREATED, "{body}");
            ids.push(body["id"].as_str().unwrap().to_string());
        }
        server.grant_finance(BOOKS.0).await;
        let employee = sqlx::query_scalar("SELECT id::text FROM users WHERE email = 'employee@example.test'")
            .fetch_one(&server.pool)
            .await
            .expect("the seeded employee exists");
        Self {
            books: signed_in(server, BOOKS.0, BOOKS.1).await,
            admin,
            employee,
            nora: ids[1].clone(),
            omar: ids[2].clone(),
        }
    }

    async fn terms(&self, server: &TestServer, person: &str, version: Value) {
        let (status, body) = post(server, &self.books, &format!("/api/v1/users/{person}/pay-terms"), version).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }

    async fn history(&self, server: &TestServer, person: &str) -> Value {
        let (status, body) = server.get_with_cookie(&format!("/api/v1/users/{person}/pay-terms"), Some(&self.books)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    async fn audit(&self, server: &TestServer, action: &str) -> Vec<Value> {
        let (status, body) = server.get_with_cookie(&format!("/api/v1/audit?action={action}"), Some(&self.admin)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body.as_array().expect("the log answers a list").clone()
    }
}

fn terms(from: &str, basis: &str, rate: &str, currency: &str) -> Value {
    json!({ "effective_from": from, "basis": basis, "rate": rate, "currency": currency })
}

/// A finished eight-hour day.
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

/// The details of audit entries as text. Apart from the ids and the times,
/// whose digits can spell any amount.
fn details(entries: &[Value]) -> String {
    entries.iter().map(|entry| entry["details"].to_string()).collect::<Vec<_>>().join("\n")
}

fn row<'a>(answer: &'a Value, person: &str) -> &'a Value {
    let key = if answer["people"][0]["user_id"].is_string() { "user_id" } else { "id" };
    answer["people"]
        .as_array()
        .expect("the answer lists people")
        .iter()
        .find(|row| row[key] == person)
        .unwrap_or_else(|| panic!("{person} is not in {answer}"))
}

#[tokio::test]
async fn the_overview_is_what_each_persons_own_page_says() {
    let Some(server) = TestServer::start().await else { return };
    let team = Team::of(&server).await;
    team.terms(&server, &team.employee, terms("2026-01-01", "hourly", "10", "EUR")).await;
    team.terms(&server, &team.employee, terms("2099-01-01", "hourly", "12", "EUR")).await;
    team.terms(&server, &team.employee, terms("2099-06-01", "hourly", "15", "EUR")).await;
    team.terms(&server, &team.nora, terms("2026-01-01", "monthly", "3000", "EUR")).await;
    let (status, body) = server.post_day(&server.token, day("2026-10-05")).await;
    assert!(status.is_success(), "{body}");
    for (person, kind, amount, currency) in [
        (&team.employee, "bonus", "50", "EUR"),
        (&team.nora, "bonus", "200", "EUR"),
        (&team.nora, "deduction", "500", "JPY"),
    ] {
        let entry = json!({ "date": "2026-10-20", "kind": kind, "amount": amount, "currency": currency, "note": "October" });
        let (status, body) = post(&server, &team.books, &format!("/api/v1/users/{person}/adjustments"), entry).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    // A leaver is still on the list: their last month is paid.
    let (status, _, _) = server
        .patch_with_cookie(&format!("/api/v1/users/{}", team.omar), Some(&team.admin), json!({ "active": false }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let path = "/api/v1/finance/overview?from=2026-10-01&to=2026-10-31";
    let (status, _) = server.get_with_cookie(path, Some(&team.admin)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "the role is not the privilege");
    let (status, overview) = server.get_with_cookie(path, Some(&team.books)).await;
    assert_eq!(status, StatusCode::OK, "{overview}");
    assert_eq!(overview["people"].as_array().unwrap().len(), 5, "{overview}");

    let employee = row(&overview, &team.employee);
    assert_eq!(employee["terms"]["rate"], "10.00", "{employee}");
    assert_eq!(
        employee["next_terms"]["effective_from"], "2099-01-01",
        "the nearest of the two waiting: {employee}"
    );
    assert_eq!(employee["totals"][0]["amount"], "130.00", "eight hours at ten, and the bonus");
    let omar = row(&overview, &team.omar);
    assert_eq!((&omar["active"], &omar["terms"], &omar["totals"]), (&json!(false), &Value::Null, &json!([])));

    // Each person's total is their own page's, and the team's is their sum.
    for person in [&team.employee, &team.nora] {
        let (_, own) = server
            .get_with_cookie(&format!("/api/v1/users/{person}/accruals?from=2026-10-01&to=2026-10-31"), Some(&team.books))
            .await;
        assert_eq!(row(&overview, person)["totals"], own["totals"]);
        assert_eq!(row(&overview, person)["not_accrued"], own["not_accrued"]);
    }
    let totals: Vec<(&str, &str)> = overview["totals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|total| (total["currency"].as_str().unwrap(), total["amount"].as_str().unwrap()))
        .collect();
    assert_eq!(totals, [("EUR", "330.00"), ("JPY", "-500")], "currencies are never added together");

    // One entry for the read, with the range and without a figure - not two
    // for every person on the list.
    let viewed = team.audit(&server, "pay_overview.viewed").await;
    assert_eq!(viewed.len(), 1, "{viewed:?}");
    assert_eq!(viewed[0]["details"], json!({ "from": "2026-10-01", "to": "2026-10-31", "people": 5 }));
    assert_eq!(team.audit(&server, "pay_terms.viewed").await.len(), 0);

    server.close().await;
}

#[tokio::test]
async fn a_closed_period_reads_the_same_in_the_overview() {
    let Some(server) = TestServer::start().await else { return };
    let team = Team::of(&server).await;
    team.terms(&server, &team.employee, terms("2026-01-01", "hourly", "10", "EUR")).await;
    let (status, body) = server.post_day(&server.token, day("2026-10-05")).await;
    assert!(status.is_success(), "{body}");
    let (status, _, body) = server
        .put_with_cookie(
            "/api/v1/pay-periods/schedule",
            Some(&team.books),
            json!({ "kind": "month", "from": "2026-10-01" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, closed) = post(
        &server,
        &team.books,
        "/api/v1/pay-periods/close",
        json!({ "starts_on": "2026-10-01", "ends_on": "2026-10-31" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{closed}");
    assert_eq!(closed["totals"]["frozen"][0]["amount"], "80.00", "the close adds everybody up: {closed}");

    // A late day moves what the period would come to now, and not the close.
    let (status, _) = server.post_day(&server.token, day("2026-10-06")).await;
    assert!(status.is_success());
    let (_, overview) = server
        .get_with_cookie("/api/v1/finance/overview?from=2026-10-01&to=2026-10-31", Some(&team.books))
        .await;
    assert_eq!(overview["totals"][0]["amount"], "80.00", "{overview}");
    let (_, detail) = server
        .get_with_cookie(&format!("/api/v1/pay-periods/{}", closed["id"]), Some(&team.books))
        .await;
    assert_eq!(detail["totals"]["frozen"][0]["amount"], "80.00");
    assert_eq!(detail["totals"]["now"][0]["amount"], "160.00", "{detail}");

    server.close().await;
}

#[tokio::test]
async fn a_raise_reaches_all_of_them_or_none() {
    let Some(server) = TestServer::start().await else { return };
    let team = Team::of(&server).await;
    let mut salaried = terms("2026-01-01", "monthly", "3000", "EUR");
    salaried["overtime"] = json!({ "rest_days": "2" });
    team.terms(&server, &team.nora, salaried).await;
    team.terms(&server, &team.employee, terms("2026-01-01", "hourly", "25.50", "USD")).await;
    team.terms(&server, &team.employee, terms("2099-03-01", "hourly", "40", "USD")).await;

    let raise = |people: Value, dry_run: bool| json!({ "people": people, "effective_from": "2099-01-01", "change": { "percent": "3" }, "note": "Annual review", "dry_run": dry_run });
    let everybody = json!([team.nora, team.employee, team.omar]);

    // The preview says what each would come to, and who it does not fit.
    let (status, preview) = post(&server, &team.books, "/api/v1/finance/pay-terms", raise(everybody.clone(), true)).await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["recorded"], false);
    let nora = row(&preview, &team.nora);
    assert_eq!(
        (&nora["before"]["rate"], &nora["after"]["rate"]),
        (&json!("3000.00"), &json!("3090.00")),
        "{nora}"
    );
    assert_eq!(nora["after"]["overtime"]["rest_days"], "2", "the rules come along");
    let employee = row(&preview, &team.employee);
    assert_eq!(employee["after"]["rate"], "26.27", "rounded to a cent: {employee}");
    assert_eq!(employee["until"], "2099-03-01", "a later version takes over, and the preview says when");
    let omar = row(&preview, &team.omar);
    assert_eq!((&omar["after"], &omar["misfit"]), (&Value::Null, &json!("no_terms")));

    // Sent with him in it, nothing is recorded for anybody.
    let (status, refusal) = post(&server, &team.books, "/api/v1/finance/pay-terms", raise(everybody, false)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{refusal}");
    let words = refusal["error"].as_str().unwrap();
    assert!(words.contains("does not fit 1 of 3") && words.contains("omar"), "{words}");
    assert_eq!(team.history(&server, &team.nora).await["versions"].as_array().unwrap().len(), 1);

    // Without him, a version each.
    let two = json!([team.nora, team.employee]);
    let (status, done) = post(&server, &team.books, "/api/v1/finance/pay-terms", raise(two.clone(), false)).await;
    assert_eq!(status, StatusCode::CREATED, "{done}");
    assert_eq!(done["recorded"], true);
    let history = team.history(&server, &team.nora).await;
    let version = &history["versions"][0];
    assert_eq!(version["id"], row(&done, &team.nora)["version"]);
    assert_eq!(
        (&version["rate"], &version["note"], &version["state"]),
        (&json!("3090.00"), &json!("Annual review"), &json!("upcoming"))
    );
    assert_eq!(version["recorded_by"]["name"], "books");

    // Sent again, it does not raise the raise.
    let (status, again) = post(&server, &team.books, "/api/v1/finance/pay-terms", raise(two, false)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{again}");
    assert!(again["error"].as_str().unwrap().contains("already has terms starting on that date"), "{again}");
    assert_eq!(team.history(&server, &team.nora).await["versions"].as_array().unwrap().len(), 2);

    // Each of them is told once: of the version they already had, of the
    // raise, and of nothing for the change refused or only previewed.
    let told: i64 = sqlx::query_scalar("SELECT count(*) FROM notifications WHERE kind = 'pay_terms.recorded' AND user_id::text = $1")
        .bind(&team.nora)
        .fetch_one(&server.pool)
        .await
        .unwrap();
    assert_eq!(told, 2);

    // The log: an entry per person, with neither the rate nor the percent.
    let recorded = team.audit(&server, "pay_terms.recorded").await;
    let bulk: Vec<Value> = recorded.into_iter().filter(|entry| entry["details"]["people"] == 2).collect();
    assert_eq!(bulk.len(), 2, "{bulk:?}");
    let log = details(&bulk);
    assert!(!log.contains("3090") && !log.contains("26.27") && !log.contains("percent"), "{log}");

    server.close().await;
}

#[tokio::test]
async fn an_amount_and_the_same_terms_are_the_other_two_changes() {
    let Some(server) = TestServer::start().await else { return };
    let team = Team::of(&server).await;
    team.terms(&server, &team.nora, terms("2026-01-01", "monthly", "3000", "EUR")).await;
    team.terms(&server, &team.employee, terms("2026-01-01", "hourly", "25", "EUR")).await;
    let send = |body: Value| post(&server, &team.books, "/api/v1/finance/pay-terms", body);

    // A hundred a month is not a hundred an hour.
    let hundred = json!({ "amount": { "add": "100", "currency": "EUR", "basis": "monthly" } });
    let (status, preview) = send(json!({
        "people": [team.nora, team.employee], "effective_from": "2099-01-01", "change": hundred, "dry_run": true
    }))
    .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(row(&preview, &team.nora)["after"]["rate"], "3100.00");
    assert_eq!(row(&preview, &team.employee)["misfit"], "other_terms");

    // The same terms for people who had different ones, or none.
    let same = json!({ "terms": { "basis": "hourly", "rate": "30", "currency": "EUR", "overtime": { "rest_days": "1.5" } } });
    let (status, done) = send(json!({ "people": [team.employee, team.omar], "effective_from": "2099-01-01", "change": same })).await;
    assert_eq!(status, StatusCode::CREATED, "{done}");
    let omar = team.history(&server, &team.omar).await;
    assert_eq!(
        (&omar["versions"][0]["rate"], &omar["versions"][0]["overtime"]["rest_days"]),
        (&json!("30.00"), &json!("1.5"))
    );

    for (change, why) in [
        (json!({ "percent": 5 }), "a JSON number would pass through a float"),
        (json!({ "percent": "0" }), "nothing changes"),
        (json!({ "amount": { "add": "100" } }), "an amount of what"),
        (
            json!({ "terms": { "basis": "hourly", "rate": "30", "currency": "EUR", "note": "x" } }),
            "an unknown field",
        ),
    ] {
        let (status, body) = send(json!({ "people": [team.nora], "effective_from": "2099-01-01", "change": change })).await;
        assert!(status.is_client_error(), "{why}: {status} {body}");
    }
    let (status, _) = send(json!({ "people": [], "effective_from": "2099-01-01", "change": { "percent": "5" } })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let nobody = "00000000-0000-0000-0000-000000000000";
    let (status, _) = send(json!({ "people": [team.nora, nobody], "effective_from": "2099-01-01", "change": { "percent": "5" } })).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(team.history(&server, &team.nora).await["versions"].as_array().unwrap().len(), 1);

    server.close().await;
}

#[tokio::test]
async fn a_bonus_for_several_is_an_entry_each_and_never_twice() {
    let Some(server) = TestServer::start().await else { return };
    let team = Team::of(&server).await;
    let bonus =
        |people: Value, note: &str| json!({ "people": people, "date": "2026-10-20", "kind": "bonus", "amount": "150", "currency": "EUR", "note": note });
    let path = "/api/v1/finance/adjustments";

    let (status, _) = post(&server, &team.admin, path, bonus(json!([team.nora]), "Release")).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, done) = post(&server, &team.books, path, bonus(json!([team.nora, team.omar]), "Release")).await;
    assert_eq!(status, StatusCode::CREATED, "{done}");
    assert_eq!((&done["amount"], done["people"].as_array().unwrap().len()), (&json!("150.00"), 2));

    // Each reads it as their own, with the reason.
    let nora = signed_in(&server, "nora@example.test", PASSWORD).await;
    let (_, mine) = server
        .get_with_cookie("/api/v1/me/adjustments?from=2026-10-01&to=2026-10-31", Some(&nora))
        .await;
    assert_eq!(mine["entries"][0]["note"], "Release", "{mine}");
    assert_eq!(mine["entries"][0]["id"], row(&done, &team.nora)["entry"]);

    // The same request again pays nobody twice - not even the one new person
    // in it - and another reason is another bonus.
    let (status, refusal) = post(&server, &team.books, path, bonus(json!([team.nora, team.employee]), "Release")).await;
    assert_eq!(status, StatusCode::CONFLICT, "{refusal}");
    assert!(refusal["error"].as_str().unwrap().contains("nora already has it"), "{refusal}");
    assert_eq!(server.count("adjustments").await, 2);
    let (status, body) = post(&server, &team.books, path, bonus(json!([team.nora]), "On call")).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    // A reason is required, and a correction is one person's.
    let (status, _) = post(&server, &team.books, path, bonus(json!([team.nora]), "  ")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let mut correction = bonus(json!([team.nora]), "x");
    correction["corrects"] = row(&done, &team.nora)["entry"].clone();
    let (status, _) = post(&server, &team.books, path, correction).await;
    assert!(status.is_client_error(), "{status}");

    let recorded = team.audit(&server, "adjustment.recorded").await;
    assert_eq!(recorded.len(), 3, "{recorded:?}");
    assert!(!details(&recorded).contains("150"), "no amount in the log: {recorded:?}");

    server.close().await;
}

#[tokio::test]
async fn neither_reaches_into_a_closed_period() {
    let Some(server) = TestServer::start().await else { return };
    let team = Team::of(&server).await;
    team.terms(&server, &team.nora, terms("2026-01-01", "monthly", "3000", "EUR")).await;
    let (status, _, _) = server
        .put_with_cookie(
            "/api/v1/pay-periods/schedule",
            Some(&team.books),
            json!({ "kind": "month", "from": "2026-10-01" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = post(
        &server,
        &team.books,
        "/api/v1/pay-periods/close",
        json!({ "starts_on": "2026-10-01", "ends_on": "2026-10-31" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    // The preview refuses too: it must not promise what would be refused.
    let raise = json!({ "people": [team.nora], "effective_from": "2026-10-15", "change": { "percent": "5" }, "dry_run": true });
    let (status, body) = post(&server, &team.books, "/api/v1/finance/pay-terms", raise).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    let bonus = json!({ "people": [team.nora], "date": "2026-10-31", "kind": "bonus", "amount": "1", "currency": "EUR", "note": "Late" });
    let (status, body) = post(&server, &team.books, "/api/v1/finance/adjustments", bonus).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body["error"].as_str().unwrap().contains("closed through 2026-10-31"), "{body}");

    server.close().await;
}
