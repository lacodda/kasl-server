//! Piecework: units of work, and what each unit pays (ADR 0031).
//!
//! `GET` and `POST /api/v1/users/{id}/piece-rates` and
//! `/api/v1/users/{id}/piece-work` for whoever holds the finance privilege
//! (ADR 0033); `GET
//! /api/v1/me/piece-rates` and `/api/v1/me/piece-work` for the person.
//!
//! A layer on top of a person's basis, not a basis of its own (ADR 0027): a
//! salary with piece rates is a monthly basis plus this. Two histories, both
//! appended to and never rewritten:
//!
//! * **Piece rates** - what a unit of a kind pays, per person, version by
//!   version, under the rule every history here follows
//!   ([`crate::history::in_force`]): a raise from a date leaves the units
//!   before it at the old rate.
//! * **Piece work** - units done, on a date, optionally under one of the
//!   person's kasl tasks. kasl has no notion of a unit - a task carries a name
//!   and a percentage - so whoever keeps the pay enters the units, and the
//!   task is what ties them to the tracker. A mistake is corrected by a later entry
//!   that takes the corrected one's place; a quantity of nothing withdraws it.
//!
//! Each counted entry is priced on its own: its quantity times the rate in
//! force for its unit on its date, rounded once to the currency's minor unit.
//! An entry with no rate in force on its date is said so, not priced at zero.

use std::collections::HashMap;

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
};
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use super::{
    currency::{Currencies, Currency},
    period,
    terms::{self, clean_note, email_of, parse_rate},
};
use crate::{
    app::AppState,
    audit,
    calendar::Norm,
    error::ApiError,
    history::{self, Standing, Versioned},
    login::CurrentUser,
    me::{Range, validate_range},
};

/// The longest name a kind of unit may have, as the column checks it.
const UNIT_MAX_CHARS: usize = 60;

/// The most decimal places a quantity may carry: the column is
/// `numeric(14, 4)`.
const QUANTITY_SCALE: u32 = 4;

/// Digits before the decimal point a quantity may have.
const QUANTITY_INTEGER_DIGITS: u32 = 10;

// Rates -----------------------------------------------------------------------

/// One version of what a unit of a kind pays one person, as stored.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Rate {
    pub id: i64,
    pub user_id: Uuid,
    pub unit: String,
    pub effective_from: NaiveDate,
    pub rate: Decimal,
    pub currency: String,
    pub note: Option<String>,
    pub recorded_by: Uuid,
    pub recorded_by_name: String,
    pub recorded_at: DateTime<Utc>,
}

impl Versioned for Rate {
    fn id(&self) -> i64 {
        self.id
    }
    fn effective_from(&self) -> NaiveDate {
        self.effective_from
    }
}

/// The version of `unit`'s rate in force on `date`, if any is.
pub fn rate_on<'a>(rates: &'a [Rate], unit: &str, date: NaiveDate) -> Option<&'a Rate> {
    let of_unit: Vec<&Rate> = rates.iter().filter(|rate| rate.unit == unit).collect();
    history::in_force(&of_unit, date).copied()
}

/// A kind of unit as stored: trimmed and in lower case, so "Page" and "page"
/// are one kind and a rate recorded for one prices the other.
pub fn parse_unit(text: &str) -> Result<String, ApiError> {
    let unit = text.trim().to_lowercase();
    if unit.is_empty() {
        return Err(ApiError::bad_request("unit is empty"));
    }
    if unit.chars().count() > UNIT_MAX_CHARS {
        return Err(ApiError::bad_request(format!("unit is longer than {UNIT_MAX_CHARS} characters")));
    }
    Ok(unit)
}

/// Every piece rate a person has, every version.
pub async fn rates_of(pool: &PgPool, user_id: Uuid) -> Result<Vec<Rate>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT p.id, p.user_id, p.unit, p.effective_from, p.rate, p.currency, p.note,
                p.recorded_by, r.display_name AS recorded_by_name, p.recorded_at
         FROM piece_rates p
         JOIN users r ON r.id = p.recorded_by
         WHERE p.user_id = $1
         ORDER BY p.unit, p.effective_from DESC, p.id DESC",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?)
}

