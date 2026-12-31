//! What `/api/v1` promises, held to it.
//!
//! Agents and scripts update when their owners decide to, so a path keeps its
//! meaning for as long as anybody calls it: a field may be added to an answer,
//! and nothing may be taken out of one or change its type (ADR 0043). A
//! promise like that is broken by accident, by a renamed field in a struct
//! nobody thought of as public. So every route is asked here, over the demo's
//! data, and three things are compared with what is written down:
//!
//! * the reference page `every-endpoint.md` lists exactly the routes there are,
//!   and who may call each is what the server does;
//! * the shape of every answer is the recorded one, `tests/fixtures/api-v1.json`;
//! * a new field is recorded on purpose: `KASL_BLESS=1` adds to the file what
//!   is new, and never takes anything out of it.

mod support;

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
};

use axum::http::{HeaderMap, StatusCode, header};
use kasl_server::{
    demo,
    time::{Date, Days, Moment},
    webhooks::{Destination, Webhooks},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use support::{TestDb, TestServer};
use uuid::Uuid;

const PAGE: &str = "docs/src/content/docs/reference/every-endpoint.md";
const SHAPES: &str = "tests/fixtures/api-v1.json";

fn path_to(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(file)
}

fn read(file: &str) -> String {
    fs::read_to_string(path_to(file)).unwrap_or_else(|error| panic!("{file}: {error}"))
}

/// Every `METHOD /api/v1/...` the router is built with, read out of its source.
fn routes() -> BTreeSet<String> {
    let source = read("src/app.rs");
    let start = source.find("let api_v1 = Router::new()").expect("the router of the API");
    let end = start + source[start..].find("\n\n    //").or(source[start..].find(";\n")).expect("its end");
    let mut found = BTreeSet::new();
    for route in source[start..end].split(".route(").skip(1) {
        let path = route.split('"').nth(1).expect("a route begins with its path");
        for method in ["get", "post", "put", "patch", "delete"] {
            let handler = &route[route.find(',').expect("and goes on with a handler")..];
            if handler.contains(&format!(" {method}(")) || handler.contains(&format!(".{method}(")) {
                found.insert(format!("{} /api/v1{path}", method.to_uppercase()));
            }
        }
    }
    found
}

/// Who a route is asked as. The order is the order they ask in.
const CALLERS: [&str; 6] = ["nobody", "agent", "employee", "manager", "bookkeeper", "admin"];

/// The page's words for who may call a route, and the callers that means.
///
/// The bookkeeper is an employee given access to pay, and the administrator
/// has not been: the two privileges are apart (ADR 0033).
const WHO: [(&str, &[&str]); 7] = [
    ("anybody", &["nobody", "agent", "employee", "manager", "bookkeeper", "admin"]),
    ("an agent", &["agent"]),
    ("signed in", &["employee", "manager", "bookkeeper", "admin"]),
    ("a manager", &["manager", "admin"]),
    ("an administrator", &["admin"]),
    ("access to pay", &["bookkeeper"]),
    ("an administrator or access to pay", &["bookkeeper", "admin"]),
];

/// One route and a request to it that a caller who may make it can make.
struct Call {
    route: String,
    at: String,
    body: Option<Value>,
}

fn call(route: &str, fill: &[(&str, &str)], query: &str, body: Option<Value>) -> Call {
    let mut at = route.split_once(' ').expect("a method and a path").1.to_string();
    for (name, value) in fill {
        at = at.replace(&format!("{{{name}}}"), value);
    }
    assert!(!at.contains('{'), "nothing to put into {at}");
    if !query.is_empty() {
        at = format!("{at}?{query}");
    }
    Call {
        route: route.to_string(),
        at,
        body,
    }
}

const NEW_PASSWORD: &str = "a longer fixture password";

/// The demo, with an agent of the employee's and everybody's session.
struct Stage {
    server: TestServer,
    sessions: BTreeMap<&'static str, String>,
}

impl Stage {
    async fn set() -> Option<Self> {
        let Some(db) = TestDb::create().await else {
            eprintln!("skipped: DATABASE_URL is not set");
            return None;
        };
        demo::seed(&db.pool, Moment::now()).await.expect("the demo is seeded");
        // Somewhere for the test message to go.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, axum::Router::new().fallback(|| async { "ok" })).await });
        let destination = Destination::parse("KASL_WEBHOOK_TEAM", &format!("slack http://{address}/services/T0/B0/SECRET")).unwrap();
        let server = TestServer::wrap(db).with_webhooks(Webhooks::new(vec![destination], None));
        kasl_server::alerts::sweep(&server.pool, Moment::now(), server.webhooks())
            .await
            .expect("the alerts are swept");
        server.add_agent("tomas.verhoeven@example.com", "contract-agent-token").await;

        let mut stage = Self {
            server,
            sessions: BTreeMap::new(),
        };
        stage.sign_in(demo::PASSWORD).await;
        Some(stage)
    }

    async fn sign_in(&mut self, password: &str) {
        for (caller, email) in [
            ("employee", "tomas.verhoeven@example.com"),
            ("manager", "priya.raman@example.com"),
            ("bookkeeper", "ana.lindqvist@example.com"),
            ("admin", "sam.whitfield@example.com"),
        ] {
            let (status, cookie, body) = self.server.login(email, password).await;
            assert_eq!(status, StatusCode::OK, "{email}: {body}");
            self.sessions.insert(caller, cookie.unwrap());
        }
    }

    async fn ask(&self, caller: &str, call: &Call) -> (StatusCode, HeaderMap, Vec<u8>) {
        let method = call.route.split(' ').next().unwrap();
        let who = match caller {
            "nobody" => None,
            "agent" => Some((header::AUTHORIZATION, "Bearer contract-agent-token")),
            session => Some((header::COOKIE, self.sessions[session].split(';').next().unwrap())),
        };
        self.server.ask(method, &call.at, who, call.body.as_ref()).await
    }

    async fn json(&self, caller: &str, at: &str) -> Value {
        let (status, _, body) = self.ask(caller, &call(&format!("GET {at}"), &[], "", None)).await;
        assert_eq!(status, StatusCode::OK, "{at}");
        serde_json::from_slice(&body).unwrap()
    }
}

/// A request to every route, the reads before the changes, and what ends a
/// session last.
async fn calls(stage: &Stage) -> Vec<Call> {
    let today = Moment::now().date();
    let day = |back: i64| (today - Days(back)).to_string();
    let range = format!("from={}&to={today}", today - Days(45));
    let month = format!("month={}", &today.to_string()[..7]);
    let year = format!("year={}", &today.to_string()[..4]);

    let queue = stage.json("manager", "/api/v1/team/reports").await;
    let report = |index: usize, field: &str| queue["reports"][index][field].as_str().expect("the demo has reports waiting").to_string();
    let (approved, returned, person) = (report(0, "id"), report(1, "id"), report(0, "user_id"));
    let alerts = stage.json("manager", "/api/v1/alerts").await;
    let alert = alerts["alerts"][0]["id"].as_str().expect("the demo has alerts").to_string();
    let periods = stage.json("bookkeeper", &format!("/api/v1/pay-periods?{range}")).await;
    let next = &periods["next_to_close"];
    // The one this person is in: moved elsewhere, they would be out of their
    // manager's sight for the second look.
    let department: Uuid = sqlx::query_scalar("SELECT department_id FROM users WHERE id = $1::uuid")
        .bind(&person)
        .fetch_one(&stage.server.pool)
        .await
        .unwrap();
    let hers = |name: &'static str| [("id", person.as_str()), ("name", name)];
    let hers = hers("team");

    // What the demo leaves empty for the employee: pay by the piece, a bonus in
    // a currency with no rate, a change of hours.
    let tomas: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE email LIKE 'tomas%'")
        .fetch_one(&stage.server.pool)
        .await
        .unwrap();
    let his = tomas.to_string();
    let his = [("id", his.as_str()), ("code", "CREDITS")];
    for (caller, route, body) in [
        ("bookkeeper", "PUT /api/v1/finance/currencies/{code}", json!({"name": "Credits", "places": 2})),
        (
            "bookkeeper",
            "POST /api/v1/users/{id}/piece-rates",
            json!({"unit": "page", "effective_from": next["starts_on"], "rate": "3", "currency": "EUR", "note": "Contract"}),
        ),
        (
            "bookkeeper",
            "POST /api/v1/users/{id}/piece-work",
            json!({"date": day(0), "unit": "page", "quantity": "2", "note": "Contract"}),
        ),
        (
            "bookkeeper",
            "POST /api/v1/users/{id}/adjustments",
            json!({"date": day(0), "kind": "bonus", "amount": "5", "currency": "CREDITS", "note": "Contract"}),
        ),
        (
            "admin",
            "POST /api/v1/users/{id}/employment",
            json!({"effective_from": next["starts_on"], "work_rate": 0.8, "note": "Contract"}),
        ),
    ] {
        let (status, _, answer) = stage.ask(caller, &call(route, &his, "", Some(body))).await;
        assert!(status.is_success(), "{route}: {}", String::from_utf8_lossy(&answer));
    }

    // What is made only to be undone.
    let pool = &stage.server.pool;
    let made: Uuid = sqlx::query_scalar("INSERT INTO departments (name) VALUES ('Contract') RETURNING id")
        .fetch_one(pool)
        .await
        .unwrap();
    let agent: Uuid = sqlx::query_scalar("SELECT id FROM agents WHERE user_id = $1::uuid LIMIT 1")
        .bind(&person)
        .fetch_one(pool)
        .await
        .unwrap();
    let note: Uuid = sqlx::query_scalar("SELECT n.id FROM day_notes n JOIN users u ON u.id = n.author_id WHERE u.email LIKE 'priya%' LIMIT 1")
        .fetch_one(pool)
        .await
        .unwrap();
    let (status, _, token) = stage
        .ask(
            "admin",
            &call("POST /api/v1/read-tokens", &[], "", Some(json!({"name": "contract", "scope": "hours"}))),
        )
        .await;
    assert!(status.is_success());
    let token: Value = serde_json::from_slice(&token).unwrap();
    let token = token["id"].as_str().unwrap().to_string();

    let upload = json!({
        "date": day(1), "started_at": format!("{}T09:00:00+00:00", day(1)), "ended_at": format!("{}T17:00:00+00:00", day(1)),
        "pauses": [{"started_at": format!("{}T12:00:00+00:00", day(1)), "ended_at": format!("{}T12:30:00+00:00", day(1))}],
        "tasks": [{"agent_task_id": 900_001, "recorded_at": Moment::now().to_string(), "name": "Contract", "completeness": 50}],
    });
    let money = json!({"date": day(3), "kind": "bonus", "amount": "10", "currency": "EUR", "note": "Contract"});
    let get = |route: &str, query: &str| call(&format!("GET {route}"), &hers, query, None);
    let send = |route: &str, body: Value| call(route, &hers, "", Some(body));
    let at = |route: &str, id: &str, body: Option<Value>| call(route, &[("id", id), ("code", "POINTS"), ("date", &day(1))], "", body);

    vec![
        get("/api/v1/demo/accounts", ""),
        get("/api/v1/auth/me", ""),
        get("/api/v1/me/days", &range),
        get("/api/v1/me/notifications", ""),
        get("/api/v1/me/export.xlsx", &range),
        get("/api/v1/me/export/summary.csv", &range),
        get("/api/v1/me/export/days.csv", &range),
        get("/api/v1/me/timesheet", &month),
        get("/api/v1/me/timesheet.xlsx", &month),
        get("/api/v1/me/pay-terms", ""),
        get("/api/v1/me/employment", ""),
        get("/api/v1/me/accruals", &range),
        get("/api/v1/me/earnings", ""),
        get("/api/v1/me/earnings/months", ""),
        get("/api/v1/me/piece-rates", ""),
        get("/api/v1/me/piece-work", &range),
        get("/api/v1/me/adjustments", &range),
        get("/api/v1/team/days", &range),
        get("/api/v1/team/export.xlsx", &range),
        get("/api/v1/team/export/summary.csv", &range),
        get("/api/v1/team/export/days.csv", &range),
        get("/api/v1/team/timesheet", &month),
        get("/api/v1/team/timesheet.xlsx", &month),
        get("/api/v1/team/live", ""),
        get("/api/v1/team/heatmap", &month),
        get("/api/v1/team/signals", ""),
        get("/api/v1/team/reports", ""),
        get("/api/v1/alerts", ""),
        get("/api/v1/webhooks", ""),
        get("/api/v1/users", ""),
        get("/api/v1/users/{id}/days", &range),
        get("/api/v1/users/{id}/trend", ""),
        get("/api/v1/users/{id}/agents", ""),
        get("/api/v1/users/{id}/employment", ""),
        get("/api/v1/users/{id}/pay-terms", ""),
        get("/api/v1/users/{id}/accruals", &range),
        get("/api/v1/users/{id}/piece-rates", ""),
        get("/api/v1/users/{id}/piece-work", &range),
        get("/api/v1/users/{id}/adjustments", &range),
        get("/api/v1/reports/approval", ""),
        get("/api/v1/read-tokens", ""),
        get("/api/v1/departments", ""),
        get("/api/v1/calendar", &year),
        get("/api/v1/finance/people", ""),
        get("/api/v1/finance/overview", &range),
        get("/api/v1/finance/currencies", ""),
        get("/api/v1/finance/rates", ""),
        get("/api/v1/pay-periods", &range),
        get("/api/v1/pay-periods/schedule", ""),
        at("GET /api/v1/pay-periods/{id}", "1", None),
        get("/api/v1/audit", ""),
        get("/api/v1/privacy", ""),
        get("/api/v1/privacy/agent", ""),
        get("/api/v1/agent/whoami", ""),
        get("/api/v1/agent/calendar", &year),
        get("/api/v1/agent/notifications", ""),
        send("POST /api/v1/agent/heartbeat", json!({"state": "working", "at": Moment::now().to_string()})),
        send("POST /api/v1/agent/notifications/ack", json!({"through": 1})),
        send("POST /api/v1/agent/notifications/read", json!({"through": 1})),
        send("POST /api/v1/days", upload.clone()),
        send(
            "POST /api/v1/days/batch",
            json!({"days": [upload, {"date": day(4), "started_at": "2026-01-01T09:00:00Z", "ended_at": "2026-01-01T08:00:00Z", "pauses": [], "tasks": []}]}),
        ),
        send("POST /api/v1/agent/reports", json!({"date": day(1)})),
        send("POST /api/v1/me/reports", json!({"date": day(1)})),
        at("DELETE /api/v1/days/{date}", "", None),
        send("POST /api/v1/me/notifications/read", json!({"through": 1})),
        send("PUT /api/v1/me/take-home", json!({"percent": "70"})),
        at("POST /api/v1/alerts/{id}/acknowledge", &alert, None),
        send(
            "PUT /api/v1/alerts/thresholds",
            json!({"alert_silence_hours": 12, "alert_overwork_factor": 1.5, "alert_open_day_hours": 16}),
        ),
        send("POST /api/v1/webhooks/{name}/test", json!({})),
        send("POST /api/v1/users/{id}/notes", json!({"date": day(2), "text": "Contract"})),
        at("DELETE /api/v1/notes/{id}", &note.to_string(), None),
        send("POST /api/v1/reports/approve", json!({"ids": [approved]})),
        at("POST /api/v1/reports/{id}/return", &returned, Some(json!({"reason": "Contract"}))),
        send("PUT /api/v1/reports/approval", json!({"enabled": true})),
        send("POST /api/v1/users", json!({"email": "contract@example.com", "display_name": "Contract"})),
        send("PATCH /api/v1/users/{id}", json!({"display_name": "Aiko Tanaka"})),
        send("POST /api/v1/users/{id}/agents", json!({"name": "contract"})),
        at("DELETE /api/v1/agents/{id}", &agent.to_string(), None),
        send("PUT /api/v1/users/{id}/department", json!({"department_id": department})),
        send("POST /api/v1/users/{id}/employment", json!({"effective_from": day(5), "work_rate": 0.5})),
        send("POST /api/v1/read-tokens", json!({"name": "another", "scope": "hours"})),
        at("DELETE /api/v1/read-tokens/{id}", &token, None),
        send("POST /api/v1/departments", json!({"name": "Another"})),
        at("PATCH /api/v1/departments/{id}", &made.to_string(), Some(json!({"name": "Contracts"}))),
        at("DELETE /api/v1/departments/{id}", &made.to_string(), None),
        call(
            "PUT /api/v1/calendar",
            &[],
            &year,
            Some(json!({"days": [{"date": format!("{}-01-01", &day(0)[..4]), "kind": "holiday", "note": "New Year"}]})),
        ),
        send("PUT /api/v1/calendar/standard-hours", json!({"standard_hours": 8})),
        send("PUT /api/v1/privacy", json!({"level": "coarse"})),
        send(
            "POST /api/v1/users/{id}/pay-terms",
            json!({"effective_from": day(0), "basis": "hourly", "rate": "20", "currency": "EUR"}),
        ),
        send(
            "POST /api/v1/users/{id}/piece-rates",
            json!({"unit": "contract", "effective_from": day(5), "rate": "3", "currency": "EUR"}),
        ),
        send(
            "POST /api/v1/users/{id}/piece-work",
            json!({"date": day(3), "unit": "contract", "quantity": "2"}),
        ),
        send("POST /api/v1/users/{id}/adjustments", money.clone()),
        send(
            "POST /api/v1/finance/adjustments",
            json!({"people": [person], "date": day(3), "kind": "bonus", "amount": "11", "currency": "EUR", "note": "Contract"}),
        ),
        send(
            "POST /api/v1/finance/pay-terms",
            json!({"people": [person], "effective_from": day(0), "change": {"percent": "5"}, "dry_run": true}),
        ),
        send("PUT /api/v1/finance/base-currency", json!({"currency": "EUR"})),
        send(
            "POST /api/v1/finance/rates",
            json!({"currency": "EUR", "quote": "USD", "rate": "1.1", "effective_from": day(5)}),
        ),
        at("PUT /api/v1/finance/currencies/{code}", "", Some(json!({"name": "Contract", "places": 2}))),
        at("DELETE /api/v1/finance/currencies/{code}", "", None),
        send("PUT /api/v1/pay-periods/schedule", json!({"kind": "half_month", "from": "2026-11-01"})),
        send(
            "POST /api/v1/pay-periods/close",
            json!({"starts_on": next["starts_on"], "ends_on": next["ends_on"]}),
        ),
        at("POST /api/v1/pay-periods/{id}/reopen", "3", Some(json!({"reason": "Contract"}))),
        send("PUT /api/v1/users/{id}/finance", json!({"finance": false})),
        send("POST /api/v1/auth/password", json!({"current": demo::PASSWORD, "new": NEW_PASSWORD})),
        send(
            "POST /api/v1/auth/login",
            json!({"email": "tomas.verhoeven@example.com", "password": NEW_PASSWORD}),
        ),
        send("POST /api/v1/auth/logout-everywhere", json!({})),
        send("POST /api/v1/auth/logout", json!({})),
    ]
}

/// What one route answers with: `days[].ended_at` is a `moment`.
///
/// Whether a field may be empty is not recorded: it depends on the day the
/// demo is seeded, and a test that fails on some Mondays is not a promise.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Shape {
    status: u16,
    kind: String,
    fields: BTreeMap<String, String>,
}

