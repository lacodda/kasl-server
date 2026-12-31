---
title: Managing the team
description: Once an administrator exists, people, departments and agent tokens are managed over the API.
---

Once an administrator exists, people and agent tokens are managed over the API
rather than through the host's environment.

```console
$ curl -X POST http://127.0.0.1:8080/api/v1/users -H "Cookie: kasl_session=..."     -H "Content-Type: application/json"     -d '{"email":"ivan@example.com","display_name":"Ivan","password":"..."}'
{"id":"9b5c1fd8-cf3d-433e-bb9e-0c2bf1c1cfac"}

$ curl -X POST http://127.0.0.1:8080/api/v1/users/9b5c1fd8-.../agents     -H "Cookie: kasl_session=..." -H "Content-Type: application/json"     -d '{"name":"ivan-laptop"}'
{"id":"b749b090-db08-464d-b48d-4fe15f7acc43","name":"ivan-laptop",
 "token":"kasl_<64 hex chars>",
 "notice":"this token is shown once; the server keeps only its hash"}

$ curl -X DELETE http://127.0.0.1:8080/api/v1/agents/b749b090-... -H "Cookie: kasl_session=..."
# 204; the same token now gets 401 from the ingest routes
```

| Route | Who |
| --- | --- |
| `GET /users`, `GET /users/{id}/agents` | admin (everyone), manager (their departments) |
| `GET /departments` | admin, manager |
| `POST /departments`, `PATCH`/`DELETE /departments/{id}` | admin |
| `PUT /users/{id}/department` | admin |
| `POST /users`, `PATCH /users/{id}` | admin |
| `POST /users/{id}/agents`, `DELETE /agents/{id}` | admin |
| `GET /users/{id}/employment` | admin (everyone), manager (their departments) |
| `POST /users/{id}/employment` | admin |
| `GET /me/employment` | anyone signed in, for their own share of a full day |
| `PUT /users/{id}/finance` | [finance](/kasl-server/reference/access-to-pay/) holders; an admin only while nobody active holds it |
| `GET /finance/people` | [finance](/kasl-server/reference/access-to-pay/) holders |
| `GET`/`POST /users/{id}/pay-terms` | [finance](/kasl-server/reference/access-to-pay/) holders |
| `GET /me/pay-terms` | anyone signed in, for their own terms |
| `GET`/`POST /users/{id}/piece-rates`, `GET`/`POST /users/{id}/piece-work` | [finance](/kasl-server/reference/access-to-pay/) holders |
| `GET /me/piece-rates`, `GET /me/piece-work` | anyone signed in, for their own piecework |
| `GET`/`POST /users/{id}/adjustments` | [finance](/kasl-server/reference/access-to-pay/) holders |
| `GET /me/adjustments` | anyone signed in, for their own bonuses and deductions |
| `GET`/`PUT /pay-periods/schedule`, `GET /pay-periods`, `POST /pay-periods/close`, `GET /pay-periods/{id}`, `POST /pay-periods/{id}/reopen` | [finance](/kasl-server/reference/access-to-pay/) holders |
| `GET /users/{id}/accruals` | [finance](/kasl-server/reference/access-to-pay/) holders |
| `GET /me/accruals` | anyone signed in, for what their own hours earned |
| `POST /auth/password` | anyone signed in, for their own password |
| `GET /audit` | admin |

**A manager reads their departments and changes nothing.** A department names its
manager, and a person belongs to one:

```console
$ curl -X POST http://127.0.0.1:8080/api/v1/departments -H "Cookie: kasl_session=..."     -H "Content-Type: application/json"     -d '{"name":"Engineering","manager_id":"d7c9ef3a-..."}'
{"id":"997c3947-4028-45e6-9c1c-9cd334b10c5d"}

$ curl -X PUT http://127.0.0.1:8080/api/v1/users/<id>/department -H "Cookie: kasl_session=..."     -H "Content-Type: application/json" -d '{"department_id":"997c3947-..."}'
# 204; `{"department_id":null}` takes them out again without deleting anything
```

