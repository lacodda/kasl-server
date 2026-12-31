//! A fictional team, so the dashboards can be seen before a single agent is
//! installed on anybody's machine.
//!
//! Turned on with `KASL_DEMO=true`. On an empty database the server creates
//! three departments, their managers and employees, an agent for each, and
//! eight weeks of days shaped so every state the dashboard knows how to show
//! is on screen at once: someone steady, someone working long days, someone
//! whose hours are shrinking week by week, a day open right now, an agent gone
//! silent, and one that never reported at all.
//!
//! On a database that already holds accounts it refuses to start (ADR 0013).
//! The installation is marked as a demo in `settings`, which is what the web
//! UI reads to say "nothing here is real" - the environment variable can be
//! dropped later and the label stays.
//!
//! The team is generated, not stored: names, emails and the shape of every
//! day live in this file, and the generator is deterministic for a given
//! "today", so two demos started on the same date show the same numbers and a
//! screenshot can be reproduced.
//!
//! Every person's history is written through `import::write_days` - the path
//! an operator's own import takes - rather than through a private INSERT, so
//! the demo exercises the same rows the dashboards were built on.

use anyhow::{Context, Result, bail};
use axum::{Json, extract::State, http::StatusCode, response::IntoResponse};
use rust_decimal::Decimal;
use serde::Serialize;
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    app::AppState,
    audit,
    auth::hash_token,
    calendar::{CalendarDayKind, WorkdayKind},
    employment,
    error::ApiError,
    heartbeat::{self, AgentState},
    import::{self, AgentDay, AgentPause, AgentTask},
    model::UserRole,
    notes,
    pay::{
        adjustment,
        currency::{Currencies, Currency},
        earnings,
        overtime::{LadderWire, OvertimeWire, StepWire},
        period::{self, Kind as PeriodKind},
        piece, rates,
        terms::{self, Basis, NewVersion},
    },
    reports::{self, Reviewer},
    session::hash_password,
    time::{Date, Days, LocalTime, Moment, Offset, SignedDuration, Weekday},
};

/// The one password every demo account signs in with.
///
/// Fixed and documented, not generated: a demo server has nothing to protect,
/// and a visitor who has to dig three passwords out of a log before seeing a
/// dashboard has been handed a chore instead of a demo.
pub const PASSWORD: &str = "kasl-demo";

/// The domain every demo address is under. Reserved by RFC 2606, so no demo
/// account can ever be somebody's real one.
const DOMAIN: &str = "example.com";

/// How far back the history goes.
const WEEKS: i64 = 8;

/// How long a day stands open before the alert about it: the default of
/// `alert_open_day_hours`, which a demo keeps.
const OPEN_TOO_LONG: SignedDuration = SignedDuration::from_hours(16);

/// How a person's days are shaped over the eight weeks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pattern {
    /// Roughly eight hours, a couple of interruptions, every weekday.
    Steady,
    /// Long days, the worst of them past the overwork threshold: the row the
    /// manager should be looking at.
    ///
    /// The span reaches past half again the norm on purpose. At ten and a half
    /// hours - which is what this was - the pattern was the row a manager
    /// *would* look at and the one the alerts never mentioned, so the demo
    /// showed one of the three rules and the milestone's own installation
    /// could not demonstrate it.
    Long,
    /// A full week at the start, five-hour days by the end - the trend the
    /// "trends and anomalies" milestone will point at.
    Fading,
    /// Steady, but the breaks are entered by hand, with reasons.
    Breaks,
    /// Six-tenths of a day, every weekday: what part time looks like against
    /// a norm that knows about it. Paired with an entry in [`PART_TIME`] -
    /// the shape of the days and the rate on the account have to agree, or
    /// the demo draws either permanent overtime or permanent shortfall.
    PartTime,
    /// Working right now: a day open on today's date.
    Open,
    /// Steady, and then the last day worked left open - yesterday's on a
    /// weekday, Friday's on a weekend: kasl still running on a machine nobody
    /// is at.
    ///
    /// The state the "day not closed" alert exists for, and one no other
    /// pattern produces. `Open` cannot double as it - that row is somebody
    /// working right now, which the live column needs, and a day that is both
    /// current and stale is not a thing.
    Stranded,
    /// Reported until a week ago, then nothing: the agent went quiet.
    Silent,
    /// Has an agent, has never sent a day.
    Never,
}

impl Pattern {
    /// Every pattern, so a test can hold the team against the set rather than
    /// against a second copy of it that somebody has to remember to extend.
    ///
    /// The `match` below is what keeps it honest: a new variant fails to
    /// compile here until it is added, which a `[...]` literal would not.
    const ALL: [Self; 9] = [
        Self::Steady,
        Self::Long,
        Self::Fading,
        Self::Breaks,
        Self::PartTime,
        Self::Open,
        Self::Stranded,
        Self::Silent,
        Self::Never,
    ];

    /// Exists only to fail compilation when a variant is added without being
    /// put in [`Pattern::ALL`]. Never called.
    #[allow(dead_code)]
    fn exhaustive(self) -> usize {
        let at = match self {
            Self::Steady => 0,
            Self::Long => 1,
            Self::Fading => 2,
            Self::Breaks => 3,
            Self::PartTime => 4,
            Self::Open => 5,
            Self::Stranded => 6,
            Self::Silent => 7,
            Self::Never => 8,
        };
        debug_assert!(matches!(Self::ALL[at], p if p == self), "ALL and this match have drifted apart");
        at
    }
}

/// One member of the fictional team.
struct Person {
    first: &'static str,
    last: &'static str,
    role: UserRole,
    /// `None` for the administrator, who runs the installation rather than
    /// belonging to a department, and for the bookkeeper, who keeps its pay
    /// from outside it.
    department: Option<&'static str>,
    /// UTC offset in minutes. A distributed team, so the dashboard shows what
    /// it looks like when "09:00" means five different instants.
    offset_minutes: i32,
    /// `None` for someone who has no agent at all: the administrator and the
    /// bookkeeper, whom nobody tracks.
    pattern: Option<Pattern>,
}

impl Person {
    fn email(&self) -> String {
        format!("{}.{}@{DOMAIN}", self.first.to_ascii_lowercase(), self.last.to_ascii_lowercase())
    }

    fn display_name(&self) -> String {
        format!("{} {}", self.first, self.last)
    }

    /// Whether this is the bookkeeper, the one holder of the finance privilege.
    fn keeps_the_pay(&self) -> bool {
        self.email().starts_with(&format!("{BOOKKEEPER}@"))
    }

    /// The agent's bearer token. Fixed like the password, and for the same
    /// reason - and it means a real kasl can be pointed at the demo.
    fn token(&self) -> String {
        format!("demo-{}", self.first.to_ascii_lowercase())
    }

    fn offset(&self) -> Offset {
        Offset::from_seconds(self.offset_minutes * 60).expect("the offsets in the team table are valid")
    }
}

/// A department and the email of the person who runs it.
struct Department {
    name: &'static str,
    manager: &'static str,
}

const DEPARTMENTS: [Department; 3] = [
    Department {
        name: "Engineering",
        manager: "priya.raman",
    },
    Department {
        name: "Design",
        manager: "daniel.okafor",
    },
    Department {
        name: "Support",
        manager: "elena.novak",
    },
];

/// The team. Order matters for the generator's seeds and for nothing else -
/// which is why a newcomer joins at the end.
const TEAM: [Person; 13] = [
    Person {
        first: "Sam",
        last: "Whitfield",
        role: UserRole::Admin,
        department: None,
        offset_minutes: 0,
        pattern: None,
    },
    Person {
        first: "Priya",
        last: "Raman",
        role: UserRole::Manager,
        department: Some("Engineering"),
        offset_minutes: 5 * 60 + 30,
        pattern: Some(Pattern::Steady),
    },
    Person {
        first: "Daniel",
        last: "Okafor",
        role: UserRole::Manager,
        department: Some("Design"),
        offset_minutes: 60,
        pattern: Some(Pattern::Steady),
    },
    Person {
        first: "Elena",
        last: "Novak",
        role: UserRole::Manager,
        department: Some("Support"),
        offset_minutes: 2 * 60,
        pattern: Some(Pattern::Long),
    },
    Person {
        first: "Tomas",
        last: "Verhoeven",
        role: UserRole::Employee,
        department: Some("Engineering"),
        offset_minutes: 2 * 60,
        pattern: Some(Pattern::Stranded),
    },
    Person {
        first: "Aiko",
        last: "Tanaka",
        role: UserRole::Employee,
        department: Some("Engineering"),
        offset_minutes: 9 * 60,
        pattern: Some(Pattern::Breaks),
    },
    Person {
        first: "Lukas",
        last: "Brandt",
        role: UserRole::Employee,
        department: Some("Engineering"),
        offset_minutes: 60,
        pattern: Some(Pattern::Fading),
    },
    Person {
        first: "Sofia",
        last: "Reyes",
        role: UserRole::Employee,
        department: Some("Engineering"),
        offset_minutes: -3 * 60,
        pattern: Some(Pattern::Open),
    },
    Person {
        first: "Mira",
        last: "Halvorsen",
        role: UserRole::Employee,
        department: Some("Design"),
        offset_minutes: 2 * 60,
        pattern: Some(Pattern::PartTime),
    },
    Person {
        first: "Jonas",
        last: "Petit",
        role: UserRole::Employee,
        department: Some("Design"),
        offset_minutes: 60,
        pattern: Some(Pattern::Silent),
    },
    Person {
        first: "Yusuf",
        last: "Demir",
        role: UserRole::Employee,
        department: Some("Support"),
        offset_minutes: 3 * 60,
        pattern: Some(Pattern::Long),
    },
    Person {
        first: "Hana",
        last: "Kowalski",
        role: UserRole::Employee,
        department: Some("Support"),
        offset_minutes: 60,
        pattern: Some(Pattern::Never),
    },
    // The bookkeeper from outside the company: an employee by role, in no
    // department and with no agent, holding the one thing the role does not
    // give - the pay (ADR 0033). The administrator beside her does not hold
    // it, which is the point the demo makes.
    Person {
        first: "Ana",
        last: "Lindqvist",
        role: UserRole::Employee,
        department: None,
        offset_minutes: 60,
        pattern: None,
    },
];

