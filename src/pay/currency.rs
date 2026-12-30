//! The currencies money is written in, and the one it is added up in
//! (ADR 0036).
//!
//! `GET /api/v1/finance/currencies`, `PUT` and `DELETE
//! /api/v1/finance/currencies/{code}` and `PUT /api/v1/finance/base-currency`,
//! all for whoever holds the finance privilege (ADR 0033).
//!
//! Two kinds of currency, and one place that knows about both:
//!
//! * **ISO 4217**, which needs no setting up. Its codes, and how many places
//!   each is counted in, come with the program.
//! * **The installation's own**, for what people are paid in and no standard
//!   lists - a stablecoin, a voucher. Somebody who keeps the pay names it and
//!   says how many places it is counted in.
//!
//! How many places a currency is counted in decides how every amount in it is
//! rounded, so it does not change once anything is written in that currency:
//! a figure already read would come out another.

use std::collections::BTreeMap;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
};
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use super::{
    period,
    terms::{RATE_SCALE, Recorder},
};
use crate::{app::AppState, audit, error::ApiError, login::CurrentUser};

/// The most places an installation's own currency can be counted in: what the
/// columns hold (`numeric(18, 4)`).
const PLACES_MAX: u32 = RATE_SCALE;

/// The longest code an installation's own currency can have.
const CODE_MAX_CHARS: usize = 10;

/// The longest name one can have, as the column checks it.
const NAME_MAX_CHARS: usize = 60;

/// A currency money can be written in: its code, and how many places it is
/// counted in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Currency {
    code: String,
    places: u32,
}

impl Currency {
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The places its smallest unit is at: two for a cent, none for a yen.
    pub fn places(&self) -> u32 {
        self.places
    }

    /// An ISO 4217 currency by its code, for what is written here rather than
    /// typed in: the demo's team, a test.
    ///
    /// # Panics
    ///
    /// If the code is not one people are paid in.
    pub fn iso(code: &str) -> Self {
        Currencies::default().parse(code).expect("an ISO 4217 currency people are paid in")
    }
}

/// One of the installation's own currencies.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
struct Own {
    code: String,
    name: String,
    places: i16,
    added_by: Uuid,
    added_by_name: String,
    added_at: DateTime<Utc>,
}

/// Every currency this installation can write money in, and the one it adds it
/// up in: read once for a request and passed to whatever writes an amount.
#[derive(Debug, Clone, Default)]
pub struct Currencies {
    /// The installation's own, by code. ISO's are not listed: they are known.
    own: BTreeMap<String, u32>,
    base: Option<Currency>,
}

impl Currencies {
    pub async fn load(pool: &PgPool) -> Result<Self, ApiError> {
        let mut connection = pool.acquire().await?;
        Self::load_in(&mut connection).await
    }

    /// As [`Currencies::load`], inside a transaction that is about to write
    /// money: read after the period lock is held, so a currency named here
    /// cannot be removed before the row in it is written.
    pub async fn load_in(connection: &mut sqlx::PgConnection) -> Result<Self, ApiError> {
        let own: Vec<(String, i16)> = sqlx::query_as("SELECT code, places FROM currencies").fetch_all(&mut *connection).await?;
        let base: Option<String> = sqlx::query_scalar("SELECT base_currency FROM settings").fetch_one(&mut *connection).await?;
        let mut currencies = Self {
            own: own.into_iter().map(|(code, places)| (code, u32::try_from(places).unwrap_or(0))).collect(),
            base: None,
        };
        currencies.base = base.map(|code| Currency {
            places: currencies.places(&code),
            code,
        });
        Ok(currencies)
    }

    /// The currency totals are also given in, when one is set.
    pub fn base(&self) -> Option<&Currency> {
        self.base.as_ref()
    }

    /// How many places a currency's amounts are rounded to.
    ///
    /// The installation's own come first: were ISO to take a code already in
    /// use here, what is written in it would go on being read as it was. A
    /// code neither knows is one the standard has dropped since, and keeps the
    /// places the columns hold.
    pub fn places(&self, code: &str) -> u32 {
        if let Some(places) = self.own.get(code) {
            return *places;
        }
        iso_currency::Currency::from_code(code)
            .and_then(iso_currency::Currency::exponent)
            .map_or(RATE_SCALE, u32::from)
    }

