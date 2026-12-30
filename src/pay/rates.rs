//! Exchange rates, and what money comes to in the base currency (ADR 0036).
//!
//! `GET` and `POST /api/v1/finance/rates`, for whoever holds the finance
//! privilege (ADR 0033).
//!
//! What a person earns is in the currency their terms name, and stays in it:
//! that is what they are paid. A sum over several currencies is another
//! thing - a reading of the money, for whoever has to compare a team paid in
//! three of them - and this module makes it. Three rules shape it:
//!
//! * **Every amount is converted at its own date's rate.** A day in November
//!   is worth November's rate whenever it is asked about, and a range comes to
//!   the sum of its dates whichever range asks.
//! * **It is never stored and never frozen.** A close keeps what was earned,
//!   in the currency it was earned in (ADR 0032). A rate entered late, or
//!   another base chosen, changes the reading and not the money.
//! * **What has no rate is said, not left out.** A total that quietly dropped
//!   the guaranies would be a smaller number that looks complete.

use std::collections::{BTreeMap, BTreeSet};

use axum::{Json, extract::State, http::StatusCode, response::IntoResponse};
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use super::{
    currency::{Currencies, Currency},
    feed::Bank,
    terms::{Recorder, clean_note},
};
use crate::{app::AppState, audit, calendar::Norm, error::ApiError, login::CurrentUser};

/// The most places a rate may carry, which is also the scale of the column.
pub const SCALE: u32 = 10;

/// Digits before the decimal point the column holds: `numeric(24, 10)`.
const INTEGER_DIGITS: u32 = 14;

/// How many entered rates one answer carries, newest first.
const ENTERED_LISTED: i64 = 100;

/// Who said what a currency is worth. Mirrors the `exchange_rate_source` enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "exchange_rate_source", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Somebody who keeps the pay.
    Entered,
    /// The European Central Bank.
    Ecb,
    /// The Bank of Russia.
    Cbr,
}

/// A rate as stored, without the pair it is of.
#[derive(Debug, Clone, Copy)]
struct Dated {
    effective_from: NaiveDate,
    id: i64,
    source: Source,
    rate: Decimal,
}

/// A rate that applies to a date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InForce {
    pub rate: Decimal,
    /// Since when. For a rate made out of two, the earlier of theirs.
    pub effective_from: NaiveDate,
    pub source: Source,
}

impl InForce {
    /// Which of two applies: the newer, and of two as new the one somebody
    /// entered - they were looking at the bank's when they did.
    fn standing(&self) -> (NaiveDate, bool) {
        (self.effective_from, self.source == Source::Entered)
    }
}

/// The rates between the currencies of an installation, read once and asked
/// about any date.
#[derive(Debug, Clone, Default)]
pub struct Rates {
    /// By the pair as it was stated, each oldest first and, on one date, in
    /// the order they win.
    stated: BTreeMap<(String, String), Vec<Dated>>,
    /// What each currency has a rate with, either way round.
    beside: BTreeMap<String, BTreeSet<String>>,
}

impl Rates {
    /// Every rate that can turn one of `codes` into another by `through`.
    ///
    /// A bank prices everything against its own currency, so its rows are read
    /// for the codes asked about and for the banks' own; an entered one is
    /// read whatever it is between, since a chain can go through it.
    async fn load(connection: &mut sqlx::PgConnection, codes: &[String], through: NaiveDate) -> Result<Self, ApiError> {
        let mut wanted: BTreeSet<String> = codes.iter().cloned().collect();
        wanted.extend(Bank::ALL.iter().map(|bank| bank.home().to_string()));
        let wanted: Vec<String> = wanted.into_iter().collect();
        let rows: Vec<(String, String, NaiveDate, i64, Source, Decimal)> = sqlx::query_as(
            "SELECT currency, quote, effective_from, id, source, rate
             FROM exchange_rates
             WHERE effective_from <= $2 AND (source = 'entered' OR (currency = ANY($1) AND quote = ANY($1)))",
        )
        .bind(wanted)
        .bind(through)
        .fetch_all(connection)
        .await?;
        Ok(Self::of(rows))
    }

