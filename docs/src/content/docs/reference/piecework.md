---
title: Piecework
description: GET/POST /api/v1/users/{id}/piece-rates and /piece-work, GET /api/v1/me/piece-rates and /me/piece-work - units of work, what each unit pays, and how a mistake is corrected.
---

Piecework is a **layer over a person's basis**, not a basis of its own: a
salary with a fee for each illustration is a `monthly` basis on the
[pay terms](/kasl-server/reference/pay-terms/) plus piecework here, and an
hourly one the same. Two histories make it, both appended to and never
rewritten:

- **piece rates** - what one unit of a kind pays a person, from which date;
- **piece work** - how many units were done on a date, optionally under one of
  the person's kasl tasks.

What they earned is [worked out on every read](/kasl-server/reference/accruals/#piecework)
until its [pay period](/kasl-server/reference/pay-periods/) is closed, and
frozen with it then. The reasoning is in
[ADR 0031](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0031-salaries-and-piecework.md).

kasl has no notion of a unit - a task carries a name, a comment and a
percentage - so whoever keeps the pay enters the units, and the task is what ties
them to the tracker.

## Piece rates

```console
$ curl -X POST -H "Cookie: kasl_session=..." -H "Content-Type: application/json" \
    -d '{"unit":"page","effective_from":"2026-01-01","rate":"4.50","currency":"EUR","note":"agreed"}' \
    http://127.0.0.1:8080/api/v1/users/9dce4dd0-.../piece-rates
```

| Field | |
| --- | --- |
| `unit` | the kind of unit, up to 60 characters; stored trimmed and in lower case, so `Page` and `page` are one kind |
| `effective_from` | the first date the rate applies to |
| `rate` | per unit, a decimal **string**, at most four places - as a rate on the terms |
| `currency` | an ISO 4217 code |
| `note` | why, up to 500 characters |

[The finance privilege](/kasl-server/reference/access-to-pay/) only; answers `201` with all the person's rates. A rate
starting on or before the last closed date of a
[pay period](/kasl-server/reference/pay-periods/#what-a-closed-period-refuses)
is refused with `409`. Each kind of
unit is its own history under the rule the terms follow: the version in force
on a date is the one with the latest start on or before it, and a version with
the same start as an earlier one corrects it, which then reads as
`superseded`.

```console
$ curl -H "Cookie: kasl_session=..." http://127.0.0.1:8080/api/v1/users/9dce4dd0-.../piece-rates
{"user_id":"9dce4dd0-...","as_of":"2026-11-30",
 "units":[{"unit":"page","versions":[
   {"id":4,"effective_from":"2026-10-07","rate":"5.00","currency":"EUR","note":null,"state":"current", "...":"..."},
   {"id":3,"effective_from":"2026-01-01","rate":"4.50","currency":"EUR","note":"agreed","state":"ended", "...":"..."}]}]}
```

## Entering the work

```console
$ curl -X POST -H "Cookie: kasl_session=..." -H "Content-Type: application/json" \
    -d '{"date":"2026-10-05","unit":"page","quantity":"12","task":41}' \
    http://127.0.0.1:8080/api/v1/users/9dce4dd0-.../piece-work
{"id":12,"date":"2026-10-05","unit":"page","quantity":"12",
 "task":{"group":41,"name":"Translate the manual"},"note":null,
 "corrects":null,"corrected_by":null,"counted":true, "...":"..."}
```

| Field | |
| --- | --- |
| `date` | the date the work counts on - the one an accrual, and later a pay period, cuts it by |
| `unit` | a kind the person has a rate for, on some date. A kind nobody ever priced is a typo, refused with the kinds they do have |
| `quantity` | a decimal **string**, at most four places: half a page is a quantity too |
| `task` | optional: the kasl task chain the work was done under, as the person's days carry it (`agent_group_id`). It must be one of the person's own tasks |
| `note` | optional, up to 500 characters |
| `corrects` | optional: the entry this one replaces |

[The finance privilege](/kasl-server/reference/access-to-pay/) only; answers `201` with the entry. An entry dated in a closed
pay period is refused with `409`, and so is a correction of one: a unit dated
there would count in no period at all. **The task's name is read
from the task whenever it is shown**, never copied into the entry: a
[privacy level](/kasl-server/concepts/what-the-server-stores-about-you/) that
stops keeping tasks takes the names away from the piecework too, and the entry
keeps only the chain's number (`"name": null`).

## Correcting an entry

An entry is never edited or deleted. A mistake is corrected by a later entry
that names it in `corrects` and takes its place whole - date, unit, quantity,
task and all:

```json
{"date": "2026-10-05", "unit": "page", "quantity": "3", "corrects": 12, "note": "three, not thirty"}
```

A correction to a quantity of `"0"` **withdraws** the entry; `"0"` is refused
anywhere else. An entry is corrected once: correcting it again is a `409`
naming the correction, which is the one to correct. Correcting an entry of
somebody else is a `404`.

## Reading the work

```console
$ curl -H "Cookie: kasl_session=..." \
    "http://127.0.0.1:8080/api/v1/users/9dce4dd0-.../piece-work?from=2026-10-01&to=2026-10-31"
```

Every entry dated in the range, oldest first - corrected ones and withdrawals
included, because the history is what somebody disputing a month needs to
read. `corrected_by` names the entry that replaced one; `counted` is whether
an entry counts: nothing has corrected it, and it is not a withdrawal.
`from` and `to` are dates, both included, at most 400 days apart.

## What it earns

Each counted entry is its quantity times the rate in force for its unit on its
date, rounded once to the currency's minor unit - in the
[accruals](/kasl-server/reference/accruals/#piecework), beside the days, and in
each currency's total. An entry dated before any rate of its kind is
`no_rate`: not priced at zero, and counted as such.

## Who reads it

| Who | What |
| --- | --- |
| the person | their own, at `GET /api/v1/me/piece-rates` and `GET /api/v1/me/piece-work` |
| [the finance privilege](/kasl-server/reference/access-to-pay/) | anybody's; and they record rates and enter work |
| the manager of a department, an administrator | nothing for the role alone (`403`) |

A holder reading somebody else's rates or work is recorded in
[the audit log](/kasl-server/reference/the-audit-log/) as `piece_rates.viewed`
and `piece_work.viewed`; recording them is `piece_rate.recorded` and
`piece_work.recorded`. None of them carries a rate or a quantity, which with
each other are the money.
