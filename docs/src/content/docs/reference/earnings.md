---
title: Your earnings
description: GET /api/v1/me/earnings, GET /api/v1/me/earnings/months and PUT /api/v1/me/take-home - a month of your own pay as so many hours at such a rate, what it would come to by its end, and the share that reaches you.
---

Your own pay by the month. The figures are the
[accruals](/kasl-server/reference/accruals/), added up the way somebody checks
them by hand. No role and no privilege is asked: `/me` answers only about
whoever is asking.

## A month

```console
$ curl -H "Cookie: kasl_session=..." \
    "http://127.0.0.1:8080/api/v1/me/earnings?month=2026-12"
{"month":"2026-12","from":"2026-12-01","to":"2026-12-31","as_of":"2026-12-16",
 "closed":false,"closed_periods":[],
 "earned":{
   "totals":[{"currency":"USD","amount":"3466.25","basis_amount":"3212.00","overtime_amount":"54.75",
              "piece_amount":"0.00","bonus_amount":"250.00","deduction_amount":"50.50",
              "worked_seconds":320400,"overtime_seconds":3600}],
   "in_base":null,
   "take_home":{"percent":"78","totals":[{"currency":"USD","amount":"2703.68"}],"in_base":null},
   "not_accrued":{"no_terms_seconds":0,"open_days":1,"no_rate_pieces":0}},
 "basis":[
   {"kind":"hours","currency":"USD","days":11,"seconds":316800,"of_seconds":null,"share":null,
    "rate":"36.50","multiplier":"1","amount":"3212.00"},
   {"kind":"overtime","currency":"USD","days":1,"seconds":3600,"of_seconds":null,"share":null,
    "rate":"36.50","multiplier":"1.5","amount":"54.75"}],
 "pieces":[],
 "adjustments":[
   {"id":7,"date":"2026-12-08","kind":"bonus","amount":"250.00","currency":"USD","note":"Release"},
   {"id":9,"date":"2026-12-11","kind":"deduction","amount":"50.50","currency":"USD","note":"Advance"}],
 "forecast":{"totals":[{"currency":"USD","amount":"6970.25", ...}],"in_base":null,
             "take_home":{"percent":"78","totals":[{"currency":"USD","amount":"5436.80"}],"in_base":null},
             "not_accrued":{"no_terms_seconds":0,"open_days":0,"no_rate_pieces":0},
             "pace":"1","pace_days":20,"days_left":12}}
```

`month` is `YYYY-MM`, the running one when it is left out.

- `earned` is what the month has come to: one entry per currency, read in the
  [base currency](/kasl-server/reference/currencies-and-rates/#the-base-currency)
  when the installation has one. `amount` is `basis_amount` plus
  `overtime_amount`, `piece_amount` and `bonus_amount`, less `deduction_amount`.
- `basis` is how the first two were made: the same
  [lines](/kasl-server/reference/accruals/#a-line) your days have, added up by
  rate and multiplier. A raise in the middle of a month is two lines.
- `pieces` adds up [piecework](/kasl-server/reference/piecework/) by unit and
  rate; `adjustments` lists each
  [bonus and deduction](/kasl-server/reference/bonuses-and-deductions/) with the
  reason you were given.
- `closed` is `true` when every date of the month is in a
  [closed pay period](/kasl-server/reference/pay-periods/): then the figures are
  final. Until then a day sent late can move them.

## What it would come to

`forecast` is the whole month if the rest of it went as the last four weeks did:
what is `earned` already, and the days still owed worked at your `pace`.

- **`pace`** is the hours you worked over the hours you owed in the four weeks
  before today: `1` is exactly the norm. Leave owes nothing, so it changes
  nothing; a day owed with nothing recorded lowers it.
- **`pace_days`** is how many days owed it was measured over. `0` means there
  were fewer than five, and the norm was taken instead.
- **`days_left`** is how many days were filled in, today's included until it has
  ended. Leave entered ahead is not one of them.

The days filled in are priced exactly as finished ones are: overtime past the
norm, a salary's share of its month, a raise that starts next week. Bonuses,
deductions and pieces are those recorded already - nobody can foresee a bonus.

It is `null` for a month that is over or has not begun, and when no terms are in
force on the days left.

## Month by month

```console
$ curl -H "Cookie: kasl_session=..." \
    "http://127.0.0.1:8080/api/v1/me/earnings/months?to=2026-12"
{"months":[{"month":"2026-01","closed":true,"totals":[...],"in_base":null,"take_home":null,
            "not_accrued":{...}}, ...]}
```

Twelve months ending with `to`, the running one when it is left out, oldest
first. A month with nothing in it is listed with no totals.

## What you take home

```console
$ curl -X PUT -H "Cookie: kasl_session=..." -H "Content-Type: application/json" \
    -d '{"percent":"78"}' \
    http://127.0.0.1:8080/api/v1/me/take-home
```

The server knows no taxes and works none out. If you say what share of your pay
reaches you, every sum above also carries that share of it, as `take_home`. Take
it from your last payslip: what was paid, over what was earned.

**It is a guide, not a payslip.** The real figure depends on where you live, on
what you have earned since January and on what is deducted from it. Your
employer's bookkeeping is what counts.

It is more than 0, at most 100, with up to two decimal places; `null` unsets it.
Only you can read it: no other route answers it, not even to the people with
[access to pay](/kasl-server/reference/access-to-pay/).

## Letting another program read it

A home ledger, a sheet or a script can read your pay with a
[read token](/kasl-server/reference/the-bi-api/#earnings) of scope `earnings`.
Anybody may issue one for themselves, and it reads nobody else.

The reasoning is in
[ADR 0037](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0037-a-persons-own-earnings.md).
