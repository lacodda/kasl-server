//! One change for several people at once (ADR 0034).
//!
//! `POST /api/v1/finance/pay-terms` records a version of the terms for each of
//! the people named - their rate raised by a percent or by an amount, or the
//! same terms for all of them - and `POST /api/v1/finance/adjustments` a bonus
//! or a deduction for each.
//!
//! What is written is what the one-person routes write: a version per person
//! in their own history, an entry per person in theirs, an audit entry per
//! person. There is no "bulk raise" to look up later or to undo as a whole,
//! because nobody's pay is a property of a group.
//!
//! * **All of them or none.** One transaction, and a person the change does
//!   not fit refuses the whole of it. A raise that reached nineteen people out
//!   of twenty leaves somebody to find out which nineteen.
//! * **A change is never made twice.** A raise is computed from the version in
//!   force on its date, so sending it again would raise the raise. Anybody who
//!   already has a version starting on that date is refused: a correction is a
//!   decision about one person, and is made on their own page.
//! * **`dry_run` is the same code**, stopped before it writes: what it shows is
//!   what would be recorded, and who it would be refused for.

use std::collections::HashMap;

use axum::{Json, extract::State, http::StatusCode, response::IntoResponse};
use chrono::NaiveDate;
use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::{
    adjustment,
    currency::{Currencies, Currency},
    period,
    terms::{self, Basis, Checked, RATE_INTEGER_DIGITS, Version, clean_note, in_force, parse_rate},
};
use crate::{
    app::AppState,
    audit,
    error::ApiError,
    login::CurrentUser,
    pay::overtime::{Overtime, OvertimeWire},
};

/// How many people one change reaches at most. A ceiling on the work of one
/// request, far above any team this server is for.
const MAX_PEOPLE: usize = 1000;

/// The most decimal places a percent may carry.
const PERCENT_SCALE: u32 = 4;

/// The people a change names, each once, in a stable order.
fn named(mut people: Vec<Uuid>) -> Result<Vec<Uuid>, ApiError> {
    people.sort_unstable();
    people.dedup();
    if people.is_empty() {
        return Err(ApiError::bad_request("people is empty: name at least one person"));
    }
    if people.len() > MAX_PEOPLE {
        return Err(ApiError::bad_request(format!(
            "people names {} accounts; at most {MAX_PEOPLE} at once",
            people.len()
        )));
    }
    Ok(people)
}

/// A person a change is made for.
#[derive(Debug, Clone, sqlx::FromRow)]
struct Target {
    id: Uuid,
    display_name: String,
    email: String,
}

/// Reads the people named and holds them until the transaction ends, so the
/// same change sent twice at once is made once: the second waits, and then
/// finds the first one's rows.
async fn hold(tx: &mut Transaction<'_, Postgres>, people: &[Uuid]) -> Result<Vec<Target>, ApiError> {
    let mut targets: Vec<Target> = sqlx::query_as("SELECT id, display_name, email FROM users WHERE id = ANY($1) ORDER BY id FOR UPDATE")
        .bind(people)
        .fetch_all(&mut **tx)
        .await?;
    if targets.len() != people.len() {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            format!("{} of the people named do not exist", people.len() - targets.len()),
        ));
    }
    targets.sort_by(|a, b| a.display_name.cmp(&b.display_name).then(a.id.cmp(&b.id)));
    Ok(targets)
}

// Terms -------------------------------------------------------------------------

/// A change of terms for several people.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TermsRequest {
    pub people: Vec<Uuid>,
    /// The first date the new versions apply to.
    pub effective_from: NaiveDate,
    pub change: ChangeWire,
    /// Written on every version recorded.
    #[serde(default)]
    pub note: Option<String>,
    /// Answer what would be recorded, and record nothing.
    #[serde(default)]
    pub dry_run: bool,
}

/// What changes, one of three:
///
/// ```json
/// { "percent": "5" }
/// { "amount": { "add": "100", "currency": "EUR", "basis": "monthly" } }
/// { "terms": { "basis": "hourly", "rate": "25", "currency": "EUR", "overtime": {} } }
/// ```
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeWire {
    /// Each person's rate raised by a percent of itself, a decimal string;
    /// below zero it is a cut. Basis, currency and overtime stay theirs.
    Percent(String),
    /// The same amount added to each rate.
    Amount(AmountWire),
    /// The same terms for everybody, whatever each had before. Boxed: with
    /// three overtime rules it is several times the size of the other two.
    Terms(Box<TermsWire>),
}