    fn of(rows: Vec<(String, String, NaiveDate, i64, Source, Decimal)>) -> Self {
        let mut rates = Self::default();
        for (currency, quote, effective_from, id, source, rate) in rows {
            rates.beside.entry(currency.clone()).or_default().insert(quote.clone());
            rates.beside.entry(quote.clone()).or_default().insert(currency.clone());
            rates.stated.entry((currency, quote)).or_default().push(Dated {
                effective_from,
                id,
                source,
                rate,
            });
        }
        for dated in rates.stated.values_mut() {
            dated.sort_by_key(|rate| (rate.effective_from, rate.source == Source::Entered, rate.id));
        }
        rates
    }

    /// The rate stated for a pair, one way round only.
    fn stated_on(&self, currency: &str, quote: &str, date: NaiveDate) -> Option<InForce> {
        let dated = self.stated.get(&(currency.to_string(), quote.to_string()))?;
        let after = dated.partition_point(|rate| rate.effective_from <= date);
        let rate = dated.get(after.checked_sub(1)?)?;
        Some(InForce {
            rate: rate.rate,
            effective_from: rate.effective_from,
            source: rate.source,
        })
    }

    /// The rate of a pair, whichever way round it was stated.
    fn between(&self, currency: &str, quote: &str, date: NaiveDate) -> Option<InForce> {
        let turned = self.stated_on(quote, currency, date).and_then(|rate| {
            Some(InForce {
                rate: Decimal::ONE.checked_div(rate.rate)?,
                ..rate
            })
        });
        newer(self.stated_on(currency, quote, date), turned)
    }

    /// What one unit of `currency` is worth in `quote` on a date: the newest
    /// rate that had started by then, stated either way round, or through one
    /// currency both have a rate with - a bank's own, usually.
    ///
    /// One step and no more. A longer chain would find a figure where nobody
    /// ever gave one.
    pub fn on(&self, currency: &str, quote: &str, date: NaiveDate) -> Option<InForce> {
        let mut best = self.between(currency, quote, date);
        let (Some(of_one), Some(of_other)) = (self.beside.get(currency), self.beside.get(quote)) else {
            return best;
        };
        for through in of_one.intersection(of_other) {
            let (Some(one), Some(other)) = (self.between(currency, through, date), self.between(quote, through, date)) else {
                continue;
            };
            let Some(rate) = one.rate.checked_div(other.rate) else { continue };
            // As old as the older of the two, and entered if either was: the
            // figure rests on what somebody typed.
            let older = if one.effective_from <= other.effective_from { one } else { other };
            let entered = [one, other].iter().any(|rate| rate.source == Source::Entered);
            let made = InForce {
                rate,
                source: if entered { Source::Entered } else { older.source },
                ..older
            };
            // A pair somebody stated beats one worked out for the same date.
            if best.is_none_or(|best| made.effective_from > best.effective_from) {
                best = Some(made);
            }
        }
        best
    }
}

fn newer(one: Option<InForce>, other: Option<InForce>) -> Option<InForce> {
    match (one, other) {
        (Some(one), Some(other)) => Some(if other.standing() > one.standing() { other } else { one }),
        (one, other) => one.or(other),
    }
}

/// What turns figures into the amounts an answer writes: the currencies, and
/// the rates between them. Read once for a request.
#[derive(Debug, Clone, Default)]
pub struct Money {
    pub currencies: Currencies,
    rates: Rates,
}

impl Money {
    /// For answering about dates up to `through`.
    pub async fn load(pool: &PgPool, through: NaiveDate) -> Result<Self, ApiError> {
        let mut connection = pool.acquire().await?;
        let currencies = Currencies::load_in(&mut connection).await?;
        let rates = match currencies.base() {
            Some(base) => {
                let mut codes = super::currency::in_use(&mut connection).await?;
                codes.push(base.code().to_string());
                Rates::load(&mut connection, &codes, through).await?
            }
            // Nothing is converted without a base, so nothing is read.
            None => Rates::default(),
        };
        Ok(Self { currencies, rates })
    }

