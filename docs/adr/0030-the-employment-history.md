# 0030. The employment history

Date: 2026-11-30

Status: Accepted

## Context

A norm is the calendar, the installation's full day, and a person's share of
it (ADR 0017). The share was one column on the account, `users.work_rate`, and
whether somebody still worked here was another, `users.active`, with no date
on either.

Both columns answered "what now" and lost "what then". A part-timer moved to
full time back-dated moved the norm of every month before the move: the
signals, the overwork alerts, the thresholds of overtime that stand on the
norm (ADR 0028), all recomputed for a past that had not changed. Salaries,
prorated by the norm from this version on, would move the money too - exactly
what ADR 0027 built the terms' history to prevent, and named as the limit left
open. And somebody who left in the middle of a month owed that month's whole
norm, because nothing said when they went: their hours were right and their
share of the norm was wrong, on the team table, in the exports, in the
timesheet.

Four questions stood before the table.

**Which history.** Terms already had one shape: versions with a first date and
no last one, appended to and never rewritten, the one in force on a date found
by a single rule. A second shape for the norm would be a second set of rules
to learn and to get wrong.

**What leaving is.** A flag with a date, or a version.

**What a date nobody recorded anything about owes.** Pay terms answer that with
"no terms", which is not a rate of zero and is said as such. A norm has always
had an answer: a full day. History routinely begins before anybody records
anything about a person - a year imported from kasl, days an agent sends after
the fact.

**What the account switch is.** An administrator deactivating an account is,
almost always, somebody leaving; it is also the way to shut out a lost laptop
or a suspected password, and the way the server is told nobody should be
signing in as them any more.

## Decision

**The share and leaving are one history, `employment`, kept the way pay terms
are.** A version names the first date it applies to and gives the share of a
full day owed from it, or says the person is not employed from it. It is never
updated and never deleted except with the account, and a trigger refuses both.
A correction is a later version with the same start. The rule for the version
in force on a date is the terms' rule, moved to one module (`history`) that
pay terms, employment and piece rates all ask.

**Leaving is a version.** "Not employed from the 20th" ends the norm on the 20th
and nothing else; a return is a later version with a share. So is a hire: not
employed from the start, then employed from the date they were taken on.

**Two rules differ from the terms', because a norm has a default and money does
not.** A version may start *from the start* (`effective_from` null): before
every dated version, as far back as the person's days go. And a date no
version covers owes a full day, as every date did before this table. Read the
other way - "before the first version, not employed" - every imported day
would owe nothing, and every hour of it would be priced as overtime past a
norm of zero, without a word. Read as "the first version reaches back", a
change recorded from September for a new account would reach back over the
whole imported year. With an explicit start, a share that was always so is
said as such, a change from a date changes only what follows it, and a hire is
stated rather than guessed.

**One truth for the share.** `users.work_rate` is dropped. Every norm - the
personal page, the team table, the exports, the timesheet, the alerts, the BI
API, the accruals - asks the history for the share of each date. Where a
single figure describes a person (the team row's `work_rate`, the BI people's),
it is the share owed on the range's last date that has come, or - for somebody
who has left - the last share they had: a description, never the arithmetic.

**The account stays a switch, and the switch writes the history.** Whether an
account may sign in and send days is `users.active`, a present-tense fact that
a recovery command or a security response must be able to flip without
touching anybody's employment. But the administrator's switch is how people
leave, so deactivating an account records "not employed from today" and
reactivating it records a return at the last share they had - unless the
history already says so, as when the administrator recorded the real leaving
date first. Versions starting after today are left alone: a change planned for
next month is the administrator's to keep or correct.

**The upgrade moves no norm.** A share other than a full day becomes a version
from the start. A deactivated account becomes "not employed from the day after
the last stored day": the date its work stopped is the best evidence there is,
since nothing recorded the deactivation.

**Who reads it.** The person, at `/me/employment`; an administrator, and the
managers who see the person's days - the share is what their norm is made of,
and the team table already shows it. Writing is an administrator's, recorded as
`employment.recorded` with the share: it is not money.

## Consequences

- A back-dated change of share no longer reaches back past its date, so the
  salaries of this version prorate against a norm that does not move under
  them.
- The month somebody leaves owes only the days before they left - the case the
  team table got wrong since people who left were first listed (v0.27).
- A hire is two versions. It is rarer than a change of share and its absence
  costs nothing - a date nobody recorded owes a full day, as before - so the
  extra step stays where it is cheap.
- The account and the employment can disagree - an account switched back on by
  a recovery command, a person who left keeping access to read their pay for a
  while. That is two facts, not one fact stored twice.
- `PUT /users/{id}/work-rate` is gone, replaced by recording a version; the
  audit log keeps the `calendar.work_rate_changed` entries written before it.