/// A version of a piece rate to record.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewRate {
    pub unit: String,
    pub effective_from: NaiveDate,
    /// A decimal string per unit, like `"12.50"`.
    pub rate: String,
    pub currency: String,
    #[serde(default)]
    pub note: Option<String>,
}

/// A rate checked and ready to write.
#[derive(Debug, Clone)]
pub struct CheckedRate {
    pub unit: String,
    pub effective_from: NaiveDate,
    pub rate: Decimal,
    pub currency: Currency,
    pub note: Option<String>,
}

impl NewRate {
    pub fn check(self, currencies: &Currencies) -> Result<CheckedRate, ApiError> {
        Ok(CheckedRate {
            unit: parse_unit(&self.unit)?,
            effective_from: self.effective_from,
            rate: parse_rate(&self.rate)?,
            currency: currencies.parse(&self.currency)?,
            note: clean_note(self.note)?,
        })
    }
}

/// Writes one version of a piece rate, and answers its id. Shared by the
/// handler and the demo's seed.
pub async fn write_rate<'c, E>(executor: E, user_id: Uuid, rate: &CheckedRate, recorded_by: Uuid) -> Result<i64, sqlx::Error>
where
    E: sqlx::PgExecutor<'c>,
{
    sqlx::query_scalar(
        "INSERT INTO piece_rates (user_id, unit, effective_from, rate, currency, note, recorded_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         RETURNING id",
    )
    .bind(user_id)
    .bind(&rate.unit)
    .bind(rate.effective_from)
    .bind(rate.rate)
    .bind(rate.currency.code())
    .bind(rate.note.as_deref())
    .bind(recorded_by)
    .fetch_one(executor)
    .await
}

/// A person's piece rates, one history per kind of unit.
#[derive(Debug, Serialize)]
pub struct RateHistory {
    pub user_id: Uuid,
    /// The day each `state` was read on (ADR 0003).
    pub as_of: NaiveDate,
    /// In the order of their names.
    pub units: Vec<UnitRates>,
}

#[derive(Debug, Serialize)]
pub struct UnitRates {
    pub unit: String,
    /// Latest start first; of two with one start, the later recorded first.
    pub versions: Vec<RateView>,
}

#[derive(Debug, Serialize)]
pub struct RateView {
    pub id: i64,
    pub effective_from: NaiveDate,
    /// A decimal string, as rates are everywhere here.
    pub rate: String,
    pub currency: String,
    pub note: Option<String>,
    pub state: Standing,
    pub recorded_at: DateTime<Utc>,
    pub recorded_by: terms::Recorder,
}

/// A person's piece rates as the API answers them.
pub async fn rate_history(pool: &PgPool, user_id: Uuid) -> Result<RateHistory, ApiError> {
    let rates = rates_of(pool, user_id).await?;
    let today = Norm::today(pool).await?;
    let currencies = Currencies::load(pool).await?;
    let mut units: Vec<UnitRates> = Vec::new();
    for unit in rates.chunk_by(|a, b| a.unit == b.unit) {
        units.push(UnitRates {
            unit: unit[0].unit.clone(),
            versions: unit
                .iter()
                .map(|rate| RateView {
                    id: rate.id,
                    effective_from: rate.effective_from,
                    rate: currencies.written(rate.rate, &rate.currency),
                    currency: rate.currency.clone(),
                    note: rate.note.clone(),
                    state: history::standing(rate, unit, today),
                    recorded_at: rate.recorded_at,
                    recorded_by: terms::Recorder {
                        id: rate.recorded_by,
                        name: rate.recorded_by_name.clone(),
                    },
                })
                .collect(),
        });
    }
    Ok(RateHistory { user_id, as_of: today, units })
}

/// Somebody's piece rates. The finance privilege's, like their terms;
/// reading another person's is recorded.
pub async fn rates_of_user(State(state): State<AppState>, user: CurrentUser, Path(target): Path<Uuid>) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    let email = email_of(&state.pool, target).await?;
    let history = rate_history(&state.pool, target).await?;
    if target != user.user_id {
        audit::Entry::new(audit::action::PIECE_RATES_VIEWED)
            .by(user.user_id)
            .by_email(&user.email)
            .on(target)
            .labelled(email)
            .record(&state.pool)
            .await;
    }
    Ok(Json(history))
}