/// An amount to add to a rate.
///
/// The currency and the basis are named rather than taken from each person: a
/// hundred a month and a hundred an hour are written alike, and only the
/// person sending it knows which was meant. Anybody paid otherwise is refused.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmountWire {
    /// A decimal string; below zero it is a cut.
    pub add: String,
    pub currency: String,
    pub basis: Basis,
}

/// Terms without a date or a note, which the request carries once for all.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TermsWire {
    pub basis: Basis,
    pub rate: String,
    pub currency: String,
    #[serde(default)]
    pub overtime: OvertimeWire,
}

/// A change checked and ready to apply.
#[derive(Debug, Clone)]
enum Change {
    Percent(Decimal),
    Amount { add: Decimal, currency: Currency, basis: Basis },
    Terms(Offer),
}

/// What somebody is paid under, apart from since when.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Offer {
    basis: Basis,
    rate: Decimal,
    currency: Currency,
    overtime: Overtime,
}

/// Why a change does not fit a person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Misfit {
    /// Nothing is in force on the date, so there is no rate to raise.
    NoTerms,
    /// A version starting on that date is recorded already.
    AlreadyChanged,
    /// Paid in another currency or by another basis than the amount names.
    OtherTerms,
    /// The change would record what is in force already.
    Unchanged,
    /// The rate would come to nothing or less, or to more than can be kept.
    OutOfRange,
    /// Their currency is one nobody is paid in any longer.
    RetiredCurrency,
}

impl Misfit {
    /// The reason in the words of the refusal, after the person's name.
    fn words(self) -> &'static str {
        match self {
            Self::NoTerms => "has no terms in force on that date",
            Self::AlreadyChanged => "already has terms starting on that date",
            Self::OtherTerms => "is paid in another currency or by another basis",
            Self::Unchanged => "would be paid exactly as now",
            Self::OutOfRange => "would come to a rate that cannot be recorded",
            Self::RetiredCurrency => "is paid in a currency that has been replaced",
        }
    }
}

impl ChangeWire {
    fn check(self, currencies: &Currencies) -> Result<Change, ApiError> {
        match self {
            Self::Percent(text) => Ok(Change::Percent(parse_percent(&text)?)),
            Self::Amount(amount) => {
                let currency = currencies.parse(&amount.currency)?;
                // A cut is read as its size and turned around: the size has
                // the bounds of a rate.
                let text = amount.add.trim();
                let add = match text.strip_prefix('-') {
                    Some(size) => -parse_rate(size)?,
                    None => parse_rate(text)?,
                };
                Ok(Change::Amount {
                    add,
                    currency,
                    basis: amount.basis,
                })
            }
            Self::Terms(terms) => Ok(Change::Terms(Offer {
                basis: terms.basis,
                rate: parse_rate(&terms.rate)?,
                currency: currencies.parse(&terms.currency)?,
                overtime: Overtime::parse(&terms.overtime)?,
            })),
        }
    }
}

/// Reads a percent written as a decimal string.
fn parse_percent(text: &str) -> Result<Decimal, ApiError> {
    let percent = Decimal::from_str_exact(text.trim())
        .map_err(|_| {
            ApiError::bad_request(format!(
                "percent must be a decimal number written as a string, like \"5\" or \"2.5\" - not {text:?}"
            ))
        })?
        .normalize();
    if percent.is_zero() {
        return Err(ApiError::bad_request("a change of zero percent changes nothing"));
    }
    if percent <= Decimal::from(-100) {
        return Err(ApiError::bad_request("percent must be more than -100: a rate cannot come to nothing"));
    }
    if percent > Decimal::from(1000) {
        return Err(ApiError::bad_request("percent is more than 1000; record terms like these one person at a time"));
    }
    if percent.scale() > PERCENT_SCALE {
        return Err(ApiError::bad_request(format!("percent has more than {PERCENT_SCALE} decimal places")));
    }
    Ok(percent)
}