    /// What dated amounts come to in the base currency; nothing without one.
    pub fn in_base<'a>(&self, amounts: impl IntoIterator<Item = (NaiveDate, &'a str, Decimal)>) -> Option<InBase> {
        let base = self.currencies.base()?;
        let mut sum = Decimal::ZERO;
        let mut without_rate: BTreeMap<&str, Decimal> = BTreeMap::new();
        let mut used: BTreeMap<&str, (NaiveDate, InForce)> = BTreeMap::new();
        for (date, currency, amount) in amounts {
            if currency == base.code() {
                sum += amount;
                continue;
            }
            let converted = self
                .rates
                .on(currency, base.code(), date)
                .and_then(|rate| Some((rate, amount.checked_mul(rate.rate)?)));
            match converted {
                Some((rate, converted)) => {
                    sum += converted;
                    let newest = used.entry(currency).or_insert((date, rate));
                    if date >= newest.0 {
                        *newest = (date, rate);
                    }
                }
                None => *without_rate.entry(currency).or_default() += amount,
            }
        }
        Some(InBase {
            currency: base.code().to_string(),
            amount: self.rounded(sum, base),
            without_rate: without_rate
                .into_iter()
                .map(|(currency, amount)| Unconverted {
                    currency: currency.to_string(),
                    amount: self.currencies.written(amount, currency),
                })
                .collect(),
            rates: used.into_iter().map(|(currency, (_, rate))| RateView::of(currency, rate)).collect(),
        })
    }

    /// Several people's sums in the base currency added up: the sum of what
    /// their own pages show.
    pub fn added_up_in_base<'a>(&self, each: impl IntoIterator<Item = &'a InBase>) -> Option<InBase> {
        let base = self.currencies.base()?;
        let exact = |amount: &str| Decimal::from_str_exact(amount).expect("an amount is written as an exact decimal");
        let mut sum = Decimal::ZERO;
        let mut without_rate: BTreeMap<String, Decimal> = BTreeMap::new();
        let mut rates: BTreeMap<String, RateView> = BTreeMap::new();
        for one in each {
            sum += exact(&one.amount);
            for left in &one.without_rate {
                *without_rate.entry(left.currency.clone()).or_default() += exact(&left.amount);
            }
            for rate in &one.rates {
                let newest = rates.entry(rate.currency.clone()).or_insert_with(|| rate.clone());
                if rate.effective_from > newest.effective_from {
                    *newest = rate.clone();
                }
            }
        }
        Some(InBase {
            currency: base.code().to_string(),
            amount: self.currencies.written(sum, base.code()),
            without_rate: without_rate
                .into_iter()
                .map(|(currency, amount)| Unconverted {
                    amount: self.currencies.written(amount, &currency),
                    currency,
                })
                .collect(),
            rates: rates.into_values().collect(),
        })
    }

    fn rounded(&self, amount: Decimal, currency: &Currency) -> String {
        let amount = amount.round_dp_with_strategy(currency.places(), RoundingStrategy::MidpointAwayFromZero);
        self.currencies.written(amount, currency.code())
    }

    #[cfg(test)]
    pub(crate) fn with(currencies: Currencies, rates: &[(&str, &str, &str, &str, Source)]) -> Self {
        let rows = rates
            .iter()
            .zip(1..)
            .map(|((currency, quote, from, rate, source), id)| {
                (
                    (*currency).to_string(),
                    (*quote).to_string(),
                    from.parse().expect("a calendar date"),
                    id,
                    *source,
                    rate.parse().expect("a decimal"),
                )
            })
            .collect();
        Self {
            currencies,
            rates: Rates::of(rows),
        }
    }
}

/// Money over a range, read in the base currency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InBase {
    /// The base currency.
    pub currency: String,
    /// Everything that could be converted, rounded once, as a decimal string.
    pub amount: String,
    /// What could not, because no rate had started by its date: not in
    /// `amount`, and said here so that nobody reads that as the whole.
    pub without_rate: Vec<Unconverted>,
    /// The newest rate used for each other currency.
    pub rates: Vec<RateView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Unconverted {
    pub currency: String,
    /// A decimal string.
    pub amount: String,
}