/// The person's own piece rates.
pub async fn my_rates(State(state): State<AppState>, user: CurrentUser) -> Result<impl IntoResponse, ApiError> {
    Ok(Json(rate_history(&state.pool, user.user_id).await?))
}

/// Records a version of somebody's piece rate. The finance privilege's.
pub async fn record_rate(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(target): Path<Uuid>,
    Json(input): Json<NewRate>,
) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    let email = email_of(&state.pool, target).await?;

    let mut tx = state.pool.begin().await?;
    period::hold(&mut tx).await?;
    let rate = input.check(&Currencies::load_in(&mut tx).await?)?;
    period::require_open(&mut tx, &[rate.effective_from], "a piece rate starting").await?;
    let id = write_rate(&mut *tx, target, &rate, user.user_id).await?;
    tx.commit().await?;
    let history = rate_history(&state.pool, target).await?;
    let corrects = history
        .units
        .iter()
        .filter(|unit| unit.unit == rate.unit)
        .flat_map(|unit| &unit.versions)
        .filter(|other| other.effective_from == rate.effective_from && other.id < id)
        .map(|other| other.id)
        .max();

    tracing::info!(user = %target, version = id, by = %user.user_id, "recorded a piece rate");
    // The fact, never the amount (ADR 0027).
    audit::Entry::new(audit::action::PIECE_RATE_RECORDED)
        .by(user.user_id)
        .by_email(&user.email)
        .on(target)
        .labelled(email)
        .with(serde_json::json!({
            "version": id,
            "unit": rate.unit,
            "effective_from": rate.effective_from,
            "currency": rate.currency.code(),
            "corrects": corrects,
        }))
        .record(&state.pool)
        .await;

    Ok((StatusCode::CREATED, Json(history)))
}

// Work ------------------------------------------------------------------------

/// One entry of units done, as stored.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Entry {
    pub id: i64,
    pub user_id: Uuid,
    pub date: NaiveDate,
    pub unit: String,
    pub quantity: Decimal,
    pub task_group: Option<i32>,
    pub note: Option<String>,
    pub corrects: Option<i64>,
    /// The later entry that took this one's place, when one did.
    pub corrected_by: Option<i64>,
    pub recorded_by: Uuid,
    pub recorded_by_name: String,
    pub recorded_at: DateTime<Utc>,
}

impl Entry {
    /// Whether the entry counts: nothing has corrected it, and it is not
    /// itself a withdrawal.
    pub fn counted(&self) -> bool {
        self.corrected_by.is_none() && self.quantity > Decimal::ZERO
    }
}

/// Reads a quantity written as a decimal string, refusing what the column
/// would change or cannot hold. Zero is allowed here; whether it may be
/// written is the entry's to say.
pub fn parse_quantity(text: &str) -> Result<Decimal, ApiError> {
    let quantity = Decimal::from_str_exact(text.trim()).map_err(|_| {
        ApiError::bad_request(format!(
            "quantity must be a decimal number written as a string, like \"3\" or \"2.5\" - not {text:?}"
        ))
    })?;
    if quantity < Decimal::ZERO {
        return Err(ApiError::bad_request("quantity cannot be negative: correct the entry instead"));
    }
    let quantity = quantity.normalize();
    if quantity.scale() > QUANTITY_SCALE {
        return Err(ApiError::bad_request(format!(
            "quantity has more than {QUANTITY_SCALE} decimal places, and would be rounded"
        )));
    }
    if quantity.trunc() >= Decimal::from(10_i64.pow(QUANTITY_INTEGER_DIGITS)) {
        return Err(ApiError::bad_request("quantity is too large"));
    }
    Ok(quantity)
}

