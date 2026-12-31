---
title: The audit log
description: Every change to people, departments or agent tokens, plus sign-ins and the attempts that failed.
---

Everything that changes people, departments or agent tokens is recorded, along
with sign-ins and the attempts that failed:

```console
$ curl -H "Cookie: kasl_session=..." "http://127.0.0.1:8080/api/v1/audit?limit=2"
[{"id":4,"actor_id":null,"actor_email":"ivan@example.com","action":"auth.login_failed",
  "target_id":null,"target_label":null,"details":null,"at":"2026-08-22T00:58:12.880538Z"},
 {"id":3,"actor_id":"85440341-...","actor_email":"boss@example.com","action":"agent.issued",
  "target_id":"dcb60120-...","target_label":"ivan-laptop",
  "details":{"user_id":"9dce4dd0-..."},"at":"2026-08-22T00:58:11.850690Z"}]
```

A [note on a day](/kasl-server/reference/notes-on-a-day/) is recorded as
`note.added` and `note.withdrawn`, against the person whose day it is, with the
note's id and date - never its words, which a withdrawal has to be able to
remove from everywhere.

An answer to a [report](/kasl-server/reference/reports-and-approval/) is
recorded as `report.approved` or `report.returned`, against the person whose day
it is, with the report's id and date - never the reason, which the report keeps
where the person reads it. Turning approval on or off is
`reports.approval_changed`, with both values.

A day an agent [takes back](/kasl-server/reference/api/) is `day.removed`, by and
against the person whose day it was, with the date, what kind of day it had been and
which agent asked. Uploads are not recorded: a day that was corrected is there to be
looked at, and a day that was removed is not.

Downloading other people's hours is recorded as `hours.exported`, with the
file (`workbook`, `summary.csv` or `days.csv`), the range and how many people it
held: of everything read on this server, it is the one read after which the data
has left it. Downloading your own is not recorded. See
[exporting hours](/kasl-server/reference/exporting-hours/).

A [read token](/kasl-server/reference/the-bi-api/) is recorded as
`read_token.issued` and `read_token.revoked`, with its name and scope (`hours`,
`earnings` or `metrics`). The reads made with it are not: a dashboard asks every
few minutes, Prometheus every few seconds, and the issue entry stands for all of
them - from that moment, what its scope reads can be read from wherever the
token is.

[Pay terms](/kasl-server/reference/pay-terms/) are recorded as
`pay_terms.recorded`, against the person they are about, with the version's
id, start, basis and currency, whether it has overtime rules - and, for a
correction, the version it corrects. Somebody with
[access to pay](/kasl-server/reference/access-to-pay/) reading somebody else's
terms is `pay_terms.viewed`, and somebody else's
[accruals](/kasl-server/reference/accruals/) `accruals.viewed`, with the range
read; reading your own is not recorded. The [team's pay](/kasl-server/reference/the-teams-pay/)
read at once is one `pay_overview.viewed` with the range and the number of
people, and no `target_id`: to find everybody who saw one person's pay, look at
it beside the entries about that person. A change made for several people is an
entry for each, with `people` saying how many it reached. [Piecework](/kasl-server/reference/piecework/)
is the same: `piece_rate.recorded` names the unit, its start and currency,
`piece_work.recorded` the entry, its date, unit and task and what it corrects,
and reading somebody else's is `piece_rates.viewed` and `piece_work.viewed`.
[Bonuses and deductions](/kasl-server/reference/bonuses-and-deductions/) too:
`adjustment.recorded` names the entry, its date, kind and currency and what it
corrects, and reading somebody else's is `adjustments.viewed`.
[Pay periods](/kasl-server/reference/pay-periods/) leave
`pay_schedule.changed`, `pay_period.closed` with the dates and how many
people's figures were frozen, `pay_period.reopened` with the reason, and
`pay_period.viewed` for reading a close - everybody's money in it.
[Currencies and exchange rates](/kasl-server/reference/currencies-and-rates/)
leave `currency.changed`, `currency.removed`, `base_currency.changed` and
`exchange_rate.recorded`, the last with the rate itself: what a euro is worth
is nobody's pay.
No entry about somebody's pay carries a rate, a quantity or an amount: who reads this log and who
reads the money are different people unless an administrator was also given
access to pay. That access itself is `finance.granted` and
`finance.withdrawn`, naming whom it was given to or taken from, with
`details.recovery` when an administrator gave it because nobody held it; a
`finance.granted` with no actor is the 0.36 upgrade, which gave it to every
active administrator.

[Employment](/kasl-server/reference/employment/) is recorded as
`employment.recorded`, with the version, its start, the share and whether the
person is employed - the share is not money. Deactivating or reactivating an
account that writes a version says so in its `user.updated` entry
(`employment_version`). An account the server switched off itself, on the day a
[leaving recorded ahead](/kasl-server/reference/employment/#a-leaving-recorded-ahead)
came, is `user.left` with no actor and the same `employment_version`. Entries
written before 0.34 carry `calendar.work_rate_changed`, the route the history
replaced.

Filter with `actor_id`, `target_id`, `action`, `since`, `until`, and page with
`limit` (500 at most) and `offset`. "Everything that happened to this person" is
`?target_id=...`.

**Nothing secret goes in.** An issued token is recorded as having been issued,
never as a value; a password change is recorded as having happened. A failed
sign-in keeps the address that was tried — a run of them against one account is
the thing worth seeing — but never the password, which is often a real one
belonging to somewhere else. After ten in a row for one address its attempts
[begin to wait](/kasl-server/guides/signing-in/), which is one
`auth.login_slowed`; the attempts refused while they wait are not recorded.

**There is no route to delete from it.** Not for old entries, not for a date
range. A journal the watched party can erase is not a journal, and the
administrator is the log's main subject; trimming it is an operation for
whoever holds the database. Reading the log is not itself recorded — an audit of
the audit buries the actions under a log of people looking at the log.

Only an administrator may read it. The reasoning is in
[ADR 0010](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0010-the-audit-log.md).
