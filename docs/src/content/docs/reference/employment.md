---
title: Employment
description: GET/POST /api/v1/users/{id}/employment and GET /api/v1/me/employment - the share of a full day a person owes, from which date, and when they left.
---

A person's norm is the calendar, the installation's full day, and **their share
of it** ([the calendar and the norm](/kasl-server/reference/the-calendar-and-the-norm/)).
The share is a history, dated, with the person's leaving in it: a change from
March leaves February's norm as it was, and somebody who left on the 20th owes
nothing from the 20th. Every norm on every screen - and every salary, which is
prorated by the norm - reads the share of each date from here.

The history is kept the way [pay terms](/kasl-server/reference/pay-terms/) are:
versions with a first date and no last one, appended and never rewritten. The
reasoning is in
[ADR 0030](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0030-the-employment-history.md).

## Reading it

```console
$ curl -H "Cookie: kasl_session=..." http://127.0.0.1:8080/api/v1/users/9dce4dd0-.../employment
{"user_id":"9dce4dd0-...","as_of":"2026-11-30","employed":true,"work_rate":0.5,
 "versions":[
   {"id":7,"effective_from":"2026-09-21","status":"employed","work_rate":0.5,
    "close_account":false,"account_closed_at":null,"note":"moved to half time","state":"current","recorded_at":"2026-09-18T10:12:00Z","recorded_by":{"id":"...","name":"Sam Whitfield"}},
   {"id":3,"effective_from":null,"status":"employed","work_rate":1,
    "close_account":false,"account_closed_at":null,"note":null,"state":"ended","recorded_at":"2026-08-14T09:00:00Z","recorded_by":null}]}
```

| Field | What it is |
| --- | --- |
| `employed`, `work_rate` | whether the person is employed today, and the share they owe today - `0` when they are not |
| `effective_from` | the first date a version applies to; **`null` is from the start** - every date before the first dated version |
| `status` | `employed`, or `not_employed` - they left, or were not taken on yet |
| `work_rate` | the share of a full day; absent when not employed |
| `close_account` | the account is switched off [once the date has come](#a-leaving-recorded-ahead) |
| `account_closed_at` | when the server did that; `null` until it has |
| `state` | `current`, `upcoming`, `ended` or `superseded`, as on [pay terms](/kasl-server/reference/pay-terms/) |
| `recorded_by` | who entered it; `null` where the server wrote it itself |

Versions are listed latest start first, "from the start" last; of two with
one start, the later recorded first.

## Recording a version

```console
$ curl -X POST -H "Cookie: kasl_session=..." -H "Content-Type: application/json" \
    -d '{"effective_from":"2026-09-21","work_rate":0.5,"note":"moved to half time"}' \
    http://127.0.0.1:8080/api/v1/users/9dce4dd0-.../employment
```

Administrators only. Answers `201` with the whole history, because one version
can change another's state: a version with the same start as an earlier one
**corrects** it, and the earlier one becomes `superseded` - kept, so the
history says what was entered by mistake and when it was put right.

| Field | |
| --- | --- |
| `effective_from` | a date, or `null` for "from the start". **Required either way**: a forgotten date must not be read as reaching back over everything |
| `work_rate` | the share of a full day, `0` to `2`, at most three decimal places - half time is `0.5`, and stays half when the installation's day changes. `0` is somebody on the books who owes no hours |
| `employed` | `false` records that the person is not employed from the date; `work_rate` is then left out. Defaults to `true` |
| `close_account` | with `"employed": false`: whether [the account is switched off](#a-leaving-recorded-ahead) once the date has come. Left out, it is when the date is after today |
| `note` | why, up to 500 characters; read by the person too |

A share with `"employed": false`, neither a share nor `"employed": false`, a
`close_account` for somebody who stays, a fourth decimal place, or a field the server does not know are each refused with
a `400` or `422`, and nothing is written.

## What a date owes

| The history says, for the date | The share |
| --- | --- |
| a version is in force, with a share | that share |
| a version is in force, not employed | `0` - the date owes nothing |
| nothing - no version starts on or before it, and none is from the start | `1`, a full day, as every date did before the history existed |

The last row is deliberate. An account's days routinely begin before anybody
records anything about the person - a year [imported from kasl](/kasl-server/guides/importing-history/),
days an agent sends after the fact - and a hire nobody told the server of is no
reason for them to owe nothing: read that way, every hour of them would be
priced as overtime past a norm of zero.

So the common cases are each one version:

| To say | Record |
| --- | --- |
| she has always been half time | `{"effective_from": null, "work_rate": 0.5}` |
| half time from the 21st of September | `{"effective_from": "2026-09-21", "work_rate": 0.5}` - the dates before it keep what they owed |
| he left on the 20th of November | `{"effective_from": "2026-11-20", "employed": false}` |
| she came back in March at 0.8 | `{"effective_from": "2027-03-01", "work_rate": 0.8}` |

and a hire is two: not employed from the start, then employed from the day:

```json
{"effective_from": null, "employed": false, "note": "not taken on yet"}
{"effective_from": "2026-09-16", "work_rate": 1, "note": "hired"}
```

## Deactivating an account

Whether an account may sign in and send days is a switch, `active`, on
[the account](/kasl-server/guides/managing-the-team/). It is how people leave,
so throwing it writes the history too:

- **Deactivating** somebody employed today records `not_employed` from today,
  with the note "Account deactivated" - their norm stops on the day they went.
- **Reactivating** somebody not employed today records `employed` from today at
  the last share they had, with the note "Account reactivated".
- **Nothing**, when the history already says it: record the real leaving date
  first, then deactivate, and the date you recorded stands.

Versions starting after today are left as they are. The account and the
employment are different facts: a recovery command that lets an administrator
back in touches only the account.

### A leaving recorded ahead

Notice is given weeks before the last day, and the server carries it out:

```json
{"effective_from": "2026-11-20", "employed": false, "note": "Left"}
```

recorded on the 6th, switches the account off on the 20th. Sessions end, and
agents and read tokens are refused, as when an administrator throws the switch.
[The audit log](/kasl-server/reference/the-audit-log/) records `user.left` with no actor - the version it names
says who decided it.

- **At noon UTC on the day**, when the date has begun in every time zone. By then the day
  before is over everywhere, so nobody is locked out of the evening of their
  last day with its hours still to be sent. Hours sent later than that are
  refused. For an account that has to stop at a given minute, deactivate it.
- **A leaving taken back closes nothing.** Record the share they go on with from
  the same date, and the leaving is `superseded`; a new leaving with a later
  date takes its place.
- **Once.** Somebody let back in afterwards stays in.
- **Not at all**, with `"close_account": false`: they left, and keep their account to
  read their last pay. A leaving dated today or earlier leaves the account
  alone too, unless `"close_account": true` is said.
- **Never the only administrator.** Recording it is refused with a `409` until
  somebody else is one.

The reasoning is in
[ADR 0038](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0038-a-leaving-recorded-ahead-is-carried-out.md).
Leavings recorded before 0.39 close nothing; record one again, with the same
date, to have it carried out.

## Who reads it

| Who | What |
| --- | --- |
| the person | their own, at `GET /api/v1/me/employment` |
| administrators | anybody's; and they record versions |
| the manager of a department | the people whose days they see - the share is what their norm is made of |

Recording a version is `employment.recorded` in
[the audit log](/kasl-server/reference/the-audit-log/), with the version, its
start, the share and what it corrects. The share is not money, so the log
carries it.
