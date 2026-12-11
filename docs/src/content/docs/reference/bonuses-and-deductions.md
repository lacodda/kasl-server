---
title: Bonuses and deductions
description: GET/POST /api/v1/users/{id}/adjustments and GET /api/v1/me/adjustments - one-off money by the hand of whoever keeps the pay, each with its reason, corrected rather than edited.
---

A bonus for a release, a deduction for an advance already paid: one-off money,
entered by hand. Like [piecework](/kasl-server/reference/piecework/), it is a
**layer over a person's basis** - it lands in their
[accruals](/kasl-server/reference/accruals/#bonuses-and-deductions) beside the
days and the pieces - and it is history: an entry is never edited or deleted.
The reasoning is in
[ADR 0032](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0032-bonuses-deductions-and-closing-a-pay-period.md).

## Recording one

```console
$ curl -X POST -H "Cookie: kasl_session=..." -H "Content-Type: application/json" \
    -d '{"date":"2026-11-20","kind":"bonus","amount":"150","currency":"EUR","note":"Release of 1.24"}' \
    http://127.0.0.1:8080/api/v1/users/9dce4dd0-.../adjustments
{"id":7,"date":"2026-11-20","kind":"bonus","amount":"150.00","currency":"EUR",
 "note":"Release of 1.24","corrects":null,"corrected_by":null,"counted":true, "...":"..."}
```

| Field | |
| --- | --- |
| `date` | the date it counts on - the [pay period](/kasl-server/reference/pay-periods/) it belongs to is the one this date falls in |
| `kind` | `bonus` adds to what the person earned, `deduction` takes from it |
| `amount` | a decimal **string**, never negative - the kind says which way it goes - with at most the places of the currency's minor unit: `"12.505"` dollars or `"10.5"` yen is refused, not rounded |
| `currency` | an ISO 4217 code |
| `note` | **required**, up to 500 characters: why the money is given or taken. The person reads it |
| `corrects` | optional: the entry this one replaces |

[The finance privilege](/kasl-server/reference/access-to-pay/) only; answers `201` with the entry. A date in a
[closed pay period](/kasl-server/reference/pay-periods/#what-a-closed-period-refuses)
is refused with `409`: that money is frozen, and what the period missed is
settled by an entry dated in one still open.

## Correcting one

An entry is corrected by a later entry that names it in `corrects` and takes
its place whole - date, kind, amount, currency and note:

```json
{"date": "2026-11-20", "kind": "bonus", "amount": "250", "currency": "EUR", "corrects": 7, "note": "250, not 150"}
```

A correction to an amount of `"0"` **withdraws** the entry; `"0"` is refused
anywhere else. An entry is corrected once: correcting it again is a `409`
naming the correction, which is the one to correct. Neither the correction's
date nor the corrected entry's may be in a closed pay period.

The same bonus or deduction for several people is one request:
[the team's pay](/kasl-server/reference/the-teams-pay/#a-bonus-or-a-deduction-for-several-people).

## Reading them

```console
$ curl -H "Cookie: kasl_session=..." \
    "http://127.0.0.1:8080/api/v1/users/9dce4dd0-.../adjustments?from=2026-11-01&to=2026-11-30"
```

Every entry dated in the range, oldest first - corrected ones and withdrawals
included. `corrected_by` names the entry that replaced one, and `counted` is
whether an entry counts: nothing has corrected it, and it is not a withdrawal.
`from` and `to` are dates, both included, at most 400 days apart. The
accruals list only the counted ones.

## Who reads them

| Who | What |
| --- | --- |
| the person | their own, with the reasons, at `GET /api/v1/me/adjustments` |
| [the finance privilege](/kasl-server/reference/access-to-pay/) | anybody's; and they record them |
| the manager of a department, an administrator | nothing for the role alone (`403`) |

Recording one is `adjustment.recorded` in
[the audit log](/kasl-server/reference/the-audit-log/), naming the entry, its
date, kind and currency and what it corrects - never the amount; a
holder reading somebody else's is `adjustments.viewed`.
