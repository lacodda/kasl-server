//! Bonuses and deductions: one-off money by the hand of whoever keeps the pay
//! (ADR 0032).
//!
//! `GET` and `POST /api/v1/users/{id}/adjustments` for whoever holds the
//! finance privilege (ADR 0033), and
//! `GET /api/v1/me/adjustments` for the person.
//!
//! A layer over the basis, like piecework (ADR 0027): a bonus for a release, a
//! deduction for an advance already paid. Every entry says why - the note is
//! required, because money given or taken by hand with no reason written down
//! is the one entry nobody can explain a month later.
//!
//! An entry is history, kept the way piecework is: never rewritten, a mistake
//! corrected by a later entry that names it and takes its place whole, and an
//! entry withdrawn corrected to an amount of nothing. The amount is always
//! positive and the kind says which way it goes, so the audit log can name the
//! kind without the amount.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
};
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use super::{
    currency::{Currencies, Currency},
    period,
    terms::{self, clean_note, email_of},
};
use crate::{
    app::AppState,
    audit,
    error::ApiError,
    login::CurrentUser,
    me::{Range, validate_range},
};

/// Digits before the decimal point the column holds: `numeric(18, 4)`.
const AMOUNT_INTEGER_DIGITS: u32 = 14;

/// Which way an adjustment goes. Mirrors the `adjustment_kind` enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "adjustment_kind", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Added to what the person earned.
    Bonus,
    /// Taken from it.
    Deduction,
}

/// One entry, as stored.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Entry {
    pub id: i64,
    pub user_id: Uuid,
    pub date: NaiveDate,
    pub kind: Kind,
    pub amount: Decimal,
    pub currency: String,
    pub note: String,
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
        self.corrected_by.is_none() && self.amount > Decimal::ZERO
    }
}

/// A counted entry as an accrual carries it - and as a closed period freezes
/// it, so every field is exact and the note goes with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counted {
    pub id: i64,
    pub date: NaiveDate,
    pub kind: Kind,
    #[serde(with = "rust_decimal::serde::str")]
    pub amount: Decimal,
    pub currency: String,
    pub note: String,
}

impl Counted {
    /// The amount with its sign: what it adds to a total.
    pub fn signed(&self) -> Decimal {
        match self.kind {
            Kind::Bonus => self.amount,
            Kind::Deduction => -self.amount,
        }
    }
}

/// The entries that count, as an accrual carries them.
pub fn counted(entries: &[Entry]) -> Vec<Counted> {
    entries
        .iter()
        .filter(|entry| entry.counted())
        .map(|entry| Counted {
            id: entry.id,
            date: entry.date,
            kind: entry.kind,
            amount: entry.amount,
            currency: entry.currency.clone(),
            note: entry.note.clone(),
        })
        .collect()
}

/// Reads an amount written as a decimal string in `currency`, refusing what
/// the currency cannot pay - a fraction of a yen, a tenth of a cent - rather
/// than rounding it away. Zero is allowed here; whether it may be written is
/// the entry's to say.
pub fn parse_amount(text: &str, currency: &Currency) -> Result<Decimal, ApiError> {
    let amount = Decimal::from_str_exact(text.trim())
        .map_err(|_| ApiError::bad_request(format!("amount must be a decimal number written as a string, like \"150.00\" - not {text:?}")))?;
    if amount < Decimal::ZERO {
        return Err(ApiError::bad_request("amount cannot be negative: a deduction is a kind, not a sign"));
    }
    let amount = amount.normalize();
    let minor = currency.places();
    if amount.scale() > minor {
        return Err(ApiError::bad_request(format!(
            "amount has more than {minor} decimal places, which {} does not have",
            currency.code()
        )));
    }
    if amount.trunc() >= Decimal::from(10_i64.pow(AMOUNT_INTEGER_DIGITS)) {
        return Err(ApiError::bad_request("amount is too large"));
    }
    Ok(amount)
}

