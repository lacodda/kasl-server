---
title: Pay periods
description: The schedule that cuts the dates into pay periods, and closing one - GET/PUT /api/v1/pay-periods/schedule, GET /api/v1/pay-periods, POST /api/v1/pay-periods/close, GET /api/v1/pay-periods/{id} and POST /api/v1/pay-periods/{id}/reopen.
---

Money is priced date by date ([accruals](/kasl-server/reference/accruals/)); a
pay period only cuts the ribbon of dates into pieces. While a period is open,
its money is worked out on every read, so a day uploaded late or a version
back-dated changes it. **Closing** a period freezes it: each person's dates,
pieces, bonuses and deductions are written down as they stand, and from then on
every reader of the money - the person and the holders of the pay alike - gets
those. The reasoning is in
[ADR 0032](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0032-bonuses-deductions-and-closing-a-pay-period.md).

Everything on this page is for the holders of
[the finance privilege](/kasl-server/reference/access-to-pay/): a close
freezes everybody's money at once, which is why the privilege reaches the
whole installation. A person sees which closed periods their own money reaches into in
their accruals' `closed_periods`.

## The schedule

```console
$ curl -X PUT -H "Cookie: kasl_session=..." -H "Content-Type: application/json" \
    -d '{"kind":"half_month","from":"2026-10-01"}' \
    http://127.0.0.1:8080/api/v1/pay-periods/schedule
{"kind":"half_month","from":"2026-10-01","closed_through":null}
```

One schedule for the installation: a period is closed for the whole team at
once. `from` is the first date of the first period; dates before it belong to
no period. Until a schedule is set there are no periods and nothing to close.

| `kind` | A period |
| --- | --- |
| `week` | Monday to Sunday |
| `two_weeks` | fourteen days, counted from the first date not closed |
| `half_month` | the 1st to the 15th, and the 16th to the month's last day |
| `month` | a calendar month |

The first period starts on `from`, so it may be short: a monthly schedule from
the 10th makes the first period the 10th to the month's end. **The kind can
change at any time**: a closed period keeps its own dates, so a change reshapes
only the periods still open, from the first date not closed - a weekly
schedule after a monthly close starts with the days up to that week's Sunday.
`from` can change only while nothing is closed (`409` after that).

## The periods

```console
$ curl -H "Cookie: kasl_session=..." \
    "http://127.0.0.1:8080/api/v1/pay-periods?from=2026-10-01&to=2026-12-31"
{"schedule":{"kind":"half_month","from":"2026-10-01","closed_through":"2026-10-31"},
 "as_of":"2026-12-04","from":"2026-10-01","to":"2026-12-31",
 "periods":[
   {"starts_on":"2026-10-01","ends_on":"2026-10-15","state":"closed",
    "close":{"id":1,"closed_at":"2026-10-17T09:12:03Z","closed_by":{"id":"...","name":"Anna"}, "...":"..."}},
   {"starts_on":"2026-10-16","ends_on":"2026-10-31","state":"closed","close":{"id":2, "...":"..."}},
   {"starts_on":"2026-11-01","ends_on":"2026-11-15","state":"open","close":null},
   {"starts_on":"2026-11-16","ends_on":"2026-11-30","state":"open","close":null},
   {"starts_on":"2026-12-01","ends_on":"2026-12-15","state":"current","close":null},
   {"starts_on":"2026-12-16","ends_on":"2026-12-31","state":"upcoming","close":null}],
 "next_to_close":{"starts_on":"2026-11-01","ends_on":"2026-11-15","closable":true},
 "reopened":[]}
```

Every period overlapping the range, oldest first: `closed` ones as they were
closed, the rest as the schedule cuts them now - `open` once ended, `current`
with today in it, `upcoming` after. `next_to_close` is the next period to
close wherever it falls, and `closable` whether it has ended. `reopened` lists
the closes in the range that were reopened, newest first. `from` and `to` are
at most 400 days apart.

## Closing one

```console
$ curl -X POST -H "Cookie: kasl_session=..." -H "Content-Type: application/json" \
    -d '{"starts_on":"2026-11-01","ends_on":"2026-11-15"}' \
    http://127.0.0.1:8080/api/v1/pay-periods/close
```

