//! What a person has earned, read by that person (ADR 0037).
//!
//! `GET /api/v1/me/earnings`, `GET /api/v1/me/earnings/months` and
//! `PUT /api/v1/me/take-home`. No role and no privilege is asked: like the
//! rest of `/me`, it answers only about whoever is asking.
//!
//! The figures are the accruals' (ADR 0028, 0031, 0032), read the way somebody
//! reads their own pay: by the month, as so many hours at such a rate. Two
//! things are added to them, and both are guesses said to be guesses:
//!
//! * **A forecast** of the month still running: what is owed of it from today
//!   on, worked at the pace of the last four weeks, and priced by the very
//!   code that prices a day once it is over.
//! * **The take-home**: the share of their pay that reaches the person, if
//!   they have said what it is. The server knows no taxes and works none out.

use std::collections::BTreeMap;

use axum::{
    Json,
    extract::{Query, State},
    response::IntoResponse,
};
use chrono::{Days, Months, NaiveDate};
use rust_decimal::{Decimal, RoundingStrategy, prelude::ToPrimitive};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use super::{
    accrual::{self, AdjustmentView, ClosedPeriod, Figures, Ledger, LineKind, NotAccrued, Total, Worked, first_of_month, last_of_month},
    currency::Currencies,
    rates::{InBase, Money},
    terms::in_force,
};
use crate::{
    app::AppState,
    calendar::{Norm, WorkdayKind},
    error::ApiError,
    login::CurrentUser,
    me::Range,
    timesheet::month_bounds,
};

/// How far back the pace is measured: whole weeks, so that no weekday counts
/// more often than another.
const PACE_DAYS: u64 = 28;

/// Under this many days owed there is no pace to speak of, and the forecast
/// takes the norm itself.
const PACE_OWED_DAYS_MIN: i64 = 5;

/// How many months the list goes back.
const MONTHS_LISTED: u32 = 12;

const SECONDS_PER_DAY: i64 = 86_400;

// The forecast ------------------------------------------------------------------

/// How much somebody works of what they owe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pace {
    /// Worked over owed: `1` is exactly the norm.
    share: Decimal,
    /// How many days owed it was measured over; `0` when there were too few,
    /// and the norm was taken instead.
    measured_days: i64,
}

/// The pace of the four weeks before `today`.
///
/// Everything worked over everything owed: a Saturday at the desk raises it,
/// and a day owed with nothing recorded lowers it. A day of leave owes
/// nothing, so a holiday does not. An open day has no total and is left out
/// whole. Nothing is owed before `since`, the first day the person ever
/// recorded: somebody who installed the agent last week did not idle through
/// the three before it.
fn pace_of(ledger: &Ledger, since: Option<NaiveDate>, today: NaiveDate) -> Pace {
    let by_norm = Pace {
        share: Decimal::ONE,
        measured_days: 0,
    };
    let Some(since) = since else { return by_norm };
    let from = since.max(today - Days::new(PACE_DAYS));

    let (mut worked, mut owed, mut owed_days) = (0_i64, 0_i64, 0);
    for date in from.iter_days().take_while(|date| *date < today) {
        let day = ledger.days.iter().find(|day| day.date == date);
        let norm = match day {
            Some(day) if day.worked_seconds.is_none() => continue,
            Some(day) if !day.kind.owes_the_norm() => 0,
            _ => ledger.norm.seconds_on(&ledger.calendar, date),
        };
        worked += day.and_then(|day| day.worked_seconds).unwrap_or(0).max(0);
        owed += norm;
        owed_days += i64::from(norm > 0);
    }
    if owed_days < PACE_OWED_DAYS_MIN {
        return by_norm;
    }
    Pace {
        share: (Decimal::from(worked) / Decimal::from(owed)).round_dp(4),
        measured_days: owed_days,
    }
}

