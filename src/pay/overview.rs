//! Everybody's pay at once: the first screen of whoever keeps it (ADR 0034).
//!
//! `GET /api/v1/finance/overview?from&to` answers, for every person, the terms
//! in force today, the version that takes over next if one is waiting, and
//! what the range came to - and the range's totals for everybody.
//!
//! The same figures the per-person routes answer, from the same functions: a
//! total here and the total on somebody's own page cannot differ. What is
//! left out is the date-by-date detail, which is read one person at a time.
//!
//! One request and one audit entry. Asking each person's two routes instead
//! would write two entries per person every time the screen opened, and the
//! log's answer to "who looked at my pay" would drown in page loads.

use axum::{
    Json,
    extract::{Query, State},
    response::IntoResponse,
};
use chrono::NaiveDate;
use serde::Serialize;
use uuid::Uuid;

use super::{
    access::{self, Person},
    accrual::{self, NotAccrued, Total},
    period,
    rates::{InBase, Money},
    terms::{self, Version, VersionView},
};
use crate::{
    app::AppState,
    audit,
    calendar::Norm,
    error::ApiError,
    login::CurrentUser,
    me::{Range, validate_range},
};

/// Everybody's pay over a range.
#[derive(Debug, Serialize)]
pub struct Overview {
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// The day "current" and "next" were read on.
    pub as_of: NaiveDate,
    /// What the range came to for everybody, one entry per currency.
    pub totals: Vec<Total>,
    /// The same money read in the base currency; absent without one
    /// (ADR 0036).
    pub in_base: Option<InBase>,
    /// Everybody, by name, deactivated people included: a leaver is still
    /// paid for their last month.
    pub people: Vec<PersonPay>,
}

/// One person's pay in outline.
#[derive(Debug, Serialize)]
pub struct PersonPay {
    #[serde(flatten)]
    pub person: Person,
    /// The terms in force today; absent when none are.
    pub terms: Option<VersionView>,
    /// The version that takes over next, when one with a later start is
    /// recorded already.
    pub next_terms: Option<VersionView>,
    pub totals: Vec<Total>,
    pub in_base: Option<InBase>,
    pub not_accrued: NotAccrued,
}

/// The version that takes over next: of those starting after `today`, the one
/// with the earliest start, as corrected.
fn next_after(versions: &[Version], today: NaiveDate) -> Option<&Version> {
    let start = versions.iter().map(|version| version.effective_from).filter(|start| *start > today).min()?;
    terms::in_force(versions, start)
}

/// Everybody's terms and what a range came to. The finance privilege's.
pub async fn show(State(state): State<AppState>, user: CurrentUser, Query(range): Query<Range>) -> Result<impl IntoResponse, ApiError> {
    user.require_finance()?;
    validate_range(&range)?;

    let today = Norm::today(&state.pool).await?;
    let everybody = access::everybody(&state.pool).await?;
    let ids: Vec<Uuid> = everybody.iter().map(|person| person.id).collect();
    let versions = terms::versions_for(&state.pool, &ids).await?;
    let with_money = period::people_with_money(&state.pool, range.from, range.to).await?;
    // Read once for everybody: two hundred people's accruals are not two
    // hundred readings of the rates.
    let money = Money::load(&state.pool, range.to).await?;

    let mut people = Vec::with_capacity(everybody.len());
    for person in everybody {
        let versions = versions.get(&person.id).map(Vec::as_slice).unwrap_or_default();
        let view = |version: &Version| VersionView::of(version, versions, today, &money.currencies);
        let (totals, in_base, not_accrued) = if with_money.contains(&person.id) {
            let accruals = accrual::accruals_for(&state.pool, person.id, &range, &money).await?;
            (accruals.totals, accruals.in_base, accruals.not_accrued)
        } else {
            (Vec::new(), money.in_base([]), NotAccrued::default())
        };
        people.push(PersonPay {
            terms: terms::in_force(versions, today).map(view),
            next_terms: next_after(versions, today).map(view),
            person,
            totals,
            in_base,
            not_accrued,
        });
    }

    // The range and the number of people, never an amount (ADR 0027).
    audit::Entry::new(audit::action::PAY_OVERVIEW_VIEWED)
        .by(user.user_id)
        .by_email(&user.email)
        .with(serde_json::json!({ "from": range.from, "to": range.to, "people": people.len() }))
        .record(&state.pool)
        .await;

    Ok(Json(Overview {
        from: range.from,
        to: range.to,
        as_of: today,
        totals: accrual::added_up(people.iter().flat_map(|person| &person.totals), &money.currencies),
        in_base: money.added_up_in_base(people.iter().filter_map(|person| person.in_base.as_ref())),
        people,
    }))
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};
    use rust_decimal::Decimal;

    use super::*;
    use crate::pay::{overtime::Overtime, terms::Basis};

    fn version(id: i64, effective_from: &str) -> Version {
        Version {
            id,
            user_id: Uuid::nil(),
            effective_from: effective_from.parse().expect("a calendar date"),
            basis: Basis::Monthly,
            rate: Decimal::from(3000),
            currency: "EUR".to_string(),
            note: None,
            recorded_by: Uuid::nil(),
            recorded_by_name: "books".to_string(),
            recorded_at: DateTime::<Utc>::UNIX_EPOCH,
            overtime: Overtime::default(),
        }
    }

    #[test]
    fn the_next_version_is_the_nearest_one_as_corrected() {
        let today = "2026-12-11".parse().unwrap();
        let next = |versions: &[Version]| next_after(versions, today).map(|version| version.id);

        assert_eq!(next(&[]), None);
        assert_eq!(
            next(&[version(1, "2026-01-01"), version(2, "2026-12-11")]),
            None,
            "one starting today is in force already"
        );
        assert_eq!(
            next(&[version(1, "2027-06-01"), version(2, "2027-01-01")]),
            Some(2),
            "the nearest, not the last recorded"
        );
        assert_eq!(next(&[version(1, "2027-01-01"), version(2, "2027-01-01")]), Some(2), "and its correction");
    }
}
