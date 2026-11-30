//! Histories of versions: the one rule for which version applies on a date.
//!
//! Three things on this server change underneath everything computed from
//! them, and all three are kept the same way: as versions with a first date
//! and no last one, appended to and never rewritten. How a person is paid
//! (ADR 0027), how much of a full day they owe and whether they are still
//! employed (ADR 0030), and what a unit of their piecework pays (ADR 0031).
//!
//! A version ends where the next one begins, so two can neither overlap nor
//! leave a gap. A mistake is corrected by a later version with the same start,
//! which takes the date over while the one it corrects stays readable. Which
//! version applies to a date is [`in_force`], and nothing else may answer it:
//! a second copy of the rule is a second answer waiting to disagree.

use chrono::NaiveDate;
use serde::Serialize;

/// A version in a history.
pub trait Versioned {
    /// Also the order of recording: of two versions with one start, the one
    /// with the larger id is in force. A counter rather than a timestamp,
    /// because two writes can share a clock reading.
    fn id(&self) -> i64;
    /// The first date the version applies to.
    fn effective_from(&self) -> NaiveDate;
}

impl<T: Versioned + ?Sized> Versioned for &T {
    fn id(&self) -> i64 {
        (**self).id()
    }
    fn effective_from(&self) -> NaiveDate {
        (**self).effective_from()
    }
}

/// The version that applies to `date`, if any does.
///
/// Of the versions starting on or before the date, the one with the latest
/// start; of two with the same start, the one recorded later. Before the first
/// version nothing applies, and that is answered as `None` - what it means is
/// the caller's to say: no terms is not a rate of zero.
pub fn in_force<T: Versioned>(versions: &[T], date: NaiveDate) -> Option<&T> {
    versions
        .iter()
        .filter(|version| version.effective_from() <= date)
        .max_by_key(|version| (version.effective_from(), version.id()))
}

/// Where a version stands on a given day.
///
/// Worked out on the server rather than on a screen: which version is current
/// is [`in_force`], and a client deriving it again would be a second copy of
/// the rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Standing {
    /// Applies today.
    Current,
    /// Starts after today.
    Upcoming,
    /// Applied, until a version with a later start took over.
    Ended,
    /// Never applies: a version recorded later with the same start corrected
    /// it. Kept, because a correction that erased what it corrected would also
    /// erase the reason a month once came to a different figure.
    Superseded,
}

/// The state of `version` among `versions` on `today`.
pub fn standing<T: Versioned>(version: &T, versions: &[T], today: NaiveDate) -> Standing {
    let corrected = versions
        .iter()
        .any(|other| other.effective_from() == version.effective_from() && other.id() > version.id());
    if corrected {
        return Standing::Superseded;
    }
    if version.effective_from() > today {
        return Standing::Upcoming;
    }
    match in_force(versions, today) {
        Some(current) if current.id() == version.id() => Standing::Current,
        _ => Standing::Ended,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct V(i64, &'static str);

    impl Versioned for V {
        fn id(&self) -> i64 {
            self.0
        }
        fn effective_from(&self) -> NaiveDate {
            self.1.parse().expect("a test date")
        }
    }

    fn date(text: &str) -> NaiveDate {
        text.parse().expect("a test date")
    }

    fn id_on(versions: &[V], day: &str) -> Option<i64> {
        in_force(versions, date(day)).map(|version| version.0)
    }

    #[test]
    fn the_latest_start_on_or_before_the_date_applies() {
        let versions = [V(1, "2026-01-01"), V(2, "2026-03-01")];
        assert_eq!(id_on(&versions, "2025-12-31"), None, "nothing before the first");
        assert_eq!(id_on(&versions, "2026-02-28"), Some(1));
        assert_eq!(id_on(&versions, "2026-03-01"), Some(2), "a version applies from its first day");
        assert_eq!(id_on(&versions, "2030-01-01"), Some(2), "and until something replaces it");
    }

    #[test]
    fn of_two_with_one_start_the_later_recorded_applies_whatever_the_order() {
        assert_eq!(id_on(&[V(7, "2026-03-01"), V(5, "2026-03-01")], "2026-03-15"), Some(7));
        assert_eq!(id_on(&[V(5, "2026-03-01"), V(7, "2026-03-01")], "2026-03-15"), Some(7));
    }

    #[test]
    fn a_later_start_beats_a_later_record() {
        let versions = [V(1, "2026-03-01"), V(2, "2026-01-01")];
        assert_eq!(id_on(&versions, "2026-02-01"), Some(2));
        assert_eq!(id_on(&versions, "2026-04-01"), Some(1));
    }

    #[test]
    fn each_version_says_where_it_stands() {
        let versions = [V(1, "2026-01-01"), V(2, "2026-03-01"), V(3, "2026-03-01"), V(4, "2026-12-01")];
        let today = date("2026-10-31");
        let states: Vec<Standing> = versions.iter().map(|version| standing(version, &versions, today)).collect();
        assert_eq!(states, [Standing::Ended, Standing::Superseded, Standing::Current, Standing::Upcoming]);
    }

    #[test]
    fn the_wire_names_are_the_contract() {
        assert_eq!(serde_json::to_value(Standing::Current).unwrap(), "current");
        assert_eq!(serde_json::to_value(Standing::Upcoming).unwrap(), "upcoming");
        assert_eq!(serde_json::to_value(Standing::Ended).unwrap(), "ended");
        assert_eq!(serde_json::to_value(Standing::Superseded).unwrap(), "superseded");
    }
}