/// A rate into the base currency, as the API writes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RateView {
    pub currency: String,
    /// What one unit is worth in the base currency, a decimal string of at
    /// most ten places.
    pub rate: String,
    pub effective_from: NaiveDate,
    pub source: Source,
}

impl RateView {
    fn of(currency: &str, rate: InForce) -> Self {
        Self {
            currency: currency.to_string(),
            rate: rate.rate.round_dp(SCALE).normalize().to_string(),
            effective_from: rate.effective_from,
            source: rate.source,
        }
    }
}

// The API ---------------------------------------------------------------------

/// The rates of an installation, as the API answers them.
#[derive(Debug, Serialize)]
pub struct RatesView {
    /// Absent until one is chosen, and then there is nothing to convert to.
    pub base: Option<String>,
    /// The day the rates were read for.
    pub as_of: NaiveDate,
    /// The bank whose tables are fetched, when the operator named one.
    pub bank: Option<BankView>,
    /// Every currency something is written in, other than the base, with what
    /// it is worth today - or nothing, which is the one to enter.
    pub in_force: Vec<PairView>,
    /// The newest rates entered by hand, newest first.
    pub entered: Vec<EnteredView>,
}

#[derive(Debug, Serialize)]
pub struct BankView {
    pub source: Source,
    /// The date of the newest table kept; absent before the first.
    pub through: Option<NaiveDate>,
}

#[derive(Debug, Serialize)]
pub struct PairView {
    pub currency: String,
    pub rate: Option<RateView>,
}

/// A rate somebody entered.
#[derive(Debug, Serialize)]
pub struct EnteredView {
    pub id: i64,
    /// One unit of this...
    pub currency: String,
    /// ...is worth `rate` of this.
    pub quote: String,
    pub rate: String,
    pub effective_from: NaiveDate,
    pub note: Option<String>,
    pub recorded_at: DateTime<Utc>,
    pub recorded_by: Recorder,
}

#[derive(Debug, sqlx::FromRow)]
struct EnteredRow {
    id: i64,
    currency: String,
    quote: String,
    rate: Decimal,
    effective_from: NaiveDate,
    note: Option<String>,
    recorded_at: DateTime<Utc>,
    recorded_by: Uuid,
    recorded_by_name: String,
}

async fn view(pool: &PgPool, bank: Option<Bank>) -> Result<RatesView, ApiError> {
    let today = Norm::today(pool).await?;
    let money = Money::load(pool, today).await?;
    let base = money.currencies.base().map(|base| base.code().to_string());
    let mut connection = pool.acquire().await?;
    let in_force = match &base {
        Some(base) => super::currency::in_use(&mut connection)
            .await?
            .into_iter()
            .filter(|code| code != base)
            .map(|code| PairView {
                rate: money.rates.on(&code, base, today).map(|rate| RateView::of(&code, rate)),
                currency: code,
            })
            .collect(),
        None => Vec::new(),
    };
    let entered: Vec<EnteredRow> = sqlx::query_as(
        "SELECT x.id, x.currency, x.quote, x.rate, x.effective_from, x.note, x.recorded_at,
                x.recorded_by, u.display_name AS recorded_by_name
         FROM exchange_rates x
         JOIN users u ON u.id = x.recorded_by
         WHERE x.source = 'entered'
         ORDER BY x.effective_from DESC, x.id DESC
         LIMIT $1",
    )
    .bind(ENTERED_LISTED)
    .fetch_all(&mut *connection)
    .await?;
    let bank = match bank {
        Some(bank) => Some(BankView {
            source: bank.source(),
            through: sqlx::query_scalar("SELECT max(effective_from) FROM exchange_rates WHERE source = $1")
                .bind(bank.source())
                .fetch_one(&mut *connection)
                .await?,
        }),
        None => None,
    };
    Ok(RatesView {
        base,
        as_of: today,
        bank,
        in_force,
        entered: entered
            .into_iter()
            .map(|row| EnteredView {
                id: row.id,
                currency: row.currency,
                quote: row.quote,
                rate: row.rate.normalize().to_string(),
                effective_from: row.effective_from,
                note: row.note,
                recorded_at: row.recorded_at,
                recorded_by: Recorder {
                    id: row.recorded_by,
                    name: row.recorded_by_name,
                },
            })
            .collect(),
    })
}

