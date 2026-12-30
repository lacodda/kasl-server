//! Pay periods and their close (ADR 0032).
//!
//! `GET` and `PUT /api/v1/pay-periods/schedule`, `GET /api/v1/pay-periods`,
//! `POST /api/v1/pay-periods/close`, `GET /api/v1/pay-periods/{id}` and
//! `POST /api/v1/pay-periods/{id}/reopen` - whoever holds the finance
//! privilege (ADR 0033): a close freezes everybody's money at once.
//!
//! Money is priced date by date (ADR 0028, 0031); a period only cuts the
//! ribbon of dates into pieces - a week, two, half a month, a month. Until a
//! period is closed its figures are derived on every read, so a day uploaded
//! late or a version recorded back-dated changes them, which is what open
//! means. **Closing** freezes them: each person's dates, pieces, bonuses and
//! deductions are written down as they stand, and from then on every reader of
//! the money answers those dates from what was frozen.
//!
//! Three rules keep a closed period closed:
//!
//! * **Periods close in order**, each the day after the last, and only once
//!   they have ended. The closed dates are then one stretch, and "closed" is
//!   one date: the last one closed.
//! * **The money's histories refuse a date in it.** A version of the terms or
//!   of a piece rate starting there, piecework or a bonus dated there, or a
//!   correction of an entry dated there would change money already frozen;
//!   what a closed period missed is settled by an entry in one still open.
//!   The writers take a shared lock, a close an exclusive one, so a write
//!   cannot slip in between the check and the close.
//! * **What cannot be refused is said.** A kasl agent sends a day when it can,
//!   and the ingest contract takes it. A closed period's figures stand; its
//!   detail shows beside them what the same dates would come to now.
//!
//! Only the last close can be reopened, with a reason; the close and what it
//! froze stay in the history.

use std::collections::{BTreeMap, HashMap, HashSet};

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
};
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use super::{
    accrual::{self, Figures, NotAccrued, Total, first_of_month, last_of_month, monday_of},
    currency::Currencies,
    rates::{InBase, Money},
    terms::{Recorder, clean_note},
};
use crate::{
    app::AppState,
    audit,
    calendar::Norm,
    error::ApiError,
    login::CurrentUser,
    me::{Range, validate_range},
};

/// The advisory lock that orders closes against the money's writers: a close
/// or a reopen holds it alone, a writer shares it. "kaslpay" in ASCII.
const LOCK: i64 = 0x006b_6173_6c70_6179;

/// The version of the frozen document's shape. A reader meeting another one
/// refuses it rather than misreading money.
const FORMAT: u32 = 1;

// The schedule ----------------------------------------------------------------

/// How long a period is. Mirrors the `pay_period_kind` enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "pay_period_kind", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Monday to Sunday, as every week on this server.
    Week,
    /// Fourteen days, counted from the first date still open.
    TwoWeeks,
    /// The 1st to the 15th, the 16th to the month's end.
    HalfMonth,
    /// A calendar month.
    Month,
}

/// The installation's schedule: the kind of period, and the first date of the
/// first one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Schedule {
    pub kind: Kind,
    pub from: NaiveDate,
}

/// A stretch of dates, both ends included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub starts_on: NaiveDate,
    pub ends_on: NaiveDate,
}

impl Span {
    pub fn range(self) -> Range {
        Range {
            from: self.starts_on,
            to: self.ends_on,
        }
    }
}

/// The open period `date` falls in, when periods of `kind` run from
/// `first_open` - the first date not closed. `date` is on or after it.
///
/// A period ends where its kind ends one - a Sunday, the 15th, the month's last
/// day - and starts where its kind starts one, or at `first_open` when that is
/// later: the first period after a change of kind, or after the first date of
/// the schedule, may be short. Two weeks have no calendar boundary of their
/// own, so they count from `first_open`.
pub fn containing(kind: Kind, first_open: NaiveDate, date: NaiveDate) -> Span {
    let (natural_start, ends_on) = match kind {
        Kind::Week => {
            let monday = monday_of(date);
            (monday, monday + Duration::days(6))
        }
        Kind::TwoWeeks => {
            let steps = (date - first_open).num_days().max(0) / 14;
            let start = first_open + Duration::days(steps * 14);
            (start, start + Duration::days(13))
        }
        Kind::HalfMonth => {
            let first = first_of_month(date);
            if date.day() <= 15 {
                (first, first + Duration::days(14))
            } else {
                (first + Duration::days(15), last_of_month(date))
            }
        }
        Kind::Month => (first_of_month(date), last_of_month(date)),
    };
    Span {
        starts_on: natural_start.max(first_open),
        ends_on,
    }
}