impl Shape {
    /// Takes in one more answer: what is empty in one is filled in another.
    fn see(&mut self, status: StatusCode, headers: &HeaderMap, body: &[u8]) {
        let kind = headers.get(header::CONTENT_TYPE).map_or("nothing", |kind| kind.to_str().unwrap());
        let fields = &mut self.fields;
        if kind == "application/json" {
            walk("", &serde_json::from_slice(body).expect("what says it is JSON is"), fields);
        } else if kind.starts_with("text/csv") {
            let text = std::str::from_utf8(body).unwrap().trim_start_matches('\u{feff}');
            fields.insert("columns".to_string(), text.lines().next().unwrap().to_string());
        } else {
            assert!(kind == "nothing" || !body.is_empty(), "{kind} with nothing in it");
        }
        if self.status == 0 {
            (self.status, self.kind) = (status.as_u16(), kind.to_string());
        }
    }

    /// What this answer has done to the recorded one: broken it, or added to it.
    fn against(&self, recorded: &Self, optional: &BTreeSet<String>) -> (Vec<String>, Vec<String>) {
        let (mut broken, mut added) = (Vec::new(), Vec::new());
        if (self.status, &self.kind) != (recorded.status, &recorded.kind) {
            broken.push(format!("answers {} {}, not {} {}", self.status, self.kind, recorded.status, recorded.kind));
        }
        for (field, kind) in &self.fields {
            match recorded.fields.get(field) {
                Some(known) if known == kind || known == EMPTY || kind == EMPTY => {}
                Some(known) if field == "columns" && kind.starts_with(&format!("{known},")) => added.push(format!("columns after {known}")),
                Some(known) => broken.push(format!("`{field}` is {kind}, not {known}")),
                // What was always empty has been filled for the first time: the
                // demo's doing, not the server's.
                None if !recorded.fields.contains_key(parent(field)) => {}
                None if optional.contains(name(field)) => {}
                None => added.push(format!("`{field}`, {kind}")),
            }
        }
        for field in recorded.fields.keys() {
            let there_to_be_seen = self.fields.get(parent(field)).is_some_and(|kind| kind == "object" || kind == "list");
            let missing = !self.fields.contains_key(field) && !field.is_empty() && !field.ends_with("[]");
            if missing && there_to_be_seen && !optional.contains(name(field)) {
                broken.push(format!("`{field}` is gone"));
            }
        }
        (broken, added)
    }
}

