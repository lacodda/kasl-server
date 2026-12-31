//! Dates and moments, as this server keeps them.
//!
//! Two types of its own over [`jiff`] (ADR 0041), so that everything outside
//! this file says what it means and nothing outside it knows the library: how a
//! date reaches a PostgreSQL column, how a moment is written in the API, what a
//! date a client sent may look like. The written forms are part of
//! `/api/v1`, and are held to the letter by the tests below.
//!
//! - [`Date`]: a day on the calendar, belonging to no time zone. The agent says
//!   which date a day is; the server never works it out (ADR 0004).
//! - [`Moment`]: a point in time. Whatever offset it came with is spent on
//!   finding it, and is not kept.
//!
//! A length of time is a [`SignedDuration`], and a number of days is [`Days`].

use std::{
    fmt,
    ops::{Add, AddAssign, Sub, SubAssign},
    str::FromStr,
};

use jiff::{Timestamp, civil};
use jiff_sqlx::ToSqlx;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use sqlx::{
    Decode, Encode, Postgres, Type,
    encode::IsNull,
    error::BoxDynError,
    postgres::{PgArgumentBuffer, PgHasArrayType, PgTypeInfo, PgValueRef},
};

pub use jiff::{
    SignedDuration,
    civil::{DateTime as LocalTime, Weekday},
    tz::Offset,
};

/// A number of whole days, to step a [`Date`] or a [`Moment`] by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Days(pub i64);

impl Days {
    pub const fn weeks(weeks: i64) -> Self {
        Self(weeks * 7)
    }
}

/// A day on the calendar.
///
/// Stepping past either end of the calendar stops at the end: a request may
/// name the last day of the year 9999, and the week around it is a short week
/// rather than a crash. A loop that walks forward asks [`Date::tomorrow`],
/// which says when there is none.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date(civil::Date);

impl Date {
    /// Before every date anybody writes.
    pub const MIN: Self = Self(civil::Date::MIN);
    pub const MAX: Self = Self(civil::Date::MAX);

    /// The date, where the calendar has one.
    pub fn new(year: i32, month: u32, day: u32) -> Option<Self> {
        civil::Date::new(year.try_into().ok()?, month.try_into().ok()?, day.try_into().ok()?)
            .ok()
            .map(Self)
    }

    pub fn year(self) -> i32 {
        self.0.year().into()
    }

    /// From 1.
    pub fn month(self) -> u32 {
        self.0.month().unsigned_abs().into()
    }

    /// The day of the month, from 1.
    pub fn day(self) -> u32 {
        self.0.day().unsigned_abs().into()
    }

    pub fn weekday(self) -> Weekday {
        self.0.weekday()
    }

    /// Whether it is a Saturday or a Sunday.
    pub fn is_weekend(self) -> bool {
        matches!(self.weekday(), Weekday::Saturday | Weekday::Sunday)
    }

    pub fn tomorrow(self) -> Option<Self> {
        self.0.tomorrow().ok().map(Self)
    }

    pub fn yesterday(self) -> Option<Self> {
        self.0.yesterday().ok().map(Self)
    }

    /// The Monday of its week.
    pub fn monday(self) -> Self {
        self - Days(self.weekday().to_monday_zero_offset().into())
    }

    pub fn first_of_month(self) -> Self {
        Self(self.0.first_of_month())
    }

    pub fn last_of_month(self) -> Self {
        Self(self.0.last_of_month())
    }

    /// The same day so many months on, or the last day of that month where it
    /// is shorter; nothing past the end of the calendar.
    pub fn plus_months(self, months: i32) -> Option<Self> {
        self.0.checked_add(jiff::Span::new().try_months(months).ok()?).ok().map(Self)
    }

    /// How many days after `earlier` it is; negative when it is before.
    pub fn days_since(self, earlier: Self) -> i64 {
        self.0.duration_since(earlier.0).as_hours() / 24
    }

    /// Every date from this one on.
    pub fn onward(self) -> impl Iterator<Item = Self> {
        std::iter::successors(Some(self), |date| date.tomorrow())
    }

    /// Every date from this one to `last`, both included; none when `last` is
    /// before it.
    pub fn through(self, last: Self) -> impl Iterator<Item = Self> {
        self.onward().take_while(move |date| *date <= last)
    }

    /// The first moment of the day, on a clock that is no zone's.
    pub fn midnight(self) -> LocalTime {
        self.0.to_datetime(civil::Time::midnight())
    }