/// The open periods that overlap `from..=to`, oldest first.
pub fn open_periods(kind: Kind, first_open: NaiveDate, from: NaiveDate, to: NaiveDate) -> Vec<Span> {
    let mut periods = Vec::new();
    let mut date = from.max(first_open);
    while date <= to {
        let period = containing(kind, first_open, date);
        periods.push(period);
        let Some(next) = period.ends_on.succ_opt() else { break };
        date = next;
    }
    periods
}

/// The schedule, when one is set.
pub async fn schedule<'c, E>(executor: E) -> Result<Option<Schedule>, sqlx::Error>
where
    E: sqlx::PgExecutor<'c>,
{
    let (kind, from): (Option<Kind>, Option<NaiveDate>) = sqlx::query_as("SELECT pay_period, pay_periods_from FROM settings WHERE singleton")
        .fetch_one(executor)
        .await?;
    Ok(kind.zip(from).map(|(kind, from)| Schedule { kind, from }))
}

// Closes ----------------------------------------------------------------------

/// A close, as stored, with the names of who closed and reopened it.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Close {
    pub id: i64,
    pub starts_on: NaiveDate,
    pub ends_on: NaiveDate,
    pub closed_by: Uuid,
    pub closed_by_name: String,
    pub closed_at: DateTime<Utc>,
    pub reopened_by: Option<Uuid>,
    pub reopened_by_name: Option<String>,
    pub reopened_at: Option<DateTime<Utc>>,
    pub reopen_reason: Option<String>,
}

impl Close {
    pub fn span(&self) -> Span {
        Span {
            starts_on: self.starts_on,
            ends_on: self.ends_on,
        }
    }
}

const CLOSE_COLUMNS: &str = "c.id, c.starts_on, c.ends_on, c.closed_by, b.display_name AS closed_by_name, c.closed_at,
                c.reopened_by, o.display_name AS reopened_by_name, c.reopened_at, c.reopen_reason";

const CLOSE_FROM: &str = "FROM pay_period_closes c
         JOIN users b ON b.id = c.closed_by
         LEFT JOIN users o ON o.id = c.reopened_by";

/// The closes in effect - not reopened - that overlap a range, oldest first.
pub async fn closes_overlapping(pool: &PgPool, from: NaiveDate, to: NaiveDate) -> Result<Vec<Close>, ApiError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {CLOSE_COLUMNS} {CLOSE_FROM}
         WHERE c.reopened_at IS NULL AND c.starts_on <= $2 AND c.ends_on >= $1
         ORDER BY c.starts_on"
    )))
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?)
}

/// The reopened closes that overlap a range, newest first.
async fn reopened_overlapping(pool: &PgPool, from: NaiveDate, to: NaiveDate) -> Result<Vec<Close>, ApiError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {CLOSE_COLUMNS} {CLOSE_FROM}
         WHERE c.reopened_at IS NOT NULL AND c.starts_on <= $2 AND c.ends_on >= $1
         ORDER BY c.id DESC"
    )))
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?)
}

/// The last close in effect: the one every later close follows.
async fn last_close<'c, E>(executor: E) -> Result<Option<Close>, ApiError>
where
    E: sqlx::PgExecutor<'c>,
{
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {CLOSE_COLUMNS} {CLOSE_FROM}
         WHERE c.reopened_at IS NULL
         ORDER BY c.ends_on DESC
         LIMIT 1"
    )))
    .fetch_optional(executor)
    .await?)
}

/// One close, in effect or reopened.
async fn close_by_id(pool: &PgPool, id: i64) -> Result<Option<Close>, ApiError> {
    Ok(
        sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {CLOSE_COLUMNS} {CLOSE_FROM} WHERE c.id = $1")))
            .bind(id)
            .fetch_optional(pool)
            .await?,
    )
}

/// The first date no close in effect covers: the day after the last close,
/// or the schedule's first date when nothing is closed.
fn first_open(schedule: Schedule, last: Option<&Close>) -> NaiveDate {
    last.and_then(|close| close.ends_on.succ_opt()).unwrap_or(schedule.from)
}

/// The last date closed, if any is.
async fn closed_through<'c, E>(executor: E) -> Result<Option<NaiveDate>, sqlx::Error>
where
    E: sqlx::PgExecutor<'c>,
{
    sqlx::query_scalar("SELECT max(ends_on) FROM pay_period_closes WHERE reopened_at IS NULL")
        .fetch_one(executor)
        .await
}