/// A field no answer has had anything in.
const EMPTY: &str = "empty";

/// `days[].pauses[].ended_at` hangs on `days[].pauses[]`, and that on
/// `days[].pauses`.
fn parent(field: &str) -> &str {
    match field.strip_suffix("[]") {
        Some(list) => list,
        None => field.rsplit_once('.').map_or("", |(parent, _)| parent),
    }
}

fn name(field: &str) -> &str {
    field.rsplit('.').next().unwrap().trim_end_matches("[]")
}

fn walk(at: &str, value: &Value, fields: &mut BTreeMap<String, String>) {
    let kind = match value {
        Value::Null => EMPTY,
        Value::Bool(_) => "yes or no",
        Value::Number(number) if number.is_f64() => "number",
        Value::Number(_) => "integer",
        Value::String(text) if text.parse::<Date>().is_ok() => "date",
        Value::String(text) if text.ends_with('Z') && text.parse::<Moment>().is_ok() => "moment",
        Value::String(text) if text.len() == 36 && text.parse::<Uuid>().is_ok() => "id",
        Value::String(_) => "text",
        Value::Array(_) => "list",
        Value::Object(_) => "object",
    };
    let known = fields.entry(at.to_string()).or_insert_with(|| kind.to_string());
    if known == EMPTY {
        *known = kind.to_string();
    } else if kind != EMPTY && known != kind {
        // Words that happen to look like a date in one row and not in the next.
        assert!(
            ["date", "moment", "id", "text"].contains(&kind) && known != "object",
            "`{at}` is both {known} and {kind}"
        );
        *known = "text".to_string();
    }
    match value {
        Value::Array(items) => items.iter().for_each(|item| walk(&format!("{at}[]"), item, fields)),
        // Whatever an action had to say for itself: the log's reader is a person.
        Value::Object(_) if at == "[].details" => {}
        Value::Object(object) => {
            for (key, value) in object {
                // A key that is a value - a currency, a date - stands for all of them.
                let is_a_name = key.starts_with(|first: char| first.is_ascii_lowercase());
                let key = if is_a_name { key } else { "*" };
                walk(&if at.is_empty() { key.to_string() } else { format!("{at}.{key}") }, value, fields);
            }
        }
        _ => {}
    }
}