/// Who keeps the demo's pay: the one holder of the finance privilege. Every
/// version of the terms, piece rate, piece of work, bonus and close is
/// recorded as hers, as a real installation's would be.
const BOOKKEEPER: &str = "ana.lindqvist";

/// What each department's people log their days against.
fn task_pool(department: &str) -> &'static [&'static str] {
    match department {
        "Engineering" => &[
            "Reliable ingest",
            "Batch upload retries",
            "Migration to the new query layer",
            "Review: departments API",
            "Flaky CI on arm64",
            "Onboarding checklist",
            "Release notes for 2.3",
            "Connection pool tuning",
        ],
        "Design" => &[
            "Dashboard empty states",
            "Icon set, second pass",
            "Login screen polish",
            "Design tokens audit",
            "Mobile layout study",
            "Timeline colours in dark mode",
        ],
        _ => &[
            "Ticket triage",
            "Customer call: Northbridge",
            "Knowledge base: backups",
            "Escalation: lost password",
            "Weekly support digest",
            "Renewal follow-ups",
        ],
    }
}

/// Reasons a person gives for a break they entered by hand.
const BREAK_REASONS: [&str; 5] = ["Lunch", "School run", "Dentist", "Walk", "Errand"];

/// An account a visitor can sign in as.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Account {
    pub role: UserRole,
    /// Whether they keep the team's pay (ADR 0033): what sets the bookkeeper
    /// apart from the employee, whose role is the same.
    pub finance: bool,
    pub email: String,
    pub display_name: String,
}

/// One of each role and the bookkeeper, in the order a visitor would try them:
/// the manager's dashboard is what the demo exists to show, so it is not last.
pub fn showcase() -> Vec<Account> {
    let of_role = |role: UserRole| TEAM.iter().find(move |person| person.role == role && !person.keeps_the_pay());
    [
        of_role(UserRole::Manager),
        of_role(UserRole::Employee),
        TEAM.iter().find(|person| person.keeps_the_pay()),
        of_role(UserRole::Admin),
    ]
    .into_iter()
    .flatten()
    .map(|person| Account {
        role: person.role,
        finance: person.keeps_the_pay(),
        email: person.email(),
        display_name: person.display_name(),
    })
    .collect()
}

/// What the database says about itself before the demo touches it.
#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    /// No accounts: the demo may seed.
    Empty,
    /// Already the demo: start and say nothing.
    Demo,
    /// Somebody's real installation. The demo must not run here.
    Populated { accounts: i64 },
}

pub async fn status(pool: &PgPool) -> Result<Status> {
    let demo: bool = sqlx::query_scalar("SELECT demo FROM settings WHERE singleton")
        .fetch_one(pool)
        .await
        .context("failed to read the installation's settings")?;
    if demo {
        return Ok(Status::Demo);
    }
    let accounts: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(pool)
        .await
        .context("failed to count accounts")?;
    Ok(if accounts == 0 { Status::Empty } else { Status::Populated { accounts } })
}

/// What a seed created.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Seeded {
    pub departments: usize,
    pub people: usize,
    pub days: usize,
    /// Dated exceptions written into the production calendar.
    pub calendar_days: usize,
    /// Notes the managers wrote on their people's days.
    pub notes: usize,
    /// Days reported, of which some approved, one returned and the rest
    /// waiting (ADR 0022).
    pub reports: usize,
    /// Versions of the team's pay terms (ADR 0027, 0028).
    pub pay_terms: usize,
    /// Versions of the team's employment: the one share that is not a full
    /// day (ADR 0030).
    pub employment: usize,
    /// Rows of piecework: the rate of a unit, and the entries over it, one
    /// corrected (ADR 0031).
    pub piece_work: usize,
    /// Bonuses and deductions, one corrected (ADR 0032).
    pub adjustments: usize,
    /// Pay periods closed: every one that has ended but the last (ADR 0032).
    pub closed_periods: usize,
    /// What the team's currencies are worth in the base one (ADR 0036).
    pub exchange_rates: usize,
}

/// One version of somebody's terms in the demo.
struct DemoTerms {
    person: &'static str,
    /// The Monday this many weeks before the seed's...
    weeks_ago: i64,
    /// ...and this many days after it.
    days_later: i64,
    /// Everything but the start, which is relative.
    version: NewVersion,
}

fn ladder(after: &str, multiplier: &str, then: Option<(&str, &str)>) -> LadderWire {
    LadderWire {
        after: after.to_string(),
        multiplier: multiplier.to_string(),
        then: then.map(|(after, multiplier)| StepWire {
            after: after.to_string(),
            multiplier: multiplier.to_string(),
        }),
    }
}

/// A version from before the eight weeks of history, so every day of it is
/// priced.
fn hired(person: &'static str, basis: Basis, rate: &str, currency: &str, overtime: OvertimeWire) -> DemoTerms {
    DemoTerms {
        person,
        weeks_ago: WEEKS + 1,
        days_later: 0,
        version: NewVersion {
            effective_from: Date::MIN,
            basis,
            rate: rate.to_string(),
            currency: currency.to_string(),
            note: None,
            overtime,
        },
    }
}

/// How the team is paid: one version each, and a raise for the person a
/// visitor signs in as first.
///
/// Every basis, and the overtime of the laws the finance module was planned
/// against, in currencies the team's own time zones suggest - so the
/// accruals a visitor reads show a daily ladder at the norm, a fixed one, a
/// weekly threshold, rest days, a day rate, a salary with piecework over it
/// and a person with no terms at all.
fn demo_pay() -> Vec<DemoTerms> {
    // The employee a visitor signs in as: past the norm at 1.5 for two hours,
    // then 2, and rest days at 2 - and a raise in the middle of a week, so the
    // history shows both rates and the week shows the change.
    let tomas = || OvertimeWire {
        daily: Some(ladder("norm", "1.5", Some(("2", "2")))),
        rest_days: Some("2".to_string()),
        ..OvertimeWire::default()
    };
    let mut first = hired("tomas.verhoeven", Basis::Hourly, "34", "USD", tomas());
    first.version.note = Some("Hired".to_string());
    let mut raise = hired("tomas.verhoeven", Basis::Hourly, "36.50", "USD", tomas());
    raise.weeks_ago = 3;
    raise.days_later = 2;
    raise.version.note = Some("Annual review".to_string());
    // A raise already recorded and not yet in force: what the list of people
    // shows beside the terms of today.
    let mut agreed = hired("daniel.okafor", Basis::Monthly, "6500", "EUR", OvertimeWire::default());
    agreed.weeks_ago = -3;
    agreed.version.note = Some("Agreed at the annual review".to_string());

    vec![
        first,
        raise,
        agreed,
        hired(
            "priya.raman",
            Basis::Daily,
            "14500",
            "INR",
            OvertimeWire {
                daily: Some(ladder("9", "2", None)),
                ..OvertimeWire::default()
            },
        ),
        // A salary, prorated by the norm date by date - with piecework over it
        // (see `PIECEWORKER`).
        hired("daniel.okafor", Basis::Monthly, "6200", "EUR", OvertimeWire::default()),
        // The long days the alerts point at, paid past the norm: the first
        // two hours at 1.5, the rest at 2.
        hired(
            "elena.novak",
            Basis::Hourly,
            "31",
            "EUR",
            OvertimeWire {
                daily: Some(ladder("norm", "1.5", Some(("2", "2")))),
                rest_days: Some("2".to_string()),
                ..OvertimeWire::default()
            },
        ),
        // A quarter more past eight hours a day and forty a week, a third
        // more on a rest day - and yen, which have no minor unit.
        hired(
            "aiko.tanaka",
            Basis::Hourly,
            "4200",
            "JPY",
            OvertimeWire {
                daily: Some(ladder("8", "1.25", None)),
                weekly: Some(ladder("40", "1.25", None)),
                rest_days: Some("1.35".to_string()),
            },
        ),
        hired("lukas.brandt", Basis::Daily, "380", "EUR", OvertimeWire::default()),
        hired(
            "sofia.reyes",
            Basis::Hourly,
            "95",
            "BRL",
            OvertimeWire {
                daily: Some(ladder("8", "1.5", None)),
                rest_days: Some("2".to_string()),
                ..OvertimeWire::default()
            },
        ),
        // Part time, so the norm the threshold stands on is hers, not eight
        // hours.
        hired(
            "mira.halvorsen",
            Basis::Hourly,
            "410",
            "NOK",
            OvertimeWire {
                daily: Some(ladder("norm", "1.4", None)),
                ..OvertimeWire::default()
            },
        ),
        // A day rate with a weekly threshold: the hours over it inside a paid
        // day earn only the premium.
        hired(
            "yusuf.demir",
            Basis::Daily,
            "4800",
            "TRY",
            OvertimeWire {
                weekly: Some(ladder("45", "1.5", None)),
                ..OvertimeWire::default()
            },
        ),
        // Jonas, Hana, the administrator and the bookkeeper have no terms:
        // worked time with nothing in force is said as such, not priced at
        // zero.
    ]
}

/// Who works less than a full day, and how much less.
///
/// One person, deliberately: a demo where everybody is full time never shows
/// what a norm does for part-time work, and a demo where half the team is
/// would make it look like the common case.
///
/// The rate is not decoration - [`Pattern::PartTime`] shortens her days to
/// match. A full-length day against a six-tenths norm would draw sixty per
/// cent of overtime on every row, which is the opposite of what part time
/// looks like.
const PART_TIME: [(&str, &str); 1] = [("mira.halvorsen", "0.6")];

/// How far ahead of the history a demo holiday is placed.
///
/// The calendar is seeded relative to the day of the seed, like everything
/// else here: a fixed date would be inside the eight weeks this month and
/// outside them in three (the same relativity the history already has).
const HOLIDAY_WEEKS_AGO: [(i64, CalendarDayKind, &str); 3] = [
    (5, CalendarDayKind::Holiday, "Spring holiday"),
    (2, CalendarDayKind::ShortDay, "Holiday eve"),
    (2, CalendarDayKind::WorkingWeekend, "Transferred working day"),
];

