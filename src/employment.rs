//! Employment: how much of a full day a person owes, and from when (ADR 0030).
//!
//! `GET` and `POST /api/v1/users/{id}/employment`, and
//! `GET /api/v1/me/employment` for the person it is about.
//!
//! The norm is the calendar, the installation's full day, and the person's
//! share of it (ADR 0017). The share used to be one column, and leaving was
//! not recorded at all - so a part-timer moved to full time back-dated moved
//! the norm of every month before, and somebody who left mid-month owed that
//! month's whole norm. Both are now one history, kept the way pay terms are
//! ([`crate::history`]): versions with a first date and no last one, appended
//! to and never rewritten. A version gives the share owed from its date, or
//! says the person is not employed from it - they left, or were not taken on
//! yet. Every norm on every screen asks [`Employment::share_on`].
//!
//! Two things differ from the terms, because a norm has a default and money
//! does not:
//!
//! * **A version may start "from the start"** (`effective_from` null): before
//!   every dated version, as far back as the person's days go. That is how a
//!   share that was always so is said, and how a hire is: not employed from
//!   the start, then employed from the date they were taken on.
//! * **A date no version covers owes a full day**, as every date did before
//!   the history existed. An account's days routinely begin before anybody
//!   records anything about it - a year imported from kasl - and a hire the
//!   server was never told of is no reason for them to owe nothing: read that
//!   way, every hour of them would be priced as overtime past a norm of zero.
//!
//! An account and an employment are different facts. Whether an account may
//! sign in and send days is a switch (`users.active`); whether a date owed
//! hours is history. The one place they meet is the administrator's switch:
//! deactivating an account records leaving from that day, and reactivating it
//! records rejoining, unless the history already says so.

use std::collections::HashMap;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
};
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::{PgExecutor, PgPool};
use uuid::Uuid;

use crate::{
    app::AppState,
    audit,
    calendar::Norm,
    error::ApiError,
    history::{self, Standing, Versioned},
    login::CurrentUser,
    pay::terms::clean_note,
    team::may_read,
};

/// The most decimal places a share may carry: the column is `numeric(4, 3)`,
/// and a fourth place would be rounded away by it unseen.
const SHARE_SCALE: u32 = 3;

/// The largest share of a full day anybody owes.
const SHARE_MAX: i64 = 2;

/// Where a version starts, for the rule that orders them: "from the start"
/// comes before every date.
fn start_of(effective_from: Option<NaiveDate>) -> NaiveDate {
    effective_from.unwrap_or(NaiveDate::MIN)
}

/// One version of a person's employment, as stored.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Version {
    pub id: i64,
    pub user_id: Uuid,
    /// `None`: from the start, before every dated version.
    pub effective_from: Option<NaiveDate>,
    /// The share of a full day owed from `effective_from`; `None` when the
    /// person is not employed from it.
    pub work_rate: Option<Decimal>,
    /// The account is switched off once `effective_from` has come (ADR 0038).
    pub close_account: bool,
    /// When it was.
    pub account_closed_at: Option<DateTime<Utc>>,
    pub note: Option<String>,
    /// `None` where the server wrote the version itself.
    pub recorded_by: Option<Uuid>,
    pub recorded_by_name: Option<String>,
    pub recorded_at: DateTime<Utc>,
}

impl Versioned for Version {
    fn id(&self) -> i64 {
        self.id
    }
    fn effective_from(&self) -> NaiveDate {
        start_of(self.effective_from)
    }
}

/// A version as the norm reads it: when, and what it owes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::FromRow)]
pub struct Span {
    pub id: i64,
    /// `None`: from the start.
    pub effective_from: Option<NaiveDate>,
    pub work_rate: Option<Decimal>,
}

impl Versioned for Span {
    fn id(&self) -> i64 {
        self.id
    }
    fn effective_from(&self) -> NaiveDate {
        start_of(self.effective_from)
    }
}

