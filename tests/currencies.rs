//! Currencies and exchange rates through the real router and a real database
//! (ADR 0036).
//!
//! The arithmetic is unit-tested in `pay::rates` and the reading of a bank's
//! table in `pay::feed`. These hold what only the HTTP surface, the schema and
//! a server on the other end can: that a currency added here is written in
//! everywhere, that its places stay once it is, that totals are given in the
//! base beside their own, that a rate entered for a closed period moves no
//! money, and that a bank is asked for what is missing and for nothing else.

mod support;

use std::sync::{Arc, Mutex};

use axum::{
    Router,
    extract::{RawQuery, State},
    http::StatusCode,
    routing::get,
};
use chrono::NaiveDate;
use kasl_server::pay::feed::{self, Bank, Feed};
use serde_json::{Value, json};
use support::TestServer;

const ADMIN: (&str, &str) = ("admin@example.test", "admin-password");
const EMPLOYEE: (&str, &str) = ("employee@example.test", "employee-password");

/// Somebody who keeps the pay, signed in, and the id of the employee.
async fn bookkeeper_and_employee(server: &TestServer) -> (String, String) {
    server.add_admin(ADMIN.0, ADMIN.1).await;
    server.grant_finance(ADMIN.0).await;
    let (status, cookie, _) = server.login(ADMIN.0, ADMIN.1).await;
    assert_eq!(status, StatusCode::OK);
    let employee: String = sqlx::query_scalar("SELECT id::text FROM users WHERE lower(email) = lower($1)")
        .bind(EMPLOYEE.0)
        .fetch_one(&server.pool)
        .await
        .expect("the seeded employee exists");
    (cookie.expect("a successful login sets a cookie"), employee)
}

async fn put(server: &TestServer, cookie: &str, path: &str, body: Value) -> (StatusCode, Value) {
    let (status, _, body) = server.put_with_cookie(&format!("/api/v1/finance/{path}"), Some(cookie), body).await;
    (status, body)
}

async fn post(server: &TestServer, cookie: &str, path: &str, body: Value) -> (StatusCode, Value) {
    let (status, _, body) = server.post_with_cookie(&format!("/api/v1/{path}"), Some(cookie), body).await;
    (status, body)
}

