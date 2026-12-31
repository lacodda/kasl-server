use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post, put},
};
use serde_json::json;
use sqlx::PgPool;
use tower_http::trace::TraceLayer;

use crate::{
    admin, alerts, audit, auth, bi, browser, calendar, config::Config, demo, department, employment, export, guesses::Guesses, heartbeat, heatmap, ingest,
    login, me, metrics, notes, notifications, pay, privacy, read_token, reports, session::CookieName, signals, team, timesheet, web, webhooks,
};

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    /// Days one batch may carry; enforced by the batch handler.
    pub max_batch_days: usize,
    /// Whether session cookies carry `Secure`.
    pub secure_cookies: bool,
    /// Where events are sent. Shared rather than cloned per request: it is
    /// read on every upload and never changes while the server runs.
    pub webhooks: Arc<webhooks::Webhooks>,
    /// What this process has counted, for `/metrics` (ADR 0026). The same one
    /// the background tasks report their runs to.
    pub recorder: Arc<metrics::Recorder>,
    /// The bank whose exchange rates are fetched, when the operator named one.
    pub bank: Option<pay::feed::Bank>,
    /// Who has been trying which address, for the two places that take a
    /// password (ADR 0042).
    pub guesses: Arc<Guesses>,
    /// What this installation calls its session cookie.
    pub cookie: Arc<CookieName>,
}