/// One person's employment, as every norm reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Employment {
    spans: Vec<Span>,
}

impl Employment {
    pub fn new(spans: Vec<Span>) -> Self {
        Self { spans }
    }

    /// Employed at one share from the start. What a test, or a caller
    /// describing a share rather than a person, starts from.
    pub fn constant(share: Decimal) -> Self {
        Self::new(vec![Span {
            id: 0,
            effective_from: None,
            work_rate: Some(share),
        }])
    }

    /// The share of a full day owed on `date`: zero while the person is not
    /// employed, and a full day where no version says anything. The one
    /// answer every norm uses.
    pub fn share_on(&self, date: NaiveDate) -> Decimal {
        match history::in_force(&self.spans, date) {
            Some(span) => span.work_rate.unwrap_or(Decimal::ZERO),
            None => Decimal::ONE,
        }
    }

    /// Whether the person was employed on `date`, at any share.
    pub fn employed_on(&self, date: NaiveDate) -> bool {
        history::in_force(&self.spans, date).is_none_or(|span| span.work_rate.is_some())
    }

    /// The share a person is described by on `date`, never used to compute a
    /// norm: the one owed, or - while they are not employed - the last one
    /// they had before it, or the first they had after. A screen saying "part
    /// time" about a month reads this.
    pub fn share_as_of(&self, date: NaiveDate) -> Decimal {
        if self.employed_on(date) {
            return self.share_on(date);
        }
        let mut ordered: Vec<&Span> = self.spans.iter().collect();
        ordered.sort_by_key(|span| (span.effective_from(), span.id));
        let before = ordered
            .iter()
            .rev()
            .filter(|span| span.effective_from() <= date)
            .find_map(|span| span.work_rate);
        before.or_else(|| ordered.iter().find_map(|span| span.work_rate)).unwrap_or(Decimal::ONE)
    }

    /// The versions, in no particular order.
    pub fn spans(&self) -> &[Span] {
        &self.spans
    }

    /// One person's history.
    pub async fn load<'c>(executor: impl PgExecutor<'c>, user_id: Uuid) -> Result<Self, ApiError> {
        let spans = sqlx::query_as("SELECT id, effective_from, work_rate FROM employment WHERE user_id = $1")
            .bind(user_id)
            .fetch_all(executor)
            .await?;
        Ok(Self::new(spans))
    }

    /// Several people's, in one query: a team table asks for a dozen at once.
    /// A person with no history is absent from the map; the default in its
    /// place owes a full day, like any [`Employment`] with no version.
    pub async fn load_many(pool: &PgPool, ids: &[Uuid]) -> Result<HashMap<Uuid, Self>, ApiError> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows: Vec<(Uuid, i64, Option<NaiveDate>, Option<Decimal>)> =
            sqlx::query_as("SELECT user_id, id, effective_from, work_rate FROM employment WHERE user_id = ANY($1)")
                .bind(ids)
                .fetch_all(pool)
                .await?;
        let mut histories: HashMap<Uuid, Self> = HashMap::new();
        for (user_id, id, effective_from, work_rate) in rows {
            histories.entry(user_id).or_default().spans.push(Span { id, effective_from, work_rate });
        }
        Ok(histories)
    }
}

// Writing --------------------------------------------------------------------

/// A version checked and ready to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    /// `None`: from the start.
    pub effective_from: Option<NaiveDate>,
    /// `None` records that the person is not employed from the date.
    pub work_rate: Option<Decimal>,
    /// Switch the account off once the date has come (ADR 0038).
    pub close_account: bool,
    pub note: Option<String>,
}