/// Units of work to record, or a correction of an entry recorded before.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewEntry {
    pub date: NaiveDate,
    pub unit: String,
    /// A decimal string, like `"3"` or `"2.5"`. `"0"` only in a correction,
    /// where it withdraws the entry corrected.
    pub quantity: String,
    /// The kasl task the work was done under: the task's chain id, as the
    /// person's days carry it.
    #[serde(default)]
    pub task: Option<i32>,
    #[serde(default)]
    pub note: Option<String>,
    /// The entry this one corrects, which it replaces whole.
    #[serde(default)]
    pub corrects: Option<i64>,
}

/// An entry checked and ready to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedEntry {
    pub date: NaiveDate,
    pub unit: String,
    pub quantity: Decimal,
    pub task: Option<i32>,
    pub note: Option<String>,
    pub corrects: Option<i64>,
}

impl NewEntry {
    pub fn check(self) -> Result<CheckedEntry, ApiError> {
        let quantity = parse_quantity(&self.quantity)?;
        if quantity == Decimal::ZERO && self.corrects.is_none() {
            return Err(ApiError::bad_request("a quantity of nothing only withdraws an entry: name it in corrects"));
        }
        Ok(CheckedEntry {
            date: self.date,
            unit: parse_unit(&self.unit)?,
            quantity,
            task: self.task,
            note: clean_note(self.note)?,
            corrects: self.corrects,
        })
    }
}

/// Writes one entry, and answers its id. Shared by the handler and the
/// demo's seed.
pub async fn write_entry<'c, E>(executor: E, user_id: Uuid, entry: &CheckedEntry, recorded_by: Uuid) -> Result<i64, sqlx::Error>
where
    E: sqlx::PgExecutor<'c>,
{
    sqlx::query_scalar(
        "INSERT INTO piece_work (user_id, date, unit, quantity, task_group, note, corrects, recorded_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         RETURNING id",
    )
    .bind(user_id)
    .bind(entry.date)
    .bind(&entry.unit)
    .bind(entry.quantity)
    .bind(entry.task)
    .bind(entry.note.as_deref())
    .bind(entry.corrects)
    .bind(recorded_by)
    .fetch_one(executor)
    .await
}

/// The columns an [`Entry`] is read with, `w` being `piece_work`.
const ENTRY_COLUMNS: &str = "w.id, w.user_id, w.date, w.unit, w.quantity, w.task_group, w.note, w.corrects,
                c.id AS corrected_by, w.recorded_by, r.display_name AS recorded_by_name, w.recorded_at";

/// Every entry dated in a range, counted or not, oldest first.
pub async fn entries_in(pool: &PgPool, user_id: Uuid, range: &Range) -> Result<Vec<Entry>, ApiError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ENTRY_COLUMNS}
         FROM piece_work w
         JOIN users r ON r.id = w.recorded_by
         LEFT JOIN piece_work c ON c.corrects = w.id
         WHERE w.user_id = $1 AND w.date BETWEEN $2 AND $3
         ORDER BY w.date, w.id"
    )))
    .bind(user_id)
    .bind(range.from)
    .bind(range.to)
    .fetch_all(pool)
    .await?)
}

/// One entry, whoever it belongs to.
async fn entry(pool: &PgPool, id: i64) -> Result<Option<Entry>, ApiError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ENTRY_COLUMNS}
         FROM piece_work w
         JOIN users r ON r.id = w.recorded_by
         LEFT JOIN piece_work c ON c.corrects = w.id
         WHERE w.id = $1"
    )))
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

/// The name each task chain goes by now: its newest row's.
///
/// Read when shown rather than copied into the entry, so a privacy level that
/// stops keeping tasks takes the names away from piecework too (ADR 0011):
/// the entry keeps the chain's number, and the name is simply no longer there.
pub async fn task_names(pool: &PgPool, user_id: Uuid, groups: &[i32]) -> Result<HashMap<i32, String>, ApiError> {
    if groups.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(i32, String)> = sqlx::query_as(
        "SELECT DISTINCT ON (agent_group_id) agent_group_id, name
         FROM tasks
         WHERE user_id = $1 AND agent_group_id = ANY($2)
         ORDER BY agent_group_id, date DESC, recorded_at DESC",
    )
    .bind(user_id)
    .bind(groups)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().collect())
}

