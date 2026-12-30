//! Notifications: the server tells the person a fact is about.
//!
//! Everything said before this milestone was said to a manager - on the
//! dashboard (ADR 0018), in a team's chat (ADR 0019). The person an alert is
//! about heard nothing, including about the one alert they can fix: a day the
//! server has held open for seventeen hours is usually a close kasl made on
//! the laptop that never arrived, and the only person able to send it again
//! was the only person not told.
//!
//! **A notification is a message to one person, and it is stored.** Written in
//! the transaction that made its fact true, so the fact and the telling commit
//! together - the same rule the webhooks follow, for the same reason: a notice
//! held in memory is lost on the restart that happens at the wrong moment.
//!
//! Two readers, and one text for both (ADR 0020):
//!
//! * **kasl**, which cannot be reached - laptops sleep behind NAT - and so asks.
//!   The pulse it sends every minute is answered with how many notices this
//!   machine has not shown; it reads them, shows them as toasts, and says how
//!   far it got. The cursor is kept here, per machine, so a reinstall does not
//!   replay a year and a second machine gets its own toast rather than none.
//! * **the web inbox**, which is the person's own record of what they were
//!   told, read up to a point like any list of messages.
//!
//! The server writes the sentence. An agent older than a kind shows the words
//! and is right; one that knows the kind can act on the fields beside them.

use axum::{Json, extract::State, http::StatusCode, response::IntoResponse};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    alerts::AlertRule,
    app::AppState,
    auth::AuthenticatedAgent,
    calendar::WorkdayKind,
    error::ApiError,
    login::CurrentUser,
    privacy::PrivacyLevel,
    webhooks::{AlertPayload, Webhooks, hours, span},
};

/// What a notification is about. Mirrors the `notification_kind` enum.
///
/// Each is a fact the employee cannot see from where they are. Acknowledging
/// an alert is deliberately not among them: "your manager decided it was fine"
/// is a comfort rather than something to act on, and a channel that says
/// everything teaches people to ignore it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "notification_kind")]
pub enum NotificationKind {
    /// The server raised an alert about you, and your manager was told.
    #[serde(rename = "alert.raised")]
    #[sqlx(rename = "alert.raised")]
    AlertRaised,
    /// A new token can report as you.
    #[serde(rename = "agent.issued")]
    #[sqlx(rename = "agent.issued")]
    AgentIssued,
    /// A machine can no longer report as you.
    #[serde(rename = "agent.revoked")]
    #[sqlx(rename = "agent.revoked")]
    AgentRevoked,
    /// What this server keeps about your days changed.
    #[serde(rename = "privacy.changed")]
    #[sqlx(rename = "privacy.changed")]
    PrivacyChanged,
    /// A manager wrote a note on one of your days (ADR 0021).
    #[serde(rename = "note.added")]
    #[sqlx(rename = "note.added")]
    NoteAdded,
    /// A manager approved one or more of the days you reported (ADR 0022).
    #[serde(rename = "report.approved")]
    #[sqlx(rename = "report.approved")]
    ReportApproved,
    /// A manager sent one of the days you reported back, and said why.
    #[serde(rename = "report.returned")]
    #[sqlx(rename = "report.returned")]
    ReportReturned,
    /// Who can read and record your pay changed (ADR 0034).
    #[serde(rename = "pay_access.changed")]
    #[sqlx(rename = "pay_access.changed")]
    PayAccessChanged,
    /// A version of your pay terms was recorded (ADR 0027).
    #[serde(rename = "pay_terms.recorded")]
    #[sqlx(rename = "pay_terms.recorded")]
    PayTermsRecorded,
}

/// The machine a notice is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentFact {
    pub id: Uuid,
    /// Its name as it was when the person was told. A rename later does not
    /// change a notice already read.
    pub name: String,
}

/// A change of privacy level, as both ends of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivacyFact {
    pub from: PrivacyLevel,
    pub to: PrivacyLevel,
}

/// The note a notice announces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteFact {
    pub id: Uuid,
    /// The person's local date the note is written on.
    pub date: NaiveDate,
    /// Who wrote it, as they were named when the person was told.
    pub author: String,
    /// The words. **Never stored in the payload**: the note's own row is the
    /// only place they are kept, and they are read from it when the notice is.
    /// Withdrawing a note empties that row, and a second copy here would be
    /// the words surviving their withdrawal (ADR 0021). The note cannot be
    /// edited, so what is read is what was told. Absent once withdrawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// One reported day an approval covered, with the figure it was approved at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportedDay {
    pub date: NaiveDate,
    pub kind: WorkdayKind,
    pub worked_seconds: i64,
}

/// An approval: who gave it, and which days it covered.
///
/// One notice for the act rather than one per day. Approving a week is one
/// thing a manager did, and five toasts saying it teach a person to stop
/// reading them (ADR 0020).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovedFact {
    /// Who approved, as they were named when the person was told.
    pub reviewer: String,
    /// Oldest first, each with the figures it was approved at - stored, never
    /// re-derived: the day may move later, and what was approved does not.
    pub days: Vec<ReportedDay>,
}

/// A report sent back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReturnedFact {
    /// The report, so a reader can find it.
    pub id: Uuid,
    pub date: NaiveDate,
    /// Who returned it, as they were named when the person was told.
    pub reviewer: String,
    /// Why. **Never stored in the payload**: the report holds the only copy,
    /// and it is read from there when the notice is (ADR 0022) - the rule the
    /// words of a note follow (ADR 0021).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Which way somebody's access to pay went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PayAccessChange {
    Granted,
    /// Withdrawn by a holder, or ended with the account it stood on: from
    /// where the reader stands the two are one fact.
    Withdrawn,
}