    /// An amount or a rate as the API writes it: exact, as a string, with the
    /// currency's smallest unit shown and nothing beyond what the figure
    /// carries - `25.50` dollars, `3000` yen, `10.125` dollars an hour.
    ///
    /// A string because a JSON number is a float in every browser that reads
    /// it, and money is not.
    pub fn written(&self, figure: Decimal, code: &str) -> String {
        let mut figure = figure.normalize();
        // A code nobody knows any longer is written exactly as stored, without
        // padding - the one reading of it that cannot be wrong.
        let known = self.own.contains_key(code) || iso_currency::Currency::from_code(code).is_some();
        let places = if known { self.places(code) } else { 0 };
        if figure.scale() < places {
            figure.rescale(places);
        }
        figure.to_string()
    }

    /// Reads the code of a currency somebody is to be paid in.
    pub fn parse(&self, text: &str) -> Result<Currency, ApiError> {
        let code = text.trim().to_ascii_uppercase();
        if let Some(places) = self.own.get(&code) {
            return Ok(Currency { places: *places, code });
        }
        let currency = iso_currency::Currency::from_code(&code)
            .ok_or_else(|| ApiError::bad_request(format!("{text:?} is not an ISO 4217 currency code, nor a currency added to this installation")))?;
        // A retired code is almost always an old habit - kuna after the euro -
        // and would split one person's history across two units for no reason.
        if let Some(successor) = currency.is_superseded() {
            return Err(ApiError::bad_request(format!("{code} has been replaced by {}", successor.latest().code())));
        }
        // Gold, test codes, "no currency": the codes with no minor unit are the
        // ones that are not money anybody earns.
        match currency.exponent() {
            Some(places) if !currency.is_special() => Ok(Currency {
                code,
                places: u32::from(places),
            }),
            _ => Err(ApiError::bad_request(format!("{code} is not a currency anybody is paid in"))),
        }
    }

    #[cfg(test)]
    pub(crate) fn with(own: &[(&str, u32)], base: Option<&str>) -> Self {
        let mut currencies = Self {
            own: own.iter().map(|(code, places)| ((*code).to_string(), *places)).collect(),
            base: None,
        };
        currencies.base = base.map(|code| currencies.parse(code).expect("a currency"));
        currencies
    }
}

/// Reads the code of a currency being added: one ISO does not already know.
fn parse_own_code(text: &str) -> Result<String, ApiError> {
    let code = text.trim().to_ascii_uppercase();
    let shaped =
        (3..=CODE_MAX_CHARS).contains(&code.len()) && code.starts_with(|c: char| c.is_ascii_uppercase()) && code.chars().all(|c| c.is_ascii_alphanumeric());
    if !shaped {
        return Err(ApiError::bad_request(format!(
            "a currency's code is 3 to {CODE_MAX_CHARS} letters and digits, starting with a letter - not {text:?}"
        )));
    }
    if iso_currency::Currency::from_code(&code).is_some() {
        return Err(ApiError::bad_request(format!(
            "{code} is an ISO 4217 code: it needs no adding, and cannot mean something else here"
        )));
    }
    Ok(code)
}

// The API ---------------------------------------------------------------------

/// The currencies of an installation, as the API answers them.
#[derive(Debug, Serialize)]
pub struct CurrenciesView {
    /// The currency totals are also given in; absent until one is set.
    pub base: Option<String>,
    /// The installation's own, by code.
    pub added: Vec<OwnView>,
    /// Every code anything is written in, by code: terms, piece rates,
    /// bonuses and deductions.
    pub in_use: Vec<String>,
}

/// One of the installation's own currencies as the API answers it.
#[derive(Debug, Serialize)]
pub struct OwnView {
    pub code: String,
    pub name: String,
    pub places: i16,
    /// Whether anything is written in it, or it is the base: then its places
    /// stay, and it cannot be removed.
    pub in_use: bool,
    pub added_at: DateTime<Utc>,
    pub added_by: Recorder,
}

/// Every code something is written in.
pub(super) async fn in_use(connection: &mut sqlx::PgConnection) -> Result<Vec<String>, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT currency FROM pay_terms
         UNION SELECT currency FROM piece_rates
         UNION SELECT currency FROM adjustments
         ORDER BY 1",
    )
    .fetch_all(connection)
    .await?)
}