/// Writes one version, and answers its id.
///
/// The one insert into `employment`: the administrator's endpoint, the account
/// switch and the demo all come through here, so every history is written the
/// same way.
pub async fn write<'c, E>(executor: E, user_id: Uuid, version: &Checked, recorded_by: Option<Uuid>) -> Result<i64, sqlx::Error>
where
    E: PgExecutor<'c>,
{
    sqlx::query_scalar(
        "INSERT INTO employment (user_id, effective_from, work_rate, close_account, note, recorded_by)
         VALUES ($1, $2, $3, $4, $5, $6)
         RETURNING id",
    )
    .bind(user_id)
    .bind(version.effective_from)
    .bind(version.work_rate)
    .bind(version.close_account)
    .bind(version.note.as_deref())
    .bind(recorded_by)
    .fetch_one(executor)
    .await
}

/// What the account switch records, given the history and the day it was
/// thrown: leaving from today for somebody employed today, rejoining at the
/// last share they had for somebody who is not. Nothing when the history
/// already says it - a leaving date recorded in advance stands, and so does a
/// return.
///
/// Versions starting after today are left as they are: a change planned for
/// next month is the administrator's to keep or correct, not the switch's to
/// guess about.
pub fn on_switch(employment: &Employment, today: NaiveDate, active: bool) -> Option<Checked> {
    match (active, employment.employed_on(today)) {
        (false, true) => Some(Checked {
            effective_from: Some(today),
            work_rate: None,
            // The switch this records is what closed it.
            close_account: false,
            note: Some("Account deactivated".to_string()),
        }),
        (true, false) => Some(Checked {
            effective_from: Some(today),
            work_rate: Some(employment.share_as_of(today)),
            close_account: false,
            note: Some("Account reactivated".to_string()),
        }),
        _ => None,
    }
}

// The API --------------------------------------------------------------------

/// Whether a version gives a share, or says the person is not employed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Employed,
    /// Left, or not taken on yet: owes nothing.
    NotEmployed,
}

/// A person's employment, newest first, with where each version stands.
#[derive(Debug, Serialize)]
pub struct History {
    pub user_id: Uuid,
    /// The day each `state` was read on: the server's date (ADR 0003).
    pub as_of: NaiveDate,
    /// Whether the person is employed on `as_of`, and the share they owe -
    /// zero when they are not.
    pub employed: bool,
    pub work_rate: Decimal,
    /// Latest start first, "from the start" last; of two with one start, the
    /// later recorded first.
    pub versions: Vec<VersionView>,
}

/// One version as the API answers it.
#[derive(Debug, Serialize)]
pub struct VersionView {
    pub id: i64,
    /// `null`: from the start.
    pub effective_from: Option<NaiveDate>,
    pub status: Status,
    /// The share of a full day; absent when the person is not employed.
    pub work_rate: Option<Decimal>,
    /// Whether the account is switched off once `effective_from` has come.
    pub close_account: bool,
    /// When the server did that, if it has.
    pub account_closed_at: Option<DateTime<Utc>>,
    pub note: Option<String>,
    pub state: Standing,
    pub recorded_at: DateTime<Utc>,
    /// Who entered it; absent where the server wrote it itself.
    pub recorded_by: Option<Recorder>,
}

#[derive(Debug, Serialize)]
pub struct Recorder {
    pub id: Uuid,
    pub name: String,
}

/// A version to record: a share from a date, or that the person is not
/// employed from it.
///
/// Unknown fields are refused, as on pay terms: a typo in an optional field's
/// name would otherwise vanish without a word.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewVersion {
    /// A date, or `null` for "from the start". Required either way: a request
    /// that forgot the date must not be read as reaching back over everything.
    #[serde(deserialize_with = "Option::deserialize")]
    pub effective_from: Option<NaiveDate>,
    #[serde(default)]
    pub work_rate: Option<Decimal>,
    /// `false` records that the person is not employed from
    /// `effective_from`: they left, or were not taken on yet. Said in so many
    /// words rather than read from a missing share: a request that forgot the
    /// share must not be taken for somebody leaving.
    #[serde(default = "employed_by_default")]
    pub employed: bool,
    /// Whether the account is switched off once the date has come. Left out, a
    /// leaving recorded ahead closes the account and one recorded after the
    /// fact does not: by then the account is what the administrator made it.
    #[serde(default)]
    pub close_account: Option<bool>,
    #[serde(default)]
    pub note: Option<String>,
}

