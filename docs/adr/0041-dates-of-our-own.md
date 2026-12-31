# 0041. Dates and moments of our own, over jiff

Date: 2026-12-31

Status: Accepted

## Context

chrono is declared unmaintained (RUSTSEC-2026-0543). No flaw is known in it and
no release will answer the next one. Everything here stands on dates: the
columns, the API's payloads, the norm, the pay periods, the workbooks.

jiff is what replaces it across the line, and it reaches PostgreSQL through a
bridge crate of wrapper types. Taken as they come, the wrappers would stand in
every row and at every bind - a hundred and seventeen fields and as many
conversions - and the way a moment is written in the API would be whatever the
library's `Display` happens to print. That is not what chrono printed:
`12.880Z` becomes `12.88Z`.

## Decision

**Two types of the server's own, `Date` and `Moment`, in `src/time.rs`.** They
know the column's type, the API's notation and the arithmetic this server does,
and nothing outside that file names the library. The next time a library of
dates ends, one file changes.

**The API writes what it wrote.** No fraction, or three, six or nine places of
it, and `Z`. The identifier of a `day.closed` delivery is derived from such a
text, so a different one would announce again every day closed before the
upgrade.

**What is read is a stated notation**, not whatever a parser accepts: a date is
a year, a month and a day with hyphens; a moment is RFC 3339, with an offset
also read without its colon. Four hundred thousand moments and dates were
written and read by both libraries and compared. What is no longer read was
never documented: a moment ending in ` UTC`, single digits in its clock, a sign
before the year, spaces inside a date. The sixtieth second of a leap second is
now the fifty-ninth.

**The end of the calendar is an end.** It is the year 9999, and arithmetic
stops there instead of panicking: a request may name it.

**No time zone database is compiled in.** The server knows UTC and the offset
an agent's times arrive with, and no zones.

## Consequences

- `chrono` is gone from the dependency tree, and its entry from `deny.toml`.
- Reading an agent's own database no longer needs rusqlite's date support: it
  never used it, the file keeps its times as text.