/// A change in who can read and record everybody's pay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PayAccessFact {
    /// Whose access changed.
    pub id: Uuid,
    /// Their name, as it was when the person was told.
    pub name: String,
    pub change: PayAccessChange,
    /// Everybody who could after the change, in the words the privacy
    /// manifest names them with.
    pub holders: Vec<String>,
    /// Whether the person told is the one whose access changed.
    pub yours: bool,
}

/// A version of the reader's pay terms, without what it pays.
///
/// The dates and never the money. A notice travels to every machine of the
/// person's and is shown there as a toast, over whatever is on the screen and
/// in front of whoever is looking at it; the rate is on the person's own page,
/// behind their own sign-in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PayTermsFact {
    /// The version, as `/me/pay-terms` lists it.
    pub version: i64,
    /// The first date it applies to.
    pub effective_from: NaiveDate,
    /// Whether that date had not come yet when the person was told. Stored:
    /// which tense the sentence takes is a fact of the day it was said on.
    pub upcoming: bool,
    /// Whether it corrects a version recorded earlier for the same date.
    pub corrects: bool,
    /// Who recorded it, as they were named when the person was told.
    pub recorded_by: String,
}

/// The facts a notice was made from, stored as its `payload`.
///
/// One field is set, the one its kind names. A struct of options rather than
/// an enum because this is also the response's shape, flattened next to the
/// words: an agent reads `alert.subject_date` whatever else it does not know.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Facts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alert: Option<AlertPayload>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentFact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub privacy: Option<PrivacyFact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<NoteFact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved: Option<ApprovedFact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub returned: Option<ReturnedFact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pay_access: Option<PayAccessFact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pay_terms: Option<PayTermsFact>,
}

// Writing -----------------------------------------------------------------------
//
// `sqlx::Error` rather than `ApiError`: these run inside handlers and inside
// the startup provisioning alike, and each caller already knows how to turn a
// database error into its own.

/// Tells a person that an alert about them was raised.
///
/// In the sweep's transaction. `ON CONFLICT (alert_id)`: one alert is told
/// once, and two sweeps racing to raise it would otherwise tell it twice.
pub async fn alert_raised(conn: &mut PgConnection, user_id: Uuid, alert: &AlertPayload) -> Result<(), sqlx::Error> {
    let facts = Facts {
        alert: Some(alert.clone()),
        ..Facts::default()
    };
    sqlx::query(
        "INSERT INTO notifications (user_id, kind, alert_id, payload) VALUES ($1, 'alert.raised', $2, $3)
         ON CONFLICT (alert_id) DO NOTHING",
    )
    .bind(user_id)
    .bind(alert.id)
    .bind(sqlx::types::Json(&facts))
    .execute(conn)
    .await?;
    Ok(())
}

/// Tells a person that a machine can now report as them, or no longer can.
///
/// Wherever a token is issued or withdrawn - the admin screen and the
/// environment's `KASL_AGENTS` alike. The reason for the notice is that the
/// person may not know, and that is as true of a token an operator seeded as
/// of one an administrator clicked.
pub async fn agent_changed(conn: &mut PgConnection, kind: NotificationKind, user_id: Uuid, agent_id: Uuid, name: &str) -> Result<(), sqlx::Error> {
    debug_assert!(matches!(kind, NotificationKind::AgentIssued | NotificationKind::AgentRevoked));
    let facts = Facts {
        agent: Some(AgentFact {
            id: agent_id,
            name: name.to_string(),
        }),
        ..Facts::default()
    };
    sqlx::query("INSERT INTO notifications (user_id, kind, agent_id, payload) VALUES ($1, $2, $3, $4)")
        .bind(user_id)
        .bind(kind)
        .bind(agent_id)
        .bind(sqlx::types::Json(&facts))
        .execute(conn)
        .await?;
    Ok(())
}

/// Tells everybody active that what the server keeps about them changed.
///
/// Everybody, because the level is the installation's and not a person's
/// (ADR 0011); active, because a deactivated account has nobody left to read
/// it. Returns how many were told.
pub async fn privacy_changed(conn: &mut PgConnection, from: PrivacyLevel, to: PrivacyLevel) -> Result<u64, sqlx::Error> {
    let facts = Facts {
        privacy: Some(PrivacyFact { from, to }),
        ..Facts::default()
    };
    let written = sqlx::query("INSERT INTO notifications (user_id, kind, payload) SELECT id, 'privacy.changed', $1 FROM users WHERE active")
        .bind(sqlx::types::Json(&facts))
        .execute(conn)
        .await?;
    Ok(written.rows_affected())
}

/// Tells everybody active that somebody can now read and record their pay, or
/// no longer can.
///
/// Everybody, because the privilege reaches the whole installation
/// (ADR 0033): each of them reads the same list of names in the privacy
/// manifest, and a list that grows without a word is one nobody can rely on.
/// The person whose access it is hears it as theirs. `fact.yours` is set here,
/// per reader. Returns how many were told.
pub async fn pay_access_changed(conn: &mut PgConnection, fact: &PayAccessFact) -> Result<u64, sqlx::Error> {
    let told = |yours: bool| {
        sqlx::types::Json(Facts {
            pay_access: Some(PayAccessFact { yours, ..fact.clone() }),
            ..Facts::default()
        })
    };
    let written = sqlx::query(
        "INSERT INTO notifications (user_id, kind, payload)
         SELECT id, 'pay_access.changed', CASE WHEN id = $1 THEN $2::jsonb ELSE $3::jsonb END
         FROM users WHERE active",
    )
    .bind(fact.id)
    .bind(told(true))
    .bind(told(false))
    .execute(conn)
    .await?;
    Ok(written.rows_affected())
}

