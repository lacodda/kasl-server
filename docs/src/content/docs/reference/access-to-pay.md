---
title: Access to pay
description: The finance privilege - who reads and writes everybody's pay, PUT /api/v1/users/{id}/finance and GET /api/v1/finance/people. No role gives it, the administrator's included.
---

Everybody's money - [pay terms](/kasl-server/reference/pay-terms/),
[accruals](/kasl-server/reference/accruals/),
[piecework](/kasl-server/reference/piecework/),
[bonuses and deductions](/kasl-server/reference/bonuses-and-deductions/) and
[pay periods](/kasl-server/reference/pay-periods/), one person at a time or
[the team at once](/kasl-server/reference/the-teams-pay/) - is read and written by the
people holding the **finance privilege**, and by nobody else. Each person still
reads their own under `/me`.

The privilege sits beside the role, not inside it:

| Who | Their money | Everybody's money |
| --- | --- | --- |
| an employee | reads it | with the privilege |
| a department's manager | reads it | with the privilege - and then the whole installation's, not only their departments' |
| an administrator | reads it | with the privilege; running the installation does not give it |

A bookkeeper can hold it as an employee, with no department and no access to
anybody's days. An administrator who issues agent tokens and manages accounts
need not see what anybody earns. The reasoning is in
[ADR 0033](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0033-the-finance-privilege.md).

It reaches the whole installation because a [pay period](/kasl-server/reference/pay-periods/)
closes for everybody at once. It gives nothing but the money: a holder with
the role of employee still gets `403` on the team's days, the list of people
under `/users`, and the audit log.

## Giving it and taking it back

```console
$ curl -X PUT -H "Cookie: kasl_session=..." -H "Content-Type: application/json" \
    -d '{"finance": true}' \
    http://127.0.0.1:8080/api/v1/users/9dce4dd0-.../finance
```

Answers `204`, whether or not anything changed. Three rules decide who may:

- **Those who hold it give it**, and withdraw it - from anybody, themselves
  included.
- **An administrator gives it only when nobody active holds it.** That is the
  first setup of an installation, and the day its last holder left: the money
  always has a way back to somebody through this route, without a command on
  the host. While anybody active holds it, an administrator gets `403` with
  `access to pay is given by the people who hold it`.
- **The last active holder keeps it.** Withdrawing it is `409`; give it to
  somebody else first. Deactivating them is never refused - access ends the
  day somebody leaves - and the rule above is what follows.

It is not given to a deactivated account (`409`). A withdrawal takes effect on
the holder's next request; nobody has to sign in again.

Every change is in [the audit log](/kasl-server/reference/the-audit-log/):
`finance.granted` and `finance.withdrawn`, with the person it was given to or
taken from and `details.recovery` set when an administrator gave it because
nobody held it. Asking for what already stands records nothing.

## The people a holder works from

```console
$ curl -H "Cookie: kasl_session=..." http://127.0.0.1:8080/api/v1/finance/people
[{"id":"9dce4dd0-...","email":"ana.lindqvist@example.com","display_name":"Ana Lindqvist",
  "role":"employee","active":true,"finance":true,"department":null}, ...]
```

Everybody in the installation, deactivated people included - a leaver is
still paid for their last month - with their department and whether they hold
the privilege. Nothing of their days: no agents, no last-seen time. Holders
only.

## Who can see who holds it

Everybody. [What the server stores about
you](/kasl-server/concepts/what-the-server-stores-about-you/) names every active
holder in `pay_visible_to`, with their role beside the name, on the web page
and on the agent's copy that kasl prints. `GET /api/v1/auth/me` answers
`finance` for the person signed in, and the administrators' list of people
under `/users` has a `finance` column. Beside `finance`, `may_give_finance`
says whether the rules above let them give it right now.

**Everybody is told when the list changes**: every active person gets a
[notification](/kasl-server/reference/what-you-are-told/) that somebody can now
read their pay, or no longer can, with everybody who can after the change. It
does not matter how the list came to change - given or withdrawn here, a
holder's account deactivated or brought back.

## Upgrading to 0.36

The upgrade gives the privilege to every **active administrator**: whoever
could read the money before reads it after. Each of those grants is in the
audit log as `finance.granted` with no actor - the server did it, as it does
when it provisions from the environment. From there a holder can hand it to
the person who keeps the pay and withdraw it from the administrators who do
not.

A backup taken before 0.36 restores with nobody holding it; an administrator
then gives it, as on a new installation.