/// Refuses a write to the money dated in a closed pay period, and holds the
/// periods still until the transaction ends.
///
/// `dates` are every date the write touches - an entry's own, and the one of
/// the entry it corrects. Called by every writer of the money's histories
/// inside the transaction that writes, so a close cannot freeze a period
/// between this check and the write.
pub async fn require_open(tx: &mut Transaction<'_, Postgres>, dates: &[NaiveDate], what: &str) -> Result<(), ApiError> {
    hold(tx).await?;
    let Some(through) = closed_through(&mut **tx).await? else { return Ok(()) };
    if let Some(date) = dates.iter().copied().filter(|date| *date <= through).min() {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!(
                "pay periods are closed through {through}: {what} on {date} would change money already frozen - \
                 settle it with an entry dated after {through}"
            ),
        ));
    }
    Ok(())
}

/// Holds the periods, and the currencies money is written in, as they are
/// until the transaction ends: shared with every other writer of money, and
/// not with a close.
pub(super) async fn hold(tx: &mut Transaction<'_, Postgres>) -> Result<(), ApiError> {
    sqlx::query("SELECT pg_advisory_xact_lock_shared($1)").bind(LOCK).execute(&mut **tx).await?;
    Ok(())
}

/// Holds the periods alone until the transaction ends.
pub(super) async fn lock_alone(tx: &mut Transaction<'_, Postgres>) -> Result<(), ApiError> {
    sqlx::query("SELECT pg_advisory_xact_lock($1)").bind(LOCK).execute(&mut **tx).await?;
    Ok(())
}

// Frozen figures --------------------------------------------------------------

/// A person's figures over a closed period, as the database keeps them.
///
/// Nested rather than flattened: a flattened struct is read through serde's
/// buffered content, where a null reaches the decimal fields' own reader as a
/// unit it does not take.
#[derive(Debug, Serialize, Deserialize)]
struct Frozen {
    format: u32,
    figures: Figures,
}

/// Each close's frozen figures for one person, by close.
pub async fn frozen_of(pool: &PgPool, close_ids: &[i64], user_id: Uuid) -> Result<HashMap<i64, Figures>, ApiError> {
    if close_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(i64, serde_json::Value)> = sqlx::query_as("SELECT close_id, figures FROM pay_period_figures WHERE close_id = ANY($1) AND user_id = $2")
        .bind(close_ids)
        .bind(user_id)
        .fetch_all(pool)
        .await?;
    rows.into_iter().map(|(id, value)| Ok((id, thaw(value)?))).collect()
}

fn freeze(figures: Figures) -> Result<serde_json::Value, ApiError> {
    serde_json::to_value(Frozen { format: FORMAT, figures })
        .map_err(|error| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, format!("could not freeze the figures: {error}")))
}

fn thaw(value: serde_json::Value) -> Result<Figures, ApiError> {
    let frozen: Frozen = serde_json::from_value(value)
        .map_err(|error| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, format!("frozen figures could not be read: {error}")))?;
    if frozen.format != FORMAT {
        return Err(ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("frozen figures are in format {}, which this server does not read", frozen.format),
        ));
    }
    Ok(frozen.figures)
}

/// Everybody with anything in a span: a stored day, piecework or a bonus or
/// deduction dated in it.
async fn people_in(pool: &PgPool, span: Span) -> Result<Vec<Uuid>, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT user_id FROM workday_figures WHERE date BETWEEN $1 AND $2
         UNION SELECT user_id FROM piece_work WHERE date BETWEEN $1 AND $2
         UNION SELECT user_id FROM adjustments WHERE date BETWEEN $1 AND $2",
    )
    .bind(span.starts_on)
    .bind(span.ends_on)
    .fetch_all(pool)
    .await?)
}

/// Everybody whose accruals over a range can come to anything: what
/// [`people_in`] finds, and whoever has figures frozen in a close it reaches
/// into. Anybody else has nothing there, and need not be derived to find out.
pub async fn people_with_money(pool: &PgPool, from: NaiveDate, to: NaiveDate) -> Result<HashSet<Uuid>, ApiError> {
    let mut people: HashSet<Uuid> = people_in(pool, Span { starts_on: from, ends_on: to }).await?.into_iter().collect();
    let frozen: Vec<Uuid> = sqlx::query_scalar(
        "SELECT DISTINCT f.user_id
         FROM pay_period_figures f
         JOIN pay_period_closes c ON c.id = f.close_id
         WHERE c.reopened_at IS NULL AND c.starts_on <= $2 AND c.ends_on >= $1",
    )
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;
    people.extend(frozen);
    Ok(people)
}

// The API ---------------------------------------------------------------------

/// The schedule as the API answers it.
#[derive(Debug, Serialize)]
pub struct ScheduleView {
    /// Absent until somebody with the finance privilege sets a schedule.
    pub kind: Option<Kind>,
    /// The first date of the first period.
    pub from: Option<NaiveDate>,
    /// The last date closed; absent while nothing is.
    pub closed_through: Option<NaiveDate>,
}