/// The days of a month as they would be if the rest of it went at `pace`:
/// those already there, and one worked for each day still owed from `today` on.
///
/// A day already recorded is taken as it is, today's too once it has ended;
/// leave entered ahead stays leave. Answers how many days were put in.
fn days_foreseen(ledger: &Ledger, pace: Pace, today: NaiveDate, last: NaiveDate) -> (Vec<Worked>, i64) {
    let mut days: Vec<Worked> = ledger.days.iter().filter(|day| day.date < today).copied().collect();
    let mut foreseen = 0;
    for date in today.iter_days().take_while(|date| *date <= last) {
        let recorded = ledger.days.iter().find(|day| day.date == date).copied();
        if let Some(day) = recorded.filter(|day| day.worked_seconds.is_some() || !day.kind.owes_the_norm()) {
            days.push(day);
            continue;
        }
        let norm = ledger.norm.seconds_on(&ledger.calendar, date);
        if norm == 0 {
            days.extend(recorded);
            continue;
        }
        let worked = (Decimal::from(norm) * pace.share).round().to_i64().unwrap_or(norm);
        days.push(Worked {
            date,
            kind: WorkdayKind::Work,
            worked_seconds: Some(worked.clamp(0, SECONDS_PER_DAY)),
        });
        foreseen += 1;
    }
    (days, foreseen)
}

/// What the running month would come to.
struct Foreseen {
    figures: Figures,
    pace: Pace,
    days: i64,
}

/// The forecast of the month `range` is, given what is already `earned` in it;
/// `None` when no terms are in force on any of its days still to come, for
/// then there is nothing to price them by.
fn foresee(ledger: &Ledger, since: Option<NaiveDate>, earned: &Figures, range: &Range, today: NaiveDate, currencies: &Currencies) -> Option<Foreseen> {
    if !(range.from..=range.to).contains(&today) {
        return None;
    }
    today
        .iter_days()
        .take_while(|date| *date <= range.to)
        .find(|date| in_force(&ledger.versions, *date).is_some())?;

    let pace = pace_of(ledger, since, today);
    let (days, foreseen) = days_foreseen(ledger, pace, today, range.to);
    let to_come = Range { from: today, to: range.to };
    // The dates before today are what they are - some of them frozen - and the
    // pieces, bonuses and deductions are those recorded: nobody can foresee a
    // bonus.
    let mut figures = Figures {
        days: earned.days.iter().filter(|day| day.date < today).cloned().collect(),
        ..earned.clone()
    };
    figures.append(Figures {
        days: ledger.accrue(&days, &to_come, currencies),
        ..Figures::default()
    });
    Some(Foreseen { figures, pace, days: foreseen })
}

// The answers -------------------------------------------------------------------

/// Money over a month: in the currencies it was earned in, in the base
/// currency, and as it reaches the person.
#[derive(Debug, Serialize)]
pub struct Sum {
    /// One entry per currency.
    pub totals: Vec<Total>,
    /// Absent while the installation has no base currency (ADR 0036).
    pub in_base: Option<InBase>,
    /// Absent while the person has not said what share reaches them.
    pub take_home: Option<TakeHome>,
    /// What was worked and not priced, and why.
    pub not_accrued: NotAccrued,
}

impl Sum {
    fn of(figures: &Figures, money: &Money, percent: Option<Decimal>) -> Self {
        let (totals, not_accrued) = figures.totals(&money.currencies);
        let in_base = money.in_base(figures.dated_amounts());
        let take_home = percent.map(|percent| TakeHome::of(&totals, in_base.as_ref(), percent, &money.currencies));
        Self {
            totals,
            in_base,
            take_home,
            not_accrued,
        }
    }
}

/// The share of a sum that reaches the person, by their own reckoning.
#[derive(Debug, Serialize)]
pub struct TakeHome {
    /// What share, as they set it: `"87"`.
    pub percent: String,
    pub totals: Vec<Amount>,
    /// The same share of `in_base`.
    pub in_base: Option<Amount>,
}

/// An amount and its currency.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Amount {
    pub currency: String,
    /// A decimal string.
    pub amount: String,
}

impl TakeHome {
    fn of(totals: &[Total], in_base: Option<&InBase>, percent: Decimal, currencies: &Currencies) -> Self {
        let share = |amount: &str, currency: &str| {
            let amount = Decimal::from_str_exact(amount).expect("a total is written as an exact decimal");
            let share = (amount * percent / Decimal::ONE_HUNDRED).round_dp_with_strategy(currencies.places(currency), RoundingStrategy::MidpointAwayFromZero);
            Amount {
                currency: currency.to_string(),
                amount: currencies.written(share, currency),
            }
        };
        Self {
            percent: percent.normalize().to_string(),
            totals: totals.iter().map(|total| share(&total.amount, &total.currency)).collect(),
            in_base: in_base.map(|sum| share(&sum.amount, &sum.currency)),
        }
    }
}