    /// The date in the words of a `strftime` template.
    pub fn format(self, template: &str) -> String {
        self.0.strftime(template).to_string()
    }

    /// The date somebody else writes by a `strptime` template of their own.
    pub fn read(template: &str, text: &str) -> Option<Self> {
        civil::Date::strptime(template, text).ok().map(Self)
    }

    /// The library's own date, for the workbook that is written in it.
    pub fn to_jiff(self) -> civil::Date {
        self.0
    }
}

impl From<civil::Date> for Date {
    fn from(date: civil::Date) -> Self {
        Self(date)
    }
}

impl Add<Days> for Date {
    type Output = Self;

    fn add(self, days: Days) -> Self {
        // In hours, because a length of time is what the calendar saturates by.
        Self(
            self.0
                .saturating_add(SignedDuration::from_hours(days.0.saturating_mul(24).clamp(-FAR_IN_HOURS, FAR_IN_HOURS))),
        )
    }
}

/// More hours than the calendar has.
const FAR_IN_HOURS: i64 = 24 * 366 * 20_000;

impl Sub<Days> for Date {
    type Output = Self;

    fn sub(self, days: Days) -> Self {
        self + Days(days.0.saturating_neg())
    }
}

impl AddAssign<Days> for Date {
    fn add_assign(&mut self, days: Days) {
        *self = *self + days;
    }
}

impl SubAssign<Days> for Date {
    fn sub_assign(&mut self, days: Days) {
        *self = *self - days;
    }
}

/// `2026-08-14`.
impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl fmt::Debug for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// What a text that is not a date, or not a moment, is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable(String);

impl fmt::Display for Unreadable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unreadable {}

/// A year, a month and a day, in that order and with hyphens. The library reads
/// more than that - a date with a time after it, one without hyphens - and a
/// form nobody meant to accept is one nobody can take back.
impl FromStr for Date {
    type Err = Unreadable;

    fn from_str(text: &str) -> Result<Self, Unreadable> {
        let number = |part: &str, digits: std::ops::RangeInclusive<usize>| -> Option<u32> {
            (digits.contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit())).then(|| part.parse().ok())?
        };
        let mut parts = text.trim().splitn(3, '-');
        let mut part = |digits| number(parts.next()?, digits);
        (|| Self::new(part(4..=4)?.try_into().ok()?, part(1..=2)?, part(1..=2)?))()
            .ok_or_else(|| Unreadable(format!("{text:?} is not a date, such as 2026-08-14")))
    }
}

impl Serialize for Date {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Date {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(Text::<Self>::new("a date, such as 2026-08-14"))
    }
}

/// A point in time.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Moment(Timestamp);

impl Moment {
    /// The first moment of 1970.
    pub const UNIX_EPOCH: Self = Self(Timestamp::UNIX_EPOCH);

    pub fn now() -> Self {
        Self(Timestamp::now())
    }

    /// The date it is then in UTC.
    pub fn date(self) -> Date {
        Date(self.utc().date())
    }

    /// The clock and the calendar in UTC.
    pub fn utc(self) -> LocalTime {
        self.local(Offset::UTC)
    }

    /// The clock and the calendar at an offset from UTC.
    pub fn local(self, offset: Offset) -> LocalTime {
        offset.to_datetime(self.0)
    }

    /// The moment a clock at this offset showed that time; nothing where the
    /// calendar ends before it.
    pub fn at(time: LocalTime, offset: Offset) -> Option<Self> {
        offset.to_timestamp(time).ok().map(Self)
    }

    /// Seconds since 1970.
    pub fn unix_seconds(self) -> i64 {
        self.0.as_second()
    }

    /// To the second, for a file somebody reads: `2026-08-14T12:00:00Z`.
    pub fn to_the_second(self) -> String {
        format!("{:.0}", self.0)
    }

    /// With the offset spelled out: `2026-08-14T12:00:00+00:00`.
    ///
    /// Identifiers are derived from this text (`webhooks`), so a change of it
    /// would send again what has been sent.
    pub fn rfc3339(self) -> String {
        format!("{:.*}", self.places(), self.0.display_with_offset(Offset::UTC))
    }

    /// How many places its fraction is written with: none, or as many threes as
    /// it takes. What `/api/v1` has always answered with.
    fn places(self) -> usize {
        match self.0.subsec_nanosecond().unsigned_abs() {
            0 => 0,
            nanos if nanos % 1_000_000 == 0 => 3,
            nanos if nanos % 1_000 == 0 => 6,
            _ => 9,
        }
    }
}

