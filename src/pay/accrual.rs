//! Accruals: what the hours earned under the terms in force (ADR 0028).
//!
//! `GET /api/v1/me/accruals` for the person, and
//! `GET /api/v1/users/{id}/accruals` for whoever holds the finance privilege
//! (ADR 0033).
//!
//! An accrual is derived, never stored, like the norm it reads: a function of
//! the days worked, the norm each date owed and the version of the terms in
//! force on it ([`super::terms::in_force`]). Until a pay period is closed,
//! a late upload or a back-dated version simply changes the answer.
//!
//! Three properties hold the arithmetic, and the tests hold them:
//!
//! * **A date earns the same whichever range asks.** The weekly threshold
//!   needs the earlier days of its week, so a range is read out to whole
//!   Monday-to-Sunday weeks and cut back afterwards; and every line is rounded
//!   to the currency's minor unit on its own, so the days of a month add up to
//!   the month, and the months to the year, to the cent.
//! * **No hour is paid twice for being over.** Where several rules reach one
//!   hour - a long Saturday - it takes the largest multiplier, never their
//!   product; and an hour a daily step or a rest day already paid more for is
//!   not counted again towards the weekly threshold.
//! * **Every line can be checked by hand.** A line is units times a rate times
//!   a multiplier, all three written on it, and its amount is that product
//!   rounded once.
//!
//! A salary is priced date by date like the rest (ADR 0031): each date earns
//! the share of its month that its covered norm is, and the month's amounts
//! are rounded as a running total, so a month worked in full comes to exactly
//! the salary and the dates still add up to the month.
//!
//! What this does not accrue is said, not drawn as zero: a day still open, a
//! date with no terms, a day of leave.
//!
//! Bonuses and deductions are a layer like piecework (ADR 0032), each entry
//! its own amount. And once a pay period is closed, its dates are no longer
//! derived: every reader of the money answers them from the figures frozen at
//! the close ([`super::period`]), so a late day or a back-dated version cannot
//! move money already closed.

use axum::{
    Json,
    extract::{Path, Query, State},
    response::IntoResponse,
};
use std::collections::HashMap;

use chrono::{Datelike, Duration, NaiveDate};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use super::{
    adjustment::{self, Counted},
    currency::Currencies,
    overtime::{Ladder, Overtime},
    period,
    piece::{self, PieceStatus, PieceView, Priced},
    rates::{InBase, Money},
    terms::{self, Basis, RATE_SCALE, Version, in_force},
};
use crate::{
    app::AppState,
    audit,
    calendar::{Calendar, Norm, WorkdayKind},
    error::ApiError,
    login::CurrentUser,
    me::{Range, validate_range},
};

const SECONDS_PER_HOUR: i64 = 3600;

/// A day as the accrual reads it: the date, its kind, and the figure the
/// rest of the server reads for it (`workday_figures`, ADR 0023).
#[derive(Debug, Clone, Copy)]
pub struct Worked {
    pub date: NaiveDate,
    pub kind: WorkdayKind,
    /// `None` while the day is open: it has no total yet, and so earns
    /// nothing yet.
    pub worked_seconds: Option<i64>,
}

/// Which rule made an hour pay more than an ordinary one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    Daily,
    Weekly,
    RestDay,
}

/// A stretch of a day's worked time paying one multiplier, in the order the
/// day was worked: ordinary first, then whatever came past a threshold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stretch {
    seconds: i64,
    multiplier: Decimal,
    /// `None` for ordinary time.
    rule: Option<Rule>,
}

/// What a line is a line of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineKind {
    /// Hours at the hourly rate.
    Hours,
    /// The share of a day the day rate pays.
    Day,
    /// Hours past a threshold, at the multiplier.
    Overtime,
    /// Hours past a threshold that the day rate or the salary already pays
    /// for, earning only what the multiplier adds to them.
    OvertimePremium,
    /// The share of a month's salary a date earns: the seconds of the date's
    /// norm covered, over the month's norm.
    Salary,
}

impl LineKind {
    /// Whether the line is for time past a threshold.
    pub fn is_overtime(self) -> bool {
        matches!(self, LineKind::Overtime | LineKind::OvertimePremium)
    }
}

/// One line of a day's accrual: units, times a rate, times a multiplier.
///
/// Serialized only to be frozen with a closed period, every amount as an
/// exact decimal string.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub kind: LineKind,
    pub rule: Option<Rule>,
    /// Seconds, for a line of hours or of a salary; `None` for a share of a
    /// day.
    pub seconds: Option<i64>,
    /// For a salary line, the seconds of the month's norm the salary pays
    /// for: the line is `seconds / of_seconds` of the month.
    pub of_seconds: Option<i64>,
    /// The share of a day, to four places; `None` for a line of hours.
    #[serde(with = "rust_decimal::serde::str_option")]
    pub share: Option<Decimal>,
    /// Per hour for a line of hours - for a day rate or a salary, the hourly
    /// equivalent of the day or the month, to four places - per day for the
    /// share of a day, and per month for a salary line.
    #[serde(with = "rust_decimal::serde::str")]
    pub rate: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub multiplier: Decimal,
    /// The product, rounded to the currency's minor unit - for a salary line,
    /// the month so far rounded less the month before the date rounded, which
    /// differs from the line's own product by at most one minor unit.
    #[serde(with = "rust_decimal::serde::str")]
    pub amount: Decimal,
}

/// Where a date stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Priced: the lines say how.
    Accrued,
    /// The day has not ended, so it has no total to price.
    Open,
    /// Leave or illness with nothing worked. The tracker accrues no holiday or
    /// sick pay: the law computes those otherwise, and that is bookkeeping.
    Away,
    /// Worked, but no terms were in force - which is not a rate of zero.
    NoTerms,
}

/// One date's accrual.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayAccrual {
    pub date: NaiveDate,
    pub kind: WorkdayKind,
    /// A date the calendar asks nothing of: a weekend not moved into the week,
    /// a holiday.
    pub rest_day: bool,
    pub worked_seconds: Option<i64>,
    /// What the date owed, as the norm module says it: zero on a rest day, on
    /// a day of leave, and on a date the person was not employed.
    pub norm_seconds: i64,
    pub status: Status,
    /// The version in force on the date, when there is one.
    pub terms: Option<TermsRef>,
    pub lines: Vec<Line>,
    /// The sum of the lines, in the version's currency; `None` unless accrued.
    #[serde(with = "rust_decimal::serde::str_option")]
    pub amount: Option<Decimal>,
}

/// Which version priced a date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermsRef {
    pub id: i64,
    pub basis: Basis,
    pub currency: String,
}

/// The rest of what an accrual reads.
///
/// The calendar must hold every month the days touch, whole: a salary is a
/// share of its month's norm.
pub struct Inputs<'a> {
    pub calendar: &'a Calendar,
    pub norm: &'a Norm,
    pub versions: &'a [Version],
    /// How many places each currency is rounded to.
    pub currencies: &'a Currencies,
}

/// The Monday of a date's week. Weeks run Monday to Sunday here, as they do
/// on every screen of this server.
pub fn monday_of(date: NaiveDate) -> NaiveDate {
    date - Duration::days(i64::from(date.weekday().num_days_from_monday()))
}

/// The first day of a date's month.
pub fn first_of_month(date: NaiveDate) -> NaiveDate {
    date.with_day(1).expect("every month has a first day")
}