/// What the managers have written on their people's days (ADR 0021).
///
/// Dated from the Monday of the week the demo is seeded in, like everything
/// else here is relative to that day. The first is the reason notes are keyed
/// by date rather than by a workday: leave approved on a day that has not
/// happened, on the week after this one, for the employee a visitor is
/// offered to sign in as - so it is behind their bell, and the notice opens
/// the week it is on.
const NOTES: [DemoNote; 3] = [
    DemoNote {
        author: "priya.raman",
        subject: "tomas.verhoeven",
        from_monday: 11,
        text: "Your day off on Friday is approved - enjoy the long weekend.",
    },
    DemoNote {
        author: "priya.raman",
        subject: "tomas.verhoeven",
        from_monday: -6,
        text: "Thanks for the careful review of the departments API.",
    },
    DemoNote {
        author: "elena.novak",
        subject: "yusuf.demir",
        from_monday: -5,
        text: "Thanks for staying late for the queue. Take Friday afternoon back.",
    },
];

/// One note of [`NOTES`]: who to whom, on which day, saying what.
struct DemoNote {
    /// The author's address before the `@`, as the team table assigns it.
    author: &'static str,
    subject: &'static str,
    /// Days from the Monday of the seed's week.
    from_monday: i64,
    text: &'static str,
}

/// Who reports their days on the demo: the department of the manager a visitor
/// is offered to sign in as, so that manager has days waiting. Not all of it -
/// Lukas reports nothing, because a team where everybody does would never show
/// a day nobody reported.
const REPORTERS: [&str; 3] = ["tomas.verhoeven", "aiko.tanaka", "sofia.reyes"];

/// Who answers them.
const REVIEWER: &str = "priya.raman";

/// How far back the reported days go.
const REPORTED_DAYS: i64 = 14;

/// How recent a reported day has to be to still wait for an answer. Older
/// ones were answered. Counted back from the seed rather than by weekday, so
/// the queue holds the last few working days whichever day the stand was
/// born on - a Monday's included.
const WAITING_DAYS: i64 = 4;

/// Who files a day late on the demo, and who forgets one.
///
/// A report is on time when it arrives before the next working day begins
/// (ADR 0024). The demo backdates every report to a few minutes after its day
/// ended - the seed writes them all at once, today, and left at that moment
/// every one of them would be late - and then makes two of one person's
/// arrive the next morning and leaves one of another's out, so the matrix of
/// reports shows all three marks to the manager a visitor is offered.
const LATE_REPORTER: &str = "aiko.tanaka";
const FORGETFUL_REPORTER: &str = "sofia.reyes";

/// Who is away on the demo: three days of vacation, Wednesday to Friday of the
/// week before last.
///
/// The week before last rather than last week: the signals compare the last
/// complete week with the person's own median, and a week of leave read there
/// as an unusual week is a defect of the signals, not something the demo
/// should put on its front page.
const ON_LEAVE: Pattern = Pattern::Breaks;

/// Why the newest answered day of the employee a visitor is offered came back,
/// so the bell of that account carries the notice and the day carries the
/// words.
const RETURNED_REASON: &str =
    "The day ends later than you usually leave - was kasl left running after you went home? Check the end in kasl and report it again.";

/// The version whose generator made a demo, recorded when it seeds.
///
/// Compared on startup: a demo made by any other version is generated again
/// (see [`regeneration_due`]).
const GENERATOR: &str = env!("CARGO_PKG_VERSION");

/// Seeds the team into an empty database.
///
/// `now` is the moment the history is built back from: the last eight weeks
/// end yesterday, and the one open day is open as of this instant. Passed in
/// rather than read from the clock so a test can pin it.
///
/// Refuses a database that holds accounts already - the check is here as
/// well as in `status`, because this is the function that writes.
pub async fn seed(pool: &PgPool, now: Moment) -> Result<Seeded> {
    match status(pool).await? {
        Status::Empty => {}
        Status::Demo => bail!("this database already holds the demo team"),
        Status::Populated { accounts } => bail!("this database already holds {accounts} accounts; the demo only seeds an empty one"),
    }

    let mut seeded = Seeded::default();

    // People, departments and agents in one transaction, with the demo mark
    // first: if the process dies between here and the last day written, the
    // next start sees a demo and starts, rather than seeing accounts it did
    // not make and refusing.
    let mut tx = pool.begin().await?;
    // Days are approved on the demo: the queue, the answers and the notices
    // they leave are what a visitor has to be able to see (ADR 0022).
    sqlx::query("UPDATE settings SET demo = true, demo_seeded_by = $1, day_approval = true WHERE singleton")
        .bind(GENERATOR)
        .execute(&mut *tx)
        .await?;

    let mut department_ids = Vec::with_capacity(DEPARTMENTS.len());
    for department in &DEPARTMENTS {
        let id: Uuid = sqlx::query_scalar("INSERT INTO departments (name) VALUES ($1) RETURNING id")
            .bind(department.name)
            .fetch_one(&mut *tx)
            .await
            .with_context(|| format!("failed to create the {} department", department.name))?;
        department_ids.push((department.name, id));
        seeded.departments += 1;
    }
    let department_id = |name: &str| department_ids.iter().find(|(n, _)| *n == name).map(|(_, id)| *id);

    // One hash for one password: argon2 is deliberately slow, and twelve of
    // them at startup is a pause a visitor would notice.
    let password_hash = hash_password(PASSWORD)?;

    let mut user_ids = Vec::with_capacity(TEAM.len());
    for person in &TEAM {
        let id: Uuid = sqlx::query_scalar(
            "INSERT INTO users (email, display_name, role, password_hash, active, department_id, finance)
             VALUES ($1, $2, $3, $4, true, $5, $6) RETURNING id",
        )
        .bind(person.email())
        .bind(person.display_name())
        .bind(person.role)
        .bind(&password_hash)
        .bind(person.department.and_then(department_id))
        .bind(person.keeps_the_pay())
        .fetch_one(&mut *tx)
        .await
        .with_context(|| format!("failed to create the account for {}", person.display_name()))?;

        if person.pattern.is_some() {
            sqlx::query("INSERT INTO agents (user_id, name, token_hash) VALUES ($1, $2, $3)")
                .bind(id)
                .bind(format!("{}-laptop", person.first.to_ascii_lowercase()))
                .bind(hash_token(&person.token()))
                .execute(&mut *tx)
                .await
                .with_context(|| format!("failed to create the agent for {}", person.display_name()))?;
        }

        user_ids.push(id);
        seeded.people += 1;
    }

    let administrator = TEAM
        .iter()
        .position(|person| person.role == UserRole::Admin)
        .map(|index| user_ids[index])
        .expect("the team has an administrator");
    let bookkeeper = TEAM
        .iter()
        .position(Person::keeps_the_pay)
        .map(|index| user_ids[index])
        .expect("the team has a bookkeeper");
    let seed_monday = now.date().monday();

    // The one share that is not a full day: why one row on the dashboard is
    // shorter than the rest, and how the screen says so rather than leaving it
    // to be read as slacking. A version from the start, recorded by the
    // administrator through the insert the endpoint uses (ADR 0030); everybody
    // else owes a full day, which needs no version.
    for (person, id) in TEAM.iter().zip(&user_ids) {
        let Some((_, share)) = PART_TIME.iter().find(|(prefix, _)| person.email().starts_with(&format!("{prefix}@"))) else {
            continue;
        };
        let version = employment::Checked {
            effective_from: None,
            work_rate: Some(share.parse().expect("the part-time table holds decimals")),
            close_account: false,
            note: Some("Part time since she joined".to_string()),
        };
        employment::write(&mut *tx, *id, &version, Some(administrator))
            .await
            .with_context(|| format!("failed to record the employment of {}", person.display_name()))?;
        seeded.employment += 1;
    }

    // The team's pay, recorded by the bookkeeper through the same insert her
    // own version goes through.
    for demo in demo_pay() {
        let person = TEAM
            .iter()
            .position(|person| person.email().starts_with(&format!("{}@", demo.person)))
            .map(|index| user_ids[index])
            .expect("every version in the table names a member of the team");
        let mut version = demo.version;
        version.effective_from = seed_monday - Days::weeks(demo.weeks_ago) + Days(demo.days_later);
        let version = version
            .check(&Currencies::default())
            .map_err(|error| anyhow::anyhow!("the demo's pay for {}: {error}", demo.person))?;
        terms::write(&mut *tx, person, &version, bookkeeper).await?;
        seeded.pay_terms += 1;
    }

    // A calendar with something in it, placed relative to the seed like the
    // history is. A demo with an empty calendar would show every weekday at a
    // full norm, which is the one case the feature does not need to exist for.
    let today = now.date();
    for (date, kind, note) in demo_calendar(now) {
        sqlx::query("INSERT INTO calendar_days (date, kind, note) VALUES ($1, $2, $3) ON CONFLICT (date) DO NOTHING")
            .bind(date)
            .bind(kind)
            .bind(note)
            .execute(&mut *tx)
            .await?;
        seeded.calendar_days += 1;
    }

    for department in &DEPARTMENTS {
        let manager = TEAM
            .iter()
            .position(|person| person.email().starts_with(department.manager))
            .expect("every department in the table names a member of the team");
        sqlx::query("UPDATE departments SET manager_id = $1 WHERE name = $2")
            .bind(user_ids[manager])
            .bind(department.name)
            .execute(&mut *tx)
            .await?;
    }

    // Through `notes::write`, the path a manager's own note takes, so the
    // demo carries the rows a real one leaves - the notice included.
    let monday = today.monday();
    let member = |prefix: &str| {
        TEAM.iter()
            .position(|person| person.email().starts_with(&format!("{prefix}@")))
            .map(|index| user_ids[index])
            .expect("every note in the table names members of the team")
    };
    for note in &NOTES {
        notes::write(&mut tx, member(note.subject), monday + Days(note.from_monday), member(note.author), note.text)
            .await
            .with_context(|| format!("failed to write the note for {}", note.subject))?;
        seeded.notes += 1;
    }
    tx.commit().await?;

    for (index, person) in TEAM.iter().enumerate() {
        let Some(pattern) = person.pattern else { continue };
        let days = days_for(person, pattern, index as u64, now);
        // One commit per person: the same rows an import writes, without the
        // per-day commit an import needs to survive failing halfway.
        let mut tx = pool.begin().await?;
        for day in &days {
            import::write_day(&mut tx, user_ids[index], day, person.offset()).await?;
        }
        tx.commit().await?;
        seeded.days += days.len();

        // When the server last heard from this machine: the end of the last
        // day for most, this very moment for the open one, never for the
        // agent that never reported. The dashboard's "last data 2 d ago" and
        // "never reported" come from here.
        let last_seen: Option<Moment> = match pattern {
            Pattern::Never => None,
            Pattern::Open => Some(now),
            _ => days
                .iter()
                .filter_map(|day| day.end)
                .max()
                .map(|end| import::at_offset(end, person.offset()))
                .transpose()?,
        };
        let (pulse, age) = pulse_for(pattern);
        sqlx::query(
            "UPDATE agents SET last_seen_at = $2, heartbeat_state = $3, demo_pulse_age_seconds = $4,
                    heartbeat_at = CASE WHEN $3 IS NULL THEN NULL ELSE now() - coalesce($4, 0) * interval '1 second' END,
                    heartbeat_received_at = CASE WHEN $3 IS NULL THEN NULL ELSE now() - coalesce($4, 0) * interval '1 second' END
             WHERE user_id = $1",
        )
        .bind(user_ids[index])
        .bind(last_seen)
        .bind(pulse)
        .bind(age)
        .execute(pool)
        .await?;
    }

    // After the days, whose finished tasks the units are tied to.
    // The rate from before the eight weeks of history, like the terms, so
    // every entry over it is priced.
    let rated_from = seed_monday - Days::weeks(WEEKS + 1);
    seeded.piece_work += seed_piecework(pool, member(PIECEWORKER), bookkeeper, rated_from).await?;

    seeded.exchange_rates = seed_rates(pool, bookkeeper, rated_from).await?;
    earnings::set_take_home_percent(pool, member(EMPLOYEE), Some(TAKE_HOME_PERCENT.into())).await?;

    // Pay periods over the history, and money by hand in them; then every
    // period that has ended is closed but the last, so a visitor finds
    // figures frozen, a period ready to close and the one under way.
    let books = PayBooks::of(today);
    sqlx::query("UPDATE settings SET pay_period = $1, pay_periods_from = $2 WHERE singleton")
        .bind(books.kind)
        .bind(books.from)
        .execute(pool)
        .await?;
    seeded.adjustments += seed_adjustments(pool, &member, bookkeeper, &books).await?;
    while let Some(next) = period::next_to_close(pool)
        .await
        .map_err(|error| anyhow::anyhow!("the demo's pay periods: {error}"))?
    {
        if next.ends_on > books.closed_through {
            break;
        }
        period::close_next(pool, bookkeeper, next, today)
            .await
            .map_err(|error| anyhow::anyhow!("closing the demo's pay period from {}: {error}", next.starts_on))?;
        seeded.closed_periods += 1;
    }

    // After the days, which a report has to find: through `reports::submit`
    // and the answers a manager gives, so the demo carries the rows - and the
    // notices - a real installation would.
    let reviewer = Reviewer {
        id: member(REVIEWER),
        is_admin: false,
    };
    for prefix in REPORTERS {
        let filing = match prefix {
            LATE_REPORTER => Filing::LateTwice,
            FORGETFUL_REPORTER => Filing::ForgetsOne,
            _ => Filing::OnTime,
        };
        seeded.reports += seed_reports(pool, member(prefix), reviewer, today, prefix == REPORTERS[0], filing).await?;
    }

    // How she came to hold it, as the log of a real installation would say:
    // given by the administrator, because nobody held it yet - the one change
    // of the privilege an administrator may make (ADR 0033).
    audit::Entry::new(audit::action::FINANCE_GRANTED)
        .by(administrator)
        .by_email(TEAM.iter().find(|person| person.role == UserRole::Admin).map(Person::email).unwrap_or_default())
        .on(bookkeeper)
        .labelled(format!("{BOOKKEEPER}@{DOMAIN}"))
        .with(serde_json::json!({ "recovery": true }))
        .record(pool)
        .await;

    audit::Entry::new(audit::action::DEMO_SEEDED)
        .with(serde_json::json!({
            "people": seeded.people,
            "departments": seeded.departments,
            "days": seeded.days,
            "calendar_days": seeded.calendar_days,
            "notes": seeded.notes,
            "reports": seeded.reports,
            "pay_terms": seeded.pay_terms,
            "employment": seeded.employment,
            "piece_work": seeded.piece_work,
            "adjustments": seeded.adjustments,
            "closed_periods": seeded.closed_periods,
            "exchange_rates": seeded.exchange_rates,
        }))
        .record(pool)
        .await;

    Ok(seeded)
}