/// The kasl task an entry was done under.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaskRef {
    /// The task's chain id, as the person's days carry it.
    pub group: i32,
    /// Its name now; absent when the task is no longer stored.
    pub name: Option<String>,
}

fn task_ref(group: Option<i32>, names: &HashMap<i32, String>) -> Option<TaskRef> {
    group.map(|group| TaskRef {
        group,
        name: names.get(&group).cloned(),
    })
}

/// One entry as the API answers it.
#[derive(Debug, Serialize)]
pub struct EntryView {
    pub id: i64,
    pub date: NaiveDate,
    pub unit: String,
    /// A decimal string.
    pub quantity: String,
    pub task: Option<TaskRef>,
    pub note: Option<String>,
    /// The entry this one replaced.
    pub corrects: Option<i64>,
    /// The entry that replaced this one.
    pub corrected_by: Option<i64>,
    /// Whether it counts: not corrected, and not a withdrawal.
    pub counted: bool,
    pub recorded_at: DateTime<Utc>,
    pub recorded_by: terms::Recorder,
}

impl EntryView {
    fn of(entry: &Entry, names: &HashMap<i32, String>) -> Self {
        Self {
            id: entry.id,
            date: entry.date,
            unit: entry.unit.clone(),
            quantity: entry.quantity.normalize().to_string(),
            task: task_ref(entry.task_group, names),
            note: entry.note.clone(),
            corrects: entry.corrects,
            corrected_by: entry.corrected_by,
            counted: entry.counted(),
            recorded_at: entry.recorded_at,
            recorded_by: terms::Recorder {
                id: entry.recorded_by,
                name: entry.recorded_by_name.clone(),
            },
        }
    }
}

/// A person's piecework over a range.
#[derive(Debug, Serialize)]
pub struct Work {
    pub user_id: Uuid,
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// Every entry dated in the range, corrected ones and withdrawals
    /// included, oldest first.
    pub entries: Vec<EntryView>,
}

async fn work_of(pool: &PgPool, user_id: Uuid, range: &Range) -> Result<Work, ApiError> {
    let entries = entries_in(pool, user_id, range).await?;
    let groups: Vec<i32> = entries.iter().filter_map(|entry| entry.task_group).collect();
    let names = task_names(pool, user_id, &groups).await?;
    Ok(Work {
        user_id,
        from: range.from,
        to: range.to,
        entries: entries.iter().map(|entry| EntryView::of(entry, &names)).collect(),
    })
}

/// Somebody's piecework. The finance privilege's; reading another person's
/// is recorded with the range.
pub async fn work_of_user(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(target): Path<Uuid>,
    Query(range): Query<Range>,
) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    validate_range(&range)?;
    let email = email_of(&state.pool, target).await?;
    let work = work_of(&state.pool, target, &range).await?;
    if target != user.user_id {
        audit::Entry::new(audit::action::PIECE_WORK_VIEWED)
            .by(user.user_id)
            .by_email(&user.email)
            .on(target)
            .labelled(email)
            .with(serde_json::json!({ "from": range.from, "to": range.to }))
            .record(&state.pool)
            .await;
    }
    Ok(Json(work))
}

/// The person's own piecework.
pub async fn my_work(State(state): State<AppState>, user: CurrentUser, Query(range): Query<Range>) -> Result<impl IntoResponse, ApiError> {
    validate_range(&range)?;
    Ok(Json(work_of(&state.pool, user.user_id, &range).await?))
}