/// Builds the router with the operator's limits applied, counting into
/// `recorder`.
pub fn router_with(pool: PgPool, config: &Config, recorder: Arc<metrics::Recorder>) -> Router {
    // `/api/v1` from the very first endpoint: kasl agents update on their own
    // schedule, so the path a working agent calls must keep meaning what it
    // meant when that agent shipped (ADR 0001).
    let api_v1 = Router::new()
        .route("/days", post(ingest::upload_day))
        .route("/days/batch", post(ingest::upload_batch))
        // The agent holds no day for this date any more (ADR 0040).
        .route("/days/{date}", delete(ingest::remove_day))
        // People, not agents: these carry a session cookie rather than a
        // bearer token, and the two never mix.
        .route("/auth/login", post(login::login))
        .route("/auth/logout", post(login::logout))
        .route("/auth/logout-everywhere", post(login::logout_everywhere))
        .route("/auth/me", get(login::me))
        .route("/auth/password", post(admin::change_own_password))
        // What a person can read about themselves. `/me` rather than their own
        // id under `/users`: this route consults no role and no department, so
        // there is no permission here to get wrong.
        .route("/me/days", get(me::days))
        // What the server has told this person. Theirs alone - no role and no
        // department in the query, the same as their days (ADR 0020).
        .route("/me/notifications", get(notifications::inbox))
        .route("/me/notifications/read", post(notifications::read))
        // The person says a day is finished. Whether or not anybody approves
        // days here: a report is true either way, and where approval is on it
        // is also the question to a manager (ADR 0022).
        .route("/me/reports", post(reports::submit_own))
        // A person's own hours as files - the same tables a manager exports,
        // with one row of people (ADR 0023).
        .route("/me/export.xlsx", get(export::my_workbook))
        .route("/me/export/summary.csv", get(export::my_summary))
        .route("/me/export/days.csv", get(export::my_days))
        // The person's own month as a timesheet, and the same as a workbook:
        // what `kasl timesheet` files from their machine, as the server has it
        // (ADR 0024).
        .route("/me/timesheet", get(timesheet::my_month))
        .route("/me/timesheet.xlsx", get(timesheet::my_workbook))
        // How the person is paid, every version of it, with the notes the
        // administrator wrote. Theirs to read whoever else may (ADR 0027).
        .route("/me/pay-terms", get(pay::terms::mine))
        // The person's own employment: the share of a full day their norm is
        // made of, and from when (ADR 0030).
        .route("/me/employment", get(employment::mine))
        // What the person's hours earned under those terms, date by date
        // (ADR 0028). Derived on every read, like the norm - except in a
        // closed pay period, whose figures were frozen with it (ADR 0032).
        .route("/me/accruals", get(pay::accrual::mine))
        // The same money read by the month, with a forecast of the running one
        // and the share that reaches the person (ADR 0037).
        .route("/me/earnings", get(pay::earnings::mine))
        .route("/me/earnings/months", get(pay::earnings::my_months))
        .route("/me/take-home", put(pay::earnings::put_take_home))
        // What a unit of the person's piecework pays, and the units entered
        // for them (ADR 0031).
        .route("/me/piece-rates", get(pay::piece::my_rates))
        .route("/me/piece-work", get(pay::piece::my_work))
        // The person's bonuses and deductions, each with its reason
        // (ADR 0032).
        .route("/me/adjustments", get(pay::adjustment::mine))
        // Other people's data, for whoever is entitled to it. Separate routes
        // from `/me` on purpose: here a permission is checked, and a route that
        // sometimes checks one is a route where forgetting is invisible.
        .route("/team/days", get(team::days))
        // The same range as files: the summary the table shows and the days
        // under it. Named as files, so a browser saves them as what they are
        // (ADR 0023).
        .route("/team/export.xlsx", get(export::team_workbook))
        .route("/team/export/summary.csv", get(export::team_summary))
        .route("/team/export/days.csv", get(export::team_days))
        // The month as a record: every date of everybody's month, what it
        // was, and whether it was reported in time - the grid a company
        // files, and the workbook it files it as (ADR 0024).
        .route("/team/timesheet", get(timesheet::team_month))
        .route("/team/timesheet.xlsx", get(timesheet::team_workbook))
        // What the team is doing right now, polled on a timer. Split from
        // `/team/days` on purpose: this one is asked every half minute and
        // must stay cheap enough to be (ADR 0014).
        .route("/team/live", get(team::live))
        // The month as a shape. Its own route rather than a field on
        // `/team/days`: that one answers a period as totals, and widening it
        // with a per-day breakdown would change the cost of the query the
        // dashboard runs on every page load, for numbers it does not draw
        // (ADR 0015).
        .route("/team/heatmap", get(heatmap::month))
        // What the manager did not know to ask about. Every other team route
        // answers a question; this one says where to look, and a person is
        // only ever compared with their own history (ADR 0016).
        .route("/team/signals", get(signals::team))
        // What the server noticed on its own, before anybody opened a page.
        // A stored record rather than a computation on read, unlike the
        // signals beside it: an alert carries when it began and what somebody
        // decided about it, and neither is derivable from a workday.
        .route("/alerts", get(alerts::feed))
        .route("/alerts/{id}/acknowledge", post(alerts::acknowledge))
        // What this installation is willing to be interrupted about. A
        // setting, unlike the signal thresholds fixed in code (ADR 0016):
        // an alert interrupts somebody, and how much silence is worth that
        // differs between a team in one timezone and a team across four.
        .route("/alerts/thresholds", put(alerts::put_thresholds))
        // Where the server says things outward, and how the last ones went.
        // Read-only: the destinations are declared in the environment, where
        // the credentials they carry belong (ADR 0019). An administrator can
        // look, and can ask for a test message - not add a hook.
        .route("/webhooks", get(webhooks::overview))
        .route("/webhooks/{name}/test", post(webhooks::send_test))
        .route("/users/{id}/days", get(team::user_days))
        // A manager's word on one of those days, told to the person whose day
        // it is. Written by whoever may see the day, taken back by whoever
        // wrote it; read beside the days, on both the personal page and the
        // drill-down, rather than from a route of its own (ADR 0021).
        .route("/users/{id}/notes", post(notes::create))
        .route("/notes/{id}", delete(notes::withdraw))
        // The answer to a report, where the installation asks for one. What
        // waits for the reader, approving any number of reports at once - a
        // manager's Friday is "approve the week" - and sending one back with
        // a reason. Who may answer is who may see the day, never its person
        // (ADR 0022).
        .route("/team/reports", get(reports::queue))
        .route("/reports/approve", post(reports::approve))
        .route("/reports/{id}/return", post(reports::send_back))
        // Whether days are approved here at all. Readable by anyone signed in,
        // set by an administrator; off unless somebody asks.
        .route("/reports/approval", get(reports::show_setting).put(reports::update_setting))
        // The twelve-week shape behind a signal, next to the days that made it.
        .route("/users/{id}/trend", get(signals::user_trend))
        // Administration. Reading the team is a manager's; changing it is not,
        // until departments give a manager something to be in charge of.
        .route("/users", get(admin::list_users).post(admin::create_user))
        .route("/users/{id}", patch(admin::update_user))
        .route("/users/{id}/agents", get(admin::list_agents).post(admin::create_agent))
        .route("/agents/{id}", delete(admin::revoke_agent))
        // Tokens a dashboard reads the BI API with. A manager's or an
        // administrator's own, reading with their eyes; listed to their owner,
        // and every one of them to an administrator (ADR 0025).
        .route("/read-tokens", get(read_token::list).post(read_token::issue))
        .route("/read-tokens/{id}", delete(read_token::revoke))
        // Departments: what gives a manager a boundary to be in charge of.
        .route("/departments", get(department::list).post(department::create))
        .route("/departments/{id}", patch(department::update).delete(department::delete))
        .route("/users/{id}/department", put(department::assign))
        // The production calendar and what a full day is here. Readable by
        // anyone signed in - which days of the year are worked is not a secret
        // from the people working them - and written by an administrator, a
        // year at a time, because that is how a calendar is published
        // (ADR 0017).
        .route("/calendar", get(calendar::year).put(calendar::put_year))
        .route("/calendar/standard-hours", put(calendar::put_standard_hours))
        // A person's employment: the share of a full day they owe from a date,
        // and their leaving - a history, appended to and never rewritten
        // (ADR 0030). Read by whoever sees the person's days, written by an
        // administrator.
        .route("/users/{id}/employment", get(employment::of_user).post(employment::record))
        // Who reads and writes other people's money: a privilege beside the
        // role, given by those who hold it - or by an administrator when
        // nobody active does - and the people its holders work from
        // (ADR 0033).
        .route("/users/{id}/finance", put(pay::access::set))
        .route("/finance/people", get(pay::access::people))
        // The team's money at once: everybody's terms and what a range came
        // to, and the same change made for several people together - all of
        // them or none (ADR 0034).
        .route("/finance/overview", get(pay::overview::show))
        .route("/finance/pay-terms", post(pay::bulk::change_terms))
        // The currencies money is written in, the one it is added up in, and
        // what each is worth (ADR 0036).
        .route("/finance/currencies", get(pay::currency::list))
        .route("/finance/currencies/{code}", put(pay::currency::put).delete(pay::currency::remove))
        .route("/finance/base-currency", put(pay::currency::put_base))
        .route("/finance/rates", get(pay::rates::show).post(pay::rates::record))
        .route("/finance/adjustments", post(pay::bulk::record_adjustments))
        // How a person is paid: a history of versions, appended to and never
        // rewritten. The finance privilege's - a department's manager sees the
        // days, not the money (ADR 0027), and an administrator runs the
        // installation, not the payroll (ADR 0033).
        .route("/users/{id}/pay-terms", get(pay::terms::of_user).post(pay::terms::record))
        .route("/users/{id}/accruals", get(pay::accrual::of_user))
        // Piecework, a layer over the basis: what each kind of unit pays,
        // version by version, and the units done - entered by whoever keeps
        // the pay, corrected by a later entry, never rewritten (ADR 0031).
        .route("/users/{id}/piece-rates", get(pay::piece::rates_of_user).post(pay::piece::record_rate))
        .route("/users/{id}/piece-work", get(pay::piece::work_of_user).post(pay::piece::record_entry))
        // One-off bonuses and deductions, the other layer: each with a reason,
        // corrected by a later entry, never rewritten (ADR 0032).
        .route("/users/{id}/adjustments", get(pay::adjustment::of_user).post(pay::adjustment::record))
        // Pay periods: the schedule that cuts the dates, the ribbon of
        // periods, and the close that freezes one - for the whole team at
        // once, which is why the finance privilege reaches everybody
        // (ADR 0032, 0033).
        .route("/pay-periods", get(pay::period::list))
        .route("/pay-periods/schedule", get(pay::period::show_schedule).put(pay::period::put_schedule))
        .route("/pay-periods/close", post(pay::period::close))
        .route("/pay-periods/{id}", get(pay::period::show))
        .route("/pay-periods/{id}/reopen", post(pay::period::reopen))
        // The record of who did what. Administrators only, and no way to
        // delete from it (ADR 0010).
        .route("/audit", get(audit::list))
        // What this installation stores about a person. Readable by anyone
        // signed in; set by an administrator alone (ADR 0011).
        .route("/privacy", get(privacy::show).put(privacy::update))
        // The same manifest for an agent's bearer token, so kasl can show it
        // in the CLI - where the employee already is - rather than requiring a
        // login to the server that watches them.
        .route("/privacy/agent", get(privacy::show_to_agent))
        // Whose token this is. The one question an agent can ask about
        // itself, and the one `kasl server connect` needs so a token pasted
        // from the wrong place is caught by a person rather than discovered
        // in a dashboard weeks later.
        .route("/agent/whoami", get(auth::whoami))
        // The production calendar, for the machine that counts the same norm.
        .route("/agent/calendar", get(calendar::year_for_agent))
        // The pulse. The only route that says anything about now rather than
        // about a day that is over (ADR 0014).
        .route("/agent/heartbeat", post(heartbeat::beat))
        // What the server has to tell the person this agent reports for. A
        // pull, because nothing can reach a laptop behind NAT: the pulse says
        // how many are waiting, the agent reads them, shows them and says how
        // far it got - `ack` for this machine, `read` for the person
        // (ADR 0020).
        .route("/agent/notifications", get(notifications::agent_queue))
        .route("/agent/notifications/ack", post(notifications::agent_ack))
        .route("/agent/notifications/read", post(notifications::agent_read))
        // A day reported from kasl, where the person closes it
        // (`kasl report --send`). The same act as `/me/reports`.
        .route("/agent/reports", post(reports::submit_from_agent))
        // Who a visitor may sign in as. Answered only on a demo - anywhere
        // else it is a 404, so no real installation lists its people to
        // someone who has not signed in (ADR 0013).
        .route("/demo/accounts", get(demo::accounts));

    // What a dashboard tool reads, with a read token rather than a session.
    // Versioned apart from `/api/v1`, which is the web UI's and grows with its
    // screens: a dashboard built on this breaks silently, so within `v1` a
    // dataset only ever gains columns (ADR 0025). Each dataset twice - the
    // same table as JSON and as CSV.
    let api_bi_v1 = Router::new()
        .route("/people", get(bi::people_json))
        .route("/people.csv", get(bi::people_csv))
        .route("/departments", get(bi::departments_json))
        .route("/departments.csv", get(bi::departments_csv))
        .route("/days", get(bi::days_json))
        .route("/days.csv", get(bi::days_csv))
        .route("/summary", get(bi::summary_json))
        .route("/summary.csv", get(bi::summary_csv))
        // Its owner's own pay, with a token of another scope (ADR 0037).
        .route("/earnings", get(bi::earnings_json))
        .route("/earnings.csv", get(bi::earnings_csv));

    Router::new()
        .route("/health", get(health))
        // The server's own health for Prometheus: an administrator's read
        // token of scope `metrics`, the OpenMetrics format, and names that
        // stay put (ADR 0026). At the root, where every scraper looks first.
        .route("/metrics", get(metrics::serve))
        // Anything under `/api` that no route matched is a client's mistake and
        // has to look like one. Without this the web UI's fallback would catch
        // it and answer a misspelled endpoint with `200` and an HTML page -
        // which a kasl agent would read as success.
        .nest("/api", Router::new().nest("/v1", api_v1).nest("/bi/v1", api_bi_v1).fallback(unknown_endpoint))
        // The web UI, compiled into the binary. Last on purpose: it answers
        // everything the API did not claim, so a real endpoint always wins
        // over the single-page app's own routing (ADR 0012).
        .fallback(web::serve)
        .with_state(AppState {
            pool,
            max_batch_days: config.max_batch_days,
            secure_cookies: config.secure_cookies,
            webhooks: Arc::new(config.webhooks.clone()),
            recorder: recorder.clone(),
            bank: config.rates,
            guesses: Arc::default(),
            cookie: Arc::default(),
        })
        // Inside the routing, so the route that answered is known by its
        // pattern; every request is counted, the refused and the unmatched
        // included.
        .layer(middleware::from_fn_with_state(recorder, metrics::track))
        // Outside the counting's reach on purpose: a request refused for the
        // page it came from never got as far as a route.
        .layer(middleware::from_fn(browser::guard))
        // A body larger than this is refused before it is buffered: backfilling
        // a year and attacking the server look identical up to the size.
        .layer(DefaultBodyLimit::max(config.max_body_bytes))
        .layer(TraceLayer::new_for_http())
}