async fn bonus(server: &TestServer, cookie: &str, user: &str, date: &str, amount: &str, currency: &str) {
    let (status, body) = post(
        server,
        cookie,
        &format!("users/{user}/adjustments"),
        json!({ "date": date, "kind": "bonus", "amount": amount, "currency": currency, "note": "Release" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

async fn accruals(server: &TestServer, cookie: &str, user: &str, from: &str, to: &str) -> Value {
    let (status, body) = server
        .get_with_cookie(&format!("/api/v1/users/{user}/accruals?from={from}&to={to}"), Some(cookie))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

#[tokio::test]
async fn a_currency_no_standard_lists_is_added_and_written_in() {
    let Some(server) = TestServer::start().await else { return };
    let (books, employee) = bookkeeper_and_employee(&server).await;
    let terms = json!({ "effective_from": "2026-01-01", "basis": "hourly", "rate": "20", "currency": "usdt" });

    let (status, body) = post(&server, &books, &format!("users/{employee}/pay-terms"), terms.clone()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    let (status, body) = put(&server, &books, "currencies/usdt", json!({ "name": "Tether", "places": 2 })).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["added"][0]["code"], "USDT");
    assert_eq!(body["added"][0]["in_use"], false);

    let (status, body) = post(&server, &books, &format!("users/{employee}/pay-terms"), terms).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    bonus(&server, &books, &employee, "2026-10-05", "150", "USDT").await;
    let read = accruals(&server, &books, &employee, "2026-10-05", "2026-10-05").await;
    assert_eq!(read["totals"][0]["currency"], "USDT");
    assert_eq!(read["totals"][0]["amount"], "150.00", "counted in the places it was given");

    // Written in now: its places stay, its name does not have to, and it
    // cannot be taken away.
    let (status, body) = put(&server, &books, "currencies/USDT", json!({ "name": "Tether", "places": 4 })).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    let (status, body) = put(&server, &books, "currencies/USDT", json!({ "name": "Tether USD", "places": 2 })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["added"][0]["name"], "Tether USD");
    assert_eq!(body["added"][0]["in_use"], true);
    let (status, _, body) = server.delete_with_cookie("/api/v1/finance/currencies/USDT", Some(&books)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    // One nothing is written in goes.
    let (status, body) = put(&server, &books, "currencies/PTS", json!({ "name": "Points", "places": 0 })).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, _, body) = server.delete_with_cookie("/api/v1/finance/currencies/PTS", Some(&books)).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (status, _, _) = server.delete_with_cookie("/api/v1/finance/currencies/PTS", Some(&books)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // What ISO knows is not anybody's to redefine.
    let (status, body) = put(&server, &books, "currencies/EUR", json!({ "name": "Mine", "places": 2 })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    server.close().await;
}

#[tokio::test]
async fn totals_are_given_in_the_base_currency_beside_their_own() {
    let Some(server) = TestServer::start().await else { return };
    let (books, employee) = bookkeeper_and_employee(&server).await;
    bonus(&server, &books, &employee, "2026-10-05", "100", "EUR").await;
    bonus(&server, &books, &employee, "2026-10-06", "100", "USD").await;
    bonus(&server, &books, &employee, "2026-10-20", "100", "USD").await;
    bonus(&server, &books, &employee, "2026-10-20", "500000", "PYG").await;

    let read = accruals(&server, &books, &employee, "2026-10-01", "2026-10-31").await;
    assert_eq!(read["in_base"], Value::Null, "no base is set");

    let (status, body) = put(&server, &books, "base-currency", json!({ "currency": "eur" })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["base"], "EUR");
    // Stated the way a bank states it: one euro in dollars.
    for (from, rate) in [("2026-10-01", "1.25"), ("2026-10-15", "1.6")] {
        let (status, body) = post(
            &server,
            &books,
            "finance/rates",
            json!({ "currency": "EUR", "quote": "USD", "rate": rate, "effective_from": from }),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }

    let read = accruals(&server, &books, &employee, "2026-10-01", "2026-10-31").await;
    assert_eq!(read["totals"].as_array().unwrap().len(), 3, "what is owed stays in its own currency");
    // 100 + 100 / 1.25 + 100 / 1.6
    assert_eq!(read["in_base"]["currency"], "EUR");
    assert_eq!(read["in_base"]["amount"], "242.50", "each date at its own rate");
    assert_eq!(
        read["in_base"]["without_rate"],
        json!([{ "currency": "PYG", "amount": "500000" }]),
        "said, not dropped"
    );

    let (status, overview) = server
        .get_with_cookie("/api/v1/finance/overview?from=2026-10-01&to=2026-10-31", Some(&books))
        .await;
    assert_eq!(status, StatusCode::OK, "{overview}");
    assert_eq!(overview["in_base"]["amount"], "242.50", "{overview}");

    let (status, rates) = server.get_with_cookie("/api/v1/finance/rates", Some(&books)).await;
    assert_eq!(status, StatusCode::OK, "{rates}");
    assert_eq!(rates["base"], "EUR");
    assert_eq!(rates["bank"], Value::Null, "nobody is asked unless the operator said so");
    let missing: Vec<&Value> = rates["in_force"].as_array().unwrap().iter().filter(|pair| pair["rate"].is_null()).collect();
    assert_eq!(missing.len(), 1, "{rates}");
    assert_eq!(missing[0]["currency"], "PYG", "the one still to enter");
    assert_eq!(rates["entered"].as_array().unwrap().len(), 2);

    // Unset, the answers are what they were.
    let (status, body) = put(&server, &books, "base-currency", json!({ "currency": null })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["base"], Value::Null);
    let (status, body) = put(&server, &books, "base-currency", json!({})).await;
    assert!(status.is_client_error(), "an empty body is not a way to lose the setting: {body}");
    server.close().await;
}

#[tokio::test]
async fn a_rate_entered_for_a_closed_period_moves_no_money() {
    let Some(server) = TestServer::start().await else { return };
    let (books, employee) = bookkeeper_and_employee(&server).await;
    bonus(&server, &books, &employee, "2026-10-05", "100", "USD").await;
    let (status, body) = put(&server, &books, "base-currency", json!({ "currency": "EUR" })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, _, body) = server
        .put_with_cookie("/api/v1/pay-periods/schedule", Some(&books), json!({ "kind": "month", "from": "2026-10-01" }))
        .await;
    assert!(status.is_success(), "{body}");
    let (status, closed) = post(
        &server,
        &books,
        "pay-periods/close",
        json!({ "starts_on": "2026-10-01", "ends_on": "2026-10-31" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{closed}");
    let id = closed["id"].as_i64().unwrap_or_else(|| panic!("a close has an id: {closed}"));

    let (status, body) = post(
        &server,
        &books,
        "finance/rates",
        json!({ "currency": "USD", "rate": "0.8", "effective_from": "2026-10-01", "note": "Settled with the bank" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let (status, detail) = server.get_with_cookie(&format!("/api/v1/pay-periods/{id}"), Some(&books)).await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    let person = &detail["people"][0];
    assert_eq!(person["changed"], false, "a rate changes the reading, not the money: {detail}");
    assert_eq!(person["frozen"]["totals"][0]["amount"], "100.00");
    assert_eq!(person["frozen"]["in_base"]["amount"], "80.00");
    assert_eq!(detail["totals"]["frozen_in_base"]["amount"], "80.00");

    let recorded: Value = server
        .scalar("SELECT details FROM audit_log WHERE action = 'exchange_rate.recorded' ORDER BY id DESC LIMIT 1")
        .await;
    assert_eq!(recorded["worth"], "0.8", "a rate is nobody's pay, so the log says it: {recorded}");
    server.close().await;
}

#[tokio::test]
async fn a_rate_is_checked_before_it_is_kept() {
    let Some(server) = TestServer::start().await else { return };
    let (books, _) = bookkeeper_and_employee(&server).await;
    let refused = [
        (
            json!({ "currency": "USD", "rate": "0.8", "effective_from": "2026-10-01" }),
            "no base to state it in",
        ),
        (
            json!({ "currency": "USD", "quote": "USD", "rate": "1", "effective_from": "2026-10-01" }),
            "itself",
        ),
        (
            json!({ "currency": "USD", "quote": "EUR", "rate": "0", "effective_from": "2026-10-01" }),
            "nothing",
        ),
        (
            json!({ "currency": "USD", "quote": "EUR", "rate": "-1", "effective_from": "2026-10-01" }),
            "less than nothing",
        ),
        (
            json!({ "currency": "USD", "quote": "EUR", "rate": 0.8, "effective_from": "2026-10-01" }),
            "a float",
        ),
        (
            json!({ "currency": "USDT", "quote": "EUR", "rate": "0.8", "effective_from": "2026-10-01" }),
            "a currency nobody added",
        ),
        (
            json!({ "currency": "HRK", "quote": "EUR", "rate": "0.13", "effective_from": "2026-10-01" }),
            "a retired one",
        ),
        (
            json!({ "currency": "PYG", "quote": "EUR", "rate": "0.00000000012", "effective_from": "2026-10-01" }),
            "more places than are kept",
        ),
    ];
    for (body, why) in refused {
        let (status, answer) = post(&server, &books, "finance/rates", body).await;
        assert!(status.is_client_error(), "{why}: {status} {answer}");
    }
    assert_eq!(server.count("exchange_rates").await, 0);

    // And what is kept is not rewritten.
    let (status, body) = post(
        &server,
        &books,
        "finance/rates",
        json!({ "currency": "USD", "quote": "EUR", "rate": "0.8", "effective_from": "2026-10-01" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert!(
        sqlx::query("UPDATE exchange_rates SET rate = 2").execute(&server.pool).await.is_err(),
        "a rate is history"
    );
    server.close().await;
}

// The bank --------------------------------------------------------------------

/// A bank that answers as the European Central Bank does, for a table on every
/// Monday of October 2026, and writes down what it was asked.
#[derive(Clone, Default)]
struct RecordingBank {
    asked: Arc<Mutex<Vec<String>>>,
}

const TABLES: [(&str, &str); 4] = [("2026-10-05", "1.25"), ("2026-10-12", "1.26"), ("2026-10-19", "1.27"), ("2026-10-26", "1.28")];

impl RecordingBank {
    async fn serve(&self) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a free port");
        let address = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new().route("/service/data/EXR/{key}", get(Self::answer)).with_state(self.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        address
    }

    async fn answer(State(bank): State<RecordingBank>, RawQuery(query): RawQuery) -> String {
        let query = query.unwrap_or_default();
        let day = |name: &str| -> NaiveDate {
            query
                .split('&')
                .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
                .unwrap_or_else(|| panic!("{name} is asked for: {query}"))
                .parse()
                .expect("a date")
        };
        let (from, to) = (day("startPeriod"), day("endPeriod"));
        bank.asked.lock().unwrap().push(format!("{from}..{to}"));
        let mut csv = String::new();
        for (date, dollars) in TABLES {
            let date: NaiveDate = date.parse().unwrap();
            if (from..=to).contains(&date) {
                if csv.is_empty() {
                    csv.push_str("KEY,FREQ,CURRENCY,CURRENCY_DENOM,EXR_TYPE,EXR_SUFFIX,TIME_PERIOD,OBS_VALUE\r\n");
                }
                csv.push_str(&format!("EXR.D.USD.EUR.SP00.A,D,USD,EUR,SP00,A,{date},{dollars}\r\n"));
                csv.push_str(&format!("EXR.D.JPY.EUR.SP00.A,D,JPY,EUR,SP00,A,{date},180.5\r\n"));
            }
        }
        csv
    }

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

#[tokio::test]
async fn a_bank_is_asked_for_what_is_missing_and_no_more() {
    let Some(server) = TestServer::start().await else { return };
    let (books, employee) = bookkeeper_and_employee(&server).await;
    bonus(&server, &books, &employee, "2026-10-06", "100", "USD").await;
    let (status, body) = put(&server, &books, "base-currency", json!({ "currency": "EUR" })).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let bank = RecordingBank::default();
    let feed = Feed::at(Bank::Ecb, bank.serve().await);
    let day = |text: &str| text.parse::<NaiveDate>().unwrap();

    let days = feed::fetch(&server.pool, &feed, day("2026-10-20")).await.expect("the bank answers");
    // From a little before the first day of anybody's money: the table in force
    // on the 6th is the one of the 5th.
    assert_eq!(bank.asked(), ["2026-09-24..2026-10-20"]);
    assert_eq!(days, 3);
    let read = accruals(&server, &books, &employee, "2026-10-06", "2026-10-06").await;
    assert_eq!(read["in_base"]["amount"], "80.00", "{read}");
    assert_eq!(read["in_base"]["rates"][0]["source"], "ecb");
    assert_eq!(read["in_base"]["rates"][0]["effective_from"], "2026-10-05");

    let again = feed::fetch(&server.pool, &feed, day("2026-10-20")).await.expect("the bank answers");
    assert_eq!(again, 0, "nothing new");

    let days = feed::fetch(&server.pool, &feed, day("2026-10-27")).await.expect("the bank answers");
    assert_eq!(days, 1);
    assert_eq!(
        bank.asked(),
        ["2026-10-20..2026-10-20", "2026-10-20..2026-10-27"],
        "from the newest kept, and never back over what is"
    );
    server.close().await;
}

#[tokio::test]
async fn a_bank_that_answers_with_an_error_loses_nothing_kept() {
    let Some(server) = TestServer::start().await else { return };
    let (books, _) = bookkeeper_and_employee(&server).await;
    let bank = RecordingBank::default();
    let day = |text: &str| text.parse::<NaiveDate>().unwrap();
    feed::fetch(&server.pool, &Feed::at(Bank::Ecb, bank.serve().await), day("2026-10-20"))
        .await
        .expect("the bank answers");
    let kept = server.count("exchange_rates").await;
    assert!(kept > 0);

    // Nothing is listening there.
    let gone = Feed::at(Bank::Ecb, "http://127.0.0.1:9");
    assert!(feed::fetch(&server.pool, &gone, day("2026-10-27")).await.is_err());
    assert_eq!(server.count("exchange_rates").await, kept);

    let (status, rates) = server.get_with_cookie("/api/v1/finance/rates", Some(&books)).await;
    assert_eq!(status, StatusCode::OK, "{rates}");
    server.close().await;
}