async fn schedule_view(pool: &PgPool) -> Result<ScheduleView, ApiError> {
    let schedule = schedule(pool).await?;
    Ok(ScheduleView {
        kind: schedule.map(|schedule| schedule.kind),
        from: schedule.map(|schedule| schedule.from),
        closed_through: closed_through(pool).await?,
    })
}

/// The schedule.
pub async fn show_schedule(State(state): State<AppState>, user: CurrentUser) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    Ok(Json(schedule_view(&state.pool).await?))
}

/// A schedule to set.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewSchedule {
    pub kind: Kind,
    pub from: NaiveDate,
}

/// Sets the schedule.
///
/// The kind can change at any time: it reshapes the periods still open, from
/// the first date not closed, and nothing closed. The first date can change
/// only while nothing is closed - after that it is where the closed periods
/// begin.
pub async fn put_schedule(State(state): State<AppState>, user: CurrentUser, Json(input): Json<NewSchedule>) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    let mut tx = state.pool.begin().await?;
    lock_alone(&mut tx).await?;
    let was = schedule(&mut *tx).await?;
    if let Some(was) = was
        && was.from != input.from
        && closed_through(&mut *tx).await?.is_some()
    {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!("pay periods are closed from {}: the first date stays, and only the kind can change", was.from),
        ));
    }
    sqlx::query("UPDATE settings SET pay_period = $1, pay_periods_from = $2 WHERE singleton")
        .bind(input.kind)
        .bind(input.from)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    audit::Entry::new(audit::action::PAY_SCHEDULE_CHANGED)
        .by(user.user_id)
        .by_email(&user.email)
        .with(serde_json::json!({
            "kind": input.kind,
            "from": input.from,
            "was": was.map(|was| serde_json::json!({ "kind": was.kind, "from": was.from })),
        }))
        .record(&state.pool)
        .await;

    Ok(Json(schedule_view(&state.pool).await?))
}

/// Where a period stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PeriodState {
    /// Closed: its figures are frozen.
    Closed,
    /// Ended and not closed yet.
    Open,
    /// Today is in it.
    Current,
    /// Starts after today.
    Upcoming,
}

/// A close, in brief.
#[derive(Debug, Serialize)]
pub struct CloseRef {
    pub id: i64,
    pub starts_on: NaiveDate,
    pub ends_on: NaiveDate,
    pub closed_at: DateTime<Utc>,
    pub closed_by: Recorder,
    pub reopened_at: Option<DateTime<Utc>>,
}

impl CloseRef {
    fn of(close: &Close) -> Self {
        Self {
            id: close.id,
            starts_on: close.starts_on,
            ends_on: close.ends_on,
            closed_at: close.closed_at,
            closed_by: Recorder {
                id: close.closed_by,
                name: close.closed_by_name.clone(),
            },
            reopened_at: close.reopened_at,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct PeriodView {
    pub starts_on: NaiveDate,
    pub ends_on: NaiveDate,
    pub state: PeriodState,
    /// The close in effect, for a closed period.
    pub close: Option<CloseRef>,
}

/// The period that closes next.
#[derive(Debug, Serialize)]
pub struct NextView {
    pub starts_on: NaiveDate,
    pub ends_on: NaiveDate,
    /// Whether it has ended, and so can be closed now.
    pub closable: bool,
}

/// The ribbon of periods over a range.
#[derive(Debug, Serialize)]
pub struct Periods {
    pub schedule: ScheduleView,
    /// The day each state was read on.
    pub as_of: NaiveDate,
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// Every period overlapping the range, oldest first.
    pub periods: Vec<PeriodView>,
    /// The next period to close, wherever it falls; absent without a schedule.
    pub next_to_close: Option<NextView>,
    /// Closes overlapping the range that were reopened, newest first: the
    /// history of what was once frozen there.
    pub reopened: Vec<CloseRef>,
}

/// The periods overlapping a range: the closed ones as they were closed, the
/// open ones as the schedule cuts them now.
pub async fn list(State(state): State<AppState>, user: CurrentUser, Query(range): Query<Range>) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    validate_range(&range)?;
    let today = Norm::today(&state.pool).await?;
    let schedule = schedule(&state.pool).await?;
    let last = last_close(&state.pool).await?;
    let closes = closes_overlapping(&state.pool, range.from, range.to).await?;

    let mut periods: Vec<PeriodView> = closes
        .iter()
        .map(|close| PeriodView {
            starts_on: close.starts_on,
            ends_on: close.ends_on,
            state: PeriodState::Closed,
            close: Some(CloseRef::of(close)),
        })
        .collect();
    let mut next_to_close = None;
    if let Some(schedule) = schedule {
        let first_open = first_open(schedule, last.as_ref());
        for span in open_periods(schedule.kind, first_open, range.from, range.to) {
            let state = if span.starts_on > today {
                PeriodState::Upcoming
            } else if span.ends_on >= today {
                PeriodState::Current
            } else {
                PeriodState::Open
            };
            periods.push(PeriodView {
                starts_on: span.starts_on,
                ends_on: span.ends_on,
                state,
                close: None,
            });
        }
        let next = containing(schedule.kind, first_open, first_open);
        next_to_close = Some(NextView {
            starts_on: next.starts_on,
            ends_on: next.ends_on,
            closable: next.ends_on < today,
        });
    }

    let reopened = reopened_overlapping(&state.pool, range.from, range.to).await?;
    Ok(Json(Periods {
        schedule: schedule_view(&state.pool).await?,
        as_of: today,
        from: range.from,
        to: range.to,
        periods,
        next_to_close,
        reopened: reopened.iter().map(CloseRef::of).collect(),
    }))
}

/// The period to close, named in full: a guard against closing one nobody
/// meant to, or the same one twice.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CloseRequest {
    pub starts_on: NaiveDate,
    pub ends_on: NaiveDate,
}

/// The period that closes next, when a schedule is set: the one starting the
/// day after the last close, or at the schedule's first date.
pub async fn next_to_close(pool: &PgPool) -> Result<Option<Span>, ApiError> {
    let Some(schedule) = schedule(pool).await? else { return Ok(None) };
    let first_open = first_open(schedule, last_close(pool).await?.as_ref());
    Ok(Some(containing(schedule.kind, first_open, first_open)))
}

/// What a close did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Closed {
    pub id: i64,
    pub span: Span,
    /// How many people's figures it froze.
    pub people: usize,
}

