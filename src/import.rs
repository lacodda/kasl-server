//! Importing an agent's local history.
//!
//! A team that adopts kasl-server late has employees who tracked their time
//! locally for months. That history is in an ordinary SQLite file on their
//! machine, and it should not be thrown away because the server arrived after
//! it. This reads that file and writes the days into the server's tables.
//!
//! The awkward part is time. kasl stores bare wall-clock text - `datetime(...,
//! 'localtime')`, no offset anywhere - which is unambiguous on the one machine
//! that wrote it and meaningless to a server serving several time zones. There
//! is nothing in the file to recover the offset from, so whoever runs the
//! import states it, and the choice is theirs to make and to get wrong (ADR
//! 0003, ADR 0006).

use anyhow::{Context, Result, bail};
use rusqlite::Connection;
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    calendar::WorkdayKind,
    employment::Employment,
    time::{Date, LocalTime, Moment, Offset},
};

/// The format kasl's `datetime()` writes: no offset, no fractional seconds.
const AGENT_TIME_FORMAT: &str = "%Y-%m-%d %H:%M:%S";

/// One workday as it appears in the agent's database.
#[derive(Debug)]
pub struct AgentDay {
    pub date: Date,
    pub start: LocalTime,
    pub end: Option<LocalTime>,
    pub pauses: Vec<AgentPause>,
    pub tasks: Vec<AgentTask>,
    /// What kind of day it was. Always `Work` when read from an agent's
    /// database: kasl has no such column yet (its own `day off` arrives in
    /// v1.35), and an import must not invent one. The demo sets it, which is
    /// how a dashboard with people on leave can be seen before any agent can
    /// send one.
    pub kind: WorkdayKind,
}

#[derive(Debug)]
pub struct AgentPause {
    pub start: LocalTime,
    pub end: Option<LocalTime>,
    pub duration_seconds: Option<i32>,
    /// True for a break the employee entered by hand. In the agent these live
    /// in a separate `breaks` table; here they are pauses with a flag, which is
    /// the shape the server's schema already had.
    pub manual: bool,
    pub reason: Option<String>,
}

#[derive(Debug)]
pub struct AgentTask {
    pub agent_task_id: i32,
    pub agent_group_id: i32,
    pub recorded_at: LocalTime,
    pub name: String,
    pub comment: Option<String>,
    pub completeness: i16,
}

/// What an import did, for the operator to read back.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ImportSummary {
    pub days: usize,
    pub pauses: usize,
    pub tasks: usize,
    /// Tasks the employee had deleted. Counted rather than silently dropped:
    /// "892 tasks" and "892 tasks, 14 skipped" describe different files.
    pub skipped_deleted_tasks: usize,
    /// Rows whose timestamps could not be parsed at all.
    pub skipped_unreadable: usize,
}

/// Reads an agent's database into days, newest last.
///
/// What is opened is a copy of the database file alone, in a directory of its
/// own, never the employee's file where it lies. SQLite opens a `-wal` file it
/// finds beside a database whatever the database says its journal is, and a
/// crafted pair of files - a database and a log with another page size - makes
/// SQLite before 3.54 return stale bytes of this process's memory as query
/// results (RUSTSEC-2026-0459). The file comes from someone else's machine, so
/// it is the less trusted party that advisory is about. kasl never writes a
/// log: a non-empty one beside its database is refused by name rather than
/// left out silently, and the copy keeps one that appears after that look from
/// being read either. The bundled SQLite is past that release now; the copy
/// stays, because a log nobody here wrote is not the employee's history.
///
/// Opened read-only all the same: an import must not be able to change what it
/// is copying from, and the copy is the employee's history too.
pub fn read_agent_db(path: &std::path::Path) -> Result<(Vec<AgentDay>, ImportSummary)> {
    if !path.exists() {
        bail!("no such file: {}", path.display());
    }
    refuse_a_log_beside(path)?;

    let copy = LoneCopy::of(path)?;
    let connection = Connection::open_with_flags(&copy.file, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| format!("failed to open {} as a SQLite database", path.display()))?;

    let mut summary = ImportSummary::default();
    let mut days = read_workdays(&connection, &mut summary)?;

    let pauses = read_pauses(&connection, &mut summary)?;
    let breaks = read_breaks(&connection, &mut summary)?;
    let tasks = read_tasks(&connection, &mut summary)?;

    // The agent has no foreign keys: it relates rows by comparing date strings,
    // and so must this. A pause whose date matches no workday is dropped rather
    // than inventing a day the employee never had.
    for (date, pause) in pauses.into_iter().chain(breaks) {
        if let Some(day) = days.iter_mut().find(|day| day.date == date) {
            day.pauses.push(pause);
            summary.pauses += 1;
        }
    }
    for (date, task) in tasks {
        if let Some(day) = days.iter_mut().find(|day| day.date == date) {
            day.tasks.push(task);
            summary.tasks += 1;
        }
    }

    summary.days = days.len();
    Ok((days, summary))
}