The request names the period in full, so a second click or a stale screen
cannot close the one after it. **Periods close in order**: only the next one -
the period starting the day after the last close, or at `from` - and only once
it has ended, by the server's date. Anything else is a `409` that names the
next period, or the date it can be closed from.

Closing freezes the figures of everybody with a stored day, piecework or a
bonus or deduction in the period. A day still open is frozen as open and
earns nothing in the period. Answers `201` with the close, as below.

## What a closed period refuses

Anything that would change money already frozen is refused with `409`:

- a version of the [pay terms](/kasl-server/reference/pay-terms/) or of a
  [piece rate](/kasl-server/reference/piecework/#piece-rates) starting on or
  before the last closed date;
- [piecework](/kasl-server/reference/piecework/#entering-the-work) or a
  [bonus or deduction](/kasl-server/reference/bonuses-and-deductions/) dated
  there, and a correction of an entry dated there.

What a closed period missed is settled by an entry dated in a period still
open - a bonus for hours that came in late, a deduction for a rate that was too
high. Two things are not refused. **Days**: a kasl agent sends a day when it
can, and the server takes it; it shows on every screen of hours, and the
closed money does not move. **Employment**: it is the norm, not money, and a
leaving date learnt late must still correct the team's hours; the money it
would have moved is frozen already.

## Reading a close

```console
$ curl -H "Cookie: kasl_session=..." http://127.0.0.1:8080/api/v1/pay-periods/3
{"id":3,"starts_on":"2026-11-01","ends_on":"2026-11-15",
 "closed_at":"2026-11-17T08:40:51Z","closed_by":{"id":"...","name":"Anna"},"reopened":null,
 "totals":{"frozen":[{"currency":"USD","amount":"2380.00", "...":"..."}],"now":[{"currency":"USD","amount":"2672.00", "...":"..."}],
           "frozen_in_base":null},
 "people":[
   {"user_id":"...","name":"Tomas Verhoeven","email":"tomas@example.com",
    "frozen":{"totals":[{"currency":"USD","amount":"2380.00", "...":"..."}],"not_accrued":{"no_terms_seconds":0,"open_days":0,"no_rate_pieces":0}},
    "now":{"totals":[{"currency":"USD","amount":"2672.00", "...":"..."}],"not_accrued":{"no_terms_seconds":0,"open_days":0,"no_rate_pieces":0}},
    "changed":true}]}
```

`totals` is everybody's, added up by currency. Each person's `frozen` totals - what was written down at the close - and what
the same dates come to `now`, from what is stored today. `changed` says the
two differ: a day arrived late, or a day that was open has ended. The frozen
figures stand; the difference is settled, if at all, by an entry in an open
period. Somebody whose first figures in the period arrived after the close is
listed with nothing frozen. A person's figures date by date are in their
[accruals](/kasl-server/reference/accruals/#closed-pay-periods) over the
period's dates.

`frozen_in_base`, and `in_base` inside each person's `frozen` and `now`, read
the same money in the
[base currency](/kasl-server/reference/currencies-and-rates/#the-base-currency);
`null` while none is set. Only the reading moves when a rate is entered later:
`changed` is about the money itself.

## Reopening the last one

```console
$ curl -X POST -H "Cookie: kasl_session=..." -H "Content-Type: application/json" \
    -d '{"reason":"Closed before the last days came in"}' \
    http://127.0.0.1:8080/api/v1/pay-periods/3/reopen
```

Only the last close can be reopened, and only with a `reason`. Its dates are
open again; the close and what it froze stay readable at its id, with
`reopened` saying when, by whom and why, and closing the dates again writes a
new close beside it. Reopening an earlier close, or one already reopened, is a
`409`.

## In the audit log

Setting the schedule is `pay_schedule.changed`, with what it was before;
closing is `pay_period.closed`, with the dates and how many people's figures it
froze - never an amount; reopening is `pay_period.reopened`, with the reason;
and reading a close is `pay_period.viewed`, because it reads everybody's money.