/// How the demo cuts its dates into pay periods, and how far it closes them.
struct PayBooks {
    kind: PeriodKind,
    /// The start of the first period anybody worked in.
    from: Date,
    /// The end of the last period closed: the one before the last that has
    /// ended.
    closed_through: Date,
    /// A date in the last closed period, and one in the period that has ended
    /// and is left open.
    in_closed: Date,
    in_open: Date,
}

impl PayBooks {
    /// Half a month: twice a month is how much of the world pays, and over
    /// eight weeks it gives the most periods to look at - a month's salary
    /// cut in two, closed halves and an open one.
    ///
    /// The schedule starts with the history's first weekday, not with its
    /// month: a history that begins on the sixteenth would otherwise open with
    /// a closed period nobody has a day in.
    fn of(today: Date) -> Self {
        let kind = PeriodKind::HalfMonth;
        let mut first_worked = today - Days::weeks(WEEKS);
        while first_worked.is_weekend() {
            first_worked += Days(1);
        }
        let from = period::containing(kind, first_worked.first_of_month(), first_worked).starts_on;
        let current = period::containing(kind, from, today);
        let ended = period::containing(kind, from, current.starts_on - Days(1));
        let closed_through = ended.starts_on - Days(1);
        let last_closed = period::containing(kind, from, closed_through);
        Self {
            kind,
            from,
            closed_through,
            in_closed: last_closed.starts_on + Days(2),
            in_open: ended.starts_on + Days(1),
        }
    }
}

/// Who gets a bonus on the demo: the employee a visitor signs in as.
const BONUS_TO: &str = "tomas.verhoeven";

/// Writes the demo's bonuses and deductions, through the insert a holder of
/// the pay goes through: a bonus in the last closed period, typed
/// wrong and corrected, so its figures carry it frozen and its history shows
/// the correction; and a deduction in the period left open.
async fn seed_adjustments(pool: &PgPool, member: &impl Fn(&str) -> Uuid, bookkeeper: Uuid, books: &PayBooks) -> Result<usize> {
    let mut tx = pool.begin().await?;
    let typo = adjustment::CheckedEntry {
        date: books.in_closed,
        kind: adjustment::Kind::Bonus,
        amount: Decimal::from(25),
        currency: Currency::iso("USD"),
        note: "Release bonus".to_string(),
        corrects: None,
    };
    let id = adjustment::write(&mut *tx, member(BONUS_TO), &typo, bookkeeper).await?;
    let corrected = adjustment::CheckedEntry {
        amount: Decimal::from(250),
        note: "Release bonus: two hundred and fifty, not twenty-five".to_string(),
        corrects: Some(id),
        ..typo
    };
    adjustment::write(&mut *tx, member(BONUS_TO), &corrected, bookkeeper).await?;
    let advance = adjustment::CheckedEntry {
        date: books.in_open,
        kind: adjustment::Kind::Deduction,
        amount: Decimal::from(400),
        currency: Currency::iso("EUR"),
        note: "Advance paid at the start of the period".to_string(),
        corrects: None,
    };
    adjustment::write(&mut *tx, member(PIECEWORKER), &advance, bookkeeper).await?;
    tx.commit().await?;
    Ok(3)
}

/// The person a visitor signs in as, whose own pay has every part of it on
/// screen.
const EMPLOYEE: &str = "tomas.verhoeven";

/// What share of it they say reaches them.
const TAKE_HOME_PERCENT: i32 = 78;

/// The currency the demo adds its team up in.
const BASE_CURRENCY: &str = "EUR";

/// What one euro is worth in each other currency somebody on the team is paid
/// in. Invented, and close enough to life that the sums look like a payroll.
const WORTH_OF_A_EURO: [(&str, &str); 6] = [("USD", "1.17"), ("INR", "105"), ("JPY", "183"), ("BRL", "6.4"), ("NOK", "11.8"), ("TRY", "50")];

/// Sets the base currency and enters a rate for every other, from before the
/// first day anybody was paid for: a total with everything in it.
async fn seed_rates(pool: &PgPool, bookkeeper: Uuid, from: Date) -> Result<usize> {
    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE settings SET base_currency = $1 WHERE singleton")
        .bind(BASE_CURRENCY)
        .execute(&mut *tx)
        .await?;
    for (code, worth) in WORTH_OF_A_EURO {
        let rate = rates::CheckedRate {
            currency: Currency::iso(BASE_CURRENCY),
            quote: Currency::iso(code),
            rate: worth.parse().expect("the table holds decimals"),
            effective_from: from,
            note: Some("Invented for the demo".to_string()),
        };
        rates::write(&mut *tx, &rate, bookkeeper).await?;
    }
    tx.commit().await?;
    Ok(WORTH_OF_A_EURO.len())
}

/// Whose pay has a layer of piecework over a salary: the design lead, paid a
/// salary and a fee for each illustration - the mixed pay the finance module
/// was planned for (ADR 0031).
const PIECEWORKER: &str = "daniel.okafor";

/// The kind of unit the demo prices, and what one pays.
const PIECE_UNIT: &str = "illustration";
const PIECE_RATE_EUR: i64 = 85;

/// How many finished tasks get an entry.
const PIECE_ENTRIES: i64 = 6;