/// The last day of a date's month.
pub fn last_of_month(date: NaiveDate) -> NaiveDate {
    let first = first_of_month(date);
    let next = if first.month() == 12 {
        NaiveDate::from_ymd_opt(first.year() + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(first.year(), first.month() + 1, 1)
    };
    next.and_then(|next| next.pred_opt()).unwrap_or(NaiveDate::MAX)
}

/// A salary's month so far: the exact amount its dates earned, and what that
/// came to rounded. Keyed by the month and the version, so a raise in the
/// middle of a month rounds each part on its own.
type Running = HashMap<(i32, u32, i64), (Decimal, Decimal)>;

/// Accrues every day given.
///
/// `days` are one person's, and must hold every stored day of each week they
/// touch - a weekly threshold reads the days before the one it prices - and
/// of each month they touch from its first day - a salary's running total
/// reads the dates before the one it prices. The handler reads whole weeks
/// from the first of the month and keeps the dates it was asked for.
pub fn accrue(inputs: &Inputs, days: &[Worked]) -> Vec<DayAccrual> {
    let mut days: Vec<Worked> = days.to_vec();
    days.sort_by_key(|day| day.date);

    let mut running = Running::new();
    let mut accrued = Vec::with_capacity(days.len());
    for week in days.chunk_by(|a, b| monday_of(a.date) == monday_of(b.date)) {
        let monday = monday_of(week[0].date);
        let sunday = monday + Duration::days(6);
        let away: Vec<NaiveDate> = week.iter().filter(|day| !day.kind.owes_the_norm()).map(|day| day.date).collect();
        let week_norm = inputs.norm.for_range(inputs.calendar, monday, sunday, &away);

        // Ordinary seconds worked earlier in the week: what a weekly threshold
        // is measured against. Every day's ordinary time counts, priced or not
        // - hours are hours, whatever terms they fell under.
        let mut ordinary_before = 0;
        for day in week {
            let (accrual, ordinary) = accrue_day(inputs, day, week_norm, ordinary_before, &mut running);
            ordinary_before += ordinary;
            accrued.push(accrual);
        }
    }
    accrued
}

/// One date, given the week so far. Answers the accrual and the ordinary
/// seconds the date adds to its week.
fn accrue_day(inputs: &Inputs, day: &Worked, week_norm: i64, ordinary_before: i64, running: &mut Running) -> (DayAccrual, i64) {
    let standard_hours = inputs.norm.standard_hours;
    let work_rate = inputs.norm.share_on(day.date);
    let rest_day = inputs.calendar.hours_on(day.date, standard_hours) == Decimal::ZERO;
    let norm_seconds = if day.kind.owes_the_norm() {
        inputs.calendar.norm_seconds(day.date, standard_hours, work_rate)
    } else {
        0
    };
    let version = in_force(inputs.versions, day.date);
    let overtime = version.map(|version| version.overtime).unwrap_or_default();

    let mut accrual = DayAccrual {
        date: day.date,
        kind: day.kind,
        rest_day,
        worked_seconds: day.worked_seconds,
        norm_seconds,
        status: Status::Accrued,
        terms: version.map(|version| TermsRef {
            id: version.id,
            basis: version.basis,
            currency: version.currency.clone(),
        }),
        lines: Vec::new(),
        amount: None,
    };

    let Some(worked) = day.worked_seconds else {
        accrual.status = Status::Open;
        return (accrual, 0);
    };
    let worked = worked.max(0);

    let mut stretches = daily_stretches(worked, norm_seconds, rest_day, &overtime);
    let ordinary = weekly_stretches(&mut stretches, ordinary_before, week_norm, overtime.weekly.as_ref());

    accrual.status = match version {
        _ if worked == 0 && !day.kind.owes_the_norm() => Status::Away,
        None => Status::NoTerms,
        Some(_) => Status::Accrued,
    };
    if let (Status::Accrued, Some(version)) = (accrual.status, version) {
        let minor = inputs.currencies.places(&version.currency);
        accrual.lines = match version.basis {
            Basis::Hourly => hourly_lines(&stretches, version.rate, minor),
            Basis::Daily => {
                let day_seconds = day_seconds(norm_seconds, standard_hours, work_rate);
                daily_lines(&stretches, worked, day_seconds, version.rate, minor)
            }
            Basis::Monthly => {
                let (first, last) = (first_of_month(day.date), last_of_month(day.date));
                let month = Month {
                    seconds: inputs.calendar.norm_seconds_over(first, last, standard_hours, work_rate),
                    installation_seconds: inputs.calendar.norm_seconds_over(first, last, standard_hours, Decimal::ONE),
                };
                let so_far = running.entry((day.date.year(), day.date.month(), version.id)).or_default();
                salary_lines(&stretches, worked, norm_seconds, month, version.rate, minor, so_far)
            }
        };
        accrual.amount = Some(accrual.lines.iter().map(|line| line.amount).sum());
    }
    (accrual, ordinary)
}

/// Splits a day's worked time by the daily rule and the rest-day rule.
///
/// Ordinary time first, then each step of the daily ladder; on a rest day
/// every stretch pays the larger of its own multiplier and the rest day's.
fn daily_stretches(worked: i64, norm_seconds: i64, rest_day: bool, overtime: &Overtime) -> Vec<Stretch> {
    let mut stretches = Vec::new();
    let mut cuts: Vec<(i64, Decimal, Option<Rule>)> = vec![(0, Decimal::ONE, None)];
    if let Some(ladder) = &overtime.daily {
        for (start, multiplier) in ladder.steps(norm_seconds) {
            cuts.push((start, multiplier, Some(Rule::Daily)));
        }
    }
    for (index, (start, multiplier, rule)) in cuts.iter().enumerate() {
        let end = cuts.get(index + 1).map_or(worked, |next| next.0.min(worked));
        let start = (*start).min(worked);
        if end > start {
            stretches.push(Stretch {
                seconds: end - start,
                multiplier: *multiplier,
                rule: *rule,
            });
        }
    }

    if rest_day && let Some(rest) = overtime.rest_days {
        for stretch in &mut stretches {
            if rest >= stretch.multiplier {
                stretch.multiplier = rest;
                stretch.rule = Some(Rule::RestDay);
            }
        }
    }
    merge(stretches)
}

/// Moves the part of a day's ordinary time past the weekly threshold onto the
/// weekly ladder, and answers the day's ordinary seconds - what it adds to
/// the week, whether or not this version has a weekly rule.
///
/// Only ordinary time counts towards the week: an hour a daily step or a rest
/// day already paid more for is not paid again for being in a long week.
fn weekly_stretches(stretches: &mut Vec<Stretch>, before: i64, week_norm: i64, ladder: Option<&Ladder>) -> i64 {
    let ordinary: i64 = stretches.iter().filter(|stretch| stretch.rule.is_none()).map(|stretch| stretch.seconds).sum();
    let Some(ladder) = ladder else { return ordinary };
    if ordinary == 0 {
        return ordinary;
    }

    // The ordinary stretch is the first, and only, one: daily steps come
    // after it and a rest day leaves none.
    let position = stretches
        .iter()
        .position(|stretch| stretch.rule.is_none())
        .expect("ordinary time was counted above");
    let (start, end) = (before, before + ordinary);
    let mut cuts: Vec<(i64, Decimal, Option<Rule>)> = vec![(i64::MIN, Decimal::ONE, None)];
    for (at, multiplier) in ladder.steps(week_norm) {
        cuts.push((at, multiplier, Some(Rule::Weekly)));
    }
    let mut pieces = Vec::new();
    for (index, (at, multiplier, rule)) in cuts.iter().enumerate() {
        let next = cuts.get(index + 1).map_or(i64::MAX, |next| next.0);
        let (from, to) = (start.max(*at), end.min(next));
        if to > from {
            pieces.push(Stretch {
                seconds: to - from,
                multiplier: *multiplier,
                rule: *rule,
            });
        }
    }
    let mut rebuilt = stretches[..position].to_vec();
    rebuilt.extend(pieces);
    rebuilt.extend_from_slice(&stretches[position + 1..]);
    *stretches = merge(rebuilt);
    ordinary
}

/// Joins neighbouring stretches that pay the same for the same reason.
fn merge(stretches: Vec<Stretch>) -> Vec<Stretch> {
    let mut merged: Vec<Stretch> = Vec::with_capacity(stretches.len());
    for stretch in stretches {
        match merged.last_mut() {
            Some(last) if last.multiplier == stretch.multiplier && last.rule == stretch.rule => last.seconds += stretch.seconds,
            _ => merged.push(stretch),
        }
    }
    merged
}

/// How long the day a day rate pays for is, in seconds.
///
/// The date's norm where it owes one. A rest day or a day of leave owes
/// nothing, and a share of nothing is undefined, so there it is the person's
/// own full day; and for somebody whose share of a full day is zero, the
/// installation's full day - the one figure that is never zero.
fn day_seconds(norm_seconds: i64, standard_hours: Decimal, work_rate: Decimal) -> i64 {
    if norm_seconds > 0 {
        return norm_seconds;
    }
    let own = super::overtime::hours_to_seconds(standard_hours * work_rate);
    if own > 0 { own } else { super::overtime::hours_to_seconds(standard_hours) }
}

/// Rounds an amount once, the way a person checking it with a calculator
/// does: half a cent and up goes up.
fn round(amount: Decimal, minor: u32) -> Decimal {
    amount.round_dp_with_strategy(minor, RoundingStrategy::MidpointAwayFromZero)
}

/// `seconds` at `rate` an hour times `multiplier`, rounded.
fn hours_amount(seconds: i64, rate: Decimal, multiplier: Decimal, minor: u32) -> Decimal {
    round(Decimal::from(seconds) * rate * multiplier / Decimal::from(SECONDS_PER_HOUR), minor)
}

fn hourly_lines(stretches: &[Stretch], rate: Decimal, minor: u32) -> Vec<Line> {
    stretches
        .iter()
        .map(|stretch| Line {
            kind: if stretch.rule.is_some() { LineKind::Overtime } else { LineKind::Hours },
            rule: stretch.rule,
            seconds: Some(stretch.seconds),
            of_seconds: None,
            share: None,
            rate,
            multiplier: stretch.multiplier,
            amount: hours_amount(stretch.seconds, rate, stretch.multiplier, minor),
        })
        .collect()
}

/// A day rate: the share of the day worked, at most the whole day, and the
/// hours past a threshold on top at the day's hourly equivalent.
///
/// The day pays for its first `day_seconds` of work. An overtime hour inside
/// them is already paid once by the day, so it earns only what its multiplier
/// adds; one past them earns the whole multiplier. Ordinary time past the day
/// earns nothing more - that is what a day rate is.
fn daily_lines(stretches: &[Stretch], worked: i64, day_seconds: i64, rate: Decimal, minor: u32) -> Vec<Line> {
    let mut lines = Vec::new();
    let covered = worked.min(day_seconds);
    if covered > 0 {
        let share = (Decimal::from(covered) / Decimal::from(day_seconds)).round_dp(4).normalize();
        lines.push(Line {
            kind: LineKind::Day,
            rule: None,
            seconds: None,
            of_seconds: None,
            share: Some(share),
            rate,
            multiplier: Decimal::ONE,
            amount: round(share * rate, minor),
        });
    }

    let hourly = hourly_equivalent(rate, day_seconds);
    lines.extend(overtime_lines(stretches, covered, hourly, minor));
    lines
}

/// The month a salary is a share of, in seconds of norm.
#[derive(Debug, Clone, Copy)]
struct Month {
    /// The month's norm at the person's share of a full day on the date.
    seconds: i64,
    /// The month's norm at a full day: what the salary's hourly equivalent is
    /// measured against for somebody whose share is zero.
    installation_seconds: i64,
}

/// A salary: the share of the month the date's covered norm is, and the
/// hours past a threshold on top at the month's hourly equivalent.
///
/// A date covers its norm up to what was worked: a short day earns less of
/// the month, and a long one no more of it - the hours past the norm are
/// overtime's to pay, or nobody's, as with a day rate. Each date's month is
/// its own calendar month at the share the person owed on that date, so a
/// month worked in full is the whole salary whatever its number of working
/// days, and a person hired on the 15th earns the part they were there for.
///
/// The salary line is rounded as a running total over the month: the date
/// earns the month so far rounded, less the month before it rounded. So the
/// dates of a month worked in full add up to exactly the salary, which a
/// rounding per date would miss by a few cents in most months.
fn salary_lines(stretches: &[Stretch], worked: i64, norm_seconds: i64, month: Month, rate: Decimal, minor: u32, so_far: &mut (Decimal, Decimal)) -> Vec<Line> {
    let mut lines = Vec::new();
    let covered = if month.seconds > 0 { worked.min(norm_seconds) } else { 0 };
    if covered > 0 {
        let (exact, rounded) = so_far;
        *exact += rate * Decimal::from(covered) / Decimal::from(month.seconds);
        let now = round(*exact, minor);
        let amount = now - *rounded;
        *rounded = now;
        lines.push(Line {
            kind: LineKind::Salary,
            rule: None,
            seconds: Some(covered),
            of_seconds: Some(month.seconds),
            share: None,
            rate,
            multiplier: Decimal::ONE,
            amount,
        });
    }

    let basis = if month.seconds > 0 { month.seconds } else { month.installation_seconds };
    if basis > 0 {
        let hourly = hourly_equivalent(rate, basis);
        lines.extend(overtime_lines(stretches, covered, hourly, minor));
    }
    lines
}

/// What an hour of a rate per `seconds` comes to, to four places: a day rate
/// over its day, a salary over its month.
fn hourly_equivalent(rate: Decimal, seconds: i64) -> Decimal {
    (rate * Decimal::from(SECONDS_PER_HOUR) / Decimal::from(seconds))
        .round_dp(RATE_SCALE)
        .normalize()
}

/// The overtime of a day already paid for its first `covered` seconds, at
/// `hourly` an hour.
///
/// An overtime hour inside the covered time is paid once already, so it earns
/// only what its multiplier adds; one past it earns the whole multiplier.
fn overtime_lines(stretches: &[Stretch], covered: i64, hourly: Decimal, minor: u32) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut at = 0;
    for stretch in stretches {
        let (start, end) = (at, at + stretch.seconds);
        at = end;
        if stretch.rule.is_none() {
            continue;
        }
        let inside = (end.min(covered) - start).max(0);
        let outside = stretch.seconds - inside;
        if inside > 0 {
            let premium = stretch.multiplier - Decimal::ONE;
            lines.push(Line {
                kind: LineKind::OvertimePremium,
                rule: stretch.rule,
                seconds: Some(inside),
                of_seconds: None,
                share: None,
                rate: hourly,
                multiplier: premium,
                amount: hours_amount(inside, hourly, premium, minor),
            });
        }
        if outside > 0 {
            lines.push(Line {
                kind: LineKind::Overtime,
                rule: stretch.rule,
                seconds: Some(outside),
                of_seconds: None,
                share: None,
                rate: hourly,
                multiplier: stretch.multiplier,
                amount: hours_amount(outside, hourly, stretch.multiplier, minor),
            });
        }
    }
    lines
}