/// Tells a person that a version of their pay terms was recorded.
///
/// In the transaction that recorded it. Nobody is told what they did
/// themselves, so a holder of the pay who records their own terms hears
/// nothing; nor is a deactivated account, which has nobody left to read it.
/// Returns whether the person was told.
pub async fn pay_terms_recorded(conn: &mut PgConnection, user_id: Uuid, recorded_by: Uuid, fact: &PayTermsFact) -> Result<bool, sqlx::Error> {
    let facts = Facts {
        pay_terms: Some(fact.clone()),
        ..Facts::default()
    };
    let written = sqlx::query(
        "INSERT INTO notifications (user_id, kind, payload)
         SELECT id, 'pay_terms.recorded', $3 FROM users WHERE id = $1 AND id <> $2 AND active",
    )
    .bind(user_id)
    .bind(recorded_by)
    .bind(sqlx::types::Json(&facts))
    .execute(conn)
    .await?;
    Ok(written.rows_affected() > 0)
}

/// Tells a person that a note was written on one of their days.
///
/// In the transaction that wrote the note. The payload carries who wrote it
/// and on which date; the words stay on the note (see [`NoteFact::text`]).
pub async fn note_added(conn: &mut PgConnection, user_id: Uuid, note: &NoteFact) -> Result<(), sqlx::Error> {
    let facts = Facts {
        note: Some(NoteFact { text: None, ..note.clone() }),
        ..Facts::default()
    };
    sqlx::query("INSERT INTO notifications (user_id, kind, note_id, payload) VALUES ($1, 'note.added', $2, $3)")
        .bind(user_id)
        .bind(note.id)
        .bind(sqlx::types::Json(&facts))
        .execute(conn)
        .await?;
    Ok(())
}

/// Tells a person that days they reported were approved.
///
/// In the approval's transaction, once per person it covered.
pub async fn reports_approved(conn: &mut PgConnection, user_id: Uuid, approved: &ApprovedFact) -> Result<(), sqlx::Error> {
    let facts = Facts {
        approved: Some(approved.clone()),
        ..Facts::default()
    };
    sqlx::query("INSERT INTO notifications (user_id, kind, payload) VALUES ($1, 'report.approved', $2)")
        .bind(user_id)
        .bind(sqlx::types::Json(&facts))
        .execute(conn)
        .await?;
    Ok(())
}

/// Tells a person that a day they reported was sent back.
///
/// In the transaction that returned it. The payload names the report, the day
/// and who returned it; the reason stays on the report (see
/// [`ReturnedFact::reason`]).
pub async fn report_returned(conn: &mut PgConnection, user_id: Uuid, returned: &ReturnedFact) -> Result<(), sqlx::Error> {
    let facts = Facts {
        returned: Some(ReturnedFact {
            reason: None,
            ..returned.clone()
        }),
        ..Facts::default()
    };
    sqlx::query("INSERT INTO notifications (user_id, kind, report_id, payload) VALUES ($1, 'report.returned', $2, $3)")
        .bind(user_id)
        .bind(returned.id)
        .bind(sqlx::types::Json(&facts))
        .execute(conn)
        .await?;
    Ok(())
}

// Reading -------------------------------------------------------------------------

/// One notification, as both the agent and the inbox receive it.
#[derive(Debug, Serialize)]
pub struct Notification {
    /// The order it was said in, and what a reader acknowledges up to.
    pub id: i64,
    pub kind: NotificationKind,
    pub created_at: DateTime<Utc>,
    /// The sentence, written here so every reader says the same one - and an
    /// agent that has never heard of `kind` still has something true to show.
    pub title: String,
    pub body: String,
    /// When what it said stopped being true: the alert it announced resolved,
    /// or the note it announced was withdrawn. A notice that is over is kept,
    /// and shown as over, rather than removed - "your manager was told on
    /// Monday" stays a fact after Tuesday fixes it.
    pub withdrawn_at: Option<DateTime<Utc>>,
    /// Whether the person has seen it.
    pub read: bool,
    /// Where to look in the web UI, when the installation knows its address
    /// (`KASL_PUBLIC_URL`). For a toast; the inbox routes itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(flatten)]
    pub facts: Facts,
}

#[derive(Debug, sqlx::FromRow)]
struct Row {
    id: i64,
    kind: NotificationKind,
    created_at: DateTime<Utc>,
    payload: sqlx::types::Json<Facts>,
    withdrawn_at: Option<DateTime<Utc>>,
    read: bool,
    /// The words of the note a `note.added` announces, read from the note
    /// itself. Null for every other kind, and for a note withdrawn.
    note_text: Option<String>,
    /// Why the report a `report.returned` announces was sent back, read from
    /// the report. Null for every other kind.
    report_reason: Option<String>,
}

impl Row {
    fn into_notification(self, webhooks: &Webhooks) -> Notification {
        let mut facts = self.payload.0;
        if let Some(note) = facts.note.as_mut() {
            note.text = self.note_text;
        }
        if let Some(returned) = facts.returned.as_mut() {
            returned.reason = self.report_reason;
        }
        let (title, body) = words(self.id, self.kind, &facts);
        Notification {
            id: self.id,
            kind: self.kind,
            created_at: self.created_at,
            title,
            body,
            withdrawn_at: self.withdrawn_at,
            read: self.read,
            link: webhooks.link(&where_to_look(self.kind, &facts)),
            facts,
        }
    }
}

/// The screen that shows what a notice is about - for a notice about one day,
/// that day, opened: `/day?date=2026-10-02` lands on its week with it expanded.
fn where_to_look(kind: NotificationKind, facts: &Facts) -> String {
    let date = match kind {
        NotificationKind::AlertRaised => facts.alert.as_ref().and_then(|alert| alert.subject_date),
        NotificationKind::NoteAdded => facts.note.as_ref().map(|note| note.date),
        // The oldest of the days approved: the week that opens holds it, and
        // usually the rest.
        NotificationKind::ReportApproved => facts.approved.as_ref().and_then(|approved| approved.days.first()).map(|day| day.date),
        NotificationKind::ReportReturned => facts.returned.as_ref().map(|returned| returned.date),
        // The manifest is where both are read in full: what is kept, and who
        // can read the pay.
        NotificationKind::PrivacyChanged | NotificationKind::PayAccessChanged => return "/privacy".to_string(),
        NotificationKind::AgentIssued | NotificationKind::AgentRevoked | NotificationKind::PayTermsRecorded => return "/notifications".to_string(),
    };
    match date {
        Some(date) => format!("/day?date={date}"),
        None => "/day".to_string(),
    }
}