The manager of Engineering sees the people in Engineering, plus themselves — a
manager who runs nothing yet would otherwise get an empty page and think the
product was broken. An administrator sees everyone.

**Someone with no department is visible to the administrator alone.** Showing
the unfiled to every manager, so nobody gets lost, fails in the direction nobody
observes: forget to file a person and they are exposed company-wide, silently.
Missing from a list is reported the same afternoon.

Deleting a department leaves its people unfiled rather than deleting them, and
an employee cannot be made to run one — they could not see it, so it would
silently have no working head. Issuing an agent token stays with the
administrator: it is the authority to write someone's history.

**An administrator sets an initial password and hands it over; the person
changes it** with `POST /auth/password`, which requires the current one. The
server has no mail channel, so there is nothing to send an invite link to that
would not be handed over the same way a password is.

Some things follow from a change rather than being asked for separately:

- Deactivating someone, or resetting their password, deletes their sessions.
- Deactivating someone records that they left today, so their norm stops on
  the day they went; reactivating them records their return at the share they
  had. When the real leaving date was another day, record it in their
  [employment](/kasl-server/reference/employment/) first - the switch then
  leaves it as it is.
- Somebody whose leaving is recorded ahead is switched off
  [on that day](/kasl-server/reference/employment/#a-leaving-recorded-ahead),
  without anybody remembering to.
- Changing your own password ends every *other* session and keeps the one you
  are using.
- The last administrator cannot be demoted or deactivated — the only way back
  from that is the `admin` subcommand on the host.
- A user is never deleted, only deactivated: their days have to keep an owner.

Agent tokens are shown once and stored as a SHA-256. The reasoning is in
[ADR 0008](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0008-roles-and-agent-tokens.md)
and [ADR 0009](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0009-departments-and-visibility.md).

**Money is not the administrator's.** Everybody's pay is read and written by
the people holding the [finance privilege](/kasl-server/reference/access-to-pay/),
whatever their role: a bookkeeper can hold it as an employee, and an
administrator holds it only when it was given to them. On a new installation
nobody holds it, and an administrator gives it - to the person who keeps the
pay, or to themselves:

```console
$ curl -X PUT http://127.0.0.1:8080/api/v1/users/4e0c2a1b-.../finance -H "Cookie: kasl_session=..."     -H "Content-Type: application/json" -d '{"finance": true}'
```

From then on the holders hand it on; an administrator gives it again only when
nobody active holds it. Upgrading from 0.35, every active administrator keeps
it until a holder withdraws it.

**How someone is paid** is recorded by a holder of the privilege, as a history
rather than a field: a raise is a new version starting on its own date, and the
old rate keeps the dates before it.

```console
$ curl -X POST http://127.0.0.1:8080/api/v1/users/9b5c1fd8-.../pay-terms -H "Cookie: kasl_session=..."     -H "Content-Type: application/json"     -d '{"effective_from":"2026-11-01","basis":"monthly","rate":"4200","currency":"EUR","note":"hired"}'
```

The person reads their own terms; a department's manager does not read
anyone's, and neither does an administrator without the privilege.
See [pay terms](/kasl-server/reference/pay-terms/), [piecework](/kasl-server/reference/piecework/)
for a fee per unit of work on top of the basis, and
[bonuses and deductions](/kasl-server/reference/bonuses-and-deductions/) for
money given or taken by hand, each with its reason.

**Closing a pay period** freezes what everybody earned in it. Set the schedule
once - `PUT /api/v1/pay-periods/schedule` with `{"kind":"month","from":"2026-11-01"}`
- and close each period after it ends; from then on its money does not move,
whatever arrives late, and a back-dated rate or bonus is refused. See
[pay periods](/kasl-server/reference/pay-periods/).

**How much of a full day someone owes** is their
[employment](/kasl-server/reference/employment/), a history too: half time from
a date leaves the weeks before it as they were.

```console
$ curl -X POST http://127.0.0.1:8080/api/v1/users/9b5c1fd8-.../employment -H "Cookie: kasl_session=..."     -H "Content-Type: application/json"     -d '{"effective_from":"2026-12-01","work_rate":0.5,"note":"moved to half time"}'
```