/// Refuses a database with a write-ahead log beside it that holds anything.
///
/// kasl keeps a rollback journal and never writes a log, so one beside its
/// database was left there by another program - or put there. Its pages are
/// either history the import would drop without a word, or the other half of
/// the crafted pair the copy exists to keep apart. An empty log holds neither,
/// and is left alone.
fn refuse_a_log_beside(path: &std::path::Path) -> Result<()> {
    let mut log = path.as_os_str().to_owned();
    log.push("-wal");
    let log = std::path::PathBuf::from(log);
    match std::fs::metadata(&log) {
        Ok(metadata) if metadata.len() > 0 => bail!(
            "{} has a write-ahead log beside it ({}), which kasl never writes; the import reads the database file alone and \
             will not leave out what the log holds: open the database once in the program that wrote the log so it is folded \
             back in, or remove the log if it is not yours",
            path.display(),
            log.display()
        ),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("failed to look for {}", log.display())),
    }
}

/// A copy of one database file, alone in a directory made for it, removed
/// with the directory when the read is over.
struct LoneCopy {
    directory: std::path::PathBuf,
    file: std::path::PathBuf,
}

impl LoneCopy {
    fn of(path: &std::path::Path) -> Result<Self> {
        let directory = std::env::temp_dir().join(format!("kasl-server-import-{}", Uuid::new_v4().simple()));
        // Made new rather than reused, so nothing can be waiting in it; and on
        // Unix readable by this user alone, because what is copied into it is
        // a person's working history.
        #[cfg(unix)]
        let made = std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700).create(&directory);
        #[cfg(not(unix))]
        let made = std::fs::DirBuilder::new().create(&directory);
        made.with_context(|| format!("failed to make a directory for the copy at {}", directory.display()))?;
        let copy = Self {
            file: directory.join("agent.db"),
            directory,
        };
        // The bytes only, not `fs::copy`: that carries the permissions over,
        // and a copy of a read-only file is one Windows will not let the
        // directory be removed around.
        let copied = std::fs::File::open(path).and_then(|mut source| {
            let mut target = std::fs::File::create_new(&copy.file)?;
            std::io::copy(&mut source, &mut target)?;
            target.sync_all()
        });
        copied.with_context(|| format!("failed to copy {} to read it", path.display()))?;
        Ok(copy)
    }
}

impl Drop for LoneCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

fn read_workdays(connection: &Connection, summary: &mut ImportSummary) -> Result<Vec<AgentDay>> {
    let mut statement = connection
        .prepare("SELECT date, start, end FROM workdays ORDER BY date")
        .context("failed to read the workdays table; is this a kasl database?")?;

    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, Option<String>>(2)?))
    })?;

    let mut days = Vec::new();
    for row in rows {
        let (date, start, end) = row?;
        let (Ok(date), Ok(start)) = (parse_date(&date), parse_time(&start)) else {
            summary.skipped_unreadable += 1;
            continue;
        };
        days.push(AgentDay {
            date,
            start,
            end: end.as_deref().and_then(|end| parse_time(end).ok()),
            pauses: Vec::new(),
            tasks: Vec::new(),
            // An agent's database has no such column: kasl learns to mark a
            // day off in v1.35, and an import must not invent one.
            kind: WorkdayKind::Work,
        });
    }

    Ok(days)
}