/// The form the API writes: `2026-08-22T00:58:12.880538Z`.
impl fmt::Display for Moment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.*}", self.places(), self.0)
    }
}

impl fmt::Debug for Moment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// RFC 3339: a date, a time and an offset, `Z` or otherwise. Without an offset
/// it is a time on somebody's wall, and no moment.
impl FromStr for Moment {
    type Err = Unreadable;

    fn from_str(text: &str) -> Result<Self, Unreadable> {
        let written = text.trim();
        (is_rfc3339(written).then(|| written.parse().ok()).flatten())
            .map(Self)
            .ok_or_else(|| Unreadable(format!("{text:?} is not a moment, such as 2026-08-14T12:00:00Z")))
    }
}

/// Whether a text has the shape RFC 3339 gives a moment. What the digits come
/// to is the library's to say; it is handed only what this lets through,
/// because it reads other notations too - a time without punctuation, an offset
/// of whole hours, a zone in brackets - and none of them is in the contract.
fn is_rfc3339(text: &str) -> bool {
    /// A digit for each `0`, and one of the characters of the other places.
    fn shaped(text: &[u8], places: &[&[u8]]) -> bool {
        text.len() == places.len()
            && text.iter().zip(places).all(|(byte, place)| match *place {
                b"0" => byte.is_ascii_digit(),
                others => others.contains(byte),
            })
    }

    let clock: [&[u8]; 19] = [
        b"0", b"0", b"0", b"0", b"-", b"0", b"0", b"-", b"0", b"0", b"Tt ", b"0", b"0", b":", b"0", b"0", b":", b"0", b"0",
    ];
    let Some((time, rest)) = text.as_bytes().split_at_checked(clock.len()) else {
        return false;
    };
    let offset = match rest {
        [b'.', fraction @ ..] => &fraction[fraction.iter().take_while(|byte| byte.is_ascii_digit()).count()..],
        rest => rest,
    };
    // An offset without its colon is not RFC 3339, and it is what the `%z` of
    // half the world's libraries writes; it has always been read.
    let offsets: [&[&[u8]]; 3] = [&[b"Zz"], &[b"+-", b"0", b"0", b":", b"0", b"0"], &[b"+-", b"0", b"0", b"0", b"0"]];
    shaped(time, &clock) && offsets.iter().any(|places| shaped(offset, places))
}

impl Serialize for Moment {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Moment {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(Text::<Self>::new("a moment, such as 2026-08-14T12:00:00Z"))
    }
}

impl Add<SignedDuration> for Moment {
    type Output = Self;

    fn add(self, length: SignedDuration) -> Self {
        Self(self.0.saturating_add(length).expect("a length of time is always in range"))
    }
}

impl Sub<SignedDuration> for Moment {
    type Output = Self;

    fn sub(self, length: SignedDuration) -> Self {
        Self(self.0.saturating_sub(length).expect("a length of time is always in range"))
    }
}

/// A day is twenty-four hours here: UTC has no other kind.
impl Add<Days> for Moment {
    type Output = Self;

    fn add(self, days: Days) -> Self {
        self + SignedDuration::from_hours(days.0.saturating_mul(24).clamp(-FAR_IN_HOURS, FAR_IN_HOURS))
    }
}

impl Sub<Days> for Moment {
    type Output = Self;

    fn sub(self, days: Days) -> Self {
        self + Days(days.0.saturating_neg())
    }
}

impl Sub for Moment {
    type Output = SignedDuration;

    fn sub(self, earlier: Self) -> SignedDuration {
        self.0.duration_since(earlier.0)
    }
}

/// An offset from UTC as an operator writes it: `-03:00`, `+05:30` or `Z`.
pub fn offset_of(text: &str) -> Option<Offset> {
    if text == "Z" {
        return Some(Offset::UTC);
    }
    // The hours and the minutes and nothing else: the library would read
    // seconds after them, and no clock on Earth has kept any for a century.
    (text.len() == "+05:30".len())
        .then(|| jiff::fmt::strtime::parse("%:z", text).ok()?.offset())
        .flatten()
}

/// Reads a type out of a string by its own `FromStr`.
struct Text<T> {
    expected: &'static str,
    read: std::marker::PhantomData<T>,
}

impl<T> Text<T> {
    fn new(expected: &'static str) -> Self {
        Self {
            expected,
            read: std::marker::PhantomData,
        }
    }
}