/// Closes the next pay period, which must be `expected`, freezing everybody's
/// figures in it. Shared by the handler and the demo's seed, so the demo
/// carries the rows a real close leaves.
///
/// Only the next period, and only once it has ended - `today` being the date
/// the caller lives in. Everybody with a stored day, piecework or a bonus or
/// deduction in it gets their figures frozen; a day still open is frozen as
/// open, earning nothing, and what it earns once it ends is shown beside the
/// frozen figures, never added to them.
pub async fn close_next(pool: &PgPool, closed_by: Uuid, expected: Span, today: NaiveDate) -> Result<Closed, ApiError> {
    let mut tx = pool.begin().await?;
    lock_alone(&mut tx).await?;

    let schedule = schedule(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "no pay schedule is set: set one before closing a period"))?;
    let last = last_close(&mut *tx).await?;
    let first_open = first_open(schedule, last.as_ref());
    let next = containing(schedule.kind, first_open, first_open);
    if expected != next {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!("periods close in order: the next one is {} to {}", next.starts_on, next.ends_on),
        ));
    }
    if next.ends_on >= today {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!(
                "the period ends on {}: it can be closed from {}",
                next.ends_on,
                next.ends_on + Duration::days(1)
            ),
        ));
    }

    let id: i64 = sqlx::query_scalar("INSERT INTO pay_period_closes (starts_on, ends_on, closed_by) VALUES ($1, $2, $3) RETURNING id")
        .bind(next.starts_on)
        .bind(next.ends_on)
        .bind(closed_by)
        .fetch_one(&mut *tx)
        .await?;

    // Read through the pool, which sees what is committed: the money's
    // writers wait on the lock this transaction holds, so nothing they write
    // can land between these reads and the commit. Days and the calendar are
    // not held - an agent's day is taken whenever it comes - and whatever
    // lands after a person's figures are read shows as a change since the
    // close.
    let currencies = Currencies::load(pool).await?;
    let mut people = 0;
    for person in people_in(pool, next).await? {
        let figures = accrual::derive(pool, person, &next.range(), &currencies).await?;
        if figures.is_empty() {
            continue;
        }
        sqlx::query("INSERT INTO pay_period_figures (close_id, user_id, figures) VALUES ($1, $2, $3)")
            .bind(id)
            .bind(person)
            .bind(freeze(figures)?)
            .execute(&mut *tx)
            .await?;
        people += 1;
    }
    tx.commit().await?;
    Ok(Closed { id, span: next, people })
}