fn read_pauses(connection: &Connection, summary: &mut ImportSummary) -> Result<Vec<(Date, AgentPause)>> {
    let mut statement = connection.prepare("SELECT start, end, duration FROM pauses ORDER BY start")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?, row.get::<_, Option<i32>>(2)?))
    })?;

    let mut pauses = Vec::new();
    for row in rows {
        let (start, end, duration_seconds) = row?;
        let Ok(start) = parse_time(&start) else {
            summary.skipped_unreadable += 1;
            continue;
        };
        pauses.push((
            Date::from(start.date()),
            AgentPause {
                start,
                end: end.as_deref().and_then(|end| parse_time(end).ok()),
                duration_seconds,
                manual: false,
                reason: None,
            },
        ));
    }

    Ok(pauses)
}

/// Manual breaks, which the agent keeps in their own table.
///
/// Missing in databases from before the agent's migration 6, so a failure to
/// read it is not a failure to import: an older file simply has no breaks.
fn read_breaks(connection: &Connection, summary: &mut ImportSummary) -> Result<Vec<(Date, AgentPause)>> {
    let Ok(mut statement) = connection.prepare("SELECT date, start_time, end_time, duration, reason FROM breaks ORDER BY start_time") else {
        return Ok(Vec::new());
    };

    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<i32>>(3)?,
            row.get::<_, Option<String>>(4)?,
        ))
    })?;

    let mut breaks = Vec::new();
    for row in rows {
        let (date, start, end, duration_seconds, reason) = row?;
        let (Ok(date), Ok(start)) = (parse_date(&date), parse_time(&start)) else {
            summary.skipped_unreadable += 1;
            continue;
        };
        breaks.push((
            date,
            AgentPause {
                start,
                end: end.as_deref().and_then(|end| parse_time(end).ok()),
                duration_seconds,
                manual: true,
                reason,
            },
        ));
    }

    Ok(breaks)
}

fn read_tasks(connection: &Connection, summary: &mut ImportSummary) -> Result<Vec<(Date, AgentTask)>> {
    // `deleted_at` arrived in the agent's migration 4; older files lack the
    // column, so the query that filters on it is tried first and the plain one
    // is the fallback.
    let (sql, filters_deleted) =
        match connection.prepare("SELECT id, task_id, timestamp, name, comment, completeness FROM tasks WHERE deleted_at IS NULL ORDER BY id") {
            Ok(_) => (
                "SELECT id, task_id, timestamp, name, comment, completeness FROM tasks WHERE deleted_at IS NULL ORDER BY id",
                true,
            ),
            Err(_) => ("SELECT id, task_id, timestamp, name, comment, completeness FROM tasks ORDER BY id", false),
        };

    if filters_deleted {
        let deleted: i64 = connection
            .query_row("SELECT count(*) FROM tasks WHERE deleted_at IS NOT NULL", [], |row| row.get(0))
            .unwrap_or(0);
        summary.skipped_deleted_tasks = deleted.max(0) as usize;
    }

    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, i32>(0)?,
            row.get::<_, i32>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, Option<String>>(4)?,
            row.get::<_, i32>(5)?,
        ))
    })?;

    let mut tasks = Vec::new();
    for row in rows {
        let (agent_task_id, task_id, recorded_at, name, comment, completeness) = row?;
        let Ok(recorded_at) = parse_time(&recorded_at) else {
            summary.skipped_unreadable += 1;
            continue;
        };
        tasks.push((
            Date::from(recorded_at.date()),
            AgentTask {
                agent_task_id,
                // The agent stores 0 for "belongs to itself"; the server stores
                // the task's own id, as a live upload would send.
                agent_group_id: if task_id == 0 { agent_task_id } else { task_id },
                recorded_at,
                name,
                comment,
                // Clamped rather than refused: a value outside 0..=100 is a bug
                // in an old agent, not a reason to lose the employee's day.
                completeness: completeness.clamp(0, 100) as i16,
            },
        ));
    }

    Ok(tasks)
}