/// So many units at such a rate: every date's lines of one kind, rate and
/// multiplier added up.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct BasisLine {
    pub kind: LineKind,
    pub currency: String,
    /// How many of the month's dates have such a line.
    pub days: i64,
    /// For hours, overtime and a salary.
    pub seconds: Option<i64>,
    /// For a salary, the month's norm it is a share of.
    pub of_seconds: Option<i64>,
    /// For a day rate, how many days it came to.
    pub share: Option<String>,
    pub rate: String,
    pub multiplier: String,
    pub amount: String,
}

/// Every counted entry of piecework of one unit at one rate, added up.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct PieceLine {
    pub unit: String,
    pub quantity: String,
    /// Absent, with the currency and the amount, when no rate for the unit was
    /// in force.
    pub rate: Option<String>,
    pub currency: Option<String>,
    pub amount: Option<String>,
}

/// What sets one line of a month apart from another, in the order the lines
/// are read: by currency, what is owed for ordinary time before what came on
/// top of it.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct BasisKey<'a> {
    currency: &'a str,
    overtime: bool,
    rate: Decimal,
    multiplier: Decimal,
    of_seconds: Option<i64>,
}

/// Pieces of one unit at one rate, or at none.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct PieceKey<'a> {
    unit: &'a str,
    rate: Option<(&'a str, Decimal)>,
}

#[derive(Default)]
struct Running {
    days: i64,
    seconds: Option<i64>,
    share: Option<Decimal>,
    amount: Decimal,
}

/// The basis of a month as lines somebody can check by hand.
fn basis_lines(figures: &Figures, currencies: &Currencies) -> Vec<BasisLine> {
    let mut lines: BTreeMap<BasisKey<'_>, (LineKind, Running)> = BTreeMap::new();
    for day in &figures.days {
        let Some(terms) = &day.terms else { continue };
        for line in &day.lines {
            let key = BasisKey {
                currency: terms.currency.as_str(),
                overtime: line.kind.is_overtime(),
                rate: line.rate,
                multiplier: line.multiplier,
                of_seconds: line.of_seconds,
            };
            let (_, running) = lines.entry(key).or_insert_with(|| (line.kind, Running::default()));
            running.days += 1;
            running.amount += line.amount;
            if let Some(seconds) = line.seconds {
                *running.seconds.get_or_insert_default() += seconds;
            }
            if let Some(share) = line.share {
                *running.share.get_or_insert_default() += share;
            }
        }
    }
    lines
        .into_iter()
        .map(|(key, (kind, running))| BasisLine {
            kind,
            currency: key.currency.to_string(),
            days: running.days,
            seconds: running.seconds,
            of_seconds: key.of_seconds,
            share: running.share.map(|share| share.normalize().to_string()),
            rate: currencies.written(key.rate, key.currency),
            multiplier: key.multiplier.normalize().to_string(),
            amount: currencies.written(running.amount, key.currency),
        })
        .collect()
}

fn piece_lines(figures: &Figures, currencies: &Currencies) -> Vec<PieceLine> {
    let mut lines: BTreeMap<PieceKey<'_>, (Decimal, Decimal)> = BTreeMap::new();
    for piece in &figures.pieces {
        let rate = piece.rate.as_ref().map(|rate| (rate.currency.as_str(), rate.rate));
        let (quantity, amount) = lines
            .entry(PieceKey {
                unit: piece.unit.as_str(),
                rate,
            })
            .or_default();
        *quantity += piece.quantity;
        *amount += piece.amount.unwrap_or_default();
    }
    lines
        .into_iter()
        .map(|(PieceKey { unit, rate }, (quantity, amount))| PieceLine {
            unit: unit.to_string(),
            quantity: quantity.normalize().to_string(),
            rate: rate.map(|(currency, rate)| currencies.written(rate, currency)),
            currency: rate.map(|(currency, _)| currency.to_string()),
            amount: rate.map(|(currency, _)| currencies.written(amount, currency)),
        })
        .collect()
}