/// Writes the piecework of [`PIECEWORKER`]: a rate from the hire, and an entry
/// on the day each of his newest finished tasks was finished, tied to it - the
/// first of them corrected, as a bookkeeper who typed one too few would.
async fn seed_piecework(pool: &PgPool, person: Uuid, bookkeeper: Uuid, rated_from: Date) -> Result<usize> {
    let mut tx = pool.begin().await?;
    let rate = piece::CheckedRate {
        unit: PIECE_UNIT.to_string(),
        effective_from: rated_from,
        rate: Decimal::from(PIECE_RATE_EUR),
        currency: Currency::iso("EUR"),
        note: Some("Agreed at hire".to_string()),
    };
    piece::write_rate(&mut *tx, person, &rate, bookkeeper).await?;
    let mut written = 1;

    // The date a chain first reached a hundred per cent is the day it was
    // finished.
    let finished: Vec<(i32, Date)> = sqlx::query_as(
        "SELECT agent_group_id, min(date) FROM tasks
         WHERE user_id = $1 AND completeness = 100
         GROUP BY agent_group_id
         ORDER BY min(date) DESC, agent_group_id
         LIMIT $2",
    )
    .bind(person)
    .bind(PIECE_ENTRIES)
    .fetch_all(&mut *tx)
    .await?;

    let mut first = None;
    for (index, (group, date)) in finished.iter().enumerate() {
        let entry = piece::CheckedEntry {
            date: *date,
            unit: PIECE_UNIT.to_string(),
            quantity: if index % 3 == 1 { Decimal::from(2) } else { Decimal::ONE },
            task: Some(*group),
            note: None,
            corrects: None,
        };
        let id = piece::write_entry(&mut *tx, person, &entry, bookkeeper).await?;
        written += 1;
        if first.is_none() {
            first = Some((id, entry));
        }
    }
    if let Some((id, entry)) = first {
        let correction = piece::CheckedEntry {
            quantity: Decimal::from(3),
            note: Some("Three, not one: the set was delivered whole".to_string()),
            corrects: Some(id),
            ..entry
        };
        piece::write_entry(&mut *tx, person, &correction, bookkeeper).await?;
        written += 1;
    }
    tx.commit().await?;
    Ok(written)
}

/// Reports one person's finished days of work of the last two weeks, and
/// answers the older ones: approved, and - where `returns_one` - the newest of
/// those sent back instead. `filing` says how the person files them (see
/// [`LATE_REPORTER`]). Returns how many days were reported.
async fn seed_reports(pool: &PgPool, user_id: Uuid, reviewer: Reviewer, today: Date, returns_one: bool, filing: Filing) -> Result<usize> {
    // Days of work only: a day of leave asks for no report (ADR 0024).
    let mut dates: Vec<Date> =
        sqlx::query_scalar("SELECT date FROM workdays WHERE user_id = $1 AND date >= $2 AND ended_at IS NOT NULL AND kind = 'work' ORDER BY date")
            .bind(user_id)
            .bind(today - Days(REPORTED_DAYS))
            .fetch_all(pool)
            .await?;
    if filing == Filing::ForgetsOne && dates.len() > 2 {
        dates.remove(2);
    }

    let mut tx = pool.begin().await?;
    let mut answered = Vec::new();
    for date in &dates {
        let submitted = reports::submit(&mut tx, user_id, *date)
            .await
            .map_err(|error| anyhow::anyhow!("failed to report {date}: {error}"))?;
        if today.days_since(*date) > WAITING_DAYS {
            answered.push(submitted.report.id);
        }
    }

    // Each report a few minutes after its day ended, as `kasl report --send`
    // files it - and, for the late one, the two oldest the next morning,
    // forty minutes after the next working day began.
    sqlx::query(
        "UPDATE reports r SET submitted_at = w.ended_at + interval '6 minutes'
         FROM workdays w WHERE w.user_id = r.user_id AND w.date = r.date AND r.user_id = $1",
    )
    .bind(user_id)
    .execute(&mut *tx)
    .await?;
    if filing == Filing::LateTwice {
        let late: Vec<Date> = dates.iter().take(2).copied().collect();
        sqlx::query(
            "UPDATE reports r SET submitted_at = coalesce((
                 SELECT n.started_at FROM workdays n
                 WHERE n.user_id = r.user_id AND n.date > r.date AND n.kind = 'work'
                 ORDER BY n.date LIMIT 1
             ) + interval '40 minutes', r.submitted_at)
             WHERE r.user_id = $1 AND r.date = ANY($2)",
        )
        .bind(user_id)
        .bind(&late)
        .execute(&mut *tx)
        .await?;
    }

    let returned = if returns_one { answered.pop() } else { None };
    if !answered.is_empty() {
        reports::approve_in(&mut tx, reviewer, &answered)
            .await
            .map_err(|error| anyhow::anyhow!("failed to approve the demo's reports: {error}"))?;
    }
    if let Some(id) = returned {
        reports::return_in(&mut tx, reviewer, id, RETURNED_REASON)
            .await
            .map_err(|error| anyhow::anyhow!("failed to return a demo report: {error}"))?;
    }
    tx.commit().await?;
    Ok(dates.len())
}

/// How a reporter on the demo files their days.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Filing {
    /// Every day, minutes after it ends.
    OnTime,
    /// The two oldest the next morning.
    LateTwice,
    /// Every day but one.
    ForgetsOne,
}

/// The demo's production calendar: the dates of [`HOLIDAY_WEEKS_AGO`], placed
/// relative to `now`.
///
/// One function for the rows the seed writes and the days the agents keep, so
/// the team rests on the holiday and works the transferred Saturday. Before
/// 0.28 the two were decided apart, and the timesheet drew every person as
/// owing a Saturday nobody had been told to work.
fn demo_calendar(now: Moment) -> Vec<(Date, CalendarDayKind, &'static str)> {
    let today = now.date();
    HOLIDAY_WEEKS_AGO
        .iter()
        .map(|&(weeks_ago, kind, note)| (weekday_near(today - Days::weeks(weeks_ago), kind), kind, note))
        .collect()
}

/// A date of the sort the kind needs, near the one asked for.
///
/// A holiday and a short day have to land on a weekday to mean anything - a
/// holiday on a Sunday takes nothing away - and a working weekend has to land
/// on a Saturday. Without this the demo's calendar would be seeded on whatever
/// weekday the install happened to fall on, and a third of the time it would
/// change no number on any screen.
fn weekday_near(date: Date, kind: CalendarDayKind) -> Date {
    let wants_weekend = kind == CalendarDayKind::WorkingWeekend;
    let mut date = date;
    for _ in 0..7 {
        let weekend = date.is_weekend();
        if weekend == wants_weekend && (!wants_weekend || date.weekday() == Weekday::Saturday) {
            return date;
        }
        date += Days(1);
    }
    date
}

/// The pulse a pattern gets, and how old it is kept.
///
/// Only the people whose day is happening now get a live one; everyone else
/// has stopped for the day, which on a real installation is silence, and
/// silence is what a visitor should see it look like (ADR 0014).
fn pulse_for(pattern: Pattern) -> (Option<AgentState>, Option<i32>) {
    let state = match pattern {
        // Mid-day, at the keyboard - the row that reads "working".
        Pattern::Open => Some(AgentState::Working),
        // Also mid-day, but away from it: the demo needs both live states on
        // screen, or "paused" would never be seen.
        Pattern::Breaks => Some(AgentState::Paused),
        // Their agent is up and reporting, they are simply done for the day.
        // This is what distinguishes `idle` from `offline` - and the reason
        // the dashboard needs both.
        Pattern::Steady => Some(AgentState::Idle),
        // The machine nobody is at. `idle` rather than `working`: kasl is up
        // and reporting, and its watcher sees no activity - which is precisely
        // why nobody closed the day. A live pulse matters here beyond the
        // colour of one cell, because it is what keeps this row out of the
        // silence alert: what is wrong with this person is an open day, and
        // two alerts about it would be the server saying one thing twice.
        Pattern::Stranded => Some(AgentState::Idle),
        // A pulse that is deliberately old: the agent was running this morning
        // and has stopped answering. That is the row a manager should look at
        // first, and it is only visible if the demo carries one - "no pulse at
        // all" reads as `unknown`, which says nothing about the person.
        Pattern::Long | Pattern::Fading => Some(AgentState::Working),
        // Silent and Never never sent one, which is `unknown`.
        _ => None,
    };
    // Zero for the live ones; well past the threshold for the two that have
    // stopped. Recorded on the row rather than recomputed, so the refresh
    // knows which is which - a pulse that merely aged is indistinguishable
    // from one seeded old.
    let age = state.map(|_| {
        if matches!(pattern, Pattern::Long | Pattern::Fading) {
            STALE_PULSE_AGE_SECONDS
        } else {
            0
        }
    });
    (state, age)
}

/// How stale the demo's newest day may be before the whole team is regenerated.
///
/// Two days, so an ordinary weekend is not staleness: the fictional team works
/// weekdays, and on a Sunday its newest day is rightly Friday's.
const STALE_HISTORY_DAYS: i64 = 2;

/// Whether the demo's history has stopped reaching the present.
///
/// The demo is generated once, anchored to the day it was seeded, and nothing
/// has moved it since - so a stand left running for a fortnight shows a team
/// that stopped working a fortnight ago. Every row reads "no days recorded for
/// 16 days", which is a truthful description of the data and a false one of
/// the product.
pub async fn history_is_stale(pool: &PgPool, now: Moment) -> Result<bool, sqlx::Error> {
    let newest: Option<Date> = sqlx::query_scalar("SELECT max(date) FROM workdays").fetch_one(pool).await?;
    // No days at all is not staleness - it is a demo mid-seed, or one whose
    // days somebody removed on purpose. Regenerating there would be this
    // function inventing a reason.
    let Some(newest) = newest else { return Ok(false) };
    Ok(now.date().days_since(newest) > STALE_HISTORY_DAYS)
}

/// Why a demo is about to be generated again.
#[derive(Debug, PartialEq, Eq)]
pub enum Regenerate {
    /// Another version of the server generated it - `None` for one from
    /// before the version was recorded.
    OtherVersion { seeded_by: Option<String> },
    /// Its newest day is more than [`STALE_HISTORY_DAYS`] behind today.
    StaleHistory,
}

/// Whether the demo is to be generated again on this start, and why.
///
/// Two reasons, one remedy. A stand left running shows a team that stopped
/// working the day it was seeded (v0.22.2). A stand upgraded to a new version
/// carries the old generator's team: a demo seeded before v0.17 had no
/// pulses, before v0.21 no calendar, before v0.25 no notes - each the one
/// thing its version was released to show. The pulse and the calendar were
/// patched in field by field (`ensure_pulses`, `ensure_calendar`) and the
/// notes would have been the third patch; instead the stand is born again on
/// every upgrade, and a milestone that adds to the seed adds nothing here.
pub async fn regeneration_due(pool: &PgPool, now: Moment) -> Result<Option<Regenerate>, sqlx::Error> {
    let seeded_by: Option<String> = sqlx::query_scalar("SELECT demo_seeded_by FROM settings WHERE singleton")
        .fetch_one(pool)
        .await?;
    if seeded_by.as_deref() != Some(GENERATOR) {
        return Ok(Some(Regenerate::OtherVersion { seeded_by }));
    }
    if history_is_stale(pool, now).await? {
        return Ok(Some(Regenerate::StaleHistory));
    }
    Ok(None)
}