// The API ---------------------------------------------------------------------

/// Everything a person's money over a range is made of: the basis date by
/// date, and the layers entry by entry. What a closed period freezes, and
/// what any range's totals are added up from - so a range inside a closed
/// period adds up from its frozen parts exactly as an open one does from its
/// derived ones.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Figures {
    pub days: Vec<DayAccrual>,
    /// Counted entries of piecework, priced.
    pub pieces: Vec<Priced>,
    /// Counted bonuses and deductions.
    pub adjustments: Vec<Counted>,
}

impl Figures {
    /// Whether there is nothing here at all.
    pub fn is_empty(&self) -> bool {
        self.days.is_empty() && self.pieces.is_empty() && self.adjustments.is_empty()
    }

    /// What of these is dated in `from..=to`.
    pub fn within(&self, from: NaiveDate, to: NaiveDate) -> Figures {
        let inside = |date: NaiveDate| date >= from && date <= to;
        Figures {
            days: self.days.iter().filter(|day| inside(day.date)).cloned().collect(),
            pieces: self.pieces.iter().filter(|piece| inside(piece.date)).cloned().collect(),
            adjustments: self.adjustments.iter().filter(|entry| inside(entry.date)).cloned().collect(),
        }
    }

    /// Every amount here with its date and currency, a deduction below zero:
    /// what a conversion reads.
    pub fn dated_amounts(&self) -> Vec<(NaiveDate, &str, Decimal)> {
        let days = self
            .days
            .iter()
            .filter_map(|day| Some((day.date, day.terms.as_ref()?.currency.as_str(), day.amount?)));
        let pieces = self
            .pieces
            .iter()
            .filter_map(|piece| Some((piece.date, piece.rate.as_ref()?.currency.as_str(), piece.amount?)));
        let adjustments = self.adjustments.iter().map(|entry| (entry.date, entry.currency.as_str(), entry.signed()));
        days.chain(pieces).chain(adjustments).collect()
    }

    /// What these come to, currency by currency, and what among them earned
    /// nothing and why.
    pub fn totals(&self, currencies: &Currencies) -> (Vec<Total>, NotAccrued) {
        let mut totals: Vec<(String, Sums)> = Vec::new();
        let mut not_accrued = NotAccrued::default();
        for accrual in &self.days {
            let worked = accrual.worked_seconds.unwrap_or(0);
            match accrual.status {
                Status::Accrued => {
                    let terms = accrual.terms.as_ref().expect("an accrued date has terms");
                    let sums = sums_of(&mut totals, &terms.currency);
                    sums.amount += accrual.amount.unwrap_or_default();
                    sums.worked_seconds += worked;
                    for line in &accrual.lines {
                        if line.kind.is_overtime() {
                            sums.overtime_amount += line.amount;
                            sums.overtime_seconds += line.seconds.unwrap_or(0);
                        } else {
                            sums.basis_amount += line.amount;
                        }
                    }
                }
                Status::NoTerms => not_accrued.no_terms_seconds += worked,
                Status::Open => not_accrued.open_days += 1,
                Status::Away => {}
            }
        }
        for priced in &self.pieces {
            match (priced.status, &priced.rate, priced.amount) {
                (PieceStatus::Accrued, Some(rate), Some(amount)) => {
                    let sums = sums_of(&mut totals, &rate.currency);
                    sums.amount += amount;
                    sums.piece_amount += amount;
                }
                _ => not_accrued.no_rate_pieces += 1,
            }
        }
        for entry in &self.adjustments {
            let sums = sums_of(&mut totals, &entry.currency);
            sums.amount += entry.signed();
            match entry.kind {
                adjustment::Kind::Bonus => sums.bonus_amount += entry.amount,
                adjustment::Kind::Deduction => sums.deduction_amount += entry.amount,
            }
        }
        (totals_of(totals, currencies), not_accrued)
    }

    /// Adds `other` to these, keeping everything in date order.
    pub fn append(&mut self, other: Figures) {
        self.days.extend(other.days);
        self.pieces.extend(other.pieces);
        self.adjustments.extend(other.adjustments);
        self.days.sort_by_key(|day| day.date);
        self.pieces.sort_by_key(|piece| (piece.date, piece.entry));
        self.adjustments.sort_by_key(|entry| (entry.date, entry.id));
    }
}

/// A person's accruals over a range.
#[derive(Debug, Serialize)]
pub struct Accruals {
    pub user_id: Uuid,
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// Every stored day in the range, oldest first: the basis.
    pub days: Vec<DayView>,
    /// Every counted entry of piecework dated in the range, oldest first: a
    /// layer over the basis, priced entry by entry (ADR 0031).
    pub pieces: Vec<PieceView>,
    /// Every counted bonus and deduction dated in the range, oldest first:
    /// the other layer (ADR 0032).
    pub adjustments: Vec<AdjustmentView>,
    /// What the accrued dates, pieces, bonuses and deductions came to, one
    /// entry per currency: what is earned stays in the currency it was earned
    /// in.
    pub totals: Vec<Total>,
    /// The same money read in the installation's base currency, each date at
    /// its own rate; absent while no base is set (ADR 0036).
    pub in_base: Option<InBase>,
    /// What was worked and not priced, and why.
    pub not_accrued: NotAccrued,
    /// The closed pay periods the range reaches into, oldest first. Their
    /// dates are answered from the figures frozen at the close.
    pub closed_periods: Vec<ClosedPeriod>,
}

