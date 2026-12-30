---
title: Currencies and exchange rates
description: GET /api/v1/finance/currencies and /api/v1/finance/rates - the currencies no standard lists, the one totals are also given in, and what each currency is worth on each date, entered by hand or fetched from a bank.
---

A person is paid in the currency their
[terms](/kasl-server/reference/pay-terms/) name, and what they earned stays in
it. Two things are set for the whole installation: the currencies ISO 4217 does
not list, and the **base currency** - one that every total is also given in, for
comparing a team paid in several.

All of it asks for [access to pay](/kasl-server/reference/access-to-pay/)
(`403` without it).

## Currencies

ISO 4217 codes need no setting up. For anything else people are paid in - a
stablecoin, a voucher - add it once:

```console
$ curl -X PUT -H "Cookie: kasl_session=..." -H "Content-Type: application/json" \
    -d '{"name":"Tether","places":2}' \
    http://127.0.0.1:8080/api/v1/finance/currencies/USDT
{"base":null,"in_use":["EUR","USD"],
 "added":[{"code":"USDT","name":"Tether","places":2,"in_use":false,
           "added_at":"2026-12-30T09:12:44Z","added_by":{"id":"9dce4dd0-...","name":"Hana Kimura"}}]}
```

- The code is 3 to 10 letters and digits, starting with a letter. A code ISO
  4217 knows is refused: it needs no adding, and cannot mean something else.
- `places` is how many decimal places the currency is counted in, from 0 to 4.
  It decides how every amount in the currency is rounded, so it stays once
  anything is written in it (`409`). The name can always change, by the same
  request.
- `DELETE /api/v1/finance/currencies/{code}` removes one nothing is written in.
  With terms, a piece rate or a bonus in it, or while it is the base, that is
  `409`.

`GET /api/v1/finance/currencies` answers the same body. `in_use` lists every
code anything is written in, ISO's included.

## The base currency

```console
$ curl -X PUT -H "Cookie: kasl_session=..." -H "Content-Type: application/json" \
    -d '{"currency":"EUR"}' \
    http://127.0.0.1:8080/api/v1/finance/base-currency
```

Until one is set, nothing changes: totals are one entry per currency. With it,
[accruals](/kasl-server/reference/accruals/), the
[team's pay](/kasl-server/reference/the-teams-pay/) and
[pay periods](/kasl-server/reference/pay-periods/) also carry the whole read in
the base currency, beside the amounts in their own:

```json
"in_base": {
  "currency": "EUR",
  "amount": "9320.44",
  "without_rate": [{ "currency": "PYG", "amount": "500000" }],
  "rates": [{ "currency": "USD", "rate": "0.8486084521", "effective_from": "2026-12-29", "source": "ecb" }]
}
```

- **Each amount is converted at its own date's rate**, and the sum is rounded
  once. So a day of November is worth November's rate whenever it is asked
  about, and a month comes to the same whichever day it is read on.
- `without_rate` is what could not be converted because no rate had started by
  its date. It is **not in `amount`**.
- `rates` is the newest rate used for each currency.

Nothing is stored in the base currency. It can be changed on any day, or unset
with `{"currency":null}`, and what people earned does not move.

## Exchange rates

```console
$ curl -X POST -H "Cookie: kasl_session=..." -H "Content-Type: application/json" \
    -d '{"currency":"USD","rate":"0.8486","effective_from":"2026-12-01","note":"Settled with the bank"}' \
    http://127.0.0.1:8080/api/v1/finance/rates
```

One unit of `currency` is worth `rate` of `quote`, which is the base currency
when it is left out. State it whichever way round is natural:
`{"currency":"EUR","quote":"PYG","rate":"7850"}` is read backwards where that is
what is needed. `rate` is a decimal string of at most ten places.

- It holds from `effective_from` until a newer one for the pair starts.
- It is never rewritten. To correct one, record another with the same date.
- A date in a closed pay period is accepted: a rate changes how money is read,
  and moves none of it.

`GET /api/v1/finance/rates` answers `in_force` - every currency something is
written in and what it is worth today, or `null`, which is the one to enter -
and `entered`, the newest hundred entered by hand.

Which rate applies to a date:

1. the newest that had started by then, entered or published;
2. of two starting on one date, the entered one, and of two entered, the later;
3. with no rate for the pair either way round, the two are joined through one
   currency both have a rate with - a bank's own, usually.

## Rates from a bank

The server asks nobody for anything unless its operator names a bank:

| `KASL_RATES` | Whose tables | What they price |
| --- | --- | --- |
| unset | nobody's | - |
| `ecb` | the European Central Bank, every working day | a euro in some thirty currencies |
| `cbr` | the Bank of Russia, every working day for the day after | some fifty currencies in roubles |

What it asks for is a **whole table for some dates**. The bank learns that a
server exists, and nothing about what anybody here is paid in.

It looks every three hours. The first time, it goes back to the first day
anybody's money is dated, two years at most, and after that asks only for the
days it does not have. What a bank said for a day is kept, and is in every
backup. A bank that does not answer is a line in the log and a failure in the
[metrics](/kasl-server/reference/server-metrics/) under `rate_fetch`; the rates
already kept go on being used.

Between two tables an entered rate holds until the bank's next one. An
installation that settles on rates of its own leaves `KASL_RATES` unset.

A currency a bank does not price - most stablecoins, the guarani at the
European Central Bank - is entered by hand, against whichever currency is at
hand.

## In the audit log

`currency.changed` and `currency.removed` name the code; `base_currency.changed`
what it was and what it became; `exchange_rate.recorded` the pair, the date and
the rate itself, because what a euro is worth is nobody's pay.

The reasoning is in
[ADR 0036](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0036-currencies-and-exchange-rates.md).