/// Records units of somebody's work, or corrects an entry. The finance
/// privilege's.
///
/// The unit must be one the person has a rate for - on some date, not
/// necessarily this one: a rate recorded later prices it then, and a unit
/// nobody ever priced is a typo. The task, when named, must be one of the
/// person's own; a correction must correct one of the person's entries, and
/// one nothing has corrected yet. Neither date may be in a closed pay period.
pub async fn record_entry(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(target): Path<Uuid>,
    Json(input): Json<NewEntry>,
) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    let entry = input.check()?;
    let email = email_of(&state.pool, target).await?;

    let units: Vec<String> = sqlx::query_scalar("SELECT DISTINCT unit FROM piece_rates WHERE user_id = $1 ORDER BY unit")
        .bind(target)
        .fetch_all(&state.pool)
        .await?;
    if !units.contains(&entry.unit) {
        return Err(ApiError::bad_request(if units.is_empty() {
            format!("no piece rate is recorded for this person, so {:?} pays nothing: record one first", entry.unit)
        } else {
            format!(
                "no piece rate is recorded for {:?}; this person has rates for: {}",
                entry.unit,
                units.join(", ")
            )
        }));
    }

    if let Some(group) = entry.task {
        let known: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM tasks WHERE user_id = $1 AND agent_group_id = $2)")
            .bind(target)
            .bind(group)
            .fetch_one(&state.pool)
            .await?;
        if !known {
            return Err(ApiError::bad_request(format!("task {group} is not among this person's tasks")));
        }
    }

    let mut dates = vec![entry.date];
    if let Some(corrected) = entry.corrects {
        match self::entry(&state.pool, corrected).await? {
            Some(previous) if previous.user_id == target => {
                if let Some(by) = previous.corrected_by {
                    return Err(ApiError::new(
                        StatusCode::CONFLICT,
                        format!("entry {corrected} has already been corrected by entry {by}: correct that one"),
                    ));
                }
                dates.push(previous.date);
            }
            _ => return Err(ApiError::new(StatusCode::NOT_FOUND, format!("no entry {corrected} for this person"))),
        }
    }

    // Neither the entry nor the one it corrects may be dated in a closed pay
    // period: a unit dated there would count in no period at all (ADR 0032).
    let mut tx = state.pool.begin().await?;
    period::require_open(&mut tx, &dates, "piecework").await?;
    let id = write_entry(&mut *tx, target, &entry, user.user_id).await.map_err(|error| match &error {
        // Two corrections of one entry at the same moment: the unique index
        // lets one through.
        sqlx::Error::Database(db) if db.is_unique_violation() => ApiError::new(
            StatusCode::CONFLICT,
            format!("entry {} has just been corrected by somebody else", entry.corrects.unwrap_or_default()),
        ),
        _ => ApiError::from(error),
    })?;
    tx.commit().await?;

    tracing::info!(user = %target, entry = id, by = %user.user_id, "recorded piecework");
    // The entry, its date and unit - not the quantity, which with the rate is
    // the money (ADR 0027).
    audit::Entry::new(audit::action::PIECE_WORK_RECORDED)
        .by(user.user_id)
        .by_email(&user.email)
        .on(target)
        .labelled(email)
        .with(serde_json::json!({
            "entry": id,
            "date": entry.date,
            "unit": entry.unit,
            "task": entry.task,
            "corrects": entry.corrects,
        }))
        .record(&state.pool)
        .await;

    let stored = self::entry(&state.pool, id)
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "an entry just written is not there"))?;
    let names = task_names(&state.pool, target, &stored.task_group.into_iter().collect::<Vec<_>>()).await?;
    Ok((StatusCode::CREATED, Json(EntryView::of(&stored, &names))))
}

// Pricing ---------------------------------------------------------------------

/// Where a counted entry stands in an accrual.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PieceStatus {
    /// Priced at the rate in force for its unit on its date.
    Accrued,
    /// No rate for its unit was in force on its date - which is not a rate of
    /// zero.
    NoRate,
}

/// One counted entry, priced. Serialized only to be frozen with a closed
/// period, every amount as an exact decimal string; the task's name is not
/// in it, and is read from the task when shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Priced {
    pub entry: i64,
    pub date: NaiveDate,
    pub unit: String,
    #[serde(with = "rust_decimal::serde::str")]
    pub quantity: Decimal,
    pub task_group: Option<i32>,
    pub status: PieceStatus,
    /// The rate version that priced it.
    pub rate: Option<RateRef>,
    /// Quantity times rate, rounded once; `None` unless accrued.
    #[serde(with = "rust_decimal::serde::str_option")]
    pub amount: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RateRef {
    pub id: i64,
    #[serde(with = "rust_decimal::serde::str")]
    pub rate: Decimal,
    pub currency: String,
}