/// A rate with `percent` of itself added.
///
/// Rounded half up to the currency's minor unit, or to the places the rate
/// already carries when it has more: a salary stays in whole cents, and an
/// hourly 10.125 keeps its third place.
fn raised(rate: Decimal, currency: &Currency, percent: Decimal) -> Option<Decimal> {
    let places = rate.normalize().scale().max(currency.places());
    let factor = (Decimal::ONE_HUNDRED + percent) / Decimal::ONE_HUNDRED;
    Some(rate.checked_mul(factor)?.round_dp_with_strategy(places, RoundingStrategy::MidpointAwayFromZero))
}

/// What a change comes to for one person: the version it starts from and the
/// terms it ends at, or why it does not fit them.
fn apply(versions: &[Version], date: NaiveDate, change: &Change, currencies: &Currencies) -> Result<Offer, Misfit> {
    if versions.iter().any(|version| version.effective_from == date) {
        return Err(Misfit::AlreadyChanged);
    }
    let current = in_force(versions, date);
    let offer = match change {
        Change::Terms(offer) => offer.clone(),
        Change::Percent(_) | Change::Amount { .. } => {
            let current = current.ok_or(Misfit::NoTerms)?;
            let currency = currencies.parse(&current.currency).map_err(|_| Misfit::RetiredCurrency)?;
            let rate = match change {
                Change::Amount { add, currency: named, basis } => {
                    if currency != *named || current.basis != *basis {
                        return Err(Misfit::OtherTerms);
                    }
                    current.rate.checked_add(*add)
                }
                Change::Percent(percent) => raised(current.rate, &currency, *percent),
                Change::Terms(_) => unreachable!("answered above"),
            };
            Offer {
                basis: current.basis,
                rate: rate.ok_or(Misfit::OutOfRange)?.normalize(),
                currency,
                overtime: current.overtime,
            }
        }
    };
    if offer.rate <= Decimal::ZERO || offer.rate.trunc() >= Decimal::from(10_i64.pow(RATE_INTEGER_DIGITS)) {
        return Err(Misfit::OutOfRange);
    }
    if current.is_some_and(|current| {
        current.basis == offer.basis && current.rate == offer.rate && current.currency == offer.currency.code() && current.overtime == offer.overtime
    }) {
        return Err(Misfit::Unchanged);
    }
    Ok(offer)
}

/// What a person is paid under, as the answer writes it.
#[derive(Debug, Serialize)]
pub struct OfferView {
    pub basis: Basis,
    /// A decimal string.
    pub rate: String,
    pub currency: String,
    pub overtime: OvertimeWire,
}

impl OfferView {
    fn of(offer: &Offer, currencies: &Currencies) -> Self {
        Self {
            basis: offer.basis,
            rate: currencies.written(offer.rate, offer.currency.code()),
            currency: offer.currency.code().to_string(),
            overtime: offer.overtime.to_wire(),
        }
    }

    fn of_version(version: &Version, currencies: &Currencies) -> Self {
        Self {
            basis: version.basis,
            rate: currencies.written(version.rate, &version.currency),
            currency: version.currency.clone(),
            overtime: version.overtime.to_wire(),
        }
    }
}

/// What a change of terms came to for one person.
#[derive(Debug, Serialize)]
pub struct TermsRow {
    pub user_id: Uuid,
    pub name: String,
    pub email: String,
    /// What was in force on the date before the change.
    pub before: Option<OfferView>,
    /// What the change records; absent when it does not fit.
    pub after: Option<OfferView>,
    /// Why it does not fit this person.
    pub misfit: Option<Misfit>,
    /// The first date a version recorded already takes over from this one, so
    /// a raise that would last two weeks is seen to.
    pub until: Option<NaiveDate>,
    /// The version recorded; absent in a dry run.
    pub version: Option<i64>,
}

/// What a change of terms came to.
#[derive(Debug, Serialize)]
pub struct TermsOutcome {
    pub effective_from: NaiveDate,
    /// Whether anything was recorded.
    pub recorded: bool,
    /// In the order of their names.
    pub people: Vec<TermsRow>,
}