#[derive(Debug, Serialize)]
pub struct DayView {
    pub date: NaiveDate,
    pub kind: WorkdayKind,
    pub rest_day: bool,
    pub worked_seconds: Option<i64>,
    pub norm_seconds: i64,
    pub status: Status,
    pub terms: Option<TermsRef>,
    pub lines: Vec<LineView>,
    /// A decimal string in the terms' currency; absent unless accrued.
    pub amount: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct LineView {
    pub kind: LineKind,
    pub rule: Option<Rule>,
    pub seconds: Option<i64>,
    pub of_seconds: Option<i64>,
    pub share: Option<String>,
    pub rate: String,
    pub multiplier: String,
    pub amount: String,
}

/// A bonus or a deduction as the accruals answer it.
#[derive(Debug, Serialize)]
pub struct AdjustmentView {
    pub id: i64,
    pub date: NaiveDate,
    pub kind: adjustment::Kind,
    /// A decimal string, always positive: the kind says which way it goes.
    pub amount: String,
    pub currency: String,
    pub note: String,
}

/// A closed pay period, as the accruals name it.
#[derive(Debug, Serialize)]
pub struct ClosedPeriod {
    pub id: i64,
    pub starts_on: NaiveDate,
    pub ends_on: NaiveDate,
    pub closed_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Total {
    pub currency: String,
    /// Everything in this currency: the dates and the pieces, with the
    /// bonuses added and the deductions taken away. Below zero when the
    /// deductions are more than the rest.
    pub amount: String,
    /// Of that, what the dates came to for ordinary time: hours, days or a
    /// salary.
    pub basis_amount: String,
    /// What the time past a threshold came to on top.
    pub overtime_amount: String,
    /// What the pieces came to.
    pub piece_amount: String,
    /// What the bonuses came to.
    pub bonus_amount: String,
    /// What the deductions came to, written positive.
    pub deduction_amount: String,
    /// Seconds worked on the dates accrued in this currency.
    pub worked_seconds: i64,
    /// Of those, the seconds past a threshold.
    pub overtime_seconds: i64,
}

/// Several people's totals added up, currency by currency.
///
/// Added from the amounts as written, which are exact: every one is already
/// rounded, so the sum is the sum of what the people's own pages show.
pub fn added_up<'a>(each: impl IntoIterator<Item = &'a Total>, currencies: &Currencies) -> Vec<Total> {
    // Written by `Currencies::written` a moment ago. A sum that quietly left one
    // out would be a wrong total, so one that cannot be read is not skipped.
    let exact = |amount: &str| Decimal::from_str_exact(amount).expect("a total is written as an exact decimal");
    let mut sums: Vec<(String, Sums)> = Vec::new();
    for total in each {
        let sum = sums_of(&mut sums, &total.currency);
        sum.amount += exact(&total.amount);
        sum.basis_amount += exact(&total.basis_amount);
        sum.overtime_amount += exact(&total.overtime_amount);
        sum.piece_amount += exact(&total.piece_amount);
        sum.bonus_amount += exact(&total.bonus_amount);
        sum.deduction_amount += exact(&total.deduction_amount);
        sum.worked_seconds += total.worked_seconds;
        sum.overtime_seconds += total.overtime_seconds;
    }
    totals_of(sums, currencies)
}

/// The sums as the API writes them, in the order of their currencies.
fn totals_of(mut sums: Vec<(String, Sums)>, currencies: &Currencies) -> Vec<Total> {
    sums.sort_by(|a, b| a.0.cmp(&b.0));
    sums.into_iter()
        .map(|(currency, sums)| Total {
            amount: currencies.written(sums.amount, &currency),
            basis_amount: currencies.written(sums.basis_amount, &currency),
            overtime_amount: currencies.written(sums.overtime_amount, &currency),
            piece_amount: currencies.written(sums.piece_amount, &currency),
            bonus_amount: currencies.written(sums.bonus_amount, &currency),
            deduction_amount: currencies.written(sums.deduction_amount, &currency),
            currency,
            worked_seconds: sums.worked_seconds,
            overtime_seconds: sums.overtime_seconds,
        })
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct NotAccrued {
    /// Seconds worked on dates with no terms in force.
    pub no_terms_seconds: i64,
    /// Days still open.
    pub open_days: i64,
    /// Counted entries of piecework with no rate for their unit in force on
    /// their date.
    pub no_rate_pieces: i64,
}

/// A currency's running sums, while the totals are added up.
#[derive(Default)]
struct Sums {
    amount: Decimal,
    basis_amount: Decimal,
    overtime_amount: Decimal,
    piece_amount: Decimal,
    bonus_amount: Decimal,
    deduction_amount: Decimal,
    worked_seconds: i64,
    overtime_seconds: i64,
}

/// The sums of `currency`, started when it first appears.
fn sums_of<'a>(totals: &'a mut Vec<(String, Sums)>, currency: &str) -> &'a mut Sums {
    let index = match totals.iter().position(|(code, _)| code == currency) {
        Some(index) => index,
        None => {
            totals.push((currency.to_string(), Sums::default()));
            totals.len() - 1
        }
    };
    &mut totals[index].1
}

impl AdjustmentView {
    pub fn of(entry: &Counted, currencies: &Currencies) -> Self {
        Self {
            id: entry.id,
            date: entry.date,
            kind: entry.kind,
            amount: currencies.written(entry.amount, &entry.currency),
            currency: entry.currency.clone(),
            note: entry.note.clone(),
        }
    }
}

impl DayView {
    fn from_accrual(accrual: DayAccrual, currencies: &Currencies) -> Self {
        let currency = accrual.terms.as_ref().map(|terms| terms.currency.clone()).unwrap_or_default();
        Self {
            date: accrual.date,
            kind: accrual.kind,
            rest_day: accrual.rest_day,
            worked_seconds: accrual.worked_seconds,
            norm_seconds: accrual.norm_seconds,
            status: accrual.status,
            lines: accrual
                .lines
                .iter()
                .map(|line| LineView {
                    kind: line.kind,
                    rule: line.rule,
                    seconds: line.seconds,
                    of_seconds: line.of_seconds,
                    share: line.share.map(|share| share.normalize().to_string()),
                    rate: currencies.written(line.rate, &currency),
                    multiplier: line.multiplier.normalize().to_string(),
                    amount: currencies.written(line.amount, &currency),
                })
                .collect(),
            amount: accrual.amount.map(|amount| currencies.written(amount, &currency)),
            terms: accrual.terms,
        }
    }
}

/// Builds the answer from the figures of the dates asked for, with the names
/// of the tasks the pieces were done under and the closed periods the range
/// reaches into.
pub fn summarize(
    user_id: Uuid,
    range: &Range,
    figures: Figures,
    task_names: &HashMap<i32, String>,
    closed_periods: Vec<ClosedPeriod>,
    money: &Money,
) -> Accruals {
    let currencies = &money.currencies;
    let (totals, not_accrued) = figures.totals(currencies);
    Accruals {
        user_id,
        from: range.from,
        to: range.to,
        in_base: money.in_base(figures.dated_amounts()),
        pieces: figures.pieces.iter().map(|priced| PieceView::of(priced, task_names, currencies)).collect(),
        adjustments: figures.adjustments.iter().map(|entry| AdjustmentView::of(entry, currencies)).collect(),
        days: figures.days.into_iter().map(|day| DayView::from_accrual(day, currencies)).collect(),
        totals,
        not_accrued,
        closed_periods,
    }
}

/// Everything the basis of one person's pay is worked out from over a range:
/// their days and what those are measured and priced against.
#[derive(Debug)]
pub struct Ledger {
    /// Oldest first, and every stored one the range's dates depend on.
    pub days: Vec<Worked>,
    pub calendar: Calendar,
    pub norm: Norm,
    pub versions: Vec<Version>,
}

impl Ledger {
    pub async fn load(pool: &PgPool, user_id: Uuid, range: &Range) -> Result<Self, ApiError> {
        // Whole weeks from the first of the month: a date's weekly overtime
        // depends on the days before it in its week, a salaried date's rounding
        // on the days before it in its month, and a date must earn the same
        // whichever range asks for it. The calendar covers whole months, which
        // a salary is a share of.
        let first = monday_of(first_of_month(range.from));
        let last = monday_of(range.to) + Duration::days(6);
        let rows: Vec<(NaiveDate, WorkdayKind, Option<i64>)> = sqlx::query_as(
            "SELECT date, kind, worked_seconds FROM workday_figures
             WHERE user_id = $1 AND date BETWEEN $2 AND $3
             ORDER BY date",
        )
        .bind(user_id)
        .bind(first)
        .bind(last)
        .fetch_all(pool)
        .await?;
        Ok(Self {
            days: rows
                .into_iter()
                .map(|(date, kind, worked_seconds)| Worked { date, kind, worked_seconds })
                .collect(),
            calendar: Calendar::load(pool, first_of_month(first), last_of_month(last)).await?,
            norm: Norm::load(pool, user_id).await?,
            versions: terms::versions_of(pool, user_id).await?,
        })
    }

    /// What `days` earn on the dates of `range`: the ledger's own, or others
    /// put in their place.
    pub fn accrue(&self, days: &[Worked], range: &Range, currencies: &Currencies) -> Vec<DayAccrual> {
        let inputs = Inputs {
            calendar: &self.calendar,
            norm: &self.norm,
            versions: &self.versions,
            currencies,
        };
        accrue(&inputs, days)
            .into_iter()
            .filter(|accrual| accrual.date >= range.from && accrual.date <= range.to)
            .collect()
    }
}

/// One person's figures over a range, derived from what is stored now -
/// closed periods or not. What a close freezes, and what every open date is
/// answered with.
pub async fn derive(pool: &PgPool, user_id: Uuid, range: &Range, currencies: &Currencies) -> Result<Figures, ApiError> {
    let ledger = Ledger::load(pool, user_id, range).await?;
    let days = ledger.accrue(&ledger.days, range, currencies);

    // The layers: the entries dated in the range, each priced on its own - no
    // week or month around it changes what an entry earns.
    let entries = piece::entries_in(pool, user_id, range).await?;
    let pieces = piece::price(&entries, &piece::rates_of(pool, user_id).await?, currencies);
    let adjustments = adjustment::counted(&adjustment::entries_in(pool, user_id, range).await?);
    Ok(Figures { days, pieces, adjustments })
}

/// The parts of `range` no close covers, oldest first.
fn open_parts(range: &Range, closed: &[(NaiveDate, NaiveDate)]) -> Vec<Range> {
    let mut parts = Vec::new();
    let mut from = range.from;
    for &(starts_on, ends_on) in closed {
        if ends_on < from || starts_on > range.to {
            continue;
        }
        if starts_on > from {
            parts.push(Range {
                from,
                to: starts_on - Duration::days(1),
            });
        }
        match ends_on.succ_opt() {
            Some(next) => from = from.max(next),
            None => return parts,
        }
    }
    if from <= range.to {
        parts.push(Range { from, to: range.to });
    }
    parts
}

/// One person's figures over a range and the closed pay periods it reaches
/// into, oldest first.
///
/// The dates in closed pay periods come from what was frozen at each close;
/// the rest are derived now.
pub async fn figures_for(pool: &PgPool, user_id: Uuid, range: &Range, currencies: &Currencies) -> Result<(Figures, Vec<ClosedPeriod>), ApiError> {
    let closes = period::closes_overlapping(pool, range.from, range.to).await?;
    let ids: Vec<i64> = closes.iter().map(|close| close.id).collect();
    let mut frozen = period::frozen_of(pool, &ids, user_id).await?;

    let mut figures = Figures::default();
    for close in &closes {
        if let Some(of_close) = frozen.remove(&close.id) {
            figures.append(of_close.within(range.from.max(close.starts_on), range.to.min(close.ends_on)));
        }
    }
    let spans: Vec<(NaiveDate, NaiveDate)> = closes.iter().map(|close| (close.starts_on, close.ends_on)).collect();
    for part in open_parts(range, &spans) {
        figures.append(derive(pool, user_id, &part, currencies).await?);
    }
    let closed = closes
        .iter()
        .map(|close| ClosedPeriod {
            id: close.id,
            starts_on: close.starts_on,
            ends_on: close.ends_on,
            closed_at: close.closed_at,
        })
        .collect();
    Ok((figures, closed))
}