/// What a notice says, as a title and a sentence.
///
/// Every sentence states what was measured and what it was measured against,
/// in the dashboard's units - the rule the alerts and the webhooks follow
/// (ADR 0016). None of them says what it means: an eleven-hour day is a
/// release, a crisis or kasl left running, and the server knows no more than
/// that it happened.
pub fn words(id: i64, kind: NotificationKind, facts: &Facts) -> (String, String) {
    match (kind, facts) {
        (NotificationKind::AlertRaised, Facts { alert: Some(alert), .. }) => alert_words(alert),
        (NotificationKind::AgentIssued, Facts { agent: Some(agent), .. }) => (
            format!("\u{201c}{}\u{201d} can now report as you", agent.name),
            "A token by that name was issued for your account. Its days will be filed under your name. If this is not your machine, tell an administrator of this server.".to_string(),
        ),
        (NotificationKind::AgentRevoked, Facts { agent: Some(agent), .. }) => (
            format!("\u{201c}{}\u{201d} can no longer report as you", agent.name),
            "Its token was revoked. What it already sent stays; anything it sends from now on is refused.".to_string(),
        ),
        (NotificationKind::PrivacyChanged, Facts { privacy: Some(privacy), .. }) => (
            "What this server keeps about you changed".to_string(),
            format!(
                "The privacy level went from {} to {}. {} It applies to what arrives from now on.",
                level_name(privacy.from),
                level_name(privacy.to),
                crate::privacy::summary_for(privacy.to)
            ),
        ),
        (NotificationKind::PayAccessChanged, Facts { pay_access: Some(access), .. }) => pay_access_words(access),
        (NotificationKind::PayTermsRecorded, Facts { pay_terms: Some(terms), .. }) => pay_terms_words(terms),
        (NotificationKind::NoteAdded, Facts { note: Some(note), .. }) => (
            format!("{} left a note on your day of {}", note.author, note.date),
            match &note.text {
                Some(text) => text.clone(),
                // Said rather than left blank: the person may have read the
                // toast already, and a notice that went quiet without a word
                // would look like the server lost it.
                None => "The note was withdrawn.".to_string(),
            },
        ),
        (NotificationKind::ReportApproved, Facts { approved: Some(approved), .. }) => approved_words(approved),
        (NotificationKind::ReportReturned, Facts { returned: Some(returned), .. }) => (
            format!("{} returned your day of {}", returned.reviewer, returned.date),
            match &returned.reason {
                Some(reason) => reason.clone(),
                // Only a row restored without its report gets here: a reason
                // is required to return a day, and a report is never deleted
                // apart from its person.
                None => "Open the web UI to read why.".to_string(),
            },
        ),
        // A row whose payload does not carry what its kind names. Nothing in
        // this module writes one, and a restore of a hand-edited backup could.
        // Said plainly rather than rendered as an empty toast, and logged so
        // the operator can find the row.
        (kind, _) => {
            tracing::warn!(id, ?kind, "a notification is missing the facts its kind needs");
            ("A notice from kasl-server".to_string(), "Open the web UI to read it.".to_string())
        }
    }
}

fn alert_words(alert: &AlertPayload) -> (String, String) {
    let date = alert.subject_date.map(|date| date.to_string()).unwrap_or_default();
    match alert.rule {
        AlertRule::DayNotClosed => (
            format!("Your day of {date} is still open here"),
            format!(
                "This server has had it open for {}, and your manager was told. If kasl closed the day on your machine, the close did not arrive: `kasl server push --date {date}` sends it again.",
                span(alert.observed_seconds)
            ),
        ),
        AlertRule::Overwork => (
            format!("Your manager was told about {date}"),
            format!(
                "You worked {} h that day, against your norm of {} h.",
                hours(alert.observed_seconds),
                alert.against_seconds.map(hours).unwrap_or_else(|| "—".to_string())
            ),
        ),
        AlertRule::NoAgentData => (
            "Your manager was told your machines went quiet".to_string(),
            format!("Nothing had arrived from any of your machines for {}.", span(alert.observed_seconds)),
        ),
    }
}

fn pay_access_words(access: &PayAccessFact) -> (String, String) {
    // Semicolons, because a name may carry its role after a comma: "Mark
    // Fisher, an administrator".
    let holders = access.holders.join("; ");
    match (access.change, access.yours) {
        (PayAccessChange::Granted, true) => (
            "You can now read and record everybody's pay".to_string(),
            "The Pay section of the web UI is open to you. Everybody here has been told, and every time you open somebody's pay it is recorded.".to_string(),
        ),
        (PayAccessChange::Granted, false) => (
            format!("{} can now read your pay", access.name),
            format!("They can read and record everybody's pay on this server. Who can now: {holders}."),
        ),
        (PayAccessChange::Withdrawn, true) => (
            "You can no longer read everybody's pay".to_string(),
            if access.holders.is_empty() {
                "Your own is still yours to read.".to_string()
            } else {
                format!("Your own is still yours to read. Who can read it now: {holders}.")
            },
        ),
        (PayAccessChange::Withdrawn, false) => (
            format!("{} can no longer read your pay", access.name),
            if access.holders.is_empty() {
                "Nobody else here can, until somebody is given access.".to_string()
            } else {
                format!("Who still can: {holders}.")
            },
        ),
    }
}

