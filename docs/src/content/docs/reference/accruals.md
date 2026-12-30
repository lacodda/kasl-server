---
title: Accruals
description: GET /api/v1/me/accruals and GET /api/v1/users/{id}/accruals - what the hours earned under the terms in force, date by date, with overtime, salaries, piecework, bonuses and deductions, frozen once a pay period is closed.
---

An accrual is what a person's hours earned under the
[pay terms](/kasl-server/reference/pay-terms/) in force on each date: an hourly
rate times the hours, a day rate times the share of the day, or a salary's
share of its month, with overtime on top - and, as layers over any of them,
their [piecework](/kasl-server/reference/piecework/) and their
[bonuses and deductions](/kasl-server/reference/bonuses-and-deductions/). While
its pay period is open it is **worked out on every read** - from the days the
agents sent, the norm of each date and the versions that applied to it - so a
day uploaded late, or a version back-dated, simply changes the answer. Once
the period is [closed](/kasl-server/reference/pay-periods/), its dates are
answered from the figures frozen at the close, and nothing that arrives later
moves them.

The module is not bookkeeping: no taxes, no holiday pay, no sick pay. The
reasoning is in
[ADR 0028](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0028-accruals-and-overtime.md);
for salaries and piecework, in
[ADR 0031](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0031-salaries-and-piecework.md);
and for bonuses, deductions and the close, in
[ADR 0032](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0032-bonuses-deductions-and-closing-a-pay-period.md).

## Reading them

```console
$ curl -H "Cookie: kasl_session=..." \
    "http://127.0.0.1:8080/api/v1/me/accruals?from=2026-10-05&to=2026-10-11"
{"user_id":"9dce4dd0-...","from":"2026-10-05","to":"2026-10-11",
 "days":[
   {"date":"2026-10-05","kind":"work","rest_day":false,"worked_seconds":32400,"norm_seconds":28800,
    "status":"accrued","terms":{"id":3,"basis":"hourly","currency":"USD"},
    "lines":[{"kind":"hours","rule":null,"seconds":32400,"share":null,"rate":"20.00","multiplier":"1","amount":"180.00"}],
    "amount":"180.00"},
   ...
   {"date":"2026-10-09","kind":"work","rest_day":false,"worked_seconds":32400,"norm_seconds":28800,
    "status":"accrued","terms":{"id":3,"basis":"hourly","currency":"USD"},
    "lines":[{"kind":"hours","rule":null,"seconds":14400,"share":null,"rate":"20.00","multiplier":"1","amount":"80.00"},
             {"kind":"overtime","rule":"weekly","seconds":18000,"share":null,"rate":"20.00","multiplier":"1.5","amount":"150.00"}],
    "amount":"230.00"}],
 "pieces":[
   {"entry":12,"date":"2026-10-07","unit":"page","quantity":"12","task":{"group":41,"name":"Translate the manual"},
    "status":"accrued","rate_id":3,"rate":"4.50","currency":"USD","amount":"54.00"}],
 "adjustments":[
   {"id":7,"date":"2026-10-08","kind":"bonus","amount":"150.00","currency":"USD","note":"Release"}],
 "totals":[{"currency":"USD","amount":"1154.00","basis_amount":"800.00","overtime_amount":"150.00","piece_amount":"54.00","bonus_amount":"150.00","deduction_amount":"0.00",
            "worked_seconds":162000,"overtime_seconds":18000}],
 "in_base":null,
 "not_accrued":{"no_terms_seconds":0,"open_days":0,"no_rate_pieces":0},
 "closed_periods":[]}
```

`from` and `to` are dates, both included, at most 400 days apart. Every stored
day in the range is listed, oldest first, every counted entry of piecework
dated in it, and every counted bonus and deduction.

**A date earns the same whichever range asks.** Friday's weekly overtime
depends on Monday to Thursday, and a salaried date's rounding on the dates
before it in its month, so the server reads each range from the Monday of the
week the first of its month falls in, out to the Sunday of its last week, and
answers only the dates asked for: Friday alone comes to exactly what it comes
to inside its week and its month.

## A day

| Field | What it is |
| --- | --- |
| `worked_seconds` | the day's figure, as every other screen reads it: start to end, less what was paused; `null` while the day is open |
| `norm_seconds` | what the date owed: zero on a rest day, on a day of leave, and on a date the person was not [employed](/kasl-server/reference/employment/) |
| `rest_day` | the calendar asks nothing of the date - a weekend it did not move into the week, or a holiday |
| `terms` | the version in force on the date: its id, basis and currency |
| `status` | see below |
| `lines` | how the amount was made |
| `amount` | the sum of the lines, as a decimal **string** in the terms' currency; `null` unless accrued |

| `status` | Meaning |
| --- | --- |
| `accrued` | priced - the lines say how |
| `open` | the day has not ended, so it has no total to price yet |
| `away` | leave or illness with nothing worked; the tracker accrues no holiday or sick pay |
| `no_terms` | worked, but no terms were in force - which is not a rate of zero |

## A line

Every line is **units times a rate times a multiplier**, all three written on
it, and its `amount` is that product rounded once to the currency's minor unit,
half a cent and up going up. A date is the sum of its lines, so the dates of a
month add up to the month to the cent.

| `kind` | Units | Rate |
| --- | --- | --- |
| `hours` | `seconds` of ordinary time | the hourly rate |
| `day` | `share` of the day, to four places | the day rate |
| `salary` | `seconds` of the date's norm covered, over `of_seconds`, the month's norm | the salary |
| `overtime` | `seconds` past a threshold, at the whole `multiplier` | the hourly rate, or the day's or the month's hourly equivalent |
| `overtime_premium` | `seconds` past a threshold that a day rate or a salary already pays for, at what the multiplier adds (`0.5` for 1.5) | the day's or the month's hourly equivalent |