async fn view(pool: &PgPool) -> Result<CurrenciesView, ApiError> {
    let mut connection = pool.acquire().await?;
    let own: Vec<Own> = sqlx::query_as(
        "SELECT c.code, c.name, c.places, c.added_by, u.display_name AS added_by_name, c.added_at
         FROM currencies c
         JOIN users u ON u.id = c.added_by
         ORDER BY c.code",
    )
    .fetch_all(&mut *connection)
    .await?;
    let base = Currencies::load_in(&mut connection).await?.base.map(|base| base.code);
    let in_use = in_use(&mut connection).await?;
    Ok(CurrenciesView {
        added: own
            .into_iter()
            .map(|own| OwnView {
                in_use: in_use.contains(&own.code) || base.as_ref() == Some(&own.code),
                code: own.code,
                name: own.name,
                places: own.places,
                added_at: own.added_at,
                added_by: Recorder {
                    id: own.added_by,
                    name: own.added_by_name,
                },
            })
            .collect(),
        base,
        in_use,
    })
}

/// The installation's currencies. The finance privilege's.
pub async fn list(State(state): State<AppState>, user: CurrentUser) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    Ok(Json(view(&state.pool).await?))
}

/// What one of the installation's own currencies is.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewCurrency {
    /// What people call it: "Tether".
    pub name: String,
    /// How many places it is counted in, from 0 to 4.
    pub places: u32,
}

/// Adds a currency no standard lists, or corrects one added. The finance
/// privilege's.
///
/// The name can always change. The places cannot once something is written in
/// the currency, because they decide how its amounts are rounded.
pub async fn put(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(code): Path<String>,
    Json(input): Json<NewCurrency>,
) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    let code = parse_own_code(&code)?;
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > NAME_MAX_CHARS {
        return Err(ApiError::bad_request(format!("name is required, and at most {NAME_MAX_CHARS} characters")));
    }
    if input.places > PLACES_MAX {
        return Err(ApiError::bad_request(format!("places is at most {PLACES_MAX}: amounts are kept to that many")));
    }
    let places = i16::try_from(input.places).expect("checked above");

    let mut tx = state.pool.begin().await?;
    // Alone, so that nothing is written in the currency while it changes.
    period::lock_alone(&mut tx).await?;
    let was: Option<i16> = sqlx::query_scalar("SELECT places FROM currencies WHERE code = $1")
        .bind(&code)
        .fetch_optional(&mut *tx)
        .await?;
    if let Some(was) = was
        && was != places
        && in_use(&mut tx).await?.contains(&code)
    {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!("amounts are written in {code} already, counted in {was} places: only its name can change"),
        ));
    }
    sqlx::query(
        "INSERT INTO currencies (code, name, places, added_by) VALUES ($1, $2, $3, $4)
         ON CONFLICT (code) DO UPDATE SET name = excluded.name, places = excluded.places",
    )
    .bind(&code)
    .bind(name)
    .bind(places)
    .bind(user.user_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    audit::Entry::new(audit::action::CURRENCY_CHANGED)
        .by(user.user_id)
        .by_email(&user.email)
        .labelled(&code)
        .with(serde_json::json!({ "name": name, "places": places, "added": was.is_none() }))
        .record(&state.pool)
        .await;

    let status = if was.is_none() { StatusCode::CREATED } else { StatusCode::OK };
    Ok((status, Json(view(&state.pool).await?)))
}

/// Removes one of the installation's own currencies, while nothing is written
/// in it. The finance privilege's.
pub async fn remove(State(state): State<AppState>, user: CurrentUser, Path(code): Path<String>) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    let code = code.trim().to_ascii_uppercase();

    let mut tx = state.pool.begin().await?;
    period::lock_alone(&mut tx).await?;
    if in_use(&mut tx).await?.contains(&code) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!("amounts are written in {code}, and would lose what they mean without it"),
        ));
    }
    let base: Option<String> = sqlx::query_scalar("SELECT base_currency FROM settings").fetch_one(&mut *tx).await?;
    if base.as_ref() == Some(&code) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!("{code} is the base currency: choose another before removing it"),
        ));
    }
    let removed = sqlx::query("DELETE FROM currencies WHERE code = $1").bind(&code).execute(&mut *tx).await?;
    if removed.rows_affected() == 0 {
        return Err(ApiError::new(StatusCode::NOT_FOUND, format!("no currency {code} was added here")));
    }
    tx.commit().await?;

    audit::Entry::new(audit::action::CURRENCY_REMOVED)
        .by(user.user_id)
        .by_email(&user.email)
        .labelled(&code)
        .record(&state.pool)
        .await;
    Ok(StatusCode::NO_CONTENT)
}