/// A month of a person's own pay.
#[derive(Debug, Serialize)]
pub struct Earnings {
    /// `YYYY-MM`.
    pub month: String,
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// Today by the server's date, which `earned` is up to.
    pub as_of: NaiveDate,
    /// Whether every date of the month is in a closed pay period: then these
    /// are the figures it was closed with, and they are final.
    pub closed: bool,
    pub closed_periods: Vec<ClosedPeriod>,
    /// What the month has come to.
    pub earned: Sum,
    /// How the basis of it was made.
    pub basis: Vec<BasisLine>,
    pub pieces: Vec<PieceLine>,
    /// Each bonus and deduction, with the reason given.
    pub adjustments: Vec<AdjustmentView>,
    /// What the month would come to; absent for a month that is over or has
    /// not begun, and when no terms are in force on the days left.
    pub forecast: Option<Forecast>,
}

/// What the running month would come to if the rest of it went as the last
/// four weeks did.
#[derive(Debug, Serialize)]
pub struct Forecast {
    /// The whole month: what is earned already and what would be.
    #[serde(flatten)]
    pub sum: Sum,
    /// Hours worked over hours owed: `"1"` is exactly the norm.
    pub pace: String,
    /// How many days owed the pace was measured over; `0` when there were too
    /// few, and the norm was taken for the pace.
    pub pace_days: i64,
    /// How many days still owed were worked out at that pace.
    pub days_left: i64,
}

/// Whether every date of `range` is inside a closed period.
fn all_closed(range: &Range, closed: &[ClosedPeriod]) -> bool {
    let mut next = range.from;
    for period in closed {
        if period.starts_on > next {
            return false;
        }
        match period.ends_on.succ_opt() {
            Some(after) => next = next.max(after),
            None => return true,
        }
    }
    next > range.to
}

fn month_of(date: NaiveDate) -> String {
    date.format("%Y-%m").to_string()
}

async fn take_home_percent(pool: &PgPool, user_id: Uuid) -> Result<Option<Decimal>, ApiError> {
    Ok(sqlx::query_scalar("SELECT take_home_percent FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_one(pool)
        .await?)
}

/// One person's month.
async fn month_for(pool: &PgPool, user_id: Uuid, range: Range) -> Result<Earnings, ApiError> {
    let today = Norm::today(pool).await?;
    let money = Money::load(pool, range.to).await?;
    let percent = take_home_percent(pool, user_id).await?;
    let (figures, closed_periods) = accrual::figures_for(pool, user_id, &range, &money.currencies).await?;

    let foreseen = if (range.from..=range.to).contains(&today) {
        let since: Option<NaiveDate> = sqlx::query_scalar("SELECT min(date) FROM workdays WHERE user_id = $1")
            .bind(user_id)
            .fetch_one(pool)
            .await?;
        let read = Range {
            from: range.from.min(today - Days::new(PACE_DAYS)),
            to: range.to,
        };
        let ledger = Ledger::load(pool, user_id, &read).await?;
        foresee(&ledger, since, &figures, &range, today, &money.currencies)
    } else {
        None
    };

    Ok(Earnings {
        month: month_of(range.from),
        from: range.from,
        to: range.to,
        as_of: today,
        closed: all_closed(&range, &closed_periods),
        closed_periods,
        earned: Sum::of(&figures, &money, percent),
        basis: basis_lines(&figures, &money.currencies),
        pieces: piece_lines(&figures, &money.currencies),
        adjustments: figures.adjustments.iter().map(|entry| AdjustmentView::of(entry, &money.currencies)).collect(),
        forecast: foreseen.map(|foreseen| Forecast {
            sum: Sum::of(&foreseen.figures, &money, percent),
            pace: foreseen.pace.share.normalize().to_string(),
            pace_days: foreseen.pace.measured_days,
            days_left: foreseen.days,
        }),
    })
}

/// The month to answer for; the running one when it is not said.
#[derive(Debug, Deserialize)]
pub struct MonthQuery {
    pub month: Option<String>,
}

/// The person's own pay for a month.
pub async fn mine(State(state): State<AppState>, user: CurrentUser, Query(query): Query<MonthQuery>) -> Result<impl IntoResponse, ApiError> {
    let (from, to) = match query.month {
        Some(month) => month_bounds(&month)?,
        None => {
            let today = Norm::today(&state.pool).await?;
            (first_of_month(today), last_of_month(today))
        }
    };
    Ok(Json(month_for(&state.pool, user.user_id, Range { from, to }).await?))
}

/// The last month of the list; the running one when it is not said.
#[derive(Debug, Deserialize)]
pub struct MonthsQuery {
    pub to: Option<String>,
}

/// Month by month.
#[derive(Debug, Serialize)]
pub struct MonthsView {
    /// Oldest first, whether or not anything was earned in them.
    pub months: Vec<MonthView>,
}

#[derive(Debug, Serialize)]
pub struct MonthView {
    /// `YYYY-MM`.
    pub month: String,
    pub closed: bool,
    #[serde(flatten)]
    pub sum: Sum,
}

/// The person's own pay over twelve months.
pub async fn my_months(State(state): State<AppState>, user: CurrentUser, Query(query): Query<MonthsQuery>) -> Result<impl IntoResponse, ApiError> {
    let to = match query.to {
        Some(month) => month_bounds(&month)?.1,
        None => last_of_month(Norm::today(&state.pool).await?),
    };
    let first = first_of_month(to)
        .checked_sub_months(Months::new(MONTHS_LISTED - 1))
        .ok_or_else(|| ApiError::bad_request("`to` is too far back"))?;
    let range = Range { from: first, to };

    let money = Money::load(&state.pool, to).await?;
    let percent = take_home_percent(&state.pool, user.user_id).await?;
    let (figures, closed) = accrual::figures_for(&state.pool, user.user_id, &range, &money.currencies).await?;
    let months = (0..MONTHS_LISTED)
        .map(|after| {
            let from = first + Months::new(after);
            let month = Range { from, to: last_of_month(from) };
            MonthView {
                month: month_of(from),
                closed: all_closed(&month, &closed),
                sum: Sum::of(&figures.within(month.from, month.to), &money, percent),
            }
        })
        .collect();
    Ok(Json(MonthsView { months }))
}

/// The share that reaches the person.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewTakeHome {
    /// A percent as a decimal string, or null for none. Required, so that an
    /// empty body is not a way to lose it.
    #[serde(deserialize_with = "Option::deserialize")]
    pub percent: Option<String>,
}