/// A bonus or a deduction to record, or a correction of one recorded before.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewEntry {
    pub date: NaiveDate,
    pub kind: Kind,
    /// A decimal string, like `"150.00"`, never negative. `"0"` only in a
    /// correction, where it withdraws the entry corrected.
    pub amount: String,
    pub currency: String,
    /// Why. Required.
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
    pub kind: Kind,
    pub amount: Decimal,
    pub currency: Currency,
    pub note: String,
    pub corrects: Option<i64>,
}

impl NewEntry {
    pub fn check(self, currencies: &Currencies) -> Result<CheckedEntry, ApiError> {
        let currency = currencies.parse(&self.currency)?;
        let amount = parse_amount(&self.amount, &currency)?;
        if amount == Decimal::ZERO && self.corrects.is_none() {
            return Err(ApiError::bad_request("an amount of nothing only withdraws an entry: name it in corrects"));
        }
        let note = clean_note(self.note)?.ok_or_else(|| ApiError::bad_request("note is required: say why the money is given or taken"))?;
        Ok(CheckedEntry {
            date: self.date,
            kind: self.kind,
            amount,
            currency,
            note,
            corrects: self.corrects,
        })
    }
}

/// Writes one entry, and answers its id. Shared by the handler and the demo's
/// seed.
pub async fn write<'c, E>(executor: E, user_id: Uuid, entry: &CheckedEntry, recorded_by: Uuid) -> Result<i64, sqlx::Error>
where
    E: sqlx::PgExecutor<'c>,
{
    sqlx::query_scalar(
        "INSERT INTO adjustments (user_id, date, kind, amount, currency, note, corrects, recorded_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         RETURNING id",
    )
    .bind(user_id)
    .bind(entry.date)
    .bind(entry.kind)
    .bind(entry.amount)
    .bind(entry.currency.code())
    .bind(&entry.note)
    .bind(entry.corrects)
    .bind(recorded_by)
    .fetch_one(executor)
    .await
}

/// The columns an [`Entry`] is read with, `a` being `adjustments`.
const ENTRY_COLUMNS: &str = "a.id, a.user_id, a.date, a.kind, a.amount, a.currency, a.note, a.corrects,
                c.id AS corrected_by, a.recorded_by, r.display_name AS recorded_by_name, a.recorded_at";

/// Every entry dated in a range, counted or not, oldest first.
pub async fn entries_in(pool: &PgPool, user_id: Uuid, range: &Range) -> Result<Vec<Entry>, ApiError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ENTRY_COLUMNS}
         FROM adjustments a
         JOIN users r ON r.id = a.recorded_by
         LEFT JOIN adjustments c ON c.corrects = a.id
         WHERE a.user_id = $1 AND a.date BETWEEN $2 AND $3
         ORDER BY a.date, a.id"
    )))
    .bind(user_id)
    .bind(range.from)
    .bind(range.to)
    .fetch_all(pool)
    .await?)
}

/// One entry, whoever it belongs to.
async fn entry<'c, E>(executor: E, id: i64) -> Result<Option<Entry>, ApiError>
where
    E: sqlx::PgExecutor<'c>,
{
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ENTRY_COLUMNS}
         FROM adjustments a
         JOIN users r ON r.id = a.recorded_by
         LEFT JOIN adjustments c ON c.corrects = a.id
         WHERE a.id = $1"
    )))
    .bind(id)
    .fetch_optional(executor)
    .await?)
}