fn employed_by_default() -> bool {
    true
}

impl NewVersion {
    /// Everything a version says, checked before anything is written. `today`
    /// is what tells a leaving recorded ahead from one recorded after it.
    pub fn check(self, today: NaiveDate) -> Result<Checked, ApiError> {
        let work_rate = match (self.work_rate, self.employed) {
            (Some(_), false) => return Err(ApiError::bad_request("somebody not employed owes no share: leave work_rate out")),
            (None, true) => return Err(ApiError::bad_request("give the share of a full day as work_rate, or \"employed\": false")),
            (None, false) => None,
            (Some(share), true) => Some(parse_share(share)?),
        };
        let close_account = match (self.close_account, self.effective_from) {
            (Some(true), _) if self.employed => {
                return Err(ApiError::bad_request(
                    "close_account goes with \"employed\": false: an account is closed when somebody leaves",
                ));
            }
            (Some(true), None) => return Err(ApiError::bad_request("close_account needs a date to close the account on: give effective_from")),
            (Some(asked), _) => asked,
            (None, from) => !self.employed && from.is_some_and(|date| date > today),
        };
        Ok(Checked {
            effective_from: self.effective_from,
            work_rate,
            close_account,
            note: clean_note(self.note)?,
        })
    }
}

/// Refuses a share the column would change or cannot hold.
fn parse_share(share: Decimal) -> Result<Decimal, ApiError> {
    if share < Decimal::ZERO || share > Decimal::from(SHARE_MAX) {
        return Err(ApiError::bad_request("a share of a full day is between 0 and 2"));
    }
    let share = share.normalize();
    if share.scale() > SHARE_SCALE {
        return Err(ApiError::bad_request(format!(
            "work_rate has more than {SHARE_SCALE} decimal places, and would be rounded"
        )));
    }
    Ok(share)
}

/// Every version of a person's employment, newest start first.
async fn versions_of(pool: &PgPool, user_id: Uuid) -> Result<Vec<Version>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT e.id, e.user_id, e.effective_from, e.work_rate, e.close_account, c.closed_at AS account_closed_at, e.note,
                e.recorded_by, r.display_name AS recorded_by_name, e.recorded_at
         FROM employment e
         LEFT JOIN account_closures c ON c.version_id = e.id
         LEFT JOIN users r ON r.id = e.recorded_by
         WHERE e.user_id = $1
         ORDER BY e.effective_from DESC NULLS LAST, e.id DESC",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?)
}

/// A person's history as the API answers it.
pub async fn history_of(pool: &PgPool, user_id: Uuid) -> Result<History, ApiError> {
    let versions = versions_of(pool, user_id).await?;
    let today = Norm::today(pool).await?;
    let employment = Employment::new(
        versions
            .iter()
            .map(|version| Span {
                id: version.id,
                effective_from: version.effective_from,
                work_rate: version.work_rate,
            })
            .collect(),
    );
    Ok(History {
        user_id,
        as_of: today,
        employed: employment.employed_on(today),
        work_rate: employment.share_on(today),
        versions: versions
            .iter()
            .map(|version| VersionView {
                id: version.id,
                effective_from: version.effective_from,
                status: if version.work_rate.is_some() { Status::Employed } else { Status::NotEmployed },
                work_rate: version.work_rate,
                close_account: version.close_account,
                account_closed_at: version.account_closed_at,
                note: version.note.clone(),
                state: history::standing(version, &versions, today),
                recorded_at: version.recorded_at,
                recorded_by: version.recorded_by.map(|id| Recorder {
                    id,
                    name: version.recorded_by_name.clone().unwrap_or_default(),
                }),
            })
            .collect(),
    })
}