impl<T: FromStr<Err = Unreadable>> de::Visitor<'_> for Text<T> {
    type Value = T;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.expected)
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<T, E> {
        text.parse().map_err(E::custom)
    }
}

/// A column's type is the bridge crate's to know; the value goes across as its
/// own.
macro_rules! column {
    ($own:ident as $theirs:ty) => {
        impl Type<Postgres> for $own {
            fn type_info() -> PgTypeInfo {
                <$theirs as Type<Postgres>>::type_info()
            }

            fn compatible(ty: &PgTypeInfo) -> bool {
                <$theirs as Type<Postgres>>::compatible(ty)
            }
        }

        impl PgHasArrayType for $own {
            fn array_type_info() -> PgTypeInfo {
                <$theirs as PgHasArrayType>::array_type_info()
            }
        }

        impl Encode<'_, Postgres> for $own {
            fn encode_by_ref(&self, buffer: &mut PgArgumentBuffer) -> Result<IsNull, BoxDynError> {
                Encode::<Postgres>::encode_by_ref(&self.0.to_sqlx(), buffer)
            }
        }

        impl<'r> Decode<'r, Postgres> for $own {
            fn decode(value: PgValueRef<'r>) -> Result<Self, BoxDynError> {
                <$theirs as Decode<'r, Postgres>>::decode(value).map(|value| Self(value.to_jiff()))
            }
        }
    };
}

column!(Date as jiff_sqlx::Date);
column!(Moment as jiff_sqlx::Timestamp);

#[cfg(test)]
mod tests {
    use super::*;

    fn date(text: &str) -> Date {
        text.parse().unwrap()
    }

    fn moment(text: &str) -> Moment {
        text.parse().unwrap()
    }

    /// The API's own words, which clients of every version already read.
    #[test]
    fn a_moment_is_written_as_the_api_always_wrote_it() {
        for (text, written) in [
            ("2026-08-14T12:00:00Z", "2026-08-14T12:00:00Z"),
            ("2026-08-14T09:12:00-03:00", "2026-08-14T12:12:00Z"),
            ("2026-08-22T00:58:12.880538Z", "2026-08-22T00:58:12.880538Z"),
            ("2026-08-22T00:58:12.8Z", "2026-08-22T00:58:12.800Z"),
            ("2026-08-22T00:58:12.88054Z", "2026-08-22T00:58:12.880540Z"),
            ("2026-08-22T00:58:12.000000001Z", "2026-08-22T00:58:12.000000001Z"),
        ] {
            assert_eq!(serde_json::to_value(moment(text)).unwrap(), written, "{text}");
        }
    }

    #[test]
    fn an_identifier_is_derived_from_the_same_text_as_before() {
        assert_eq!(moment("2026-08-14T09:12:00-03:00").rfc3339(), "2026-08-14T12:12:00+00:00");
        assert_eq!(moment("2026-08-14T12:12:00.25Z").rfc3339(), "2026-08-14T12:12:00.250+00:00");
    }

    #[test]
    fn a_file_is_written_to_the_second() {
        assert_eq!(
            moment("2026-08-14T12:12:59.999Z").to_the_second(),
            "2026-08-14T12:12:59Z",
            "cut, not rounded into the next minute"
        );
    }

    #[test]
    fn a_time_without_an_offset_is_no_moment() {
        for text in ["2026-08-14T09:12:00", "2026-08-14", "", "now", "2026-08-14T25:00:00Z"] {
            assert!(text.parse::<Moment>().is_err(), "{text:?}");
        }
    }

    #[test]
    fn a_moment_is_read_in_the_notation_of_the_contract_and_no_other() {
        for text in [
            "2026-08-14T09:12:00+00:00",
            "2026-08-14t09:12:00z",
            "2026-08-14 09:12:00-00:00",
            " 2026-08-14T12:42:00+03:30 ",
            "2026-08-14T06:12:00-0300",
        ] {
            assert_eq!(moment(text), moment("2026-08-14T09:12:00Z"), "{text:?}");
        }
        for text in [
            "20260814T091200Z",
            "2026-08-14T09:12Z",
            "2026-08-14T09:12:00+03",
            "2026-08-14T09:12:00.Z",
            "2026-08-14T09:12:00,5Z",
            "2026-08-14T09:12:00Z[UTC]",
            "2026-8-4T9:2:0Z",
            "2026-08-14T09:12:00Zulu",
            "2026-08-14T09:12:00\u{e9}",
        ] {
            assert!(text.parse::<Moment>().is_err(), "{text:?}");
        }
    }