/// One person's accruals over a range, whoever is asking. Callers check who
/// may read them first.
pub async fn accruals_for(pool: &PgPool, user_id: Uuid, range: &Range, money: &Money) -> Result<Accruals, ApiError> {
    let (figures, closed_periods) = figures_for(pool, user_id, range, &money.currencies).await?;
    let groups: Vec<i32> = figures.pieces.iter().filter_map(|priced| priced.task_group).collect();
    let task_names = piece::task_names(pool, user_id, &groups).await?;
    Ok(summarize(user_id, range, figures, &task_names, closed_periods, money))
}

/// The person's own accruals.
///
/// `/me` like their days and their terms: no role and no department are
/// consulted, so there is no permission here to get wrong.
pub async fn mine(State(state): State<AppState>, user: CurrentUser, Query(range): Query<Range>) -> Result<impl IntoResponse, ApiError> {
    validate_range(&range)?;
    let money = Money::load(&state.pool, range.to).await?;
    Ok(Json(accruals_for(&state.pool, user.user_id, &range, &money).await?))
}

/// Somebody's accruals. The finance privilege's, like their terms
/// (ADR 0033); reading another person's is recorded.
pub async fn of_user(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(target): Path<Uuid>,
    Query(range): Query<Range>,
) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    validate_range(&range)?;
    let email = terms::email_of(&state.pool, target).await?;
    let money = Money::load(&state.pool, range.to).await?;
    let accruals = accruals_for(&state.pool, target, &range, &money).await?;

    if target != user.user_id {
        // The range, never the amounts: the log is read by administrators,
        // who hold the money only if they were given it (ADR 0027, 0033).
        audit::Entry::new(audit::action::ACCRUALS_VIEWED)
            .by(user.user_id)
            .by_email(&user.email)
            .on(target)
            .labelled(email)
            .with(serde_json::json!({ "from": range.from, "to": range.to }))
            .record(&state.pool)
            .await;
    }

    Ok(Json(accruals))
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};

    use super::*;
    use crate::{
        calendar::{CalendarDay, CalendarDayKind},
        pay::overtime::{Step, Threshold},
    };

    fn date(text: &str) -> NaiveDate {
        text.parse().expect("a test date")
    }

    fn decimal(text: &str) -> Decimal {
        text.parse().expect("a test decimal")
    }

    fn hours(count: i64) -> Option<i64> {
        Some(count * 3600)
    }

    fn version(id: i64, from: &str, basis: Basis, rate: &str, currency: &str, overtime: Overtime) -> Version {
        Version {
            id,
            user_id: Uuid::nil(),
            effective_from: date(from),
            basis,
            rate: decimal(rate),
            currency: currency.to_string(),
            note: None,
            recorded_by: Uuid::nil(),
            recorded_by_name: "admin".to_string(),
            recorded_at: DateTime::<Utc>::UNIX_EPOCH,
            overtime,
        }
    }

    fn full_time() -> Norm {
        Norm::constant(Decimal::from(8), Decimal::ONE)
    }

    fn work(day: &str, worked: Option<i64>) -> Worked {
        Worked {
            date: date(day),
            kind: WorkdayKind::Work,
            worked_seconds: worked,
        }
    }

    /// A ladder from a fixed threshold.
    fn after(hours: &str, multiplier: &str) -> Ladder {
        Ladder {
            after: Threshold::Hours(decimal(hours)),
            multiplier: decimal(multiplier),
            then: None,
        }
    }

    fn then(mut ladder: Ladder, hours: &str, multiplier: &str) -> Ladder {
        ladder.then = Some(Step {
            after: decimal(hours),
            multiplier: decimal(multiplier),
        });
        ladder
    }

    fn past_norm(multiplier: &str) -> Ladder {
        Ladder {
            after: Threshold::Norm,
            multiplier: decimal(multiplier),
            then: None,
        }
    }

    fn run(calendar: &Calendar, norm: Norm, versions: &[Version], days: &[Worked]) -> Vec<DayAccrual> {
        accrue(
            &Inputs {
                calendar,
                norm: &norm,
                versions,
                currencies: &Currencies::default(),
            },
            days,
        )
    }

    fn amounts(accruals: &[DayAccrual]) -> Vec<Option<Decimal>> {
        accruals.iter().map(|accrual| accrual.amount).collect()
    }

    /// A line as (kind, rule, seconds, multiplier, amount), for asserting a
    /// day whole.
    type LineRow = (LineKind, Option<Rule>, Option<i64>, Decimal, Decimal);

    fn lines(accrual: &DayAccrual) -> Vec<LineRow> {
        accrual
            .lines
            .iter()
            .map(|line| (line.kind, line.rule, line.seconds, line.multiplier.normalize(), line.amount))
            .collect()
    }

    // 2026-11-09 is a Monday; 2026-11-14 a Saturday.

    #[test]
    fn an_hourly_day_is_its_hours_at_the_rate() {
        let versions = [version(1, "2026-01-01", Basis::Hourly, "25", "USD", Overtime::default())];
        let accruals = run(&Calendar::empty(), full_time(), &versions, &[work("2026-11-09", Some(7 * 3600 + 1800))]);
        assert_eq!(accruals[0].status, Status::Accrued);
        assert_eq!(lines(&accruals[0]), [(LineKind::Hours, None, Some(27_000), Decimal::ONE, decimal("187.50"))]);
        assert_eq!(accruals[0].amount, Some(decimal("187.50")));
    }

    #[test]
    fn a_long_day_pays_its_daily_steps() {
        // California: 1.5 after 8, 2 after 12. Thirteen hours.
        let rules = Overtime {
            daily: Some(then(after("8", "1.5"), "4", "2")),
            ..Overtime::default()
        };
        let versions = [version(1, "2026-01-01", Basis::Hourly, "20", "USD", rules)];
        let accruals = run(&Calendar::empty(), full_time(), &versions, &[work("2026-11-09", hours(13))]);
        assert_eq!(
            lines(&accruals[0]),
            [
                (LineKind::Hours, None, hours(8), Decimal::ONE, decimal("160")),
                (LineKind::Overtime, Some(Rule::Daily), hours(4), decimal("1.5"), decimal("120")),
                (LineKind::Overtime, Some(Rule::Daily), hours(1), decimal("2"), decimal("40")),
            ]
        );
        assert_eq!(accruals[0].amount, Some(decimal("320")));
    }

    #[test]
    fn a_threshold_at_the_norm_moves_with_the_norm() {
        // Russia: the first two hours past the norm at 1.5, then 2. On the
        // eve of a holiday the norm is seven hours, and so is the threshold.
        let rules = Overtime {
            daily: Some(then(past_norm("1.5"), "2", "2")),
            ..Overtime::default()
        };
        let calendar = Calendar::from_days(vec![CalendarDay {
            date: date("2026-11-10"),
            kind: CalendarDayKind::ShortDay,
            note: None,
        }]);
        let versions = [version(1, "2026-01-01", Basis::Hourly, "10", "EUR", rules)];
        let accruals = run(
            &calendar,
            full_time(),
            &versions,
            &[work("2026-11-09", hours(10)), work("2026-11-10", hours(10))],
        );
        let overtime = |accrual: &DayAccrual| -> Vec<(Option<i64>, Decimal)> {
            accrual
                .lines
                .iter()
                .filter(|line| line.kind == LineKind::Overtime)
                .map(|line| (line.seconds, line.multiplier.normalize()))
                .collect()
        };
        assert_eq!(overtime(&accruals[0]), [(hours(2), decimal("1.5"))], "an ordinary Monday: two hours over");
        assert_eq!(
            overtime(&accruals[1]),
            [(hours(2), decimal("1.5")), (hours(1), decimal("2"))],
            "the short eve: three hours over, the third at the second step"
        );

        // Half time: the norm is four hours, and so is the threshold.
        let half = Norm::constant(Decimal::from(8), decimal("0.5"));
        let accruals = run(&Calendar::empty(), half, &versions, &[work("2026-11-09", hours(5))]);
        assert_eq!(overtime(&accruals[0]), [(hours(1), decimal("1.5"))]);
    }

    #[test]
    fn a_long_week_pays_its_weekly_step_on_the_hours_past_it() {
        // Five nine-hour days against forty a week: the last five hours of
        // Friday are over.
        let rules = Overtime {
            weekly: Some(after("40", "1.5")),
            ..Overtime::default()
        };
        let versions = [version(1, "2026-01-01", Basis::Hourly, "10", "USD", rules)];
        let days: Vec<Worked> = ["2026-11-09", "2026-11-10", "2026-11-11", "2026-11-12", "2026-11-13"]
            .iter()
            .map(|day| work(day, hours(9)))
            .collect();
        let accruals = run(&Calendar::empty(), full_time(), &versions, &days);
        for accrual in &accruals[..4] {
            assert_eq!(lines(accrual), [(LineKind::Hours, None, hours(9), Decimal::ONE, decimal("90"))]);
        }
        assert_eq!(
            lines(&accruals[4]),
            [
                (LineKind::Hours, None, hours(4), Decimal::ONE, decimal("40")),
                (LineKind::Overtime, Some(Rule::Weekly), hours(5), decimal("1.5"), decimal("75")),
            ]
        );
    }

    #[test]
    fn an_hour_is_never_paid_twice_for_being_over() {
        // A daily step at 8 and a weekly one at 40, five ten-hour days. The
        // two hours a day past eight are daily overtime, and only the eight
        // ordinary hours of each day count towards the week - which reaches
        // forty on Friday's last ordinary hour and never passes it.
        let rules = Overtime {
            daily: Some(after("8", "1.5")),
            weekly: Some(after("40", "1.5")),
            ..Overtime::default()
        };
        let versions = [version(1, "2026-01-01", Basis::Hourly, "10", "USD", rules)];
        let days: Vec<Worked> = ["2026-11-09", "2026-11-10", "2026-11-11", "2026-11-12", "2026-11-13"]
            .iter()
            .map(|day| work(day, hours(10)))
            .collect();
        let accruals = run(&Calendar::empty(), full_time(), &versions, &days);
        let overtime: i64 = accruals
            .iter()
            .flat_map(|accrual| &accrual.lines)
            .filter(|line| line.kind == LineKind::Overtime)
            .filter_map(|line| line.seconds)
            .sum();
        assert_eq!(overtime, 10 * 3600, "ten hours over, not ten plus the week's");
        assert!(
            accruals.iter().flat_map(|accrual| &accrual.lines).all(|line| line.rule != Some(Rule::Weekly)),
            "no hour is weekly overtime"
        );

        // A Saturday after that week is past forty from its first hour.
        let mut days = days;
        days.push(work("2026-11-14", hours(3)));
        let accruals = run(&Calendar::empty(), full_time(), &versions, &days);
        assert_eq!(
            lines(&accruals[5]),
            [(LineKind::Overtime, Some(Rule::Weekly), hours(3), decimal("1.5"), decimal("45"))]
        );
    }

    #[test]
    fn a_rest_day_takes_the_larger_multiplier_not_the_product() {
        // Rest days at 2, and a daily step at 1.5 past the norm - which on a
        // Saturday is nothing, so every hour is past it. Every hour pays 2.
        let rules = Overtime {
            daily: Some(past_norm("1.5")),
            rest_days: Some(decimal("2")),
            ..Overtime::default()
        };
        let versions = [version(1, "2026-01-01", Basis::Hourly, "10", "USD", rules)];
        let accruals = run(&Calendar::empty(), full_time(), &versions, &[work("2026-11-14", hours(5))]);
        assert!(accruals[0].rest_day);
        assert_eq!(
            lines(&accruals[0]),
            [(LineKind::Overtime, Some(Rule::RestDay), hours(5), decimal("2"), decimal("100"))]
        );

        // A step past the rest day's multiplier still wins where it reaches.
        let rules = Overtime {
            daily: Some(then(after("8", "1.5"), "2", "3")),
            rest_days: Some(decimal("2")),
            ..Overtime::default()
        };
        let versions = [version(1, "2026-01-01", Basis::Hourly, "10", "USD", rules)];
        let accruals = run(&Calendar::empty(), full_time(), &versions, &[work("2026-11-14", hours(11))]);
        assert_eq!(
            lines(&accruals[0]),
            [
                (LineKind::Overtime, Some(Rule::RestDay), hours(10), decimal("2"), decimal("200")),
                (LineKind::Overtime, Some(Rule::Daily), hours(1), decimal("3"), decimal("30")),
            ]
        );
    }

    #[test]
    fn a_holiday_is_a_rest_day_and_a_transferred_saturday_is_not() {
        let calendar = Calendar::from_days(vec![
            CalendarDay {
                date: date("2026-11-11"),
                kind: CalendarDayKind::Holiday,
                note: None,
            },
            CalendarDay {
                date: date("2026-11-14"),
                kind: CalendarDayKind::WorkingWeekend,
                note: None,
            },
        ]);
        let rules = Overtime {
            rest_days: Some(decimal("2")),
            ..Overtime::default()
        };
        let versions = [version(1, "2026-01-01", Basis::Hourly, "10", "USD", rules)];
        let accruals = run(&calendar, full_time(), &versions, &[work("2026-11-11", hours(4)), work("2026-11-14", hours(4))]);
        assert!(accruals[0].rest_day);
        assert_eq!(accruals[0].amount, Some(decimal("80")));
        assert!(!accruals[1].rest_day, "the calendar moved Saturday into the week");
        assert_eq!(accruals[1].amount, Some(decimal("40")));
    }

    #[test]
    fn a_day_rate_pays_the_share_worked_and_no_more() {
        let versions = [version(1, "2026-01-01", Basis::Daily, "200", "USD", Overtime::default())];
        let accruals = run(
            &Calendar::empty(),
            full_time(),
            &versions,
            &[work("2026-11-09", Some(20 * 60)), work("2026-11-10", hours(6)), work("2026-11-11", hours(11))],
        );
        // Twenty minutes is not a day.
        assert_eq!(accruals[0].lines[0].share, Some(decimal("0.0417")));
        assert_eq!(accruals[0].amount, Some(decimal("8.34")), "the share on the line times the rate");
        assert_eq!(accruals[1].amount, Some(decimal("150")));
        assert_eq!(accruals[2].amount, Some(decimal("200")), "eleven hours are one day without an overtime rule");
    }

    #[test]
    fn a_day_rate_pays_overtime_at_its_hourly_equivalent() {
        // 200 a day of eight hours is 25 an hour. Eleven hours with 1.5 past
        // the norm: the day, and three hours at 37.50.
        let rules = Overtime {
            daily: Some(past_norm("1.5")),
            ..Overtime::default()
        };
        let versions = [version(1, "2026-01-01", Basis::Daily, "200", "USD", rules)];
        let accruals = run(&Calendar::empty(), full_time(), &versions, &[work("2026-11-09", hours(11))]);
        assert_eq!(
            lines(&accruals[0]),
            [
                (LineKind::Day, None, None, Decimal::ONE, decimal("200")),
                (LineKind::Overtime, Some(Rule::Daily), hours(3), decimal("1.5"), decimal("112.50")),
            ]
        );
        assert_eq!(accruals[0].lines[1].rate, decimal("25"));

        // A threshold inside the day: hours six to eight are paid by the day
        // and earn only the half their multiplier adds; eight to nine earn
        // all of it.
        let rules = Overtime {
            daily: Some(after("6", "1.5")),
            ..Overtime::default()
        };
        let versions = [version(1, "2026-01-01", Basis::Daily, "200", "USD", rules)];
        let accruals = run(&Calendar::empty(), full_time(), &versions, &[work("2026-11-09", hours(9))]);
        assert_eq!(
            lines(&accruals[0]),
            [
                (LineKind::Day, None, None, Decimal::ONE, decimal("200")),
                (LineKind::OvertimePremium, Some(Rule::Daily), hours(2), decimal("0.5"), decimal("25")),
                (LineKind::Overtime, Some(Rule::Daily), hours(1), decimal("1.5"), decimal("37.50")),
            ]
        );
    }

    #[test]
    fn a_day_rate_on_a_rest_day_is_measured_against_the_persons_own_day() {
        // A Saturday owes nothing, and a share of nothing is undefined: four
        // hours of a half-timer's four-hour day is the whole day.
        let half = Norm::constant(Decimal::from(8), decimal("0.5"));
        let versions = [version(1, "2026-01-01", Basis::Daily, "100", "USD", Overtime::default())];
        let accruals = run(&Calendar::empty(), half, &versions, &[work("2026-11-14", hours(2))]);
        assert_eq!(accruals[0].amount, Some(decimal("50")));

        // Nobody's day is zero: with no share at all, the installation's.
        let none = Norm::constant(Decimal::from(8), Decimal::ZERO);
        let accruals = run(&Calendar::empty(), none, &versions, &[work("2026-11-09", hours(2))]);
        assert_eq!(accruals[0].amount, Some(decimal("25")));
    }

    #[test]
    fn what_is_not_accrued_is_said_not_drawn_as_zero() {
        let versions = [version(1, "2026-11-10", Basis::Hourly, "10", "USD", Overtime::default())];
        let away = Worked {
            date: date("2026-11-11"),
            kind: WorkdayKind::Vacation,
            worked_seconds: Some(0),
        };
        let accruals = run(
            &Calendar::empty(),
            full_time(),
            &versions,
            &[work("2026-11-09", hours(8)), work("2026-11-10", None), away],
        );
        let statuses: Vec<Status> = accruals.iter().map(|accrual| accrual.status).collect();
        assert_eq!(statuses, [Status::NoTerms, Status::Open, Status::Away]);
        assert_eq!(amounts(&accruals), [None, None, None]);
    }

    #[test]
    fn a_raise_mid_week_prices_each_date_by_its_own_version() {
        let rules = Overtime {
            weekly: Some(after("40", "1.5")),
            ..Overtime::default()
        };
        let versions = [
            version(1, "2026-01-01", Basis::Hourly, "10", "USD", rules),
            version(2, "2026-11-12", Basis::Hourly, "12", "USD", rules),
        ];
        let days: Vec<Worked> = ["2026-11-09", "2026-11-10", "2026-11-11", "2026-11-12", "2026-11-13"]
            .iter()
            .map(|day| work(day, hours(9)))
            .collect();
        let accruals = run(&Calendar::empty(), full_time(), &versions, &days);
        assert_eq!(accruals[2].amount, Some(decimal("90")), "Wednesday at the old rate");
        assert_eq!(accruals[3].amount, Some(decimal("108")), "Thursday at the new");
        // Friday: four ordinary hours at 12, five over at 18. The days before
        // the raise count towards the week like any others.
        assert_eq!(accruals[4].amount, Some(decimal("138")));
    }

    #[test]
    fn a_date_earns_the_same_whichever_range_asks() {
        // The property the handler's whole-week read exists for. Accrue
        // twelve weeks at once, then every week and every single date alone
        // (each with its own week read in full, as the handler does): every
        // date must come to the same amount, and the parts to the whole.
        let rules = Overtime {
            daily: Some(then(past_norm("1.5"), "2", "2")),
            weekly: Some(after("40", "1.25")),
            rest_days: Some(decimal("2")),
        };
        let versions = [
            version(1, "2026-01-01", Basis::Hourly, "13.37", "USD", rules),
            version(2, "2026-10-01", Basis::Daily, "211.11", "USD", rules),
        ];
        let start = date("2026-09-07");
        let days: Vec<Worked> = (0..84)
            .map(|offset| {
                let day = start + Duration::days(offset);
                // An irregular week: some long days, some short, a Saturday.
                let worked = (offset * 7919) % (11 * 3600) + if offset % 7 == 5 { 0 } else { 3 * 3600 };
                Worked {
                    date: day,
                    kind: WorkdayKind::Work,
                    worked_seconds: Some(worked),
                }
            })
            .filter(|day| day.date.weekday() != chrono::Weekday::Sun)
            .collect();
        let calendar = Calendar::empty();
        let whole = run(&calendar, full_time(), &versions, &days);

        for day in &days {
            let week: Vec<Worked> = days.iter().filter(|other| monday_of(other.date) == monday_of(day.date)).copied().collect();
            let alone = run(&calendar, full_time(), &versions, &week);
            let mine = alone.iter().find(|accrual| accrual.date == day.date).unwrap();
            let in_whole = whole.iter().find(|accrual| accrual.date == day.date).unwrap();
            assert_eq!(mine.amount, in_whole.amount, "{} earns the same alone", day.date);
            assert_eq!(mine.lines, in_whole.lines);
        }

        let total: Decimal = whole.iter().filter_map(|accrual| accrual.amount).sum();
        let by_month: Decimal = [9, 10, 11]
            .iter()
            .map(|month| {
                whole
                    .iter()
                    .filter(|accrual| accrual.date.month() == *month)
                    .filter_map(|accrual| accrual.amount)
                    .sum::<Decimal>()
            })
            .sum();
        assert_eq!(by_month, total, "the months add up to the whole, to the cent");
    }

    #[test]
    fn every_line_is_its_units_times_its_rate_times_its_multiplier() {
        // What lets a person check a line by hand.
        let rules = Overtime {
            daily: Some(then(after("6", "1.5"), "3", "2")),
            ..Overtime::default()
        };
        for basis in [Basis::Hourly, Basis::Daily, Basis::Monthly] {
            let versions = [version(1, "2026-01-01", basis, "123.4567", "USD", rules)];
            let accruals = run(&Calendar::empty(), full_time(), &versions, &[work("2026-11-09", Some(10 * 3600 + 1234))]);
            assert!(accruals[0].lines.len() > 2, "{basis:?} has lines of every kind to check");
            for line in &accruals[0].lines {
                let product = match (line.seconds, line.of_seconds, line.share) {
                    (Some(seconds), None, None) => Decimal::from(seconds) * line.rate * line.multiplier / Decimal::from(3600),
                    (Some(seconds), Some(of), None) => Decimal::from(seconds) / Decimal::from(of) * line.rate * line.multiplier,
                    (None, None, Some(share)) => share * line.rate * line.multiplier,
                    other => panic!("a line is hours, a share of a month or a share of a day, not {other:?}"),
                };
                // The first date of its month: the running total is the line.
                assert_eq!(line.amount, round(product, 2), "{line:?}");
            }
        }
    }

    // Salaries ------------------------------------------------------------------

    /// Every working day of November 2026 at `worked`: twenty-one of them.
    fn november(worked: Option<i64>) -> Vec<Worked> {
        let mut days = Vec::new();
        let mut day = date("2026-11-01");
        while day.month() == 11 {
            if !crate::calendar::is_weekend(day) {
                days.push(Worked {
                    date: day,
                    kind: WorkdayKind::Work,
                    worked_seconds: worked,
                });
            }
            day = day.succ_opt().unwrap();
        }
        days
    }

    fn total(accruals: &[DayAccrual]) -> Decimal {
        accruals.iter().filter_map(|accrual| accrual.amount).sum()
    }

    fn salary(rate: &str, overtime: Overtime) -> [Version; 1] {
        [version(1, "2026-01-01", Basis::Monthly, rate, "USD", overtime)]
    }

    fn employed(spans: &[(&str, Option<&str>)]) -> Norm {
        let spans = spans
            .iter()
            .enumerate()
            .map(|(index, (from, share))| crate::employment::Span {
                id: index as i64 + 1,
                effective_from: (*from != "start").then(|| date(from)),
                work_rate: share.map(decimal),
            })
            .collect();
        Norm {
            standard_hours: Decimal::from(8),
            employment: crate::employment::Employment::new(spans),
        }
    }

    #[test]
    fn a_month_worked_in_full_is_exactly_the_salary() {
        // 5000 over twenty-one days is 238.0952... a day: rounded date by date
        // the month would come to 5000.10. The running total gives exactly
        // the salary, and every date is still within a cent of its share.
        let days = november(hours(8));
        assert_eq!(days.len(), 21);
        let accruals = run(&Calendar::empty(), full_time(), &salary("5000", Overtime::default()), &days);
        assert_eq!(total(&accruals), decimal("5000.00"));
        for accrual in &accruals {
            assert_eq!(accrual.status, Status::Accrued);
            let line = &accrual.lines[0];
            assert_eq!((line.kind, line.seconds, line.of_seconds), (LineKind::Salary, hours(8), Some(21 * 8 * 3600)));
            let share = decimal("5000") / Decimal::from(21);
            assert!((line.amount - share).abs() < decimal("0.01"), "{} is within a cent of its share", line.amount);
        }

        // A month of twenty days is the same salary, not less of it.
        let calendar = Calendar::from_days(vec![CalendarDay {
            date: date("2026-11-11"),
            kind: CalendarDayKind::Holiday,
            note: None,
        }]);
        let without_the_holiday: Vec<Worked> = november(hours(8)).into_iter().filter(|day| day.date != date("2026-11-11")).collect();
        let accruals = run(&calendar, full_time(), &salary("5000", Overtime::default()), &without_the_holiday);
        assert_eq!(total(&accruals), decimal("5000.00"));
    }

    #[test]
    fn a_short_day_earns_less_of_the_month_and_a_long_one_no_more() {
        let versions = salary("5040", Overtime::default());
        // 168 hours in the month: 30 an hour of norm.
        let accruals = run(
            &Calendar::empty(),
            full_time(),
            &versions,
            &[work("2026-11-09", hours(4)), work("2026-11-10", hours(11)), work("2026-11-11", Some(0))],
        );
        assert_eq!(amounts(&accruals), [Some(decimal("120")), Some(decimal("240")), Some(decimal("0"))]);
        assert!(accruals[2].lines.is_empty(), "a day not worked earns nothing of the month");
    }

    #[test]
    fn leave_is_not_paid_by_the_tracker() {
        // A week of holiday: those dates are away, and the month comes to the
        // sixteen days worked - holiday pay is the law's to compute.
        let days: Vec<Worked> = november(hours(8))
            .into_iter()
            .map(|day| {
                if (date("2026-11-16")..=date("2026-11-20")).contains(&day.date) {
                    Worked {
                        kind: WorkdayKind::Vacation,
                        worked_seconds: Some(0),
                        ..day
                    }
                } else {
                    day
                }
            })
            .collect();
        let accruals = run(&Calendar::empty(), full_time(), &salary("2100", Overtime::default()), &days);
        assert_eq!(accruals.iter().filter(|accrual| accrual.status == Status::Away).count(), 5);
        assert_eq!(total(&accruals), decimal("1600.00"));
    }

    #[test]
    fn somebody_hired_mid_month_earns_the_part_they_were_there_for() {
        // Hired on the 16th - not employed from the start until then: eleven
        // of the month's twenty-one days.
        let norm = employed(&[("start", None), ("2026-11-16", Some("1"))]);
        let days: Vec<Worked> = november(hours(8)).into_iter().filter(|day| day.date >= date("2026-11-16")).collect();
        let accruals = run(&Calendar::empty(), norm, &salary("2100", Overtime::default()), &days);
        assert_eq!(total(&accruals), decimal("1100.00"));

        // And somebody who left on the 16th, the part before it.
        let norm = employed(&[("2026-11-16", None)]);
        let accruals = run(&Calendar::empty(), norm, &salary("2100", Overtime::default()), &november(hours(8)));
        assert_eq!(total(&accruals), decimal("1000.00"), "ten days, and nothing for days worked after leaving");
    }

    #[test]
    fn a_part_timer_working_their_norm_earns_the_whole_salary() {
        // The salary is what their month comes to, at their share: four hours
        // a day of a half-time norm is the month in full.
        let half = Norm::constant(Decimal::from(8), decimal("0.5"));
        let accruals = run(&Calendar::empty(), half, &salary("3000", Overtime::default()), &november(hours(4)));
        assert_eq!(total(&accruals), decimal("3000.00"));
    }

    #[test]
    fn a_share_changed_back_dated_moves_only_the_dates_after_it() {
        // The defect the employment history was built for: half time moved to
        // full time from the 16th leaves the first half of the month at half.
        let norm = employed(&[("start", Some("0.5")), ("2026-11-16", Some("1"))]);
        let days: Vec<Worked> = november(None)
            .into_iter()
            .map(|day| Worked {
                worked_seconds: if day.date < date("2026-11-16") { hours(4) } else { hours(8) },
                ..day
            })
            .collect();
        let accruals = run(&Calendar::empty(), norm, &salary("2100", Overtime::default()), &days);
        let first = accruals.iter().find(|accrual| accrual.date == date("2026-11-02")).unwrap();
        assert_eq!(first.norm_seconds, 4 * 3600, "the 2nd owed half a day");
        assert_eq!(total(&accruals), decimal("2100.00"), "both halves worked in full");
    }

    #[test]
    fn a_raise_mid_month_rounds_each_part_on_its_own() {
        let versions = [
            version(1, "2026-01-01", Basis::Monthly, "2100", "USD", Overtime::default()),
            version(2, "2026-11-16", Basis::Monthly, "4200", "USD", Overtime::default()),
        ];
        let accruals = run(&Calendar::empty(), full_time(), &versions, &november(hours(8)));
        // Ten days of 2100 and eleven of 4200, each a twenty-first.
        assert_eq!(total(&accruals), decimal("3200.00"));
    }

    #[test]
    fn a_salarys_overtime_is_paid_at_the_months_hourly_equivalent() {
        // 5040 over the month's 168 hours is 30 an hour. Ten hours with 1.5
        // past the norm: the day's share, and two hours at 45.
        let rules = Overtime {
            daily: Some(past_norm("1.5")),
            rest_days: Some(decimal("2")),
            ..Overtime::default()
        };
        let accruals = run(
            &Calendar::empty(),
            full_time(),
            &salary("5040", rules),
            &[work("2026-11-09", hours(10)), work("2026-11-14", hours(3))],
        );
        assert_eq!(
            lines(&accruals[0]),
            [
                (LineKind::Salary, None, hours(8), Decimal::ONE, decimal("240")),
                (LineKind::Overtime, Some(Rule::Daily), hours(2), decimal("1.5"), decimal("90")),
            ]
        );
        // A Saturday owes nothing, so none of it is the salary's: all of it is
        // overtime at the rest day's multiplier.
        assert_eq!(
            lines(&accruals[1]),
            [(LineKind::Overtime, Some(Rule::RestDay), hours(3), decimal("2"), decimal("180"))]
        );

        // Without a rest-day rule, a Saturday adds nothing to a salary.
        let accruals = run(
            &Calendar::empty(),
            full_time(),
            &salary("5040", Overtime::default()),
            &[work("2026-11-14", hours(3))],
        );
        assert_eq!(accruals[0].amount, Some(decimal("0")));
    }

    #[test]
    fn a_salaried_date_earns_the_same_whichever_range_asks() {
        // The handler reads whole weeks from the first of the month. Accrue
        // three months at once, then every date with only its month so far and
        // its week: every date must come to the same amount, and every month
        // to its salary where it was worked in full.
        let rules = Overtime {
            weekly: Some(after("40", "1.5")),
            ..Overtime::default()
        };
        let versions = [version(1, "2026-01-01", Basis::Monthly, "4321.09", "USD", rules)];
        let start = date("2026-09-01");
        let days: Vec<Worked> = (0..91)
            .map(|offset| start + Duration::days(offset))
            .filter(|day| !crate::calendar::is_weekend(*day))
            .map(|day| Worked {
                date: day,
                kind: WorkdayKind::Work,
                worked_seconds: hours(8).map(|eight| eight + i64::from(day.day() % 3) * 1800),
            })
            .collect();
        let calendar = Calendar::empty();
        let whole = run(&calendar, full_time(), &versions, &days);

        for day in &days {
            let from = monday_of(first_of_month(day.date));
            let to = monday_of(day.date) + Duration::days(6);
            let part: Vec<Worked> = days.iter().filter(|other| other.date >= from && other.date <= to).copied().collect();
            let alone = run(&calendar, full_time(), &versions, &part);
            let mine = alone.iter().find(|accrual| accrual.date == day.date).unwrap();
            let in_whole = whole.iter().find(|accrual| accrual.date == day.date).unwrap();
            assert_eq!(mine.lines, in_whole.lines, "{} earns the same with its month so far", day.date);
        }
        for month in [9, 10, 11] {
            let salary: Decimal = whole
                .iter()
                .filter(|accrual| accrual.date.month() == month)
                .flat_map(|accrual| &accrual.lines)
                .filter(|line| line.kind == LineKind::Salary)
                .map(|line| line.amount)
                .sum();
            assert_eq!(salary, decimal("4321.09"), "month {month} was worked in full");
        }
    }

    #[test]
    fn amounts_round_to_the_currency_and_half_a_cent_goes_up() {
        assert_eq!(round(decimal("10.005"), 2), decimal("10.01"));
        assert_eq!(round(decimal("10.004"), 2), decimal("10.00"));
        let versions = [version(1, "2026-01-01", Basis::Hourly, "1000", "JPY", Overtime::default())];
        let accruals = run(&Calendar::empty(), full_time(), &versions, &[work("2026-11-09", Some(1801))]);
        assert_eq!(accruals[0].amount, Some(decimal("500")), "yen have no minor unit");
    }

    #[test]
    fn totals_keep_each_currency_apart() {
        let versions = [
            version(1, "2026-01-01", Basis::Hourly, "10", "USD", Overtime::default()),
            version(2, "2026-11-11", Basis::Hourly, "9", "EUR", Overtime::default()),
        ];
        let accruals = run(
            &Calendar::empty(),
            full_time(),
            &versions,
            &[work("2026-11-09", hours(8)), work("2026-11-10", hours(8)), work("2026-11-11", hours(8))],
        );
        let range = Range {
            from: date("2026-11-09"),
            to: date("2026-11-15"),
        };
        let pieces = [Priced {
            entry: 1,
            date: date("2026-11-10"),
            unit: "page".to_string(),
            quantity: decimal("3"),
            task_group: None,
            status: PieceStatus::Accrued,
            rate: Some(piece::RateRef {
                id: 1,
                rate: decimal("5"),
                currency: "EUR".to_string(),
            }),
            amount: Some(decimal("15")),
        }];
        let adjustments = vec![
            Counted {
                id: 1,
                date: date("2026-11-12"),
                kind: adjustment::Kind::Bonus,
                amount: decimal("100"),
                currency: "USD".to_string(),
                note: "Release".to_string(),
            },
            Counted {
                id: 2,
                date: date("2026-11-13"),
                kind: adjustment::Kind::Deduction,
                amount: decimal("30.50"),
                currency: "USD".to_string(),
                note: "Advance".to_string(),
            },
            Counted {
                id: 3,
                date: date("2026-11-13"),
                kind: adjustment::Kind::Deduction,
                amount: decimal("200"),
                currency: "GBP".to_string(),
                note: "Equipment".to_string(),
            },
        ];
        let figures = Figures {
            days: accruals,
            pieces: pieces.to_vec(),
            adjustments,
        };
        let summary = summarize(Uuid::nil(), &range, figures, &HashMap::new(), Vec::new(), &Money::default());
        let totals: Vec<(&str, &str, &str, &str, &str)> = summary
            .totals
            .iter()
            .map(|total| {
                (
                    total.currency.as_str(),
                    total.amount.as_str(),
                    total.piece_amount.as_str(),
                    total.bonus_amount.as_str(),
                    total.deduction_amount.as_str(),
                )
            })
            .collect();
        assert_eq!(
            totals,
            [
                ("EUR", "87.00", "15.00", "0.00", "0.00"),
                ("GBP", "-200.00", "0.00", "0.00", "200.00"),
                ("USD", "229.50", "0.00", "100.00", "30.50"),
            ],
            "a piece and a bonus add to their own currency, a deduction takes from it, and a total may go below zero"
        );
        assert_eq!(
            summary.adjustments[1].amount, "30.50",
            "a deduction is written positive, its kind says which way"
        );
    }

    #[test]
    fn frozen_figures_keep_every_amount_exact() {
        // Floats would turn 0.1 into 0.1000000000000000055511151231257827: the
        // frozen document writes every decimal as a string and reads it back
        // to the same value.
        let versions = [version(1, "2026-01-01", Basis::Daily, "100.1", "USD", Overtime::default())];
        let days = run(&Calendar::empty(), full_time(), &versions, &[work("2026-11-09", Some(1801))]);
        let figures = Figures {
            days,
            pieces: vec![Priced {
                entry: 1,
                date: date("2026-11-10"),
                unit: "page".to_string(),
                quantity: decimal("0.1"),
                task_group: Some(4),
                status: PieceStatus::Accrued,
                rate: Some(piece::RateRef {
                    id: 1,
                    rate: decimal("3.3333"),
                    currency: "USD".to_string(),
                }),
                amount: Some(decimal("0.33")),
            }],
            adjustments: vec![Counted {
                id: 1,
                date: date("2026-11-11"),
                kind: adjustment::Kind::Bonus,
                amount: decimal("0.10"),
                currency: "USD".to_string(),
                note: "a dime".to_string(),
            }],
        };
        let value = serde_json::to_value(&figures).unwrap();
        let line = &value["days"][0]["lines"][0];
        for field in ["share", "rate", "multiplier", "amount"] {
            assert!(line[field].is_string(), "{field} is a string: {line}");
        }
        assert!(value["days"][0]["amount"].is_string());
        assert_eq!(value["pieces"][0]["quantity"], "0.1");
        assert_eq!(value["pieces"][0]["rate"]["rate"], "3.3333");
        assert!(value["pieces"][0]["amount"].is_string());
        assert_eq!(value["adjustments"][0]["amount"], "0.10");
        let back: Figures = serde_json::from_value(value).unwrap();
        assert_eq!(back, figures);
    }

    #[test]
    fn a_range_inside_frozen_figures_adds_up_from_its_own_parts() {
        let versions = [version(1, "2026-01-01", Basis::Monthly, "5000", "EUR", Overtime::default())];
        let month: Vec<Worked> = (1..=30).map(|day| work(&format!("2026-11-{day:02}"), hours(8))).collect();
        let figures = Figures {
            days: run(&Calendar::empty(), full_time(), &versions, &month),
            ..Figures::default()
        };
        let total = |from: &str, to: &str| -> Decimal {
            let part = figures.within(date(from), date(to));
            let range = Range {
                from: date(from),
                to: date(to),
            };
            summarize(Uuid::nil(), &range, part, &HashMap::new(), Vec::new(), &Money::default())
                .totals
                .first()
                .map(|total| total.amount.parse().unwrap())
                .unwrap_or_default()
        };
        assert_eq!(total("2026-11-01", "2026-11-30"), decimal("5000"));
        assert_eq!(
            total("2026-11-01", "2026-11-15") + total("2026-11-16", "2026-11-30"),
            decimal("5000"),
            "two halves of a month add up to the month"
        );
    }

    #[test]
    fn the_open_parts_of_a_range_are_what_no_close_covers() {
        let range = |from: &str, to: &str| Range {
            from: date(from),
            to: date(to),
        };
        let spans = |parts: Vec<Range>| -> Vec<(NaiveDate, NaiveDate)> { parts.into_iter().map(|part| (part.from, part.to)).collect() };
        let closed = [(date("2026-10-01"), date("2026-10-31")), (date("2026-11-01"), date("2026-11-15"))];
        assert_eq!(
            spans(open_parts(&range("2026-09-20", "2026-11-20"), &closed)),
            [(date("2026-09-20"), date("2026-09-30")), (date("2026-11-16"), date("2026-11-20"))]
        );
        assert!(open_parts(&range("2026-10-05", "2026-11-10"), &closed).is_empty(), "wholly closed");
        assert_eq!(
            spans(open_parts(&range("2026-12-01", "2026-12-31"), &closed)),
            [(date("2026-12-01"), date("2026-12-31"))],
            "untouched"
        );
    }

    #[test]
    fn the_wire_names_are_the_contract() {
        assert_eq!(serde_json::to_value(Status::NoTerms).unwrap(), "no_terms");
        assert_eq!(serde_json::to_value(LineKind::Salary).unwrap(), "salary");
        assert_eq!(serde_json::to_value(Rule::RestDay).unwrap(), "rest_day");
        assert_eq!(serde_json::to_value(LineKind::OvertimePremium).unwrap(), "overtime_premium");
    }
}