fn pay_terms_words(terms: &PayTermsFact) -> (String, String) {
    let from = terms.effective_from;
    let title = match (terms.corrects, terms.upcoming) {
        (true, _) => format!("Your pay terms from {from} were corrected"),
        (false, true) => format!("Your pay terms change on {from}"),
        (false, false) => format!("Your pay terms changed as of {from}"),
    };
    // Says where the figure is and why it is not here, so its absence does not
    // read as something held back from the person it belongs to.
    let body = format!(
        "{} recorded them. What they come to is not written here, because this notice is also shown on your machines.",
        terms.recorded_by
    );
    (title, body)
}

/// How many approved days a notice lists by date before it counts the rest.
const APPROVED_DAYS_LISTED: usize = 5;

fn approved_words(approved: &ApprovedFact) -> (String, String) {
    if let [day] = approved.days.as_slice() {
        return (
            format!("{} approved your day of {}", approved.reviewer, day.date),
            format!("Approved as you reported it: {}.", reported(day)),
        );
    }
    let listed: Vec<String> = approved
        .days
        .iter()
        .take(APPROVED_DAYS_LISTED)
        .map(|day| format!("{} ({})", day.date, reported(day)))
        .collect();
    let rest = approved.days.len().saturating_sub(APPROVED_DAYS_LISTED);
    let list = match (listed.split_last(), rest) {
        (Some(_), rest) if rest > 0 => format!("{} and {rest} more", listed.join(", ")),
        (Some((last, [])), _) => last.clone(),
        (Some((last, others)), _) => format!("{} and {last}", others.join(", ")),
        (None, _) => String::new(),
    };
    (
        format!("{} approved {} of your days", approved.reviewer, approved.days.len()),
        format!("Approved as you reported them: {list}."),
    )
}

/// A reported day's figure in the dashboard's units: hours worked, or what
/// kind of day it was where the day owes no hours.
fn reported(day: &ReportedDay) -> String {
    match day.kind {
        WorkdayKind::Work => format!("{} h", hours(day.worked_seconds)),
        WorkdayKind::Vacation => "vacation".to_string(),
        WorkdayKind::Sick => "sick leave".to_string(),
        WorkdayKind::DayOff => "a day off".to_string(),
    }
}

fn level_name(level: PrivacyLevel) -> &'static str {
    match level {
        PrivacyLevel::Full => "full",
        PrivacyLevel::Moderate => "moderate",
        PrivacyLevel::Coarse => "coarse",
    }
}

/// What an agent has not shown yet: the condition, for the list and the count.
///
/// `$1` is the agent. Each line is a rule of ADR 0020:
///
/// * past this machine's cursor, and past what the person has already read -
///   something seen in the inbox is not toasted anywhere afterwards;
/// * said after this machine was issued, so a token handed out today does not
///   replay what happened before it existed;
/// * not about this machine itself - "laptop can now report as you" is news to
///   the desktop, and noise on the laptop;
/// * still true: an alert that resolved is over, and a toast about it would be
///   the server repeating yesterday; a note withdrawn is not toasted either -
///   it has no words left to show;
/// * never an agent's own silence. `no_agent_data` means nothing arrived from
///   any of the person's machines, so a machine able to ask has, by asking,
///   ended it - five minutes before the sweep notices.
///
/// `IS DISTINCT FROM` for the two comparisons against a column that is null on
/// most rows: a plain `<>` against null is null, and a null in a `WHERE` drops
/// the row without a word.
const PENDING_FOR_AGENT: &str = "
    FROM notifications n
    JOIN agents a ON a.id = $1
    JOIN users u ON u.id = a.user_id
    LEFT JOIN alerts al ON al.id = n.alert_id
    LEFT JOIN day_notes dn ON dn.id = n.note_id
    LEFT JOIN reports rp ON rp.id = n.report_id
    WHERE n.user_id = a.user_id
      AND n.id > greatest(a.notified_through, u.notifications_read_through)
      AND n.created_at >= a.created_at
      AND n.agent_id IS DISTINCT FROM a.id
      AND al.resolved_at IS NULL
      AND dn.withdrawn_at IS NULL
      AND al.rule IS DISTINCT FROM 'no_agent_data'";

/// When a notice stopped being true, as a column: the alert it announced
/// resolved, or the note it announced was withdrawn. Read from those rows
/// rather than copied onto the notice, so the two cannot disagree. Expects
/// `al` and `dn` joined; at most one of them is ever there.
const WITHDRAWN_AT: &str = "coalesce(al.resolved_at, dn.withdrawn_at)";

/// How many notices an agent has not shown. Answered on every pulse.
pub async fn pending_count(pool: &PgPool, agent_id: Uuid) -> Result<i64, ApiError> {
    // `AssertSqlSafe` on `PENDING_FOR_AGENT`, a constant in this module.
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) {PENDING_FOR_AGENT}")))
        .bind(agent_id)
        .fetch_one(pool)
        .await?)
}

/// How many notices one answer to an agent carries. More wait for the next
/// request; a machine back from a month offline is not handed them all at once.
const AGENT_PAGE: i64 = 20;

/// What an agent is told to show.
#[derive(Debug, Serialize)]
pub struct AgentQueue {
    /// Oldest first: toasts arrive in the order things happened.
    pub notifications: Vec<Notification>,
    /// Whether more are waiting past this page. An agent that has shown these
    /// and acknowledged them asks again.
    pub more: bool,
}