fn parse_percent(text: &str) -> Result<Decimal, ApiError> {
    let percent = Decimal::from_str_exact(text.trim())
        .map_err(|_| ApiError::bad_request(format!("percent must be a decimal number written as a string, like \"87\" - not {text:?}")))?
        .normalize();
    if percent <= Decimal::ZERO || percent > Decimal::ONE_HUNDRED {
        return Err(ApiError::bad_request(
            "percent is more than 0 and at most 100: the share of your pay that reaches you",
        ));
    }
    if percent.scale() > 2 {
        return Err(ApiError::bad_request("percent has at most two decimal places"));
    }
    Ok(percent)
}

/// Writes the share down, for the person themselves and for the demo's.
///
/// One function because a connection keeps a prepared statement by its text,
/// and with it the types it was first sent with. The demo wrote the same text
/// with an integer in it, and from then on that connection refused a decimal.
pub(crate) async fn set_take_home_percent(pool: &PgPool, user_id: Uuid, percent: Option<Decimal>) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE users SET take_home_percent = $2 WHERE id = $1")
        .bind(user_id)
        .bind(percent)
        .execute(pool)
        .await?;
    Ok(())
}

/// Sets what share of their pay reaches the person, or unsets it.
///
/// Theirs alone: nobody else's screen or API answers it, whoever keeps the pay
/// included, and it is not in the audit log - it changes nothing about anybody.
pub async fn put_take_home(State(state): State<AppState>, user: CurrentUser, Json(input): Json<NewTakeHome>) -> Result<impl IntoResponse, ApiError> {
    let percent = input.percent.as_deref().map(parse_percent).transpose()?;
    set_take_home_percent(&state.pool, user.user_id, percent).await?;
    Ok(Json(serde_json::json!({ "percent": percent.map(|percent| percent.to_string()) })))
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};

    use super::*;
    use crate::{
        calendar::Calendar,
        pay::{
            adjustment::{Counted, Kind},
            overtime::Overtime,
            terms::{Basis, Version},
        },
    };

    fn date(text: &str) -> NaiveDate {
        text.parse().expect("a calendar date")
    }

    fn decimal(text: &str) -> Decimal {
        text.parse().expect("a decimal")
    }

    fn version(basis: Basis, rate: &str) -> Version {
        Version {
            id: 1,
            user_id: Uuid::nil(),
            effective_from: date("2026-01-01"),
            basis,
            rate: decimal(rate),
            currency: "EUR".to_string(),
            note: None,
            recorded_by: Uuid::nil(),
            recorded_by_name: "books".to_string(),
            recorded_at: DateTime::<Utc>::UNIX_EPOCH,
            overtime: Overtime::default(),
        }
    }

    /// Eight hours owed from Monday to Friday, and `hours` worked on each day
    /// owed from `from` to `to`.
    fn ledger(basis: Basis, rate: &str, from: &str, to: &str, hours: i64) -> Ledger {
        let mut ledger = Ledger {
            days: Vec::new(),
            calendar: Calendar::empty(),
            norm: Norm::constant(Decimal::from(8), Decimal::ONE),
            versions: vec![version(basis, rate)],
        };
        for date in date(from).iter_days().take_while(|day| *day <= date(to)) {
            if ledger.norm.seconds_on(&ledger.calendar, date) > 0 {
                ledger.days.push(Worked {
                    date,
                    kind: WorkdayKind::Work,
                    worked_seconds: Some(hours * 3600),
                });
            }
        }
        ledger
    }

    fn december() -> Range {
        Range {
            from: date("2026-12-01"),
            to: date("2026-12-31"),
        }
    }

    /// The forecast of December 2026 - twenty-three days owed - on `today`.
    fn forecast(ledger: &Ledger, today: &str) -> Option<Foreseen> {
        let known = Currencies::default();
        let earned = Figures {
            days: ledger.accrue(&ledger.days, &december(), &known),
            ..Figures::default()
        };
        foresee(ledger, ledger.days.first().map(|day| day.date), &earned, &december(), date(today), &known)
    }

    fn amount(foreseen: &Foreseen) -> String {
        foreseen.figures.totals(&Currencies::default()).0[0].amount.clone()
    }

    #[test]
    fn a_month_worked_at_the_norm_comes_to_the_whole_salary() {
        let worked = ledger(Basis::Monthly, "4000", "2026-11-02", "2026-12-15", 8);
        let foreseen = forecast(&worked, "2026-12-16").unwrap();
        assert_eq!(foreseen.pace.share, Decimal::ONE);
        assert_eq!(foreseen.days, 12);
        assert_eq!(amount(&foreseen), "4000.00", "to the cent, as the month itself would");
    }

    #[test]
    fn the_rest_goes_at_the_pace_of_the_last_four_weeks() {
        // Six hours of eight a day, at 10 an hour: 23 days of 6 hours.
        let worked = ledger(Basis::Hourly, "10", "2026-11-02", "2026-12-15", 6);
        let foreseen = forecast(&worked, "2026-12-16").unwrap();
        assert_eq!(foreseen.pace.share, decimal("0.75"));
        assert_eq!(foreseen.pace.measured_days, 20);
        assert_eq!(amount(&foreseen), "1380.00");
    }

    #[test]
    fn leave_lowers_no_pace_and_a_day_missed_does() {
        let mut worked = ledger(Basis::Hourly, "10", "2026-11-02", "2026-12-15", 8);
        for day in worked.days.iter_mut().filter(|day| day.date >= date("2026-12-07")) {
            day.kind = WorkdayKind::Vacation;
            day.worked_seconds = Some(0);
        }
        assert_eq!(forecast(&worked, "2026-12-16").unwrap().pace.share, Decimal::ONE, "leave owes nothing");

        let mut missed = ledger(Basis::Hourly, "10", "2026-11-02", "2026-12-15", 8);
        missed.days.retain(|day| day.date != date("2026-12-07"));
        assert_eq!(forecast(&missed, "2026-12-16").unwrap().pace.share, decimal("0.95"));
    }

    #[test]
    fn too_few_days_have_no_pace() {
        let new = ledger(Basis::Hourly, "10", "2026-12-14", "2026-12-15", 2);
        let foreseen = forecast(&new, "2026-12-16").unwrap();
        assert_eq!(
            foreseen.pace,
            Pace {
                share: Decimal::ONE,
                measured_days: 0
            },
            "two short days are not a habit"
        );
    }

    #[test]
    fn today_counts_once() {
        // Ended: what it was. Still open, or not begun: what the pace says.
        let mut worked = ledger(Basis::Hourly, "10", "2026-11-02", "2026-12-16", 8);
        worked.days.last_mut().unwrap().worked_seconds = Some(4 * 3600);
        let ended = forecast(&worked, "2026-12-16").unwrap();
        assert_eq!((ended.days, amount(&ended).as_str()), (11, "1800.00"));

        worked.days.last_mut().unwrap().worked_seconds = None;
        let open = forecast(&worked, "2026-12-16").unwrap();
        assert_eq!((open.days, amount(&open).as_str()), (12, "1840.00"));
    }

    #[test]
    fn leave_entered_ahead_is_not_worked() {
        let mut worked = ledger(Basis::Monthly, "2300", "2026-11-02", "2026-12-15", 8);
        worked.days.push(Worked {
            date: date("2026-12-24"),
            kind: WorkdayKind::Vacation,
            worked_seconds: Some(0),
        });
        let foreseen = forecast(&worked, "2026-12-16").unwrap();
        assert_eq!(foreseen.days, 11);
        assert_eq!(amount(&foreseen), "2200.00");
    }

    #[test]
    fn there_is_no_forecast_of_a_month_over_or_of_days_nobody_priced() {
        let worked = ledger(Basis::Hourly, "10", "2026-11-02", "2026-12-15", 8);
        assert!(forecast(&worked, "2027-01-02").is_none());
        let unpriced = Ledger {
            versions: Vec::new(),
            ..worked
        };
        assert!(forecast(&unpriced, "2026-12-16").is_none());
    }

    #[test]
    fn a_month_is_told_as_so_many_hours_at_such_a_rate() {
        let known = Currencies::default();
        let mut worked = ledger(Basis::Hourly, "10", "2026-12-01", "2026-12-04", 8);
        worked.versions.push(Version {
            id: 2,
            effective_from: date("2026-12-03"),
            rate: decimal("12"),
            ..version(Basis::Hourly, "12")
        });
        let mut figures = Figures {
            days: worked.accrue(&worked.days, &december(), &known),
            ..Figures::default()
        };
        figures.adjustments.push(Counted {
            id: 1,
            date: date("2026-12-04"),
            kind: Kind::Deduction,
            amount: decimal("52"),
            currency: "EUR".to_string(),
            note: "Advance".to_string(),
        });

        let lines = basis_lines(&figures, &known);
        let told: Vec<(Option<i64>, &str, &str)> = lines
            .iter()
            .map(|line| (line.seconds.map(|seconds| seconds / 3600), line.rate.as_str(), line.amount.as_str()))
            .collect();
        assert_eq!(told, [(Some(16), "10.00", "160.00"), (Some(16), "12.00", "192.00")]);

        let sum = Sum::of(&figures, &Money::default(), Some(decimal("87")));
        assert_eq!(sum.totals[0].amount, "300.00");
        assert_eq!(sum.totals[0].basis_amount, "352.00");
        assert_eq!(sum.take_home.unwrap().totals[0].amount, "261.00", "of what is left after the deduction");
    }

    #[test]
    fn a_month_is_closed_when_all_of_it_is() {
        let period = |from: &str, to: &str| ClosedPeriod {
            id: 1,
            starts_on: date(from),
            ends_on: date(to),
            closed_at: DateTime::<Utc>::UNIX_EPOCH,
        };
        assert!(!all_closed(&december(), &[]));
        assert!(!all_closed(&december(), &[period("2026-12-01", "2026-12-15")]), "half of it");
        assert!(all_closed(
            &december(),
            &[period("2026-12-01", "2026-12-15"), period("2026-12-16", "2026-12-31")]
        ));
        assert!(all_closed(&december(), &[period("2026-11-23", "2027-01-03")]), "a period need not be a month");
        assert!(!all_closed(&december(), &[period("2026-12-02", "2026-12-31")]));
    }

    #[test]
    fn a_share_is_a_percent_of_the_pay() {
        assert_eq!(parse_percent(" 87.50 ").unwrap(), decimal("87.5"));
        assert_eq!(parse_percent("100").unwrap(), Decimal::ONE_HUNDRED);
        for text in ["0", "-5", "101", "87.555", "most of it", ""] {
            assert!(parse_percent(text).is_err(), "{text:?}");
        }
    }
}
