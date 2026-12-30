---
title: The team's pay
description: GET /api/v1/finance/overview, POST /api/v1/finance/pay-terms and POST /api/v1/finance/adjustments - everybody's terms and totals in one read, and one change made for several people.
---

The per-person routes answer one person's money. Whoever keeps the pay starts
from everybody, and these three routes are for that. All three ask for
[access to pay](/kasl-server/reference/access-to-pay/) (`403` without it). In
the web UI they are the [Pay section](/kasl-server/guides/the-web-ui/#the-pay).

## Everybody at once

```console
$ curl -H "Cookie: kasl_session=..." \
    "http://127.0.0.1:8080/api/v1/finance/overview?from=2026-11-16&to=2026-11-30"
{"from":"2026-11-16","to":"2026-11-30","as_of":"2026-12-11",
 "totals":[{"currency":"EUR","amount":"9320.00","basis_amount":"8990.00","overtime_amount":"180.00","piece_amount":"0.00","bonus_amount":"150.00",
            "deduction_amount":"0.00","worked_seconds":604800,"overtime_seconds":14400}],
 "in_base":null,
 "people":[
   {"id":"9dce4dd0-...","email":"daniel.okafor@example.com","display_name":"Daniel Okafor",
    "role":"manager","active":true,"finance":false,"department":"Design",
    "terms":{"id":5,"effective_from":"2026-10-05","basis":"monthly","rate":"6200.00","currency":"EUR", ...},
    "next_terms":{"id":12,"effective_from":"2027-01-01","basis":"monthly","rate":"6500.00","currency":"EUR", ...},
    "totals":[{"currency":"EUR","amount":"3100.00", ...}],"in_base":null,
    "not_accrued":{"no_terms_seconds":0,"open_days":0,"no_rate_pieces":0}}, ...]}
```

- `terms` is the [version](/kasl-server/reference/pay-terms/) in force on
  `as_of`, today by the server's date; `null` when none is.
- `next_terms` is the version that takes over next, when one with a later start
  is recorded already.
- `totals` and `not_accrued` of a person are the ones their
  [accruals](/kasl-server/reference/accruals/) answer over the same range, from
  the same code. Dates in a closed
  [pay period](/kasl-server/reference/pay-periods/) come from what the close
  froze.
- `totals` at the top is everybody's, added up by currency.
- `in_base`, at the top and for each person, is the same money read in the
  [base currency](/kasl-server/reference/currencies-and-rates/#the-base-currency);
  `null` while none is set.

Everybody is listed, by name, deactivated people included: a leaver is still
paid for their last month. `from` and `to` are dates, both included, at most
400 days apart.

Reading it is one `pay_overview.viewed` in
[the audit log](/kasl-server/reference/the-audit-log/), with the range and how
many people it covered.

## New terms for several people

```console
$ curl -X POST -H "Cookie: kasl_session=..." -H "Content-Type: application/json" \
    -d '{"people":["9dce4dd0-...","1f0a77c2-..."],"effective_from":"2027-01-01",
         "change":{"percent":"5"},"note":"Annual review","dry_run":true}' \
    http://127.0.0.1:8080/api/v1/finance/pay-terms
{"effective_from":"2027-01-01","recorded":false,
 "people":[
   {"user_id":"9dce4dd0-...","name":"Daniel Okafor","email":"daniel.okafor@example.com",
    "before":{"basis":"monthly","rate":"6200.00","currency":"EUR","overtime":{...}},
    "after":{"basis":"monthly","rate":"6510.00","currency":"EUR","overtime":{...}},
    "misfit":null,"until":null,"version":null},
   {"user_id":"1f0a77c2-...","name":"Hana Kimura","email":"hana.kimura@example.com",
    "before":null,"after":null,"misfit":"no_terms","until":null,"version":null}]}
```

`change` is one of three:

| `change` | What each person gets |
| --- | --- |
| `{"percent":"5"}` | their own rate plus a percent of it. Below zero it is a cut; more than -100, at most 1000 |
| `{"amount":{"add":"100","currency":"EUR","basis":"monthly"}}` | their own rate plus an amount. Anybody paid in another currency or by another basis does not fit: a hundred a month is not a hundred an hour |
| `{"terms":{"basis":"hourly","rate":"25","currency":"EUR","overtime":{}}}` | these terms, whatever they had before, or if they had none |

Figures are decimal strings, as everywhere in the pay. A raise starts from the
version in force on `effective_from` and keeps its basis, currency and overtime
rules. A percent is rounded half up to the currency's minor unit, or to the
places the rate already has when that is more: 25.50 raised by 3 percent is
26.27, and 10.125 by 10 percent is 11.138.

With `dry_run` the answer is `200` and nothing is recorded. Without it the
answer is `201`, `recorded` is `true`, and `version` names each person's new
version. `until` is the start of a later version recorded already: the change
lasts until then, and no longer.

**All of them or none.** Somebody the change does not fit refuses the whole of
it with `409`, naming them, and nothing is recorded for anybody. The dry run
answers the same people with the reason in `misfit`:

| `misfit` | Why |
| --- | --- |
| `no_terms` | nothing is in force on that date, so there is no rate to raise |
| `already_changed` | they already have a version starting on that date |
| `other_terms` | an amount was named in another currency or basis |
| `unchanged` | the change would record what is in force already |
| `out_of_range` | the rate would come to nothing or less, or to more than can be kept |
| `retired_currency` | their currency has been replaced by another |

`already_changed` is what keeps the same raise from being made twice. To
correct a version that starts on that date, record another for that person on
[their own route](/kasl-server/reference/pay-terms/#changing-and-correcting).

A date in a closed pay period is `409`, in a dry run too. At most 1000 people
at once.

## A bonus or a deduction for several people

```console
$ curl -X POST -H "Cookie: kasl_session=..." -H "Content-Type: application/json" \
    -d '{"people":["9dce4dd0-...","1f0a77c2-..."],"date":"2026-12-01","kind":"bonus",
         "amount":"150.00","currency":"EUR","note":"Release bonus"}' \
    http://127.0.0.1:8080/api/v1/finance/adjustments
{"date":"2026-12-01","kind":"bonus","amount":"150.00","currency":"EUR","note":"Release bonus",
 "people":[{"user_id":"9dce4dd0-...","name":"Daniel Okafor","email":"daniel.okafor@example.com","entry":41}, ...]}
```

Each of them gets the amount, as an entry of their own with the reason they
will read. The fields are those of
[one person's entry](/kasl-server/reference/bonuses-and-deductions/), without
`corrects`: a correction is made on one person's entry. All of them or none,
as above.

An entry equal in date, kind, amount, currency and reason to one that already
counts for any of them is `409`: it is what sending the request twice looks
like. Give a second bonus that is really meant a reason of its own.

## In the audit log

Both write the entry the one-person route writes, once per person -
`pay_terms.recorded` and `adjustment.recorded` - with `people`, the number
the change reached, in its details. Neither carries the rate, the percent or
the amount.

The reasoning is in
[ADR 0034](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0034-the-teams-pay-on-screen.md).