/// Closes the next pay period, named in full in the request.
pub async fn close(State(state): State<AppState>, user: CurrentUser, Json(request): Json<CloseRequest>) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    let expected = Span {
        starts_on: request.starts_on,
        ends_on: request.ends_on,
    };
    let today = Norm::today(&state.pool).await?;
    let closed = close_next(&state.pool, user.user_id, expected, today).await?;

    tracing::info!(close = closed.id, from = %closed.span.starts_on, to = %closed.span.ends_on, people = closed.people, by = %user.user_id, "closed a pay period");
    // The dates and how many people, never an amount (ADR 0027).
    audit::Entry::new(audit::action::PAY_PERIOD_CLOSED)
        .by(user.user_id)
        .by_email(&user.email)
        .with(serde_json::json!({
            "close": closed.id,
            "starts_on": closed.span.starts_on,
            "ends_on": closed.span.ends_on,
            "people": closed.people,
        }))
        .record(&state.pool)
        .await;

    Ok((StatusCode::CREATED, Json(detail(&state.pool, closed.id).await?)))
}

/// Why a close is reopened. Required.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReopenRequest {
    pub reason: String,
}

/// Reopens the last closed period. Its close and what it froze stay readable
/// as reopened; its dates are open again, and closing it again freezes them
/// anew.
pub async fn reopen(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
    Json(request): Json<ReopenRequest>,
) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    let reason = clean_note(Some(request.reason))?.ok_or_else(|| ApiError::bad_request("reason is required: say why the period is reopened"))?;

    let mut tx = state.pool.begin().await?;
    lock_alone(&mut tx).await?;
    let close = close_by_id(&state.pool, id)
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, format!("no close {id}")))?;
    if close.reopened_at.is_some() {
        return Err(ApiError::new(StatusCode::CONFLICT, format!("close {id} has already been reopened")));
    }
    let last = last_close(&mut *tx).await?;
    if let Some(last) = last
        && last.id != close.id
    {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!(
                "only the last closed period can be reopened: {} to {} (close {})",
                last.starts_on, last.ends_on, last.id
            ),
        ));
    }
    sqlx::query("UPDATE pay_period_closes SET reopened_by = $2, reopened_at = now(), reopen_reason = $3 WHERE id = $1")
        .bind(id)
        .bind(user.user_id)
        .bind(&reason)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    tracing::info!(close = id, by = %user.user_id, "reopened a pay period");
    audit::Entry::new(audit::action::PAY_PERIOD_REOPENED)
        .by(user.user_id)
        .by_email(&user.email)
        .with(serde_json::json!({
            "close": id,
            "starts_on": close.starts_on,
            "ends_on": close.ends_on,
            "reason": reason,
        }))
        .record(&state.pool)
        .await;

    Ok(Json(detail(&state.pool, id).await?))
}

/// One close, whole. Reading it reads everybody's money in the period, and is
/// recorded.
pub async fn show(State(state): State<AppState>, user: CurrentUser, Path(id): Path<i64>) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    let detail = detail(&state.pool, id).await?;
    audit::Entry::new(audit::action::PAY_PERIOD_VIEWED)
        .by(user.user_id)
        .by_email(&user.email)
        .with(serde_json::json!({
            "close": id,
            "starts_on": detail.starts_on,
            "ends_on": detail.ends_on,
        }))
        .record(&state.pool)
        .await;
    Ok(Json(detail))
}

/// What a person's figures over a period add up to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Summary {
    pub totals: Vec<Total>,
    /// The same money read in the base currency; absent without one.
    pub in_base: Option<InBase>,
    pub not_accrued: NotAccrued,
}

/// One person in a close.
#[derive(Debug, Serialize)]
pub struct Person {
    pub user_id: Uuid,
    pub name: String,
    pub email: String,
    /// What was frozen at the close. Empty for somebody whose first figures
    /// in the period arrived after it.
    pub frozen: Summary,
    /// What the same dates come to now, from what is stored today.
    pub now: Summary,
    /// Whether the two differ: something arrived or changed since the close.
    /// The frozen figures stand; the difference is settled, if at all, by an
    /// entry in a period still open.
    pub changed: bool,
}

#[derive(Debug, Serialize)]
pub struct Reopened {
    pub at: DateTime<Utc>,
    pub by: Recorder,
    pub reason: String,
}

/// A close, whole.
#[derive(Debug, Serialize)]
pub struct CloseView {
    pub id: i64,
    pub starts_on: NaiveDate,
    pub ends_on: NaiveDate,
    pub closed_at: DateTime<Utc>,
    pub closed_by: Recorder,
    /// Absent while the close is in effect.
    pub reopened: Option<Reopened>,
    /// Everybody's totals added up, currency by currency.
    pub totals: PeriodTotals,
    /// In the order of their names.
    pub people: Vec<Person>,
}

/// What a close came to for everybody, as frozen and as it would come to now.
#[derive(Debug, Serialize)]
pub struct PeriodTotals {
    pub frozen: Vec<Total>,
    pub now: Vec<Total>,
    /// What was frozen, read in the base currency; absent without one.
    pub frozen_in_base: Option<InBase>,
}