/// The router with default limits and a recorder of its own - what the tests
/// and `/health` callers want when neither is what is under test.
pub fn router(pool: PgPool) -> Router {
    router_with(pool, &Config::defaults_for_database(String::new()), Arc::new(metrics::Recorder::new()))
}

/// Answers a path under `/api` that no route matched.
///
/// JSON, like every other API failure: a client that parses our errors must
/// not have to special-case the one shape that says "no such endpoint".
async fn unknown_endpoint() -> Response {
    (StatusCode::NOT_FOUND, Json(json!({ "error": "no such endpoint" }))).into_response()
}

/// Liveness + readiness in one place: the process answers, and the database
/// round-trip tells whether the server can actually do its job.
///
/// The round-trip reads the demo flag rather than `SELECT 1`: the web UI asks
/// this endpoint before anyone signs in, and "is this a demo" is the one
/// fact it needs at that moment (ADR 0013).
async fn health(State(state): State<AppState>) -> Response {
    let demo: Result<bool, sqlx::Error> = sqlx::query_scalar("SELECT demo FROM settings WHERE singleton").fetch_one(&state.pool).await;
    match demo {
        Ok(demo) => (
            StatusCode::OK,
            Json(json!({
                "status": "ok",
                "version": env!("CARGO_PKG_VERSION"),
                "database": "ok",
                "demo": demo,
            })),
        )
            .into_response(),
        Err(error) => {
            tracing::error!(%error, "health check: database unreachable");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({
                    "status": "degraded",
                    "version": env!("CARGO_PKG_VERSION"),
                    "database": "unavailable",
                })),
            )
                .into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::{body::Body, http::Request};
    use http_body_util::BodyExt;
    use sqlx::postgres::PgPoolOptions;
    use tower::ServiceExt;

    use super::*;

    /// A pool pointing nowhere: `connect_lazy` never dials until a query runs,
    /// so the router can be exercised without a live database.
    fn dead_pool() -> PgPool {
        PgPoolOptions::new()
            // Keep the failure fast: the default acquire timeout is 30 s.
            .acquire_timeout(std::time::Duration::from_secs(1))
            .connect_lazy("postgres://nobody:nowhere@127.0.0.1:1/kasl")
            .expect("lazy pool creation does not touch the network")
    }

    #[tokio::test]
    async fn health_reports_degraded_without_a_database() {
        let response = router(dead_pool()).oneshot(Request::get("/health").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);

        let body = response.into_body().collect().await.unwrap().to_bytes();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["status"], "degraded");
        assert_eq!(body["database"], "unavailable");
        assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
    }

    #[tokio::test]
    async fn an_unknown_api_path_is_a_json_404() {
        // Under `/api` a path that matched nothing is a client's mistake. It
        // must not reach the web UI's fallback, which would answer `200` and
        // an HTML page - success, as far as a kasl agent can tell.
        let response = router(dead_pool())
            .oneshot(Request::get("/api/v1/nope").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        let body = response.into_body().collect().await.unwrap().to_bytes();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["error"], "no such endpoint");
    }

    #[tokio::test]
    async fn an_unknown_page_path_belongs_to_the_web_ui() {
        // Outside `/api` an unmatched path is a client-side route, and only the
        // app knows whether it exists. This used to be a flat 404; it changed
        // deliberately when the UI arrived (ADR 0012).
        let response = router(dead_pool()).oneshot(Request::get("/nope").body(Body::empty()).unwrap()).await.unwrap();

        let content_type = response
            .headers()
            .get(axum::http::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        assert!(
            content_type.starts_with("text/html") || content_type.starts_with("text/plain"),
            "the web UI answers this path, got `{content_type}`",
        );
    }
}