/// Somebody's employment. Administrators, and the managers who see the
/// person's days: the share is what their norm is made of, and the team table
/// already shows it.
pub async fn of_user(State(state): State<AppState>, user: CurrentUser, Path(target): Path<Uuid>) -> Result<impl IntoResponse, ApiError> {
    crate::admin::require_manager_or_admin(&user)?;
    if !may_read(&state.pool, user.reader(), target).await? {
        // Not "no such user": a manager probing ids should not be able to
        // tell a person in another department from one who does not exist.
        return Err(ApiError::new(StatusCode::NOT_FOUND, "no such user"));
    }
    Ok(Json(history_of(&state.pool, target).await?))
}

/// The person's own employment.
pub async fn mine(State(state): State<AppState>, user: CurrentUser) -> Result<impl IntoResponse, ApiError> {
    Ok(Json(history_of(&state.pool, user.user_id).await?))
}

/// Records a version of somebody's employment. Administrators only.
///
/// Answers `201` with the whole history, because one version can change the
/// state of another: the one it corrects becomes `superseded`.
pub async fn record(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(target): Path<Uuid>,
    Json(input): Json<NewVersion>,
) -> Result<impl IntoResponse, ApiError> {
    user.require_admin()?;
    let version = input.check(Norm::today(&state.pool).await?)?;
    let email = crate::pay::terms::email_of(&state.pool, target).await?;
    // Said now, while somebody is there to read it, rather than on a morning two
    // weeks from here when the account would be left on without a word.
    if version.close_account && crate::admin::is_last_admin(&state.pool, target).await? {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "this is the only administrator; promote someone else first, or send \"close_account\": false to keep the account on",
        ));
    }

    let id = write(&state.pool, target, &version, Some(user.user_id)).await?;
    let history = history_of(&state.pool, target).await?;
    let corrects = history
        .versions
        .iter()
        .filter(|other| other.effective_from == version.effective_from && other.id < id)
        .map(|other| other.id)
        .max();

    tracing::info!(user = %target, version = id, by = %user.user_id, "recorded employment");
    audit::Entry::new(audit::action::EMPLOYMENT_RECORDED)
        .by(user.user_id)
        .by_email(&user.email)
        .on(target)
        .labelled(email)
        .with(serde_json::json!({
            "version": id,
            "effective_from": version.effective_from,
            "work_rate": version.work_rate,
            "employed": version.work_rate.is_some(),
            "close_account": version.close_account,
            "corrects": corrects,
        }))
        .record(&state.pool)
        .await;

    Ok((StatusCode::CREATED, Json(history)))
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

    /// A span: `from` is a date, or `"start"`.
    fn span(id: i64, from: &str, share: Option<&str>) -> Span {
        Span {
            id,
            effective_from: (from != "start").then(|| date(from)),
            work_rate: share.map(decimal),
        }
    }

    #[test]
    fn a_date_nothing_covers_owes_a_full_day() {
        // A year imported from before anybody recorded anything about the
        // person owes what every date did before the history existed.
        assert_eq!(Employment::default().share_on(date("2025-11-03")), Decimal::ONE);
        assert!(Employment::default().employed_on(date("2025-11-03")));
        // Half time from September: August is not touched.
        let employment = Employment::new(vec![span(1, "2026-09-01", Some("0.5"))]);
        assert_eq!(employment.share_on(date("2026-08-31")), Decimal::ONE);
        assert_eq!(employment.share_on(date("2026-09-01")), decimal("0.5"));
    }

    #[test]
    fn a_share_from_the_start_covers_every_date_before_the_first_dated_one() {
        let employment = Employment::new(vec![span(1, "start", Some("0.6")), span(2, "2026-09-01", Some("1"))]);
        assert_eq!(employment.share_on(date("2019-01-01")), decimal("0.6"));
        assert_eq!(employment.share_on(date("2026-08-31")), decimal("0.6"));
        assert_eq!(employment.share_on(date("2026-09-01")), Decimal::ONE);
    }

    #[test]
    fn a_hire_is_not_being_employed_from_the_start_and_leaving_stops_the_norm() {
        let employment = Employment::new(vec![span(1, "start", None), span(2, "2026-03-02", Some("1")), span(3, "2026-11-20", None)]);
        assert_eq!(employment.share_on(date("2026-03-01")), Decimal::ZERO, "not hired yet");
        assert_eq!(employment.share_on(date("2026-03-02")), Decimal::ONE, "owed from the first day");
        assert_eq!(employment.share_on(date("2026-11-19")), Decimal::ONE, "the last day worked");
        assert_eq!(employment.share_on(date("2026-11-20")), Decimal::ZERO, "the day they left owes nothing");
        assert!(!employment.employed_on(date("2026-11-25")));
    }

    #[test]
    fn a_change_of_share_leaves_the_dates_before_it_alone() {
        // The defect the history exists for: half time moved to full time
        // from March no longer reaches back into February.
        let employment = Employment::new(vec![span(1, "start", Some("0.5")), span(2, "2026-03-01", Some("1"))]);
        assert_eq!(employment.share_on(date("2026-02-27")), decimal("0.5"));
        assert_eq!(employment.share_on(date("2026-03-02")), Decimal::ONE);
    }

    #[test]
    fn a_correction_from_the_start_takes_over_every_date_it_covers() {
        let employment = Employment::new(vec![span(1, "start", Some("1")), span(2, "start", Some("0.5"))]);
        assert_eq!(employment.share_on(date("2026-01-01")), decimal("0.5"), "the later recorded wins");
    }

    #[test]
    fn a_return_is_a_later_version() {
        let employment = Employment::new(vec![span(1, "2026-05-01", None), span(2, "2026-09-01", Some("0.8"))]);
        assert_eq!(employment.share_on(date("2026-04-30")), Decimal::ONE, "before anything was said");
        assert_eq!(employment.share_on(date("2026-06-15")), Decimal::ZERO);
        assert_eq!(employment.share_on(date("2026-09-01")), decimal("0.8"));
    }

    #[test]
    fn zero_is_employed_with_no_norm_and_not_the_same_as_gone() {
        let employment = Employment::new(vec![span(1, "start", Some("0"))]);
        assert!(employment.employed_on(date("2026-02-01")));
        assert_eq!(employment.share_on(date("2026-02-01")), Decimal::ZERO);
    }

    #[test]
    fn a_person_is_described_by_the_share_they_had() {
        let employment = Employment::new(vec![span(1, "start", None), span(2, "2026-01-01", Some("0.6")), span(3, "2026-05-01", None)]);
        assert_eq!(employment.share_as_of(date("2026-03-01")), decimal("0.6"));
        assert_eq!(
            employment.share_as_of(date("2026-08-01")),
            decimal("0.6"),
            "the last share, not zero, once gone"
        );
        assert_eq!(employment.share_as_of(date("2025-08-01")), decimal("0.6"), "the first, before the hire");
        assert_eq!(Employment::default().share_as_of(date("2026-01-01")), Decimal::ONE);
    }

    #[test]
    fn the_switch_records_leaving_and_rejoining_only_when_the_history_does_not_say_so() {
        let today = date("2026-11-30");
        let employed = Employment::new(vec![span(1, "start", Some("0.5"))]);
        let left = on_switch(&employed, today, false).expect("deactivating somebody employed records leaving");
        assert_eq!((left.effective_from, left.work_rate), (Some(today), None));
        assert_eq!(on_switch(&employed, today, true), None, "reactivating somebody employed changes nothing");
        assert!(
            on_switch(&Employment::default(), today, false).is_some(),
            "a person with no history is employed"
        );

        // Leaving recorded in advance stands: the switch does not move it.
        let gone = Employment::new(vec![span(1, "start", Some("0.5")), span(2, "2026-11-20", None)]);
        assert_eq!(on_switch(&gone, today, false), None);
        let back = on_switch(&gone, today, true).expect("reactivating somebody gone records a return");
        assert_eq!(back.work_rate, Some(decimal("0.5")), "at the share they had");

        let never = Employment::new(vec![span(1, "start", None)]);
        let back = on_switch(&never, today, true).expect("somebody never employed is taken on");
        assert_eq!(back.work_rate, Some(Decimal::ONE), "at a full day, as a new account");
    }

    #[test]
    fn a_version_gives_a_share_or_says_not_employed_never_both_or_neither() {
        let new = |work_rate: Option<&str>, employed: bool| NewVersion {
            effective_from: Some(date("2026-12-01")),
            work_rate: work_rate.map(decimal),
            employed,
            close_account: None,
            note: None,
        };
        assert_eq!(new(Some("0.5"), true).check(date("2026-11-30")).unwrap().work_rate, Some(decimal("0.5")));
        assert_eq!(new(None, false).check(date("2026-11-30")).unwrap().work_rate, None);
        assert!(new(Some("0.5"), false).check(date("2026-11-30")).is_err());
        assert!(new(None, true).check(date("2026-11-30")).is_err(), "a forgotten share is not leaving");
        assert!(new(Some("2.5"), true).check(date("2026-11-30")).is_err());
        assert!(new(Some("-0.1"), true).check(date("2026-11-30")).is_err());
        assert!(
            new(Some("0.3333"), true).check(date("2026-11-30")).is_err(),
            "a fourth place would be rounded away"
        );
        assert!(new(Some("0.333"), true).check(date("2026-11-30")).is_ok());
    }

    #[test]
    fn a_leaving_recorded_ahead_closes_the_account_and_one_after_the_fact_does_not() {
        let leaving = |from: Option<&str>, employed: bool, close_account: Option<bool>| {
            NewVersion {
                effective_from: from.map(date),
                work_rate: employed.then_some(Decimal::ONE),
                employed,
                close_account,
                note: None,
            }
            .check(date("2026-11-30"))
            .map(|version| version.close_account)
        };
        assert!(leaving(Some("2026-12-01"), false, None).unwrap(), "tomorrow is ahead");
        assert!(
            !leaving(Some("2026-11-30"), false, None).unwrap(),
            "today, the account is what the administrator made it"
        );
        assert!(!leaving(None, false, None).unwrap(), "not taken on yet is not leaving");
        assert!(!leaving(Some("2026-12-01"), true, None).unwrap(), "a change of share closes nothing");
        // Said outright, it is what was said.
        assert!(!leaving(Some("2026-12-01"), false, Some(false)).unwrap());
        assert!(leaving(Some("2026-11-30"), false, Some(true)).unwrap());
        assert!(leaving(Some("2026-12-01"), true, Some(true)).is_err(), "somebody who stays keeps their account");
        assert!(leaving(None, false, Some(true)).is_err(), "there is no date to close it on");
    }

    #[test]
    fn the_start_is_said_not_assumed() {
        let parsed: NewVersion = serde_json::from_str(r#"{"effective_from": "2026-12-01", "work_rate": 0.5}"#).unwrap();
        assert!(parsed.employed, "a share alone is a version of somebody employed");
        let start: NewVersion = serde_json::from_str(r#"{"effective_from": null, "work_rate": 0.5}"#).unwrap();
        assert_eq!(start.effective_from, None);
        assert!(
            serde_json::from_str::<NewVersion>(r#"{"work_rate": 0.5}"#).is_err(),
            "a forgotten date must not reach back over everything"
        );
    }

    #[test]
    fn the_wire_names_are_the_contract() {
        assert_eq!(serde_json::to_value(Status::Employed).unwrap(), "employed");
        assert_eq!(serde_json::to_value(Status::NotEmployed).unwrap(), "not_employed");
    }
}