/// The rates in force today, and those entered. The finance privilege's.
pub async fn show(State(state): State<AppState>, user: CurrentUser) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    Ok(Json(view(&state.pool, state.bank).await?))
}

/// A rate to record.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewRate {
    /// One unit of this currency...
    pub currency: String,
    /// ...is worth this many, a decimal string of at most ten places...
    pub rate: String,
    /// ...of this one. The base currency when absent.
    #[serde(default)]
    pub quote: Option<String>,
    /// The first date it applies to.
    pub effective_from: NaiveDate,
    #[serde(default)]
    pub note: Option<String>,
}

/// Reads a rate written as a decimal string.
fn parse_exchange_rate(text: &str) -> Result<Decimal, ApiError> {
    let rate = Decimal::from_str_exact(text.trim())
        .map_err(|_| ApiError::bad_request(format!("rate must be a decimal number written as a string, like \"0.8547\" - not {text:?}")))?
        .normalize();
    if rate <= Decimal::ZERO {
        return Err(ApiError::bad_request("rate must be more than zero"));
    }
    if rate.scale() > SCALE {
        return Err(ApiError::bad_request(format!(
            "rate has more than {SCALE} decimal places: state it the other way round, as what one unit of the dearer currency is worth"
        )));
    }
    if rate.trunc() >= Decimal::from(10_i64.pow(INTEGER_DIGITS)) {
        return Err(ApiError::bad_request("rate is too large"));
    }
    Ok(rate)
}

/// A rate checked and ready to be written.
#[derive(Debug, Clone)]
pub struct CheckedRate {
    pub currency: Currency,
    pub quote: Currency,
    pub rate: Decimal,
    pub effective_from: NaiveDate,
    pub note: Option<String>,
}

/// Writes a rate somebody entered - the one insert, for the endpoint and the
/// demo - and answers its id.
pub async fn write(executor: impl sqlx::PgExecutor<'_>, rate: &CheckedRate, recorded_by: Uuid) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO exchange_rates (currency, quote, rate, effective_from, source, note, recorded_by)
         VALUES ($1, $2, $3, $4, 'entered', $5, $6)
         RETURNING id",
    )
    .bind(rate.currency.code())
    .bind(rate.quote.code())
    .bind(rate.rate)
    .bind(rate.effective_from)
    .bind(rate.note.as_deref())
    .bind(recorded_by)
    .fetch_one(executor)
    .await
}