/// `GET /api/v1/agent/notifications`: what this machine has not shown yet.
pub async fn agent_queue(State(state): State<AppState>, agent: AuthenticatedAgent) -> Result<impl IntoResponse, ApiError> {
    // `AssertSqlSafe` on `PENDING_FOR_AGENT` and `WITHDRAWN_AT`, constants in
    // this module; the agent and the limit are bound.
    let mut rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT n.id, n.kind, n.created_at, n.payload, {WITHDRAWN_AT} AS withdrawn_at, false AS read, dn.text AS note_text,
                rp.reason AS report_reason
         {PENDING_FOR_AGENT}
         ORDER BY n.id
         LIMIT $2"
    )))
    .bind(agent.agent_id)
    .bind(AGENT_PAGE + 1)
    .fetch_all(&state.pool)
    .await?;

    let more = rows.len() as i64 > AGENT_PAGE;
    rows.truncate(AGENT_PAGE as usize);

    Ok(Json(AgentQueue {
        notifications: rows.into_iter().map(|row| row.into_notification(&state.webhooks)).collect(),
        more,
    }))
}

/// How far a reader got.
#[derive(Debug, Deserialize)]
pub struct Through {
    /// The id of the last notice read or shown. Everything up to it counts.
    pub through: i64,
}

/// What a cursor stands at after moving.
#[derive(Debug, Serialize)]
pub struct Cursor {
    pub through: i64,
}

fn validate(through: &Through) -> Result<(), ApiError> {
    if through.through < 0 {
        return Err(ApiError::bad_request("`through` is the id of a notification, and ids start at 1"));
    }
    Ok(())
}

/// `POST /api/v1/agent/notifications/ack`: this machine has shown everything
/// up to `through`.
///
/// The cursor only moves forward - an acknowledgement that arrives late, after
/// a later one, must not bring back toasts already shown. It also never moves
/// past what exists for this person: an agent that sent a number from the
/// future, a bug or a careless constant, would otherwise silence every notice
/// not yet written, and nothing would ever say so.
pub async fn agent_ack(State(state): State<AppState>, agent: AuthenticatedAgent, Json(through): Json<Through>) -> Result<impl IntoResponse, ApiError> {
    validate(&through)?;
    let moved: i64 = sqlx::query_scalar(
        "UPDATE agents
         SET notified_through = greatest(notified_through,
                                         least($2, (SELECT coalesce(max(id), 0) FROM notifications WHERE user_id = agents.user_id)))
         WHERE id = $1
         RETURNING notified_through",
    )
    .bind(agent.agent_id)
    .bind(through.through)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(Cursor { through: moved }))
}

/// `POST /api/v1/agent/notifications/read`: the person has seen everything up
/// to `through` - they clicked the toast, or read the list in kasl.
///
/// The same cursor the web inbox moves, because it is the same fact: the
/// person saw it, wherever they were. Other machines stop toasting it.
pub async fn agent_read(State(state): State<AppState>, agent: AuthenticatedAgent, Json(through): Json<Through>) -> Result<impl IntoResponse, ApiError> {
    validate(&through)?;
    let moved = mark_read(&state.pool, agent.user_id, through.through).await?;
    Ok(Json(Cursor { through: moved }))
}

/// Moves a person's read cursor forward, never past what they were sent.
async fn mark_read(pool: &PgPool, user_id: Uuid, through: i64) -> Result<i64, ApiError> {
    Ok(sqlx::query_scalar(
        "UPDATE users
         SET notifications_read_through = greatest(notifications_read_through,
                                                   least($2, (SELECT coalesce(max(id), 0) FROM notifications WHERE user_id = users.id)))
         WHERE id = $1
         RETURNING notifications_read_through",
    )
    .bind(user_id)
    .bind(through)
    .fetch_one(pool)
    .await?)
}

/// How much of the inbox one answer carries. The newest are what anybody
/// opens it for; this is a record of messages, not an archive to page through.
const INBOX_PAGE: i64 = 100;

/// A person's own inbox.
#[derive(Debug, Serialize)]
pub struct Inbox {
    /// Newest first.
    pub notifications: Vec<Notification>,
    /// Unread and still true: the badge. A notice that is over does not ask
    /// for attention, so it is not counted - it is still listed, as over.
    pub unread: i64,
    pub read_through: i64,
}

/// `GET /api/v1/me/notifications`: what the server has told you.
///
/// Yours alone. No role and no department in the query: what a person was told
/// is between the server and them, and the facts behind it are already visible
/// to the people entitled to them, on their own screens.
pub async fn inbox(State(state): State<AppState>, user: CurrentUser) -> Result<impl IntoResponse, ApiError> {
    let read_through: i64 = sqlx::query_scalar("SELECT notifications_read_through FROM users WHERE id = $1")
        .bind(user.user_id)
        .fetch_one(&state.pool)
        .await?;

    // `AssertSqlSafe` on `WITHDRAWN_AT`, a constant in this module.
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT n.id, n.kind, n.created_at, n.payload, {WITHDRAWN_AT} AS withdrawn_at, n.id <= $2 AS read, dn.text AS note_text,
                rp.reason AS report_reason
         FROM notifications n
         LEFT JOIN alerts al ON al.id = n.alert_id
         LEFT JOIN day_notes dn ON dn.id = n.note_id
         LEFT JOIN reports rp ON rp.id = n.report_id
         WHERE n.user_id = $1
         ORDER BY n.id DESC
         LIMIT $3"
    )))
    .bind(user.user_id)
    .bind(read_through)
    .bind(INBOX_PAGE)
    .fetch_all(&state.pool)
    .await?;

    let unread: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM notifications n
         LEFT JOIN alerts al ON al.id = n.alert_id
         LEFT JOIN day_notes dn ON dn.id = n.note_id
         WHERE n.user_id = $1 AND n.id > $2 AND al.resolved_at IS NULL AND dn.withdrawn_at IS NULL",
    )
    .bind(user.user_id)
    .bind(read_through)
    .fetch_one(&state.pool)
    .await?;

    Ok(Json(Inbox {
        notifications: rows.into_iter().map(|row| row.into_notification(&state.webhooks)).collect(),
        unread,
        read_through,
    }))
}