/// Throws the fictional team away and generates it again from today.
///
/// The third time this shape was needed decided its form. `ensure_pulses`
/// (v0.17.1) and `ensure_calendar` (v0.21) each taught the demo one new field,
/// and each time the version after brought another - because the thing being
/// repaired was never the field. It is that the demo's history is anchored to
/// the moment it was seeded, and to the version that seeded it, while the
/// whole job of a shopfront is to show "this week" of this version.
///
/// Regenerating removes the class instead of the instance: whatever a later
/// milestone adds to the seed arrives on the stand by itself, because the
/// stand is not mended, it is born again. The generator is deterministic for a
/// given "today" and writes through `import::write_days` - the same path a
/// real import takes - so this exercises what ships.
///
/// What is lost is what a visitor clicked: an acknowledged alert, a password
/// they changed. On a demo that is not a loss. "I dismissed this yesterday and
/// it is back" describes the product more honestly than a team that has not
/// worked since the third of September.
///
/// Refuses anything that is not already a demo, so a mistaken `KASL_DEMO` on a
/// real installation cannot reach this.
pub async fn reseed(pool: &PgPool, now: Moment) -> Result<Seeded> {
    if !matches!(status(pool).await?, Status::Demo) {
        bail!("only a demo installation is regenerated; this one is not one");
    }

    // Everything the seed creates, in one transaction. `users` cascades to
    // agents, workdays, pauses, tasks, alerts, notes and notices; the rest are
    // named because nothing points at them from `users`.
    let mut tx = pool.begin().await?;
    // Closes go with the bookkeeper who made them, through the cascade.
    sqlx::query("DELETE FROM users").execute(&mut *tx).await?;
    sqlx::query("DELETE FROM departments").execute(&mut *tx).await?;
    sqlx::query("DELETE FROM calendar_days").execute(&mut *tx).await?;
    sqlx::query("DELETE FROM tags").execute(&mut *tx).await?;
    sqlx::query("DELETE FROM currencies").execute(&mut *tx).await?;
    // The entered ones: a bank's name nobody, and are true of any team.
    sqlx::query("DELETE FROM exchange_rates WHERE source = 'entered'").execute(&mut *tx).await?;
    sqlx::query("DELETE FROM audit_log").execute(&mut *tx).await?;
    // The mark comes off last inside the transaction, because `seed` refuses a
    // database that still carries it. Either both happen or neither does: a
    // process that dies here leaves a demo that is still a demo.
    sqlx::query("UPDATE settings SET demo = false, pay_period = NULL, pay_periods_from = NULL, base_currency = NULL WHERE singleton")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    seed(pool, now).await
}

/// Re-stamps the demo's seeded pulses so they stay fresh.
///
/// The demo is seeded once, but a pulse is believed for three minutes - so
/// without this every live row on the demo would turn "offline" while the
/// first visitor was still reading the page, and the milestone would be
/// invisible on the one installation built to show it off.
///
/// Only rows that already carry a state are touched: which people are working,
/// paused or idle was decided at seed time and stays decided, and an agent
/// seeded silent must keep looking silent. Returns how many were re-stamped.
///
/// Only the pulses that were fresh when they were written are pulled forward.
/// Two of the demo's agents are seeded deliberately stale - they are the "this
/// machine has stopped answering" row a manager should look at first - and a
/// refresh that pulled every stamp up to `now()` would quietly heal them,
/// leaving the dashboard with no offline row to show. They are held at a fixed
/// age instead, so they stay offline for as long as the demo runs.
///
/// Nothing like this runs on a real installation - there a pulse means an
/// agent sent one, and a server that invented them would be lying about the
/// only thing this endpoint is for.
pub async fn refresh_pulses(pool: &PgPool) -> Result<u64, sqlx::Error> {
    // Each row is re-stamped to the age the seed chose for it, read off the
    // row itself. Only agents the demo gave an age are touched, so an agent a
    // visitor pointed at the demo keeps whatever pulse it actually sent.
    let updated = sqlx::query(
        "UPDATE agents
         SET heartbeat_at = now() - demo_pulse_age_seconds * interval '1 second',
             heartbeat_received_at = now() - demo_pulse_age_seconds * interval '1 second'
         WHERE heartbeat_state IS NOT NULL AND demo_pulse_age_seconds IS NOT NULL AND revoked_at IS NULL",
    )
    .execute(pool)
    .await?;
    Ok(updated.rows_affected())
}

/// How old the demo's stopped agents are kept.
///
/// Comfortably past the staleness threshold, and stable across refreshes, so
/// "this machine stopped answering" stays on the dashboard rather than healing
/// itself a minute after the visitor arrives.
const STALE_PULSE_AGE_SECONDS: i32 = (heartbeat::STALE_AFTER_SECONDS * 4) as i32;

/// Keeps the demo's pulses fresh for as long as the server runs.
///
/// Started only when the installation is a demo. Re-stamps at half the
/// staleness threshold, so a slow tick cannot let the dashboard flicker
/// through "offline" between two refreshes.
pub fn keep_pulses_fresh(pool: PgPool) {
    let period = std::time::Duration::from_secs((heartbeat::STALE_AFTER_SECONDS / 2).max(1) as u64);
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(period);
        // The first tick fires immediately and would re-stamp what `seed` just
        // wrote; skipping it costs nothing and keeps the log quiet.
        ticker.tick().await;
        loop {
            ticker.tick().await;
            if let Err(error) = refresh_pulses(&pool).await {
                // Worth a line, not worth stopping for: the dashboard degrades
                // to "offline", which is at least an honest reading of a
                // server that cannot reach its database.
                tracing::warn!(%error, "failed to refresh the demo pulses");
            }
        }
    });
}