/// Records what a currency is worth from a date on. The finance privilege's.
///
/// It holds until a newer one for the pair starts, entered or published. A
/// mistake is corrected by another with the same date, which takes it over.
/// A date in a closed pay period is allowed: no money moves (ADR 0036).
pub async fn record(State(state): State<AppState>, user: CurrentUser, Json(input): Json<NewRate>) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    let rate = parse_exchange_rate(&input.rate)?;
    let note = clean_note(input.note)?;

    let mut tx = state.pool.begin().await?;
    super::period::hold(&mut tx).await?;
    let currencies = Currencies::load_in(&mut tx).await?;
    let currency = currencies.parse(&input.currency)?;
    let quote = match input.quote {
        Some(quote) => currencies.parse(&quote)?,
        None => currencies
            .base()
            .cloned()
            .ok_or_else(|| ApiError::bad_request("quote is required while no base currency is set: say what the rate is in"))?,
    };
    if currency == quote {
        return Err(ApiError::bad_request(format!(
            "a rate is between two currencies, and both of these are {}",
            currency.code()
        )));
    }
    let checked = CheckedRate {
        currency,
        quote,
        rate,
        effective_from: input.effective_from,
        note,
    };
    let id = write(&mut *tx, &checked, user.user_id).await?;
    tx.commit().await?;

    // The rate itself is written: what a euro is worth is nobody's pay.
    audit::Entry::new(audit::action::EXCHANGE_RATE_RECORDED)
        .by(user.user_id)
        .by_email(&user.email)
        .labelled(format!("{}/{}", checked.currency.code(), checked.quote.code()))
        .with(serde_json::json!({
            "rate": id,
            "worth": checked.rate.to_string(),
            "effective_from": checked.effective_from,
        }))
        .record(&state.pool)
        .await;
    Ok((StatusCode::CREATED, Json(view(&state.pool, state.bank).await?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(text: &str) -> NaiveDate {
        text.parse().expect("a calendar date")
    }

    fn decimal(text: &str) -> Decimal {
        text.parse().expect("a decimal")
    }

    fn money(base: &str, rates: &[(&str, &str, &str, &str, Source)]) -> Money {
        Money::with(Currencies::with(&[("USDT", 2)], Some(base)), rates)
    }

    #[test]
    fn a_date_takes_the_newest_rate_that_had_started() {
        let money = money(
            "EUR",
            &[
                ("USD", "EUR", "2026-11-01", "0.80", Source::Entered),
                ("USD", "EUR", "2026-12-01", "0.90", Source::Entered),
            ],
        );
        let on = |day: &str| money.rates.on("USD", "EUR", date(day)).map(|rate| rate.rate);
        assert_eq!(on("2026-10-31"), None, "nothing had started");
        assert_eq!(on("2026-11-30"), Some(decimal("0.80")));
        assert_eq!(on("2026-12-01"), Some(decimal("0.90")));
        assert_eq!(on("2027-06-01"), Some(decimal("0.90")), "it holds until something replaces it");
    }

    #[test]
    fn a_rate_is_read_either_way_round() {
        let money = money("EUR", &[("EUR", "USD", "2026-12-01", "1.25", Source::Ecb)]);
        let rate = money.rates.on("USD", "EUR", date("2026-12-02")).unwrap();
        assert_eq!((rate.rate, rate.source), (decimal("0.8"), Source::Ecb));
    }

    #[test]
    fn a_bank_s_own_currency_joins_the_two_it_prices() {
        // The Bank of Russia prices everything in roubles: dollars into euros
        // is one of its figures over the other.
        let money = money(
            "EUR",
            &[
                ("USD", "RUB", "2026-12-01", "80", Source::Cbr),
                ("EUR", "RUB", "2026-12-01", "100", Source::Cbr),
            ],
        );
        let rate = money.rates.on("USD", "EUR", date("2026-12-15")).unwrap();
        assert_eq!(rate.rate, decimal("0.8"));
        assert_eq!((rate.source, rate.effective_from), (Source::Cbr, date("2026-12-01")));
        assert_eq!(money.rates.on("USDT", "EUR", date("2026-12-15")), None, "nobody has priced it");
    }

    #[test]
    fn an_entered_rate_holds_until_the_bank_s_next() {
        let money = money(
            "EUR",
            &[
                ("USD", "EUR", "2026-12-02", "0.95", Source::Entered),
                ("EUR", "USD", "2026-12-01", "1.25", Source::Ecb),
                ("EUR", "USD", "2026-12-02", "1.25", Source::Ecb),
                ("EUR", "USD", "2026-12-04", "1.25", Source::Ecb),
            ],
        );
        let on = |day: &str| money.rates.on("USD", "EUR", date(day)).unwrap();
        assert_eq!(on("2026-12-01").source, Source::Ecb);
        assert_eq!((on("2026-12-02").source, on("2026-12-02").rate), (Source::Entered, decimal("0.95")));
        assert_eq!(on("2026-12-03").source, Source::Entered);
        assert_eq!(on("2026-12-04").source, Source::Ecb);
    }

    #[test]
    fn of_two_entered_for_one_date_the_later_applies() {
        let money = money(
            "EUR",
            &[
                ("USD", "EUR", "2026-12-01", "8.0", Source::Entered),
                ("USD", "EUR", "2026-12-01", "0.8", Source::Entered),
            ],
        );
        assert_eq!(money.rates.on("USD", "EUR", date("2026-12-01")).unwrap().rate, decimal("0.8"));
    }

    #[test]
    fn a_rate_entered_through_another_currency_is_followed_one_step() {
        // A stablecoin priced by hand in dollars, and dollars by the bank.
        let money = money(
            "EUR",
            &[
                ("USDT", "USD", "2026-11-01", "1", Source::Entered),
                ("EUR", "USD", "2026-12-01", "1.25", Source::Ecb),
            ],
        );
        let rate = money.rates.on("USDT", "EUR", date("2026-12-02")).unwrap();
        assert_eq!((rate.rate, rate.effective_from), (decimal("0.8"), date("2026-11-01")));
    }

    #[test]
    fn each_amount_is_converted_at_its_own_date_and_the_sum_rounded_once() {
        let money = money(
            "EUR",
            &[
                ("USD", "EUR", "2026-11-01", "0.333", Source::Entered),
                ("USD", "EUR", "2026-12-01", "0.5", Source::Entered),
            ],
        );
        let in_base = money
            .in_base([
                (date("2026-11-30"), "USD", decimal("10.00")),
                (date("2026-12-01"), "USD", decimal("10.01")),
                (date("2026-12-02"), "EUR", decimal("1.00")),
                (date("2026-12-03"), "USD", decimal("-2")),
            ])
            .unwrap();
        // 3.33 + 5.005 + 1.00 - 1.00 = 8.335, and only then to the cent.
        assert_eq!((in_base.currency.as_str(), in_base.amount.as_str()), ("EUR", "8.34"));
        assert!(in_base.without_rate.is_empty());
        assert_eq!(in_base.rates.len(), 1);
        assert_eq!(in_base.rates[0].rate, "0.5", "the newest used");
    }

    #[test]
    fn what_has_no_rate_is_named_and_not_added() {
        let money = money("EUR", &[("USD", "EUR", "2026-12-10", "0.8", Source::Entered)]);
        let in_base = money
            .in_base([
                (date("2026-12-09"), "USD", decimal("100")),
                (date("2026-12-10"), "USD", decimal("100")),
                (date("2026-12-10"), "USDT", decimal("50")),
            ])
            .unwrap();
        assert_eq!(in_base.amount, "80.00");
        let left: Vec<(&str, &str)> = in_base.without_rate.iter().map(|left| (left.currency.as_str(), left.amount.as_str())).collect();
        assert_eq!(left, [("USD", "100.00"), ("USDT", "50.00")]);
    }

    #[test]
    fn without_a_base_there_is_nothing_to_convert_to() {
        let money = Money::default();
        assert_eq!(money.in_base([(date("2026-12-10"), "USD", decimal("100"))]), None);
        assert_eq!(money.added_up_in_base([]), None);
    }

    #[test]
    fn a_team_comes_to_the_sum_of_its_people() {
        let money = money("EUR", &[("USD", "EUR", "2026-12-01", "0.333", Source::Entered)]);
        let day = date("2026-12-05");
        let one = money.in_base([(day, "USD", decimal("1.00"))]).unwrap();
        let other = money.in_base([(day, "USD", decimal("1.00")), (day, "USDT", decimal("5"))]).unwrap();
        assert_eq!((one.amount.as_str(), other.amount.as_str()), ("0.33", "0.33"));
        let team = money.added_up_in_base([&one, &other]).unwrap();
        assert_eq!(team.amount, "0.66", "what the two pages show, and not 0.67");
        assert_eq!(team.without_rate[0].amount, "5.00");
    }

    #[test]
    fn a_rate_is_a_decimal_string_the_column_holds() {
        assert_eq!(parse_exchange_rate(" 0.0001355 ").unwrap(), decimal("0.0001355"));
        assert_eq!(parse_exchange_rate("7380.50").unwrap(), decimal("7380.5"));
        assert!(parse_exchange_rate("0.12345678901").unwrap_err().to_string().contains("other way round"));
        for text in ["", "0", "-1", "one", "1e5", "100000000000000"] {
            assert!(parse_exchange_rate(text).is_err(), "{text:?}");
        }
    }
}