/// `POST /api/v1/me/notifications/read`: you have seen everything up to
/// `through`.
pub async fn read(State(state): State<AppState>, user: CurrentUser, Json(through): Json<Through>) -> Result<impl IntoResponse, ApiError> {
    validate(&through)?;
    let moved = mark_read(&state.pool, user.user_id, through.through).await?;
    Ok((StatusCode::OK, Json(Cursor { through: moved })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn alert(rule: AlertRule, observed: i64, against: Option<i64>, date: Option<&str>) -> Facts {
        Facts {
            alert: Some(AlertPayload {
                id: Uuid::nil(),
                rule,
                observed_seconds: observed,
                against_seconds: against,
                subject_date: date.map(|date| date.parse::<NaiveDate>().unwrap()),
                fired_at: "2026-09-22T10:00:00Z".parse().unwrap(),
            }),
            ..Facts::default()
        }
    }

    #[test]
    fn an_open_day_says_how_to_send_it_again() {
        // The one alert the employee can fix, and the notice says how: the
        // close kasl made never arrived, and this is the command that sends it.
        let (title, body) = words(
            1,
            NotificationKind::AlertRaised,
            &alert(AlertRule::DayNotClosed, 17 * 3600, Some(16 * 3600), Some("2026-09-22")),
        );
        assert_eq!(title, "Your day of 2026-09-22 is still open here");
        assert!(body.contains("17 h"), "{body}");
        assert!(body.contains("kasl server push --date 2026-09-22"), "{body}");
    }

    #[test]
    fn a_long_day_names_both_figures() {
        // What was measured and what against, so the reader can disagree with
        // the arithmetic - never a percentage (ADR 0017).
        let (title, body) = words(
            1,
            NotificationKind::AlertRaised,
            &alert(AlertRule::Overwork, 12 * 3600 + 36 * 60, Some(8 * 3600), Some("2026-09-17")),
        );
        assert_eq!(title, "Your manager was told about 2026-09-17");
        assert_eq!(body, "You worked 12.6 h that day, against your norm of 8 h.");
    }

    #[test]
    fn silence_is_told_in_its_own_unit() {
        let (_, body) = words(
            1,
            NotificationKind::AlertRaised,
            &alert(AlertRule::NoAgentData, 13 * 3600, Some(12 * 3600), None),
        );
        assert_eq!(body, "Nothing had arrived from any of your machines for 13 h.");
    }

    #[test]
    fn a_machine_is_named_as_it_was() {
        let facts = Facts {
            agent: Some(AgentFact {
                id: Uuid::nil(),
                name: "laptop".to_string(),
            }),
            ..Facts::default()
        };
        assert_eq!(
            words(1, NotificationKind::AgentIssued, &facts).0,
            "\u{201c}laptop\u{201d} can now report as you"
        );
        assert_eq!(
            words(1, NotificationKind::AgentRevoked, &facts).0,
            "\u{201c}laptop\u{201d} can no longer report as you"
        );
    }

    #[test]
    fn a_privacy_change_names_both_levels_and_what_is_kept_now() {
        let facts = Facts {
            privacy: Some(PrivacyFact {
                from: PrivacyLevel::Full,
                to: PrivacyLevel::Coarse,
            }),
            ..Facts::default()
        };
        let (_, body) = words(1, NotificationKind::PrivacyChanged, &facts);
        assert!(body.contains("from full to coarse"), "{body}");
        assert!(
            body.contains(crate::privacy::summary_for(PrivacyLevel::Coarse)),
            "the new level is described: {body}"
        );
    }

    fn note(text: Option<&str>) -> Facts {
        Facts {
            note: Some(NoteFact {
                id: Uuid::nil(),
                date: "2026-10-02".parse().unwrap(),
                author: "Priya Raman".to_string(),
                text: text.map(str::to_string),
            }),
            ..Facts::default()
        }
    }

    #[test]
    fn a_note_is_told_in_its_own_words() {
        // The manager's sentence is the body, as written - the server adds who
        // and which day, and nothing about what it means.
        let (title, body) = words(1, NotificationKind::NoteAdded, &note(Some("Your day off on Friday is approved.")));
        assert_eq!(title, "Priya Raman left a note on your day of 2026-10-02");
        assert_eq!(body, "Your day off on Friday is approved.");
    }

    #[test]
    fn a_withdrawn_note_says_so_and_nothing_else() {
        let (title, body) = words(1, NotificationKind::NoteAdded, &note(None));
        assert_eq!(title, "Priya Raman left a note on your day of 2026-10-02");
        assert_eq!(body, "The note was withdrawn.");
    }

    fn approved(days: &[(&str, WorkdayKind, i64)]) -> Facts {
        Facts {
            approved: Some(ApprovedFact {
                reviewer: "Priya Raman".to_string(),
                days: days
                    .iter()
                    .map(|(date, kind, worked)| ReportedDay {
                        date: date.parse().unwrap(),
                        kind: *kind,
                        worked_seconds: *worked,
                    })
                    .collect(),
            }),
            ..Facts::default()
        }
    }

    #[test]
    fn one_approved_day_names_the_figure_it_was_approved_at() {
        let (title, body) = words(1, NotificationKind::ReportApproved, &approved(&[("2026-10-02", WorkdayKind::Work, 27_000)]));
        assert_eq!(title, "Priya Raman approved your day of 2026-10-02");
        assert_eq!(body, "Approved as you reported it: 7.5 h.");
    }

    #[test]
    fn an_approval_of_several_days_is_one_notice_listing_them() {
        let (title, body) = words(
            1,
            NotificationKind::ReportApproved,
            &approved(&[
                ("2026-09-28", WorkdayKind::Work, 28_800),
                ("2026-09-29", WorkdayKind::Vacation, 0),
                ("2026-09-30", WorkdayKind::Work, 27_000),
            ]),
        );
        assert_eq!(title, "Priya Raman approved 3 of your days");
        assert_eq!(
            body,
            "Approved as you reported them: 2026-09-28 (8 h), 2026-09-29 (vacation) and 2026-09-30 (7.5 h)."
        );
    }

    #[test]
    fn a_long_approval_counts_what_it_does_not_list() {
        let days: Vec<(String, WorkdayKind, i64)> = (1..=8).map(|day| (format!("2026-09-{day:02}"), WorkdayKind::Work, 28_800)).collect();
        let days: Vec<(&str, WorkdayKind, i64)> = days.iter().map(|(date, kind, worked)| (date.as_str(), *kind, *worked)).collect();
        let (title, body) = words(1, NotificationKind::ReportApproved, &approved(&days));
        assert_eq!(title, "Priya Raman approved 8 of your days");
        assert!(body.ends_with("2026-09-05 (8 h) and 3 more."), "{body}");
        assert!(!body.contains("2026-09-06"), "{body}");
    }

    fn returned(reason: Option<&str>) -> Facts {
        Facts {
            returned: Some(ReturnedFact {
                id: Uuid::nil(),
                date: "2026-10-02".parse().unwrap(),
                reviewer: "Priya Raman".to_string(),
                reason: reason.map(str::to_string),
            }),
            ..Facts::default()
        }
    }

    #[test]
    fn a_returned_day_is_told_in_the_managers_words() {
        let (title, body) = words(1, NotificationKind::ReportReturned, &returned(Some("Friday is missing its lunch break.")));
        assert_eq!(title, "Priya Raman returned your day of 2026-10-02");
        assert_eq!(body, "Friday is missing its lunch break.");
    }

    #[test]
    fn the_reason_is_never_in_the_payload() {
        // Only the report holds it; the notice reads it from there.
        let json = serde_json::to_value(returned(None)).unwrap();
        assert!(json["returned"].get("reason").is_none(), "{json}");
    }

    #[test]
    fn a_notice_about_a_day_opens_that_day() {
        assert_eq!(where_to_look(NotificationKind::NoteAdded, &note(Some("x"))), "/day?date=2026-10-02");
        assert_eq!(where_to_look(NotificationKind::ReportReturned, &returned(None)), "/day?date=2026-10-02");
        assert_eq!(
            where_to_look(
                NotificationKind::ReportApproved,
                &approved(&[("2026-09-28", WorkdayKind::Work, 1), ("2026-09-29", WorkdayKind::Work, 1)])
            ),
            "/day?date=2026-09-28"
        );
        assert_eq!(
            where_to_look(NotificationKind::AlertRaised, &alert(AlertRule::DayNotClosed, 1, None, Some("2026-09-22"))),
            "/day?date=2026-09-22"
        );
        // Silence is about no day in particular.
        assert_eq!(
            where_to_look(NotificationKind::AlertRaised, &alert(AlertRule::NoAgentData, 1, None, None)),
            "/day"
        );
        assert_eq!(where_to_look(NotificationKind::PrivacyChanged, &Facts::default()), "/privacy");
    }

    fn pay_terms(upcoming: bool, corrects: bool) -> Facts {
        Facts {
            pay_terms: Some(PayTermsFact {
                version: 4,
                effective_from: "2027-01-01".parse().unwrap(),
                upcoming,
                corrects,
                recorded_by: "Ana Lindqvist".to_string(),
            }),
            ..Facts::default()
        }
    }

    #[test]
    fn new_pay_terms_are_told_by_their_date() {
        let title = |upcoming, corrects| words(1, NotificationKind::PayTermsRecorded, &pay_terms(upcoming, corrects)).0;
        assert_eq!(title(true, false), "Your pay terms change on 2027-01-01");
        assert_eq!(title(false, false), "Your pay terms changed as of 2027-01-01");
        assert_eq!(title(true, true), "Your pay terms from 2027-01-01 were corrected");

        let (_, body) = words(1, NotificationKind::PayTermsRecorded, &pay_terms(true, false));
        assert!(body.starts_with("Ana Lindqvist recorded them."), "{body}");
    }

    #[test]
    fn a_notice_without_its_facts_still_says_something() {
        // Not an empty toast and not a panic: a row nothing here writes, which
        // a hand-edited backup could.
        let (title, body) = words(7, NotificationKind::AgentIssued, &Facts::default());
        assert!(!title.is_empty() && !body.is_empty());
    }

    #[test]
    fn the_wire_names_are_the_contract() {
        // kasl branches on these. A rename here is a new API version, not an
        // edit.
        for (kind, name) in [
            (NotificationKind::AlertRaised, "alert.raised"),
            (NotificationKind::AgentIssued, "agent.issued"),
            (NotificationKind::AgentRevoked, "agent.revoked"),
            (NotificationKind::PrivacyChanged, "privacy.changed"),
            (NotificationKind::NoteAdded, "note.added"),
            (NotificationKind::ReportApproved, "report.approved"),
            (NotificationKind::ReportReturned, "report.returned"),
            (NotificationKind::PayAccessChanged, "pay_access.changed"),
            (NotificationKind::PayTermsRecorded, "pay_terms.recorded"),
        ] {
            assert_eq!(serde_json::to_value(kind).unwrap(), serde_json::json!(name));
        }
    }

    #[test]
    fn only_the_facts_of_the_kind_travel() {
        // Flattened into the response: an alert notice carries `alert` and no
        // empty `agent` or `privacy` beside it.
        let json = serde_json::to_value(alert(AlertRule::Overwork, 1, None, None)).unwrap();
        let keys: Vec<&String> = json.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["alert"]);
    }
}