/// The currency to add everything up in.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewBase {
    /// A code, or null for none. Required, so that an empty body is not a
    /// way to lose the setting.
    #[serde(deserialize_with = "Option::deserialize")]
    pub currency: Option<String>,
}

/// Sets the base currency, or unsets it. The finance privilege's.
///
/// It can change at any time: no amount is stored in it (ADR 0036).
pub async fn put_base(State(state): State<AppState>, user: CurrentUser, Json(input): Json<NewBase>) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    let mut tx = state.pool.begin().await?;
    period::lock_alone(&mut tx).await?;
    let currencies = Currencies::load_in(&mut tx).await?;
    let base = input.currency.map(|text| currencies.parse(&text)).transpose()?;
    let was = currencies.base().map(|was| was.code.clone());
    sqlx::query("UPDATE settings SET base_currency = $1 WHERE singleton")
        .bind(base.as_ref().map(Currency::code))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    audit::Entry::new(audit::action::BASE_CURRENCY_CHANGED)
        .by(user.user_id)
        .by_email(&user.email)
        .with(serde_json::json!({ "from": was, "to": base.as_ref().map(Currency::code) }))
        .record(&state.pool)
        .await;
    Ok(Json(view(&state.pool).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_currency_is_a_current_iso_code() {
        let known = Currencies::default();
        assert_eq!(known.parse("usd").unwrap().code(), "USD", "case does not matter");
        assert_eq!(known.parse(" EUR ").unwrap().code(), "EUR");
        assert_eq!(known.parse("PYG").unwrap().places(), 0);
        assert!(known.parse("ABC").is_err(), "not a code");
        assert!(known.parse("USDT").is_err(), "not ISO 4217, and not added here");
        assert!(known.parse("XAU").is_err(), "gold is not a wage");
        assert!(known.parse("XXX").is_err(), "nor is no currency");
        let error = known.parse("HRK").unwrap_err().to_string();
        assert!(error.contains("EUR"), "a retired code names its successor: {error}");
    }

    #[test]
    fn a_currency_added_here_is_counted_in_its_own_places() {
        let known = Currencies::with(&[("USDT", 2), ("PTS", 0)], None);
        let tether = known.parse("usdt").unwrap();
        assert_eq!((tether.code(), tether.places()), ("USDT", 2));
        assert_eq!(known.written(Decimal::new(1500, 0), "USDT"), "1500.00");
        assert_eq!(known.written(Decimal::new(12, 0), "PTS"), "12");
        assert_eq!(known.parse("USD").unwrap().places(), 2, "and ISO's are still known");
    }

    #[test]
    fn a_figure_is_written_with_its_smallest_unit_and_no_more() {
        let known = Currencies::default();
        // As the column returns them: four places, whatever was sent.
        assert_eq!(known.written(Decimal::new(255_000, 4), "USD"), "25.50");
        assert_eq!(known.written(Decimal::new(30_000_000, 4), "JPY"), "3000");
        assert_eq!(known.written(Decimal::new(101_250, 4), "USD"), "10.125");
        assert_eq!(
            known.written(Decimal::new(5_000, 4), "BHD"),
            "0.500",
            "three places where the currency has three"
        );
        assert_eq!(known.written(Decimal::new(255_000, 4), "ZZZ"), "25.5", "an unknown code is written exactly");
    }

    #[test]
    fn a_code_iso_knows_cannot_be_given_another_meaning() {
        assert_eq!(parse_own_code(" usdt ").unwrap(), "USDT");
        assert_eq!(parse_own_code("BTC").unwrap(), "BTC");
        for text in ["USD", "eur", "HRK", "XAU"] {
            let error = parse_own_code(text).unwrap_err().to_string();
            assert!(error.contains("ISO 4217"), "{text}: {error}");
        }
        for text in ["", "AB", "4SQ", "US-T", "TOOLONGACODE", "ДОЛ"] {
            assert!(parse_own_code(text).is_err(), "{text:?}");
        }
    }
}