/// Records a version of the terms for each of several people, or answers what
/// it would record. The finance privilege's.
///
/// `201` with the versions recorded, `200` for a dry run. A change that does
/// not fit somebody is a `409` naming them, with nothing recorded for anybody;
/// the dry run answers the same people with the reason beside each.
pub async fn change_terms(State(state): State<AppState>, user: CurrentUser, Json(request): Json<TermsRequest>) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    let people = named(request.people)?;
    let note = clean_note(request.note)?;
    let date = request.effective_from;

    let mut tx = state.pool.begin().await?;
    period::hold(&mut tx).await?;
    let currencies = Currencies::load_in(&mut tx).await?;
    let change = request.change.check(&currencies)?;
    period::require_open(&mut tx, &[date], "a version of the terms starting").await?;
    let targets = hold(&mut tx, &people).await?;
    let histories = terms::versions_for(&mut *tx, &people).await?;

    let mut rows = Vec::with_capacity(targets.len());
    let mut misfits = Vec::new();
    for target in &targets {
        let versions = histories.get(&target.id).map(Vec::as_slice).unwrap_or_default();
        let outcome = apply(versions, date, &change, &currencies);
        let mut row = TermsRow {
            user_id: target.id,
            name: target.display_name.clone(),
            email: target.email.clone(),
            before: in_force(versions, date).map(|version| OfferView::of_version(version, &currencies)),
            after: outcome.as_ref().ok().map(|offer| OfferView::of(offer, &currencies)),
            misfit: outcome.as_ref().err().copied(),
            until: versions.iter().map(|version| version.effective_from).filter(|start| *start > date).min(),
            version: None,
        };
        match outcome {
            Err(misfit) => misfits.push(format!("{} {}", target.display_name, misfit.words())),
            Ok(offer) if !request.dry_run => {
                let version = Checked {
                    effective_from: date,
                    basis: offer.basis,
                    rate: offer.rate,
                    currency: offer.currency,
                    note: note.clone(),
                    overtime: offer.overtime,
                };
                let id = terms::write(&mut *tx, target.id, &version, user.user_id).await?;
                terms::tell(&mut tx, target.id, id, date, &user).await?;
                row.version = Some(id);
            }
            Ok(_) => {}
        }
        rows.push(row);
    }

    if request.dry_run {
        // Nothing was written; the transaction only held the people still.
        tx.rollback().await?;
        return Ok((
            StatusCode::OK,
            Json(TermsOutcome {
                effective_from: date,
                recorded: false,
                people: rows,
            }),
        ));
    }
    if !misfits.is_empty() {
        return Err(refused(&misfits, rows.len()));
    }
    tx.commit().await?;

    tracing::info!(people = rows.len(), by = %user.user_id, "recorded pay terms for several people");
    for row in &rows {
        // The entry the one-person route writes, with how many the change
        // reached beside it - and neither the rate nor the percent: a raise
        // read in the log is half of the amount (ADR 0027).
        audit::Entry::new(audit::action::PAY_TERMS_RECORDED)
            .by(user.user_id)
            .by_email(&user.email)
            .on(row.user_id)
            .labelled(&row.email)
            .with(serde_json::json!({
                "version": row.version,
                "effective_from": date,
                "basis": row.after.as_ref().map(|after| after.basis),
                "currency": row.after.as_ref().map(|after| after.currency.as_str()),
                "overtime": row.after.as_ref().is_some_and(|after| after.overtime != OvertimeWire::default()),
                "corrects": null,
                "people": rows.len(),
            }))
            .record(&state.pool)
            .await;
    }

    Ok((
        StatusCode::CREATED,
        Json(TermsOutcome {
            effective_from: date,
            recorded: true,
            people: rows,
        }),
    ))
}

/// How many people a refusal names before it counts the rest.
const NAMED_IN_REFUSAL: usize = 5;

/// A change refused for the sake of the people it does not fit.
fn refused(misfits: &[String], of: usize) -> ApiError {
    let listed = misfits.iter().take(NAMED_IN_REFUSAL).cloned().collect::<Vec<_>>().join("; ");
    let rest = misfits.len().saturating_sub(NAMED_IN_REFUSAL);
    let more = if rest > 0 { format!("; and {rest} more") } else { String::new() };
    ApiError::new(
        StatusCode::CONFLICT,
        format!(
            "nothing was recorded, because the change does not fit {} of {of}: {listed}{more}",
            misfits.len()
        ),
    )
}

// Bonuses and deductions --------------------------------------------------------