fn parse_date(raw: &str) -> Result<Date> {
    raw.parse().with_context(|| format!("not a date: {raw}"))
}

fn parse_time(raw: &str) -> Result<LocalTime> {
    let raw = raw.trim();
    LocalTime::strptime(AGENT_TIME_FORMAT, raw)
        // Some rows carry fractional seconds, depending on how they were
        // written; accept both rather than dropping the day over a decimal.
        .or_else(|_| LocalTime::strptime("%Y-%m-%d %H:%M:%S%.f", raw))
        .with_context(|| format!("not a timestamp: {raw}"))
}

/// Keeps only the days within an inclusive date range.
///
/// The range exists for the employee who changed time zones mid-history: one
/// run per stretch, each with the offset that stretch was recorded in. Both
/// ends are optional, and an absent one means "no bound on that side".
pub fn within(days: Vec<AgentDay>, since: Option<Date>, until: Option<Date>) -> Vec<AgentDay> {
    days.into_iter()
        .filter(|day| since.is_none_or(|since| day.date >= since) && until.is_none_or(|until| day.date <= until))
        .collect()
}

/// Applies the operator's offset to a wall-clock time from the agent.
///
/// A fixed offset, not a zone: there is nothing in the file to say which of two
/// possible offsets a given day was recorded in, so one is chosen for all of
/// them and stated plainly in the output (ADR 0006).
///
/// Every local time is one moment at a fixed offset, which has no transitions
/// to be ambiguous in. Only the last day of the calendar has none, and a
/// database that names it is a damaged one.
pub fn at_offset(time: LocalTime, offset: Offset) -> Result<Moment> {
    Moment::at(time, offset).with_context(|| format!("{time} is past the end of the calendar"))
}

/// Writes the days into the server's tables, as the given user.
///
/// Each day is its own transaction, matching the batch upload: an import of a
/// year that fails on day 200 leaves 199 days imported, and running it again
/// is safe because a re-imported day replaces itself.
pub async fn write_days(pool: &PgPool, user_id: Uuid, days: &[AgentDay], offset: Offset) -> Result<usize> {
    let mut written = 0;

    for day in days {
        let mut tx = pool.begin().await?;
        write_day(&mut tx, user_id, day, offset).await?;
        tx.commit().await?;
        written += 1;
    }

    Ok(written)
}

/// Writes one day inside a transaction the caller owns.
///
/// `write_days` commits each day on its own, which is right for an import
/// that must survive failing halfway. The demo has the opposite need - a
/// person's whole history in one commit, because four thousand commits is
/// the difference between a demo that opens in seconds and one that does not.
pub async fn write_day(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, user_id: Uuid, day: &AgentDay, offset: Offset) -> Result<()> {
    let workday_id: Uuid = sqlx::query_scalar(
        "INSERT INTO workdays (user_id, date, started_at, ended_at, kind) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (user_id, date) DO UPDATE SET started_at = EXCLUDED.started_at, ended_at = EXCLUDED.ended_at, kind = EXCLUDED.kind
         RETURNING id",
    )
    .bind(user_id)
    .bind(day.date)
    .bind(at_offset(day.start, offset)?)
    .bind(day.end.map(|end| at_offset(end, offset)).transpose()?)
    .bind(day.kind)
    .fetch_one(&mut **tx)
    .await
    .with_context(|| format!("failed to write the workday of {}", day.date))?;

    sqlx::query("DELETE FROM pauses WHERE workday_id = $1")
        .bind(workday_id)
        .execute(&mut **tx)
        .await?;
    for pause in &day.pauses {
        sqlx::query("INSERT INTO pauses (workday_id, started_at, ended_at, duration_seconds, manual, reason) VALUES ($1, $2, $3, $4, $5, $6)")
            .bind(workday_id)
            .bind(at_offset(pause.start, offset)?)
            .bind(pause.end.map(|end| at_offset(end, offset)).transpose()?)
            .bind(pause.duration_seconds)
            .bind(pause.manual)
            .bind(pause.reason.as_deref())
            .execute(&mut **tx)
            .await?;
    }

    for task in &day.tasks {
        sqlx::query(
            "INSERT INTO tasks (user_id, agent_task_id, agent_group_id, date, recorded_at, name, comment, completeness)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (user_id, agent_task_id) DO UPDATE SET
                 agent_group_id = EXCLUDED.agent_group_id,
                 date = EXCLUDED.date,
                 recorded_at = EXCLUDED.recorded_at,
                 name = EXCLUDED.name,
                 comment = EXCLUDED.comment,
                 completeness = EXCLUDED.completeness",
        )
        .bind(user_id)
        .bind(task.agent_task_id)
        .bind(task.agent_group_id)
        .bind(day.date)
        .bind(at_offset(task.recorded_at, offset)?)
        .bind(task.name.trim())
        .bind(task.comment.as_deref())
        .bind(task.completeness)
        .execute(&mut **tx)
        .await?;
    }

    Ok(())
}