/// Prices every counted entry given.
pub fn price(entries: &[Entry], rates: &[Rate], currencies: &Currencies) -> Vec<Priced> {
    entries
        .iter()
        .filter(|entry| entry.counted())
        .map(|entry| {
            let rate = rate_on(rates, &entry.unit, entry.date);
            Priced {
                entry: entry.id,
                date: entry.date,
                unit: entry.unit.clone(),
                quantity: entry.quantity,
                task_group: entry.task_group,
                status: if rate.is_some() { PieceStatus::Accrued } else { PieceStatus::NoRate },
                amount: rate.map(|rate| round(entry.quantity * rate.rate, currencies.places(&rate.currency))),
                rate: rate.map(|rate| RateRef {
                    id: rate.id,
                    rate: rate.rate,
                    currency: rate.currency.clone(),
                }),
            }
        })
        .collect()
}

/// A priced entry as the accruals answer it.
#[derive(Debug, Serialize)]
pub struct PieceView {
    pub entry: i64,
    pub date: NaiveDate,
    pub unit: String,
    pub quantity: String,
    pub task: Option<TaskRef>,
    pub status: PieceStatus,
    /// The rate version, its rate and currency; absent with no rate.
    pub rate_id: Option<i64>,
    pub rate: Option<String>,
    pub currency: Option<String>,
    /// A decimal string in the rate's currency; absent unless accrued.
    pub amount: Option<String>,
}

impl PieceView {
    pub fn of(priced: &Priced, names: &HashMap<i32, String>, currencies: &Currencies) -> Self {
        let currency = priced.rate.as_ref().map(|rate| rate.currency.clone());
        Self {
            entry: priced.entry,
            date: priced.date,
            unit: priced.unit.clone(),
            quantity: priced.quantity.normalize().to_string(),
            task: task_ref(priced.task_group, names),
            status: priced.status,
            rate_id: priced.rate.as_ref().map(|rate| rate.id),
            rate: priced.rate.as_ref().map(|rate| currencies.written(rate.rate, &rate.currency)),
            amount: priced
                .amount
                .zip(currency.as_deref())
                .map(|(amount, currency)| currencies.written(amount, currency)),
            currency,
        }
    }
}