/// The same bonus or deduction for several people.
///
/// No correction here: what is corrected is one person's entry, on their page.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdjustmentsRequest {
    pub people: Vec<Uuid>,
    pub date: NaiveDate,
    pub kind: adjustment::Kind,
    /// What each of them gets or is charged, a decimal string.
    pub amount: String,
    pub currency: String,
    /// Why. Required, and each of them reads it.
    #[serde(default)]
    pub note: Option<String>,
}

/// One person's entry among those recorded together.
#[derive(Debug, Serialize)]
pub struct AdjustmentRow {
    pub user_id: Uuid,
    pub name: String,
    pub email: String,
    pub entry: i64,
}

/// What was recorded for several people.
#[derive(Debug, Serialize)]
pub struct AdjustmentsOutcome {
    pub date: NaiveDate,
    pub kind: adjustment::Kind,
    pub amount: String,
    pub currency: String,
    pub note: String,
    /// In the order of their names.
    pub people: Vec<AdjustmentRow>,
}

/// Records one bonus or deduction for each of several people. The finance
/// privilege's.
///
/// An entry exactly like this one - the same date, kind, amount, currency and
/// reason - that counts already for any of them refuses the whole request: it
/// is what sending it twice looks like, and paying a bonus twice is the mistake
/// this route would otherwise make easiest. Two that are really meant differ
/// in their reason.
pub async fn record_adjustments(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(request): Json<AdjustmentsRequest>,
) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    let people = named(request.people)?;

    let mut tx = state.pool.begin().await?;
    period::hold(&mut tx).await?;
    let currencies = Currencies::load_in(&mut tx).await?;
    let entry = adjustment::NewEntry {
        date: request.date,
        kind: request.kind,
        amount: request.amount,
        currency: request.currency,
        note: request.note,
        corrects: None,
    }
    .check(&currencies)?;

    period::require_open(&mut tx, &[entry.date], "a bonus or a deduction").await?;
    let targets = hold(&mut tx, &people).await?;
    let already: HashMap<Uuid, i64> = sqlx::query_as(
        "SELECT a.user_id, a.id
         FROM adjustments a
         LEFT JOIN adjustments c ON c.corrects = a.id
         WHERE a.user_id = ANY($1) AND a.date = $2 AND a.kind = $3 AND a.amount = $4 AND a.currency = $5 AND a.note = $6
           AND c.id IS NULL",
    )
    .bind(&people)
    .bind(entry.date)
    .bind(entry.kind)
    .bind(entry.amount)
    .bind(entry.currency.code())
    .bind(&entry.note)
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .collect();
    if !already.is_empty() {
        let misfits: Vec<String> = targets
            .iter()
            .filter_map(|target| {
                already
                    .get(&target.id)
                    .map(|id| format!("{} already has it, as entry {id}", target.display_name))
            })
            .collect();
        return Err(refused(&misfits, targets.len()));
    }

    let mut rows = Vec::with_capacity(targets.len());
    for target in targets {
        let id = adjustment::write(&mut *tx, target.id, &entry, user.user_id).await?;
        rows.push(AdjustmentRow {
            user_id: target.id,
            name: target.display_name,
            email: target.email,
            entry: id,
        });
    }
    tx.commit().await?;

    tracing::info!(people = rows.len(), by = %user.user_id, "recorded an adjustment for several people");
    for row in &rows {
        audit::Entry::new(audit::action::ADJUSTMENT_RECORDED)
            .by(user.user_id)
            .by_email(&user.email)
            .on(row.user_id)
            .labelled(&row.email)
            .with(serde_json::json!({
                "entry": row.entry,
                "date": entry.date,
                "kind": entry.kind,
                "currency": entry.currency.code(),
                "corrects": null,
                "people": rows.len(),
            }))
            .record(&state.pool)
            .await;
    }

    Ok((
        StatusCode::CREATED,
        Json(AdjustmentsOutcome {
            date: entry.date,
            kind: entry.kind,
            amount: currencies.written(entry.amount, entry.currency.code()),
            currency: entry.currency.code().to_string(),
            note: entry.note,
            people: rows,
        }),
    ))
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};

    use super::*;

    fn decimal(text: &str) -> Decimal {
        text.parse().expect("a test decimal")
    }

    fn date(text: &str) -> NaiveDate {
        text.parse().expect("a calendar date")
    }

    fn version(id: i64, effective_from: &str, basis: Basis, rate: &str, currency: &str) -> Version {
        Version {
            id,
            user_id: Uuid::nil(),
            effective_from: date(effective_from),
            basis,
            rate: decimal(rate),
            currency: currency.to_string(),
            note: None,
            recorded_by: Uuid::nil(),
            recorded_by_name: "books".to_string(),
            recorded_at: DateTime::<Utc>::UNIX_EPOCH,
            overtime: Overtime {
                rest_days: Some(Decimal::TWO),
                ..Overtime::default()
            },
        }
    }

    fn rate_after(rate: &str, currency: &str, percent: &str) -> String {
        raised(decimal(rate), &Currency::iso(currency), decimal(percent)).unwrap().to_string()
    }

    fn applied(versions: &[Version], date: NaiveDate, change: &Change) -> Result<Offer, Misfit> {
        apply(versions, date, change, &Currencies::default())
    }

    #[test]
    fn a_percent_is_rounded_the_way_the_rate_is_kept() {
        assert_eq!(rate_after("3000", "EUR", "5"), "3150.00");
        assert_eq!(rate_after("25.50", "USD", "3"), "26.27", "26.265 goes up, to a cent");
        assert_eq!(rate_after("3333", "JPY", "2.5"), "3416", "3416.325, and yen have no minor unit");
        assert_eq!(rate_after("10.125", "USD", "10"), "11.138", "an hourly rate keeps the places it had");
        assert_eq!(rate_after("0.5", "BHD", "1"), "0.505", "three places where the currency has three");
        assert_eq!(rate_after("100", "EUR", "-12.5"), "87.50", "a cut is a percent below zero");
    }

    #[test]
    fn a_percent_that_means_nothing_is_refused() {
        for text in ["0", "0.0", "-100", "-150", "1000.5", "five", "", "1.00001", "NaN"] {
            assert!(parse_percent(text).is_err(), "{text:?}");
        }
        assert_eq!(parse_percent(" 2.50 ").unwrap(), decimal("2.5"));
        assert_eq!(parse_percent("-99.9999").unwrap(), decimal("-99.9999"));
    }

    #[test]
    fn a_raise_starts_from_the_version_in_force_on_its_date_and_keeps_the_rest() {
        let versions = [
            version(1, "2026-01-01", Basis::Monthly, "3000", "EUR"),
            version(2, "2026-07-01", Basis::Monthly, "3200", "EUR"),
            version(3, "2027-06-01", Basis::Monthly, "9999", "EUR"),
        ];
        let offer = applied(&versions, date("2027-01-01"), &Change::Percent(decimal("10"))).unwrap();
        assert_eq!(offer.rate, decimal("3520"), "from July's rate: not January's, and not next June's");
        assert_eq!((offer.basis, offer.currency), (Basis::Monthly, Currency::iso("EUR")));
        assert_eq!(offer.overtime.rest_days, Some(Decimal::TWO), "the overtime rules come along");
    }

    #[test]
    fn the_same_raise_cannot_be_made_twice() {
        let mut versions = vec![version(1, "2026-01-01", Basis::Monthly, "3000", "EUR")];
        let raise = Change::Percent(decimal("10"));
        let offer = applied(&versions, date("2027-01-01"), &raise).unwrap();
        versions.push(version(2, "2027-01-01", Basis::Monthly, &offer.rate.to_string(), "EUR"));
        assert_eq!(applied(&versions, date("2027-01-01"), &raise), Err(Misfit::AlreadyChanged));
        // And neither can the same terms, which would not even compound.
        let same = Change::Terms(offer);
        assert_eq!(applied(&versions, date("2027-01-01"), &same), Err(Misfit::AlreadyChanged));
        assert_eq!(applied(&versions, date("2027-02-01"), &same), Err(Misfit::Unchanged));
    }

    #[test]
    fn an_amount_is_added_only_where_it_means_what_it_says() {
        let hundred = Change::Amount {
            add: decimal("100"),
            currency: Currency::iso("EUR"),
            basis: Basis::Monthly,
        };
        let day = date("2027-01-01");
        let one = |basis, rate, currency| [version(1, "2026-01-01", basis, rate, currency)];
        assert_eq!(applied(&one(Basis::Monthly, "3000", "EUR"), day, &hundred).unwrap().rate, decimal("3100"));
        assert_eq!(
            applied(&one(Basis::Hourly, "30", "EUR"), day, &hundred),
            Err(Misfit::OtherTerms),
            "not a hundred an hour"
        );
        assert_eq!(
            applied(&one(Basis::Monthly, "300000", "JPY"), day, &hundred),
            Err(Misfit::OtherTerms),
            "nor a hundred yen"
        );
    }

    #[test]
    fn what_cannot_be_recorded_is_said_per_person() {
        let day = date("2027-01-01");
        let five = Change::Percent(decimal("5"));
        assert_eq!(applied(&[], day, &five), Err(Misfit::NoTerms), "nothing to raise");
        let later = [version(1, "2027-06-01", Basis::Monthly, "3000", "EUR")];
        assert_eq!(applied(&later, day, &five), Err(Misfit::NoTerms), "nor before the first version");
        let cut = Change::Amount {
            add: decimal("-50"),
            currency: Currency::iso("EUR"),
            basis: Basis::Hourly,
        };
        assert_eq!(
            applied(&[version(1, "2026-01-01", Basis::Hourly, "40", "EUR")], day, &cut),
            Err(Misfit::OutOfRange)
        );
        let tiny = Change::Percent(decimal("0.1"));
        assert_eq!(
            applied(&[version(1, "2026-01-01", Basis::Hourly, "300", "JPY")], day, &tiny),
            Err(Misfit::Unchanged),
            "a third of a yen rounds away, and a version that raises nothing is not recorded"
        );
        let kuna = [version(1, "2022-01-01", Basis::Monthly, "9000", "HRK")];
        assert_eq!(applied(&kuna, day, &five), Err(Misfit::RetiredCurrency));
    }

    #[test]
    fn the_same_terms_need_none_before() {
        let offer = Offer {
            basis: Basis::Hourly,
            rate: decimal("25"),
            currency: Currency::iso("EUR"),
            overtime: Overtime::default(),
        };
        assert_eq!(applied(&[], date("2027-01-01"), &Change::Terms(offer.clone())), Ok(offer));
    }

    #[test]
    fn the_change_is_one_of_three_on_the_wire() {
        let read = |value: serde_json::Value| serde_json::from_value::<ChangeWire>(value);
        assert!(matches!(read(serde_json::json!({ "percent": "5" })), Ok(ChangeWire::Percent(_))));
        assert!(read(serde_json::json!({ "percent": 5 })).is_err(), "a number would pass through a float");
        assert!(read(serde_json::json!({ "percent": "5", "amount": { "add": "1", "currency": "EUR", "basis": "daily" } })).is_err());
        assert!(read(serde_json::json!({ "amount": { "add": "100" } })).is_err(), "an amount says of what");
        let cut = read(serde_json::json!({ "amount": { "add": "-2.5", "currency": "eur", "basis": "hourly" } })).unwrap();
        assert!(matches!(cut.check(&Currencies::default()), Ok(Change::Amount { add, .. }) if add == decimal("-2.5")));
        let twice = read(serde_json::json!({ "amount": { "add": "--2.5", "currency": "eur", "basis": "hourly" } })).unwrap();
        assert!(twice.check(&Currencies::default()).is_err());
    }

    #[test]
    fn a_refusal_names_a_few_and_counts_the_rest() {
        let misfits: Vec<String> = (1..=7).map(|n| format!("Person {n} has no terms in force on that date")).collect();
        let words = refused(&misfits, 20).to_string();
        assert!(words.contains("does not fit 7 of 20"), "{words}");
        assert!(words.contains("Person 5") && !words.contains("Person 6"), "{words}");
        assert!(words.ends_with("and 2 more"), "{words}");
    }

    #[test]
    fn people_are_named_once_and_at_least_one() {
        let (one, other) = (Uuid::from_u128(1), Uuid::from_u128(2));
        assert_eq!(named(vec![other, one, other]).unwrap(), [one, other]);
        assert!(named(Vec::new()).is_err());
        assert!(named((0..=MAX_PEOPLE as u128).map(Uuid::from_u128).collect()).is_err());
    }
}