/// Finds the user an import writes for, refusing to invent one.
///
/// An import that created accounts would let a typo in an email address file a
/// year of someone's history under a person who does not exist, with nothing
/// to notice it. The account is made first, deliberately.
pub async fn resolve_user(pool: &PgPool, email: &str) -> Result<Uuid> {
    let user: Option<Uuid> = sqlx::query_scalar("SELECT id FROM users WHERE lower(email) = lower($1)")
        .bind(email)
        .fetch_optional(pool)
        .await?;

    user.with_context(|| format!("no user with the email {email}; create the account before importing into it"))
}

/// How many of `days` fall on dates the person was not employed.
///
/// A norm is owed only while somebody is employed (ADR 0030), and history from
/// before an account existed usually predates the hire the account was given.
/// The import writes the days either way - they are what was worked - and
/// says how many owe nothing, because the hire date is the operator's to
/// know and to record.
pub async fn outside_employment(pool: &PgPool, user_id: Uuid, days: &[AgentDay]) -> Result<usize> {
    let employment = Employment::load(pool, user_id)
        .await
        .map_err(|error| anyhow::anyhow!("failed to read the employment: {error}"))?;
    Ok(days.iter().filter(|day| !employment.employed_on(day.date)).count())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_agents_timestamp_format() {
        let time = parse_time("2026-08-14 09:12:00").expect("the agent's own format must parse");
        assert_eq!(time.to_string(), "2026-08-14T09:12:00");

        // Written by some paths with a fraction; the day should not be lost.
        assert!(parse_time("2026-08-14 09:12:00.123").is_ok());
        // An offset is exactly what the agent never writes; if one appears, the
        // assumption behind this whole module is wrong and it should not parse.
        assert!(parse_time("2026-08-14T09:12:00-03:00").is_err());
    }

    #[test]
    fn the_operators_offset_makes_the_instant_absolute() {
        let time = parse_time("2026-08-14 09:12:00").unwrap();
        let offset = Offset::constant(-3);

        let moment = at_offset(time, offset).unwrap();
        assert_eq!(moment.to_string(), "2026-08-14T12:12:00Z", "09:12-03:00 is 12:12 UTC");
        assert_eq!(moment.local(offset), time);
    }

    #[test]
    fn a_different_offset_is_a_different_moment() {
        // The reason the argument is required rather than defaulted: the same
        // text becomes a different instant, and only the operator knows which.
        let time = parse_time("2026-08-14 09:12:00").unwrap();
        let west = at_offset(time, Offset::constant(-3)).unwrap();
        let east = at_offset(time, Offset::constant(5)).unwrap();

        assert_ne!(west, east);
        assert_eq!(east.to_string(), "2026-08-14T04:12:00Z");
    }

    #[test]
    fn a_time_past_the_end_of_the_calendar_is_refused_by_name() {
        let time = parse_time("9999-12-31 23:59:59").unwrap();
        let refused = at_offset(time, Offset::constant(-3)).unwrap_err().to_string();
        assert!(refused.contains("9999-12-31T23:59:59"), "{refused}");
    }
}