/// Eight weeks of one person's days, ending yesterday.
///
/// Deterministic: the same person on the same date produces the same days.
/// `index` seeds the generator so people do not share a stream and reordering
/// the team table does not reshape everyone's history.
fn days_for(person: &Person, pattern: Pattern, index: u64, now: Moment) -> Vec<AgentDay> {
    if pattern == Pattern::Never {
        return Vec::new();
    }

    let mut rng = Rng::new(index);
    let now_local = now.local(person.offset());
    let today = Date::from(now_local.date());
    let first = today - Days::weeks(WEEKS);
    let pool = task_pool(person.department.unwrap_or("Support"));

    // Tasks not yet finished, carried into the next day the way kasl carries
    // them: same group id, higher completeness.
    let mut carried: Vec<(i32, &'static str, i16)> = Vec::new();
    let mut next_task_id = 1;
    let mut days = Vec::new();

    // Wednesday to Friday of the week before last; see [`ON_LEAVE`].
    let this_monday = today.monday();
    let leave = (this_monday - Days(12))..=(this_monday - Days(10));
    let calendar = demo_calendar(now);
    let marked = |date: Date, wanted: CalendarDayKind| calendar.iter().any(|&(on, kind, _)| on == date && kind == wanted);

    for offset in 0..today.days_since(first) {
        let date = first + Days(offset);

        // Nobody works the holiday, and everybody works the Saturday the
        // calendar moved into the week.
        if marked(date, CalendarDayKind::Holiday) {
            continue;
        }
        let working_weekend = marked(date, CalendarDayKind::WorkingWeekend);

        if pattern == ON_LEAVE && leave.contains(&date) {
            days.push(AgentDay {
                date,
                // Filed the way a day off is: at the hour the day would have
                // started, with no hours on it.
                start: date.midnight() + minutes(9 * 60),
                end: Some(date.midnight() + minutes(9 * 60)),
                pauses: Vec::new(),
                tasks: Vec::new(),
                kind: WorkdayKind::Vacation,
            });
            continue;
        }

        if date.is_weekend() && !working_weekend {
            continue;
        }
        if pattern == Pattern::Silent && date >= today - Days(7) {
            continue;
        }

        // A day off now and then. Two shapes, and the difference is the point:
        // a day the person marked as sick is a row saying so, and the norm
        // excuses it (ADR 0017); a day nobody recorded at all is a gap, and
        // the dashboard has to keep showing what that looks like.
        //
        // `chance` takes a percentage, not one-in-n. Written as `chance(4)`
        // and `chance(2)` this came to four per cent of two per cent - eight
        // days in ten thousand - and the demo seeded no leave at all, which a
        // count against the seeded database caught and nothing else could.
        if rng.chance(8) {
            if rng.chance(60) {
                days.push(AgentDay {
                    date,
                    // A day off still has a date and a shape: the agent files
                    // it at the hour the day would have started, with no
                    // hours on it.
                    start: date.midnight() + minutes(9 * 60),
                    end: Some(date.midnight() + minutes(9 * 60)),
                    pauses: Vec::new(),
                    tasks: Vec::new(),
                    kind: WorkdayKind::Sick,
                });
            }
            continue;
        }

        let week = (date.days_since(first) / 7) as f64;
        let (start_minute, span_minutes) = match pattern {
            // Up to thirteen and a half hours at the top of the range, so the
            // worst days clear the 1.5x overwork bar (twelve hours against the
            // eight-hour norm) while the ordinary ones stay under it. Both
            // sides matter: a pattern always over the line would make the
            // alert look like a property of the person rather than of a day.
            Pattern::Long => (rng.range(8 * 60, 8 * 60 + 30), rng.range(10 * 60, 13 * 60 + 30)),
            Pattern::Fading => (rng.range(9 * 60, 9 * 60 + 45), (8.5 * 60.0 - week * 0.45 * 60.0) as i64 + rng.range(-15, 15)),
            // Six-tenths of a full day plus the usual wobble, starting late
            // morning: the shape that matches the rate on her account.
            Pattern::PartTime => (rng.range(10 * 60, 10 * 60 + 30), rng.range(4 * 60 + 40, 5 * 60 + 10)),
            _ => (rng.range(8 * 60 + 45, 9 * 60 + 30), rng.range(7 * 60 + 45, 8 * 60 + 45)),
        };
        let start = date.midnight() + minutes(start_minute);
        let end = start + SignedDuration::from_mins(span_minutes);

        let pauses = pauses_for(&mut rng, pattern, start, span_minutes);
        let tasks = tasks_for(&mut rng, pool, &mut carried, &mut next_task_id, end);

        days.push(AgentDay {
            date,
            start,
            end: Some(end),
            pauses,
            tasks,
            kind: WorkdayKind::Work,
        });
    }

    if pattern == Pattern::Stranded {
        // The last day worked, and never closed. Not "a long day": the day is
        // still open now, which is what makes every total it will eventually
        // produce wrong, and what the alert is about.
        //
        // The last day *worked*, not yesterday's date. Yesterday is a Saturday
        // on a Sunday and a Sunday on a Monday, and on any day it can be a day
        // off or a gap - and a day stranded on a date nobody worked is a bare
        // row with no lunch and no tasks, on a weekend for a team that works
        // weekdays: a second, accidental fiction, and one the employee's own
        // screen shows first. The day is turned open where it stands, so it
        // keeps its lunch and its tasks - what makes it stranded is the
        // missing `ended_at`, not an empty day.
        //
        // And open for longer than the alert waits. In the first hours after
        // midnight yesterday's day is fifteen hours old, and a demo seeded then
        // showed nobody's day left open; the one before it is taken instead,
        // with nothing recorded since.
        let last_worked = days
            .iter()
            .rposition(|day| day.kind == WorkdayKind::Work && now_local.duration_since(day.start) >= OPEN_TOO_LONG);
        // Eight weeks of weekdays always hold one; without it there is simply
        // nothing to strand, and the person reads as steady.
        if let Some(last) = last_worked {
            days.truncate(last + 1);
            let day = &mut days[last];
            day.end = None;
            // Pauses that ended: the ones inside the day that was actually
            // worked. An open pause would say somebody is on a break right now,
            // on a machine nobody has touched since.
            day.pauses.retain(|pause| pause.end.is_some());
        }
    }

    if pattern == Pattern::Open {
        // Started three hours ago, or at midnight if the day is younger than
        // that: an open day's start cannot lie on yesterday's date, which has
        // its own row.
        let start = (now_local - SignedDuration::from_hours(3)).max(today.midnight());
        let elapsed = now_local.duration_since(start).as_mins();
        let mut pauses = Vec::new();
        if elapsed > 90 {
            let pause_start = start + SignedDuration::from_mins(elapsed / 2);
            pauses.push(AgentPause {
                start: pause_start,
                end: Some(pause_start + SignedDuration::from_mins(11)),
                duration_seconds: Some(11 * 60),
                manual: false,
                reason: None,
            });
        }
        let name = carried.first().map(|(_, name, _)| *name).unwrap_or(pool[0]);
        let group = carried.first().map(|(group, _, _)| *group).unwrap_or(next_task_id);
        days.push(AgentDay {
            date: today,
            start,
            end: None,
            pauses,
            kind: WorkdayKind::Work,
            tasks: vec![AgentTask {
                agent_task_id: next_task_id,
                agent_group_id: group,
                recorded_at: now_local - SignedDuration::from_mins(elapsed.min(20)),
                name: name.to_string(),
                comment: None,
                completeness: 40,
            }],
        });
    }

    days
}

/// The interruptions of one day.
///
/// Placed on hourly slots so they never overlap: each starts within the first
/// half hour of its slot and lasts under half an hour. Lunch sits near the
/// middle of the day; whether it is a detected absence or a break the person
/// entered depends on the pattern.
fn pauses_for(rng: &mut Rng, pattern: Pattern, start: LocalTime, span_minutes: i64) -> Vec<AgentPause> {
    let manual = pattern == Pattern::Breaks;
    let hours = span_minutes / 60;
    let mut pauses = Vec::new();

    // The fourth hour of an eight-hour day, and the middle of a shorter one.
    // A fixed fourth hour put a part-timer's lunch forty minutes before they
    // stopped, and a forty-minute lunch would then have run past the end of
    // the day it was inside.
    let lunch_hour = (hours / 2).clamp(1, 4);
    let lunch = start + SignedDuration::from_hours(lunch_hour) + SignedDuration::from_mins(rng.range(0, 15));
    pauses.push(pause(lunch, rng.range(28, 40), manual, manual.then_some("Lunch")));

    let idle_count = match pattern {
        Pattern::Long => rng.range(1, 2),
        Pattern::Breaks => rng.range(1, 3),
        _ => rng.range(2, 3),
    };
    let mut slots: Vec<i64> = (1..hours).filter(|slot| *slot != lunch_hour).collect();
    for _ in 0..idle_count {
        if slots.is_empty() {
            break;
        }
        let slot = slots.remove(rng.range(0, slots.len() as i64 - 1) as usize);
        let at = start + SignedDuration::from_hours(slot) + SignedDuration::from_mins(rng.range(0, 30));
        let reason = manual.then(|| *rng.pick(&BREAK_REASONS[1..]));
        pauses.push(pause(at, rng.range(5, 25), manual, reason));
    }

    pauses.sort_by_key(|pause| pause.start);
    pauses
}

fn pause(start: LocalTime, minutes: i64, manual: bool, reason: Option<&str>) -> AgentPause {
    AgentPause {
        start,
        end: Some(start + SignedDuration::from_mins(minutes)),
        duration_seconds: Some((minutes * 60) as i32),
        manual,
        reason: reason.map(str::to_string),
    }
}

/// The tasks logged at the end of one day.
///
/// About half the time a task continues from the day before, so the history
/// shows work carried across days the way kasl records it; the rest are new.
/// Unfinished ones are carried forward, two at most.
fn tasks_for(rng: &mut Rng, pool: &[&'static str], carried: &mut Vec<(i32, &'static str, i16)>, next_id: &mut i32, end: LocalTime) -> Vec<AgentTask> {
    let count = rng.range(2, 4);
    let mut tasks = Vec::new();
    let mut still_open = Vec::new();

    for _ in 0..count {
        let continued = !carried.is_empty() && rng.chance(55);
        let (group, name, completeness) = if continued {
            let (group, name, done) = carried.remove(0);
            (group, name, (done + rng.range(20, 50) as i16).min(100))
        } else {
            let name = *rng.pick(pool);
            (*next_id, name, [20i16, 40, 60, 80, 100][rng.range(0, 4) as usize])
        };
        let id = *next_id;
        *next_id += 1;

        tasks.push(AgentTask {
            agent_task_id: id,
            agent_group_id: group,
            recorded_at: end - SignedDuration::from_mins(rng.range(2, 15)),
            name: name.to_string(),
            comment: None,
            completeness,
        });
        if completeness < 100 && still_open.len() < 2 {
            still_open.push((group, name, completeness));
        }
    }

    *carried = still_open;
    tasks
}

fn minutes(since_midnight: i64) -> SignedDuration {
    SignedDuration::from_mins(since_midnight)
}

/// A small deterministic generator (xorshift64*).
///
/// Not `rand`: its output for a given seed is not promised to stay the same
/// across versions, and the point of seeding is that the demo looks the same
/// after a dependency update as before it.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        // Mixed so that neighbouring seeds do not produce neighbouring streams;
        // the `| 1` keeps zero - the one state xorshift never leaves - out.
        Self((seed + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A value in `low..=high`.
    fn range(&mut self, low: i64, high: i64) -> i64 {
        debug_assert!(low <= high);
        low + (self.next() % (high - low + 1) as u64) as i64
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.range(0, items.len() as i64 - 1) as usize]
    }
}

/// What `GET /api/v1/demo/accounts` answers on a demo.
#[derive(Debug, Serialize)]
struct Accounts {
    password: &'static str,
    accounts: Vec<Account>,
}

/// The accounts a visitor may sign in as, and their password.
///
/// Unauthenticated on purpose - it is what the login screen shows before
/// anyone is signed in - and answered only where the database says this is a
/// demo, so a real installation with a real team never lists anybody here.
pub async fn accounts(State(state): State<AppState>) -> Result<impl IntoResponse, ApiError> {
    let demo: bool = sqlx::query_scalar("SELECT demo FROM settings WHERE singleton").fetch_one(&state.pool).await?;
    if !demo {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "this server is not a demo"));
    }
    Ok(Json(Accounts {
        password: PASSWORD,
        accounts: showcase(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(date: &str, time: &str) -> Moment {
        format!("{date}T{time}Z").parse().expect("a test timestamp")
    }

    fn person(pattern: Pattern) -> &'static Person {
        TEAM.iter().find(|person| person.pattern == Some(pattern)).expect("every pattern has a person")
    }

    #[test]
    fn every_department_names_a_manager_who_is_in_the_team() {
        for department in &DEPARTMENTS {
            let manager = TEAM.iter().find(|person| person.email().starts_with(department.manager));
            let manager = manager.unwrap_or_else(|| panic!("{} names nobody in the team", department.name));
            assert_eq!(manager.role, UserRole::Manager, "{} is run by a {:?}", department.name, manager.role);
            assert_eq!(manager.department, Some(department.name), "a manager belongs to the department they run");
        }
    }

    #[test]
    fn the_team_has_one_of_every_role_and_every_pattern() {
        for role in [UserRole::Admin, UserRole::Manager, UserRole::Employee] {
            assert!(TEAM.iter().any(|person| person.role == role), "nobody is a {role:?}");
        }
        // Every pattern the enum has, read off the enum rather than listed
        // here. A hand-written list is the shape of guard that stays green
        // while the world grows past it: `PartTime` was added and never
        // appeared here, so nothing would have noticed if nobody carried it.
        // `Pattern::ALL` is the one place the set is written down, and a
        // variant added without a person to show it fails on the same day.
        for pattern in Pattern::ALL {
            assert!(TEAM.iter().any(|person| person.pattern == Some(pattern)), "nobody is {pattern:?}");
        }
        let offered: Vec<(UserRole, bool)> = showcase().iter().map(|account| (account.role, account.finance)).collect();
        assert_eq!(
            offered,
            [
                // The manager's dashboard is what the demo is for.
                (UserRole::Manager, false),
                (UserRole::Employee, false),
                (UserRole::Employee, true),
                (UserRole::Admin, false),
            ],
            "one account of each role to try, and whoever keeps the pay"
        );
    }

    #[test]
    fn the_pay_is_kept_by_somebody_the_role_does_not_explain() {
        // The privilege apart from the role is what the demo shows of it: an
        // employee by role keeps the pay, and the administrator does not.
        let keeper = TEAM.iter().find(|person| person.keeps_the_pay()).expect("the bookkeeper is in the team");
        assert_eq!(keeper.role, UserRole::Employee);
        assert!(keeper.department.is_none(), "she keeps the pay from outside the departments");
        assert!(keeper.pattern.is_none(), "and nobody tracks her");
    }

    #[test]
    fn every_closed_period_holds_somebodys_days_whatever_day_it_is_seeded_on() {
        // A year of first starts: the boundary between two halves of a month
        // falls somewhere else against the eight weeks on each of them.
        let mut now = at("2026-12-11", "10:00:00");
        for _ in 0..366 {
            let today = now.date();
            let books = PayBooks::of(today);
            let mut closed = period::open_periods(books.kind, books.from, books.from, books.closed_through);
            assert!(closed.len() >= 2, "{today}: {closed:?}");
            assert_eq!(closed.last().map(|last| last.ends_on), Some(books.closed_through), "{today}");
            assert!(books.in_closed <= books.closed_through && books.in_open > books.closed_through, "{today}");
            for (index, person) in TEAM.iter().enumerate() {
                let Some(pattern) = person.pattern else { continue };
                let days = days_for(person, pattern, index as u64, now);
                closed.retain(|period| !days.iter().any(|day| day.date >= period.starts_on && day.date <= period.ends_on));
                if closed.is_empty() {
                    break;
                }
            }
            assert!(closed.is_empty(), "{today}: nobody has a day in {closed:?}");
            now = now + Days(1);
        }
    }

    #[test]
    fn emails_are_under_a_reserved_domain() {
        // The names are invented; the domain guarantees the addresses are too.
        for person in &TEAM {
            assert!(person.email().ends_with("@example.com"), "{}", person.email());
        }
        let mut emails: Vec<String> = TEAM.iter().map(Person::email).collect();
        emails.dedup();
        assert_eq!(emails.len(), TEAM.len(), "two people share an address");
    }

    #[test]
    fn the_history_is_the_same_for_the_same_today() {
        // A screenshot taken from one demo must be reproducible on another
        // started the same day.
        let now = at("2026-08-29", "10:00:00");
        let person = person(Pattern::Steady);
        let one = days_for(person, Pattern::Steady, 4, now);
        let two = days_for(person, Pattern::Steady, 4, now);
        assert_eq!(one.len(), two.len());
        for (a, b) in one.iter().zip(&two) {
            assert_eq!(
                (a.date, a.start, a.end, a.pauses.len(), a.tasks.len()),
                (b.date, b.start, b.end, b.pauses.len(), b.tasks.len())
            );
        }
        assert!(
            one.len() >= 35,
            "eight weeks of weekdays, minus the odd sick day, is at least 35 days; got {}",
            one.len()
        );
    }

    #[test]
    fn days_end_yesterday_and_follow_the_demo_calendar() {
        let now = at("2026-08-29", "10:00:00");
        let person = person(Pattern::Steady);
        let days = days_for(person, Pattern::Steady, 4, now);
        let today = Date::from(now.local(person.offset()).date());
        let calendar = demo_calendar(now);
        let on = |wanted: CalendarDayKind| calendar.iter().find(|(_, kind, _)| *kind == wanted).map(|(date, _, _)| *date).unwrap();

        // The team works the transferred Saturday and rests on the holiday:
        // the calendar and the agents agree, or the timesheet draws a whole
        // team owing a day it was never told to work.
        assert!(
            days.iter().any(|day| day.date == on(CalendarDayKind::WorkingWeekend)),
            "the working Saturday is worked"
        );
        assert!(days.iter().all(|day| day.date != on(CalendarDayKind::Holiday)), "the holiday is not");

        for day in &days {
            assert!(day.date < today, "{} is not in the past", day.date);
            let weekend = day.date.is_weekend();
            assert!(!weekend || day.date == on(CalendarDayKind::WorkingWeekend), "{} is a weekend", day.date);
            assert!(day.end.is_some(), "every past day is closed");
            let end = day.end.unwrap();
            for pause in &day.pauses {
                assert!(pause.start > day.start && pause.end.unwrap() < end, "a pause lies inside its day");
            }
            for pair in day.pauses.windows(2) {
                assert!(pair[0].end.unwrap() <= pair[1].start, "pauses do not overlap on {}", day.date);
            }
        }
    }

    #[test]
    fn the_open_day_is_today_and_still_running() {
        let now = at("2026-08-29", "14:00:00");
        let person = person(Pattern::Open);
        let days = days_for(person, Pattern::Open, 7, now);
        let today = Date::from(now.local(person.offset()).date());
        let open = days.iter().find(|day| day.end.is_none()).expect("one day is open");
        assert_eq!(open.date, today);
        assert!(open.start <= now.local(person.offset()));
        assert_eq!(days.iter().filter(|day| day.end.is_none()).count(), 1);
    }

    #[test]
    fn the_stranded_day_has_been_open_too_long_at_any_hour() {
        // Shortly after midnight yesterday's day is not old enough for the
        // alert it is there to raise, and the stand is born at any hour.
        let person = person(Pattern::Stranded);
        for hour in 0..24 {
            for index in 0..10 {
                let now = at("2026-10-07", &format!("{hour:02}:17:00"));
                let days = days_for(person, Pattern::Stranded, index, now);
                let open = days.iter().find(|day| day.end.is_none()).expect("one day is stranded");
                let open_for = now.local(person.offset()).duration_since(open.start);
                assert!(open_for >= OPEN_TOO_LONG, "at {hour}:17 (seed {index}) it is {open_for:?} old");
                assert_eq!(days.last().map(|day| day.date), Some(open.date), "nothing after the day nobody closed");
            }
        }
    }

    #[test]
    fn the_stranded_day_is_the_last_day_worked_on_any_day_of_the_week() {
        // The stand is born on whatever day it is born on. Stranding
        // yesterday's date left a bare open row on Saturday when the demo
        // started on a Sunday - no lunch, no tasks, a weekend for a team that
        // works weekdays - and the same on any date that was a day off or a
        // gap. Every weekday of a week, across many generator seeds so the
        // days off land everywhere.
        let person = person(Pattern::Stranded);
        for date in ["2026-10-05", "2026-10-06", "2026-10-07", "2026-10-08", "2026-10-09", "2026-10-10", "2026-10-11"] {
            let now = at(date, "12:00:00");
            for index in 0..40 {
                let days = days_for(person, Pattern::Stranded, index, now);
                let open: Vec<&AgentDay> = days.iter().filter(|day| day.end.is_none()).collect();
                assert_eq!(open.len(), 1, "one day is stranded when seeded on {date} (seed {index})");
                let open = open[0];
                let last_worked = days.iter().filter(|day| day.kind == WorkdayKind::Work).map(|day| day.date).max();
                assert_eq!(Some(open.date), last_worked, "seeded on {date} (seed {index})");
                assert!(!open.date.is_weekend(), "stranded on a weekend: {}", open.date);
                assert!(!open.pauses.is_empty(), "the stranded day keeps its lunch: {}", open.date);
                assert!(!open.tasks.is_empty(), "the stranded day keeps its tasks: {}", open.date);
                assert!(open.pauses.iter().all(|pause| pause.end.is_some()), "nobody is on a break on {}", open.date);
            }
        }
    }

    #[test]
    fn an_open_day_started_after_midnight_does_not_reach_into_yesterday() {
        // 01:00 local: three hours ago is yesterday, which has its own row.
        let person = person(Pattern::Open);
        let now = at("2026-08-29", "04:00:00"); // 01:00 at UTC-3
        let days = days_for(person, Pattern::Open, 7, now);
        let open = days.iter().find(|day| day.end.is_none()).unwrap();
        assert_eq!(open.start, open.date.midnight());
    }

    #[test]
    fn the_silent_agent_stops_a_week_before_today() {
        let now = at("2026-08-29", "10:00:00");
        let person = person(Pattern::Silent);
        let days = days_for(person, Pattern::Silent, 9, now);
        let today = Date::from(now.local(person.offset()).date());
        assert!(!days.is_empty());
        assert!(days.iter().all(|day| day.date < today - Days(7)), "nothing in the last week");
    }

    #[test]
    fn the_fading_hours_actually_fade() {
        let now = at("2026-08-29", "10:00:00");
        let person = person(Pattern::Fading);
        let days = days_for(person, Pattern::Fading, 6, now);
        // Worked days only. This is a claim about how long a working day is,
        // and a day off is zero minutes long by construction - one landing in
        // the first five would drag the average and fail a fade that is
        // happening exactly as intended.
        let worked: Vec<&AgentDay> = days.iter().filter(|day| day.kind == WorkdayKind::Work).collect();
        let span = |day: &&AgentDay| day.end.unwrap().duration_since(day.start).as_mins();
        let first_week: Vec<i64> = worked.iter().take(5).map(span).collect();
        let last_week: Vec<i64> = worked.iter().rev().take(5).map(span).collect();
        let average = |week: &[i64]| week.iter().sum::<i64>() / week.len() as i64;
        assert!(
            average(&first_week) - average(&last_week) > 120,
            "the last week should be hours shorter than the first: {first_week:?} vs {last_week:?}"
        );
    }

    #[test]
    fn tasks_carry_across_days_under_one_group() {
        let now = at("2026-08-29", "10:00:00");
        let person = person(Pattern::Steady);
        let days = days_for(person, Pattern::Steady, 4, now);
        let mut ids = std::collections::HashSet::new();
        let mut carried = 0;
        for day in &days {
            for task in &day.tasks {
                assert!(ids.insert(task.agent_task_id), "agent_task_id {} repeats", task.agent_task_id);
                if task.agent_group_id != task.agent_task_id {
                    carried += 1;
                }
            }
        }
        assert!(carried > 0, "some work should span more than one day");
    }

    #[test]
    fn the_never_pattern_has_no_days() {
        let person = person(Pattern::Never);
        assert!(days_for(person, Pattern::Never, 11, at("2026-08-29", "10:00:00")).is_empty());
    }

    #[test]
    fn the_generator_stays_in_range() {
        let mut rng = Rng::new(3);
        for _ in 0..1000 {
            let value = rng.range(5, 7);
            assert!((5..=7).contains(&value));
        }
        let mut heads = 0;
        for _ in 0..1000 {
            if rng.chance(50) {
                heads += 1;
            }
        }
        assert!((350..=650).contains(&heads), "a 50% chance came up {heads} times in 1000");
    }
}