/// The fields an answer leaves out when there is nothing in them, by the
/// attribute that says so.
fn optional() -> BTreeSet<String> {
    fn within(folder: PathBuf, found: &mut BTreeSet<String>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                within(path, found);
                continue;
            }
            let source = fs::read_to_string(path).unwrap();
            for rest in source.split("skip_serializing_if").skip(1) {
                let field = rest.split("pub ").nth(1).and_then(|field| field.split(':').next());
                found.insert(field.expect("the attribute stands on a public field").to_string());
            }
        }
    }
    let mut found = BTreeSet::new();
    within(path_to("src"), &mut found);
    found
}

/// The page's rows: the route, and who may call it.
fn page() -> BTreeMap<String, String> {
    read(PAGE)
        .lines()
        .filter_map(|line| line.strip_prefix("| `"))
        .filter(|row| row.split('`').next().is_some_and(|route| route.contains(" /api/")))
        .map(|row| {
            let mut cells = row.split(" | ");
            let route = cells.next().unwrap().trim_end_matches('`').to_string();
            let who = cells.next().expect("who may call it").to_string();
            assert!(cells.next().is_some_and(|what| what.len() > 10), "{route}: say what it does");
            (route, who)
        })
        .collect()
}

#[test]
fn the_page_lists_the_routes_there_are() {
    let (routes, page): (_, BTreeSet<String>) = (routes(), page().into_keys().collect());
    assert!(routes.len() > 90, "the reading of src/app.rs has gone blind: {} routes", routes.len());
    let missing: Vec<_> = routes.difference(&page).collect();
    let gone: Vec<_> = page.difference(&routes).collect();
    assert!(
        missing.is_empty() && gone.is_empty(),
        "{PAGE}\n  does not list {missing:#?}\n  lists what is not there {gone:#?}"
    );
}