    #[test]
    fn a_date_is_a_year_a_month_and_a_day() {
        assert_eq!(serde_json::to_value(date("2026-08-04")).unwrap(), "2026-08-04");
        assert_eq!(date("2026-8-4"), date("2026-08-04"), "read for as long as it has been");
        for text in [
            "2026-02-30",
            "2026-13-01",
            "20260814",
            "2026-08-14T10:00",
            "26-08-14",
            "2026-08",
            "2026-08-14-1",
            "-2026-08-14",
            "",
            "today",
        ] {
            assert!(text.parse::<Date>().is_err(), "{text:?}");
        }
        let refused = serde_json::from_str::<Date>("\"2026-02-30\"").unwrap_err().to_string();
        assert!(refused.contains("\"2026-02-30\" is not a date, such as 2026-08-14"), "{refused}");
        let refused = serde_json::from_str::<Date>("20260814").unwrap_err().to_string();
        assert!(refused.contains("expected a date, such as 2026-08-14"), "{refused}");
    }

    #[test]
    fn a_week_begins_on_a_monday() {
        for offset in 0..7 {
            assert_eq!((date("2026-08-10") + Days(offset)).monday(), date("2026-08-10"), "{offset}");
        }
        assert_eq!(date("2026-08-09").monday(), date("2026-08-03"));
        assert!(date("2026-08-15").is_weekend() && date("2026-08-16").is_weekend());
        assert!(!date("2026-08-14").is_weekend() && !date("2026-08-17").is_weekend());
    }

    #[test]
    fn days_are_counted_across_months_and_years() {
        assert_eq!(date("2027-01-02").days_since(date("2026-12-30")), 3);
        assert_eq!(date("2026-12-30").days_since(date("2027-01-02")), -3);
        assert_eq!(date("2028-02-28") + Days(2), date("2028-03-01"), "a leap year");
        assert_eq!(date("2026-01-31").plus_months(1), Some(date("2026-02-28")));
        assert_eq!(date("2026-03-31").plus_months(-4), Some(date("2025-11-30")));
        assert_eq!(date("2028-02-10").last_of_month(), date("2028-02-29"));
        assert_eq!(date("2026-08-30").through(date("2026-09-01")).count(), 3);
        assert_eq!(date("2026-08-30").through(date("2026-08-29")).count(), 0);
    }

    #[test]
    fn the_end_of_the_calendar_is_an_end_and_not_a_crash() {
        assert_eq!(Date::MAX + Days(6), Date::MAX);
        assert_eq!(Date::MIN - Days(6), Date::MIN);
        assert_eq!(date("2026-08-14") + Days(i64::MAX), Date::MAX);
        assert_eq!(date("2026-08-14") - Days(i64::MAX), Date::MIN);
        assert_eq!(Date::MAX.tomorrow(), None);
        assert_eq!(Date::MAX.through(Date::MAX).count(), 1);
        assert_eq!(Date::MAX.plus_months(1), None);
        let last = moment("9999-12-30T00:00:00Z");
        assert!(last + Days(i64::MAX) > last);
        assert!(last - Days(i64::MAX) < last);
    }

    #[test]
    fn an_offset_is_a_sign_the_hours_and_the_minutes() {
        assert_eq!(offset_of("-03:00"), Some(Offset::constant(-3)));
        assert_eq!(offset_of("+05:30"), Offset::from_seconds(5 * 3600 + 30 * 60).ok());
        assert_eq!(offset_of("Z"), Some(Offset::UTC));
        for text in ["", "03:00", "-3", "-0300", "-03:00:00", "-03:60", "UTC", "z:00:0"] {
            assert_eq!(offset_of(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_clock_and_its_offset_are_a_moment() {
        let time = moment("2026-08-14T12:12:00Z").utc();
        let west = Moment::at(time, Offset::constant(-3)).unwrap();
        assert_eq!(west, moment("2026-08-14T15:12:00Z"));
        assert_eq!(west.local(Offset::constant(-3)), time);
        assert_eq!(west.date(), date("2026-08-14"));
        assert_eq!(moment("2026-08-14T23:30:00-03:00").date(), date("2026-08-15"), "the date in UTC");
        assert_eq!(west - moment("2026-08-14T12:12:00Z"), SignedDuration::from_hours(3));
    }
}