fn summary_of(user_id: Uuid, span: Span, figures: Figures, money: &Money) -> Summary {
    let accruals = accrual::summarize(user_id, &span.range(), figures, &HashMap::new(), Vec::new(), money);
    Summary {
        totals: accruals.totals,
        in_base: accruals.in_base,
        not_accrued: accruals.not_accrued,
    }
}

async fn detail(pool: &PgPool, id: i64) -> Result<CloseView, ApiError> {
    let close = close_by_id(pool, id)
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, format!("no close {id}")))?;
    let span = close.span();
    let money = Money::load(pool, span.ends_on).await?;

    let rows: Vec<(Uuid, serde_json::Value)> = sqlx::query_as("SELECT user_id, figures FROM pay_period_figures WHERE close_id = $1")
        .bind(id)
        .fetch_all(pool)
        .await?;
    let mut frozen: BTreeMap<Uuid, Figures> = BTreeMap::new();
    for (user_id, value) in rows {
        frozen.insert(user_id, thaw(value)?);
    }
    let mut ids: Vec<Uuid> = frozen.keys().copied().collect();
    for person in people_in(pool, span).await? {
        if !frozen.contains_key(&person) {
            ids.push(person);
        }
    }

    let names: Vec<(Uuid, String, String)> = sqlx::query_as("SELECT id, display_name, email FROM users WHERE id = ANY($1)")
        .bind(ids)
        .fetch_all(pool)
        .await?;
    let mut people = Vec::with_capacity(names.len());
    for (user_id, name, email) in names {
        let was = summary_of(user_id, span, frozen.remove(&user_id).unwrap_or_default(), &money);
        let now = summary_of(user_id, span, accrual::derive(pool, user_id, &span.range(), &money.currencies).await?, &money);
        people.push(Person {
            user_id,
            name,
            email,
            changed: (&was.totals, &was.not_accrued) != (&now.totals, &now.not_accrued),
            frozen: was,
            now,
        });
    }
    people.sort_by(|a, b| a.name.cmp(&b.name).then(a.user_id.cmp(&b.user_id)));

    Ok(CloseView {
        id: close.id,
        starts_on: close.starts_on,
        ends_on: close.ends_on,
        closed_at: close.closed_at,
        closed_by: Recorder {
            id: close.closed_by,
            name: close.closed_by_name.clone(),
        },
        reopened: match (close.reopened_at, close.reopened_by, close.reopen_reason) {
            (Some(at), Some(by), Some(reason)) => Some(Reopened {
                at,
                by: Recorder {
                    id: by,
                    name: close.reopened_by_name.unwrap_or_default(),
                },
                reason,
            }),
            _ => None,
        },
        totals: PeriodTotals {
            frozen: accrual::added_up(people.iter().flat_map(|person| &person.frozen.totals), &money.currencies),
            now: accrual::added_up(people.iter().flat_map(|person| &person.now.totals), &money.currencies),
            frozen_in_base: money.added_up_in_base(people.iter().filter_map(|person| person.frozen.in_base.as_ref())),
        },
        people,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(text: &str) -> NaiveDate {
        text.parse().expect("a test date")
    }

    fn span(from: &str, to: &str) -> Span {
        Span {
            starts_on: date(from),
            ends_on: date(to),
        }
    }

    #[test]
    fn a_month_runs_to_its_last_day_and_starts_short_where_the_schedule_does() {
        assert_eq!(
            containing(Kind::Month, date("2026-01-01"), date("2026-02-10")),
            span("2026-02-01", "2026-02-28")
        );
        assert_eq!(
            containing(Kind::Month, date("2026-11-10"), date("2026-11-20")),
            span("2026-11-10", "2026-11-30"),
            "the first period starts with the schedule"
        );
        assert_eq!(
            containing(Kind::Month, date("2026-11-10"), date("2028-02-29")),
            span("2028-02-01", "2028-02-29")
        );
    }

    #[test]
    fn half_a_month_is_the_first_fifteen_days_and_the_rest() {
        let first_open = date("2026-01-01");
        assert_eq!(containing(Kind::HalfMonth, first_open, date("2026-02-15")), span("2026-02-01", "2026-02-15"));
        assert_eq!(containing(Kind::HalfMonth, first_open, date("2026-02-16")), span("2026-02-16", "2026-02-28"));
        assert_eq!(containing(Kind::HalfMonth, first_open, date("2026-12-31")), span("2026-12-16", "2026-12-31"));
    }

    #[test]
    fn a_week_is_monday_to_sunday() {
        // 2026-12-01 is a Tuesday: the first week after a monthly close is
        // short, and the next is whole.
        let first_open = date("2026-12-01");
        assert_eq!(containing(Kind::Week, first_open, first_open), span("2026-12-01", "2026-12-06"));
        assert_eq!(containing(Kind::Week, first_open, date("2026-12-09")), span("2026-12-07", "2026-12-13"));
    }

    #[test]
    fn two_weeks_count_from_the_first_open_date() {
        let first_open = date("2026-12-01");
        assert_eq!(containing(Kind::TwoWeeks, first_open, first_open), span("2026-12-01", "2026-12-14"));
        assert_eq!(containing(Kind::TwoWeeks, first_open, date("2026-12-14")), span("2026-12-01", "2026-12-14"));
        assert_eq!(containing(Kind::TwoWeeks, first_open, date("2026-12-15")), span("2026-12-15", "2026-12-28"));
    }

    #[test]
    fn the_open_periods_tile_the_range_without_a_gap() {
        for kind in [Kind::Week, Kind::TwoWeeks, Kind::HalfMonth, Kind::Month] {
            let first_open = date("2026-01-07");
            let periods = open_periods(kind, first_open, date("2025-12-01"), date("2026-12-31"));
            assert_eq!(periods[0].starts_on, first_open, "{kind:?}: nothing before the first open date");
            for pair in periods.windows(2) {
                assert_eq!(pair[0].ends_on + Duration::days(1), pair[1].starts_on, "{kind:?}");
                assert!(pair[1].starts_on <= pair[1].ends_on);
            }
            assert!(periods.last().unwrap().ends_on >= date("2026-12-31"), "{kind:?}");
            // Each period is the one its own first date is in, so closing
            // them one by one walks this same ribbon.
            for period in &periods {
                assert_eq!(containing(kind, period.starts_on, period.starts_on), *period, "{kind:?}");
            }
        }
    }

    #[test]
    fn the_first_open_date_follows_the_last_close() {
        let schedule = Schedule {
            kind: Kind::Month,
            from: date("2026-10-01"),
        };
        assert_eq!(first_open(schedule, None), date("2026-10-01"));
        let close = Close {
            id: 1,
            starts_on: date("2026-10-01"),
            ends_on: date("2026-10-31"),
            closed_by: Uuid::nil(),
            closed_by_name: "admin".to_string(),
            closed_at: DateTime::<Utc>::UNIX_EPOCH,
            reopened_by: None,
            reopened_by_name: None,
            reopened_at: None,
            reopen_reason: None,
        };
        assert_eq!(first_open(schedule, Some(&close)), date("2026-11-01"));
    }

    #[test]
    fn frozen_figures_name_their_format() {
        let value = freeze(Figures::default()).unwrap();
        assert_eq!(value["format"], FORMAT);
        assert!(thaw(value).unwrap().is_empty());
        let other = serde_json::json!({ "format": 99, "figures": { "days": [], "pieces": [], "adjustments": [] } });
        assert!(thaw(other).is_err());
    }

    #[test]
    fn what_was_not_priced_thaws_as_it_froze() {
        // A date with no terms and a piece with no rate carry no amount: the
        // nulls must come back as nulls, not stop the period being read.
        use crate::{
            calendar::WorkdayKind,
            pay::{
                accrual::{DayAccrual, Status},
                piece::{PieceStatus, Priced},
            },
        };
        let figures = Figures {
            days: vec![DayAccrual {
                date: date("2026-10-05"),
                kind: WorkdayKind::Work,
                rest_day: false,
                worked_seconds: None,
                norm_seconds: 28_800,
                status: Status::Open,
                terms: None,
                lines: Vec::new(),
                amount: None,
            }],
            pieces: vec![Priced {
                entry: 1,
                date: date("2026-10-06"),
                unit: "page".to_string(),
                quantity: "2.5".parse().unwrap(),
                task_group: None,
                status: PieceStatus::NoRate,
                rate: None,
                amount: None,
            }],
            adjustments: Vec::new(),
        };
        let thawed = thaw(freeze(figures.clone()).unwrap()).unwrap();
        assert_eq!(thawed, figures);
        // And through the text the database hands back.
        let text = serde_json::to_string(&freeze(figures.clone()).unwrap()).unwrap();
        assert_eq!(thaw(serde_json::from_str(&text).unwrap()).unwrap(), figures);
    }

    #[test]
    fn the_wire_names_are_the_contract() {
        assert_eq!(serde_json::to_value(Kind::TwoWeeks).unwrap(), "two_weeks");
        assert_eq!(serde_json::to_value(Kind::HalfMonth).unwrap(), "half_month");
        assert_eq!(serde_json::to_value(PeriodState::Upcoming).unwrap(), "upcoming");
    }
}