#[tokio::test]
async fn every_route_answers_whom_and_how_it_is_written() {
    let Some(mut stage) = Stage::set().await else { return };
    let calls = calls(&stage).await;
    let asked: BTreeSet<String> = calls.iter().map(|call| call.route.clone()).collect();
    assert_eq!(asked, routes(), "every route is asked here, and only those");

    let mut seen: BTreeMap<&str, (Vec<&str>, Shape)> = BTreeMap::new();
    for call in &calls {
        if call.route.ends_with("/auth/password") {
            // Once more over the reads: what was empty before the changes is
            // filled by them.
            for read in calls.iter().filter(|call| call.route.starts_with("GET ")) {
                for caller in seen[read.route.as_str()].0.clone() {
                    let (status, headers, body) = stage.ask(caller, read).await;
                    assert!(status.is_success(), "{} to {caller} the second time: {status}", read.route);
                    seen.get_mut(read.route.as_str()).unwrap().1.see(status, &headers, &body);
                }
            }
        }
        if call.route.ends_with("/auth/logout") {
            // The one before it ended every session.
            stage.sign_in(NEW_PASSWORD).await;
        }
        let (let_in, shape) = seen.entry(&call.route).or_default();
        for caller in CALLERS {
            let (status, headers, body) = stage.ask(caller, call).await;
            if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
                continue;
            }
            let_in.push(caller);
            if status.is_success() {
                shape.see(status, &headers, &body);
            } else if shape.status == 0 {
                println!("{} to {caller}: {status} {}", call.route, String::from_utf8_lossy(&body));
            }
        }
    }

    let recorded: BTreeMap<String, Shape> = serde_json::from_str(&read(SHAPES)).expect("the recorded shapes");
    let (page, optional) = (page(), optional());
    let mut record = recorded.clone();
    let (mut broken, mut added) = (Vec::new(), Vec::new());
    for (route, (let_in, shape)) in seen {
        let written = page.get(route).map_or("", String::as_str);
        let words = |callers: &[&str]| WHO.iter().find(|(_, those)| *those == callers).map(|(words, _)| *words);
        if words(&let_in) != Some(written) {
            let should_be = words(&let_in).unwrap_or("nothing the page has a word for");
            broken.push(format!("{route}\n    the page says `{written}`, the server lets in {let_in:?}: {should_be}"));
        }
        if shape.status == 0 {
            broken.push(format!("{route}\n    nobody was given an answer to look at"));
            continue;
        }
        let known = record.entry(route.to_string()).or_insert_with(|| {
            added.push(format!("{route}\n    is new"));
            shape.clone()
        });
        let (bad, new) = shape.against(known, &optional);
        broken.extend(bad.into_iter().map(|what| format!("{route}\n    {what}")));
        added.extend(new.into_iter().map(|what| format!("{route}\n    {what}")));
        for (field, kind) in shape.fields {
            let known = known.fields.entry(field.clone()).or_insert_with(|| kind.clone());
            if known == EMPTY || (field == "columns" && kind.starts_with(&format!("{known},"))) {
                *known = kind;
            }
        }
    }

    assert!(broken.is_empty(), "the promise of /api/v1 is broken (ADR 0043):\n  {}", broken.join("\n  "));
    if std::env::var_os("KASL_BLESS").is_some() {
        fs::write(path_to(SHAPES), serde_json::to_string_pretty(&record).unwrap() + "\n").unwrap();
        return;
    }
    assert!(
        added.is_empty(),
        "not in {SHAPES} yet; a field once answered stays for good, so look at its name, and then KASL_BLESS=1:\n  {}",
        added.join("\n  ")
    );
    let unasked: Vec<_> = recorded.keys().filter(|route| !asked.contains(*route)).collect();
    assert!(unasked.is_empty(), "recorded, and no longer a route: {unasked:?}");
}