**A salary line is rounded as a running total over its month**: its `amount`
is the month so far rounded, less the month before the date rounded. So the
dates of a month worked in full add up to exactly the salary - which rounding
each date on its own would miss by a few cents in most months - and a salary
line differs from its own product by at most one minor unit.

`rule` says which threshold made an hour overtime: `daily`, `weekly` or
`rest_day`.

## How a date is priced

**By the hour:** every hour at the rate, and the hours past a threshold at the
rate times their multiplier.

**By the month:** each date earns the share of its month that its covered norm
is - the seconds of the date's norm worked, at most the norm, over the norm of
its calendar month, at the share of a full day the person owed on that date. A
month worked in full is the whole salary, whether it has twenty working days or
twenty-three. A short day earns less of it, a long day no more; a day of leave
earns nothing, because the tracker accrues no holiday or sick pay; and somebody
taken on on the 16th, or gone from it, earns the part of the month they were
there for. Hours past an overtime threshold are paid at the month's hourly
equivalent - the salary over the month's hours of norm, to four places - with
an overtime hour inside the norm earning only what its multiplier adds; on a
rest day nothing is owed, so every hour worked is overtime's to pay or
nobody's.

**By the day:** the share of the day worked, at most the whole day. The day is
the date's norm; on a rest day or a day of leave, which owe nothing, it is the
person's own full day. Twenty minutes of an eight-hour day is `0.0417` of it.
Hours past an overtime threshold are paid on top at the day's hourly equivalent
- the rate over the day's hours, to four places - times the multiplier; an
overtime hour inside the hours the day already pays for earns only what the
multiplier adds. Ordinary time past the day earns nothing more: that is what a
day rate is.

**Overtime** is set with the terms ([below](#overtime-rules)). Where several
rules reach one hour - the tenth hour of a Saturday - it pays the largest
multiplier, never their product. An hour a daily step or a rest day already paid
more for does not count towards the weekly threshold; every ordinary hour does,
whatever terms it fell under. A raise in the middle of a week prices each date
by its own version and counts the week as one.

## Overtime rules

Overtime is part of a version of the terms, under `overtime` - see
[pay terms](/kasl-server/reference/pay-terms/#overtime). Three rules, each
optional:

```json
"overtime": {
  "daily":  { "after": "norm", "multiplier": "1.5", "then": { "after": "2", "multiplier": "2" } },
  "weekly": { "after": "40", "multiplier": "1.5" },
  "rest_days": "2"
}
```

| Law | Rules |
| --- | --- |
| United States (FLSA) | `weekly`: after `"40"`, `"1.5"` |
| California | `daily`: after `"8"`, `"1.5"`, then after `"4"`, `"2"`; `weekly`: after `"40"`, `"1.5"` |
| Russia (Labour Code arts. 152, 153) | `daily`: after `"norm"`, `"1.5"`, then after `"2"`, `"2"`; `rest_days`: `"2"` |
| Japan | `daily`: after `"8"`, `"1.25"`; `weekly`: after `"40"`, `"1.25"`; `rest_days`: `"1.35"` |

These are starting points to check against the law and the contract, not legal
advice.

## Piecework

A layer over the basis, priced entry by entry: each counted entry of
[piecework](/kasl-server/reference/piecework/) dated in the range is its
`quantity` times the `rate` in force for its unit on its date, rounded once to
the currency's minor unit. `pieces` lists them beside the days; an entry dated
before any rate of its kind is `no_rate`, with no amount, and counted in
`not_accrued.no_rate_pieces`. A corrected entry and a withdrawal are not
listed - [`GET .../piece-work`](/kasl-server/reference/piecework/#reading-the-work)
shows them.

## Bonuses and deductions

The other layer: each counted [bonus or deduction](/kasl-server/reference/bonuses-and-deductions/)
dated in the range, with the reason it was given. `amount` is always written
positive; `kind` says which way it goes.

## Totals

One entry per currency: what is earned stays in the currency it was earned in.
`amount` is everything accrued in that currency - the
dates and the pieces, with the bonuses added and the deductions taken away -
and may be below zero. `basis_amount` and `overtime_amount` say what the dates
came to for ordinary time and past a threshold; `piece_amount`, `bonus_amount`
and `deduction_amount` what each layer did, the deductions written positive;
`worked_seconds` and `overtime_seconds` count the dates accrued in it.

`in_base` is everything read in the installation's
[base currency](/kasl-server/reference/currencies-and-rates/#the-base-currency),
each date at its own rate, with whatever had no rate listed beside it; `null`
while no base is set.

## Closed pay periods

`closed_periods` lists the [closed pay periods](/kasl-server/reference/pay-periods/)
the range reaches into, with each close's `id`, dates and `closed_at`. Their
dates are not worked out again: the days, pieces, bonuses and deductions come
from what was frozen when the period was closed, and the totals add them up
like any others - so half of a closed month, or a week across a close, adds up
from its own frozen parts. The dates outside them are worked out as usual. A
day the agent sends late into a closed period is stored and shown on every
screen of hours, and does not move the money; the close shows what it would
have changed.

## Who reads them

| Who | What |
| --- | --- |
| the person | their own, at `GET /api/v1/me/accruals` |
| [the finance privilege](/kasl-server/reference/access-to-pay/) | anybody's, at `GET /api/v1/users/{id}/accruals` |
| the manager of a department, an administrator | nothing for the role alone (`403`) |
| a [read token](/kasl-server/reference/the-bi-api/#earnings) of scope `earnings` | its owner's own totals, date by date; another scope reads nothing |

A holder reading somebody else's accruals is recorded in
[the audit log](/kasl-server/reference/the-audit-log/) as `accruals.viewed`,
with the range and never an amount.