/// One entry as the API answers it.
#[derive(Debug, Serialize)]
pub struct EntryView {
    pub id: i64,
    pub date: NaiveDate,
    pub kind: Kind,
    /// A decimal string in the entry's currency.
    pub amount: String,
    pub currency: String,
    pub note: String,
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
    fn of(entry: &Entry, currencies: &Currencies) -> Self {
        Self {
            id: entry.id,
            date: entry.date,
            kind: entry.kind,
            amount: currencies.written(entry.amount, &entry.currency),
            currency: entry.currency.clone(),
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

/// A person's bonuses and deductions over a range.
#[derive(Debug, Serialize)]
pub struct Adjustments {
    pub user_id: Uuid,
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// Every entry dated in the range, corrected ones and withdrawals
    /// included, oldest first.
    pub entries: Vec<EntryView>,
}

async fn adjustments_of(pool: &PgPool, user_id: Uuid, range: &Range) -> Result<Adjustments, ApiError> {
    let entries = entries_in(pool, user_id, range).await?;
    let currencies = Currencies::load(pool).await?;
    Ok(Adjustments {
        user_id,
        from: range.from,
        to: range.to,
        entries: entries.iter().map(|entry| EntryView::of(entry, &currencies)).collect(),
    })
}

/// Somebody's bonuses and deductions. The finance privilege's, like the rest
/// of their pay; reading another person's is recorded with the range.
pub async fn of_user(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(target): Path<Uuid>,
    Query(range): Query<Range>,
) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    validate_range(&range)?;
    let email = email_of(&state.pool, target).await?;
    let adjustments = adjustments_of(&state.pool, target, &range).await?;
    if target != user.user_id {
        audit::Entry::new(audit::action::ADJUSTMENTS_VIEWED)
            .by(user.user_id)
            .by_email(&user.email)
            .on(target)
            .labelled(email)
            .with(serde_json::json!({ "from": range.from, "to": range.to }))
            .record(&state.pool)
            .await;
    }
    Ok(Json(adjustments))
}

/// The person's own bonuses and deductions, with the reason given for each.
pub async fn mine(State(state): State<AppState>, user: CurrentUser, Query(range): Query<Range>) -> Result<impl IntoResponse, ApiError> {
    validate_range(&range)?;
    Ok(Json(adjustments_of(&state.pool, user.user_id, &range).await?))
}

/// Records a bonus or a deduction for somebody, or corrects one. The finance
/// privilege's (ADR 0033).
///
/// A correction must correct one of the person's entries, and one nothing has
/// corrected yet. Neither the new entry's date nor the corrected one's may be
/// in a closed pay period: a closed period's money is frozen, and what it
/// missed is settled by an entry in a period still open.
pub async fn record(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(target): Path<Uuid>,
    Json(input): Json<NewEntry>,
) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    let email = email_of(&state.pool, target).await?;

    let mut tx = state.pool.begin().await?;
    period::hold(&mut tx).await?;
    let currencies = Currencies::load_in(&mut tx).await?;
    let entry = input.check(&currencies)?;

    let mut dates = vec![entry.date];
    if let Some(corrected) = entry.corrects {
        match self::entry(&mut *tx, corrected).await? {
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

    period::require_open(&mut tx, &dates, "a bonus or a deduction").await?;
    let id = write(&mut *tx, target, &entry, user.user_id).await.map_err(|error| match &error {
        // Two corrections of one entry at the same moment: the unique index
        // lets one through.
        sqlx::Error::Database(db) if db.is_unique_violation() => ApiError::new(
            StatusCode::CONFLICT,
            format!("entry {} has just been corrected by somebody else", entry.corrects.unwrap_or_default()),
        ),
        _ => ApiError::from(error),
    })?;
    tx.commit().await?;

    tracing::info!(user = %target, adjustment = id, by = %user.user_id, "recorded an adjustment");
    // The entry, its date, kind and currency - never the amount: the log's
    // readers and the money's may not stay the same people (ADR 0027).
    audit::Entry::new(audit::action::ADJUSTMENT_RECORDED)
        .by(user.user_id)
        .by_email(&user.email)
        .on(target)
        .labelled(email)
        .with(serde_json::json!({
            "entry": id,
            "date": entry.date,
            "kind": entry.kind,
            "currency": entry.currency.code(),
            "corrects": entry.corrects,
        }))
        .record(&state.pool)
        .await;

    let stored = self::entry(&state.pool, id)
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "an entry just written is not there"))?;
    Ok((StatusCode::CREATED, Json(EntryView::of(&stored, &currencies))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decimal(text: &str) -> Decimal {
        text.parse().expect("a test decimal")
    }

    fn new(kind: Kind, amount: &str, currency: &str, note: Option<&str>, corrects: Option<i64>) -> NewEntry {
        NewEntry {
            date: "2026-11-20".parse().unwrap(),
            kind,
            amount: amount.to_string(),
            currency: currency.to_string(),
            note: note.map(str::to_string),
            corrects,
        }
    }

    #[test]
    fn an_amount_is_what_the_currency_can_pay() {
        assert_eq!(parse_amount("150", &Currency::iso("EUR")).unwrap(), decimal("150"));
        assert_eq!(parse_amount(" 12.50 ", &Currency::iso("USD")).unwrap(), decimal("12.5"));
        assert!(
            parse_amount("12.505", &Currency::iso("USD")).is_err(),
            "a tenth of a cent would be rounded away"
        );
        assert!(parse_amount("1500.5", &Currency::iso("JPY")).is_err(), "yen have no minor unit");
        assert!(parse_amount("1500", &Currency::iso("JPY")).is_ok());
        assert!(parse_amount("-10", &Currency::iso("EUR")).is_err(), "a deduction is a kind, not a sign");
        assert!(parse_amount("ten", &Currency::iso("EUR")).is_err());
        assert!(parse_amount("100000000000000", &Currency::iso("EUR")).is_err());
    }

    #[test]
    fn every_entry_says_why() {
        assert!(new(Kind::Bonus, "100", "EUR", None, None).check(&Currencies::default()).is_err(), "no note");
        assert!(
            new(Kind::Bonus, "100", "EUR", Some("   "), None).check(&Currencies::default()).is_err(),
            "a blank note"
        );
        let checked = new(Kind::Bonus, "100", "eur", Some(" Release "), None).check(&Currencies::default()).unwrap();
        assert_eq!(checked.note, "Release");
        assert_eq!(checked.currency, Currency::iso("EUR"));
    }

    #[test]
    fn nothing_is_only_a_withdrawal() {
        assert!(new(Kind::Deduction, "0", "EUR", Some("x"), None).check(&Currencies::default()).is_err());
        assert!(
            new(Kind::Deduction, "0", "EUR", Some("not owed after all"), Some(3))
                .check(&Currencies::default())
                .is_ok()
        );
    }

    fn stored(id: i64, kind: Kind, amount: &str, corrected_by: Option<i64>) -> Entry {
        Entry {
            id,
            user_id: Uuid::nil(),
            date: "2026-11-20".parse().unwrap(),
            kind,
            amount: decimal(amount),
            currency: "EUR".to_string(),
            note: "why".to_string(),
            corrects: None,
            corrected_by,
            recorded_by: Uuid::nil(),
            recorded_by_name: "admin".to_string(),
            recorded_at: DateTime::<Utc>::UNIX_EPOCH,
        }
    }

    #[test]
    fn a_corrected_entry_and_a_withdrawal_do_not_count() {
        let entries = [
            stored(1, Kind::Bonus, "500", Some(2)),
            stored(2, Kind::Bonus, "50", None),
            stored(3, Kind::Deduction, "20", Some(4)),
            stored(4, Kind::Deduction, "0", None),
        ];
        let ids: Vec<i64> = counted(&entries).iter().map(|counted| counted.id).collect();
        assert_eq!(ids, [2]);
    }

    #[test]
    fn a_deduction_takes_away() {
        let entries = [stored(1, Kind::Bonus, "50", None), stored(2, Kind::Deduction, "20", None)];
        let sum: Decimal = counted(&entries).iter().map(Counted::signed).sum();
        assert_eq!(sum, decimal("30"));
    }

    #[test]
    fn the_wire_names_are_the_contract() {
        assert_eq!(serde_json::to_value(Kind::Bonus).unwrap(), "bonus");
        assert_eq!(serde_json::to_value(Kind::Deduction).unwrap(), "deduction");
    }
}