/// Rounds once, half a cent and up going up - as an accrual's lines do.
fn round(amount: Decimal, minor: u32) -> Decimal {
    amount.round_dp_with_strategy(minor, RoundingStrategy::MidpointAwayFromZero)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(text: &str) -> NaiveDate {
        text.parse().expect("a test date")
    }

    fn decimal(text: &str) -> Decimal {
        text.parse().expect("a test decimal")
    }

    fn rate(id: i64, unit: &str, from: &str, rate: &str, currency: &str) -> Rate {
        Rate {
            id,
            user_id: Uuid::nil(),
            unit: unit.to_string(),
            effective_from: date(from),
            rate: decimal(rate),
            currency: currency.to_string(),
            note: None,
            recorded_by: Uuid::nil(),
            recorded_by_name: "admin".to_string(),
            recorded_at: DateTime::<Utc>::UNIX_EPOCH,
        }
    }

    fn entry(id: i64, day: &str, unit: &str, quantity: &str) -> Entry {
        Entry {
            id,
            user_id: Uuid::nil(),
            date: date(day),
            unit: unit.to_string(),
            quantity: decimal(quantity),
            task_group: None,
            note: None,
            corrects: None,
            corrected_by: None,
            recorded_by: Uuid::nil(),
            recorded_by_name: "admin".to_string(),
            recorded_at: DateTime::<Utc>::UNIX_EPOCH,
        }
    }

    #[test]
    fn an_entry_is_its_quantity_at_the_rate_in_force_for_its_unit_on_its_date() {
        let rates = [
            rate(1, "page", "2026-01-01", "4.50", "EUR"),
            rate(2, "page", "2026-11-16", "5", "EUR"),
            rate(3, "illustration", "2026-01-01", "85", "EUR"),
        ];
        let priced = price(
            &[
                entry(1, "2026-11-13", "page", "12"),
                entry(2, "2026-11-16", "page", "2.5"),
                entry(3, "2026-11-16", "illustration", "1"),
            ],
            &rates,
            &Currencies::default(),
        );
        let amounts: Vec<Option<Decimal>> = priced.iter().map(|priced| priced.amount).collect();
        assert_eq!(
            amounts,
            [Some(decimal("54")), Some(decimal("12.5")), Some(decimal("85"))],
            "a raise from the 16th leaves the 13th at the old rate"
        );
        assert_eq!(priced[1].rate.as_ref().map(|rate| rate.id), Some(2));
    }

    #[test]
    fn a_unit_with_no_rate_on_its_date_is_said_so_not_priced_at_zero() {
        let rates = [rate(1, "page", "2026-11-16", "5", "EUR")];
        let priced = price(&[entry(1, "2026-11-13", "page", "3")], &rates, &Currencies::default());
        assert_eq!(priced[0].status, PieceStatus::NoRate);
        assert_eq!(priced[0].amount, None);
    }

    #[test]
    fn a_corrected_entry_and_a_withdrawal_do_not_count() {
        let rates = [rate(1, "page", "2026-01-01", "5", "EUR")];
        let mut wrong = entry(1, "2026-11-13", "page", "30");
        wrong.corrected_by = Some(2);
        let mut right = entry(2, "2026-11-13", "page", "3");
        right.corrects = Some(1);
        let mut kept = entry(3, "2026-11-14", "page", "4");
        kept.corrected_by = Some(4);
        let mut withdrawn = entry(4, "2026-11-14", "page", "0");
        withdrawn.corrects = Some(3);
        let priced = price(&[wrong, right, kept, withdrawn], &rates, &Currencies::default());
        let counted: Vec<i64> = priced.iter().map(|priced| priced.entry).collect();
        assert_eq!(counted, [2], "only the correction counts; the withdrawal takes the 14th away");
    }

    #[test]
    fn amounts_round_once_to_the_currency() {
        let rates = [rate(1, "page", "2026-01-01", "3.3333", "USD"), rate(2, "ticket", "2026-01-01", "1250", "JPY")];
        let priced = price(
            &[entry(1, "2026-11-13", "page", "3"), entry(2, "2026-11-13", "ticket", "1.5")],
            &rates,
            &Currencies::default(),
        );
        assert_eq!(priced[0].amount, Some(decimal("10.00")), "9.9999 rounds up to the cent");
        assert_eq!(priced[1].amount, Some(decimal("1875")), "yen have no minor unit");
    }

    #[test]
    fn a_unit_is_one_kind_whatever_its_case() {
        assert_eq!(parse_unit("  Page ").unwrap(), "page");
        assert!(parse_unit("   ").is_err());
        assert!(parse_unit(&"x".repeat(UNIT_MAX_CHARS + 1)).is_err());
    }

    #[test]
    fn a_quantity_is_a_decimal_string_that_the_column_keeps() {
        assert_eq!(parse_quantity("3").unwrap(), decimal("3"));
        assert_eq!(parse_quantity(" 2.50 ").unwrap(), decimal("2.5"));
        assert!(parse_quantity("-1").is_err(), "a negative is a correction");
        assert!(parse_quantity("1.23456").is_err(), "a fifth place would be rounded away");
        assert!(parse_quantity("three").is_err());
        assert!(parse_quantity("10000000000").is_err());
    }

    #[test]
    fn nothing_is_only_a_withdrawal() {
        let new = |quantity: &str, corrects: Option<i64>| NewEntry {
            date: date("2026-11-13"),
            unit: "page".to_string(),
            quantity: quantity.to_string(),
            task: None,
            note: None,
            corrects,
        };
        assert!(new("0", None).check().is_err());
        assert!(new("0", Some(7)).check().is_ok());
        assert!(new("2", None).check().is_ok());
    }

    #[test]
    fn the_wire_names_are_the_contract() {
        assert_eq!(serde_json::to_value(PieceStatus::Accrued).unwrap(), "accrued");
        assert_eq!(serde_json::to_value(PieceStatus::NoRate).unwrap(), "no_rate");
    }
}
