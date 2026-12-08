# 0033. The finance privilege

Date: 2026-12-08

Status: Accepted

## Context

Since ADR 0027 every route of somebody else's money - pay terms, accruals,
piece rates and piecework, bonuses and deductions, pay periods - asked for an
administrator, with a promise written beside each check: a separate privilege
for the money would come before any screen that shows it. ADR 0027 also kept
amounts out of the audit log on the strength of that promise: the log is read
by administrators, and "who may read the log and who may read the money are
not promised to stay the same people".

Running an installation and reading everybody's pay are different duties. In
most companies the person who issues agent tokens is not the one who should
know what each colleague earns, and the person who keeps the payroll - often
an outside bookkeeper - should not be able to manage accounts or read anyone's
days. Before the screens of the money arrive (v0.37 and v0.38), who sees it
has to be settled.

Five questions stood before the code.

**A role or a privilege.** A fourth value of `user_role`, or something beside
the role.

**How far it reaches.** The whole installation, or the people a holder may
already see.

**Whether an administrator holds it by being one.**

**Who gives it.** And what happens when nobody holds it.

**What an upgrade does** to an installation where administrators have been
reading the money for five versions.

## Decision

**A privilege beside the role: `users.finance`.** A role answers whose days a
person sees; this answers whether they see everybody's money, and the two
combine freely. A bookkeeper holds it as an employee - no department, no days,
no accounts. A department's manager who also keeps the payroll holds it and
keeps the department. A fourth role would force a choice between the two, and
a set of privileges with one member would be a table for a flag. Who gave it
and when is the audit log's to say (ADR 0010), not a second history beside it.

**It reaches the whole installation.** A pay period closes for everybody at
once (ADR 0032), and a privilege narrower than that could not close one. A
manager holding it reads the pay of people outside their departments - and
still not their days: the privilege widens the money and nothing else.

**No role implies it, the administrator's included.** Every route of somebody
else's money and every pay period route asks `require_finance`, which reads
the flag and never the role. An administrator without it gets the `403` an
employee gets, while the audit log they still read tells them who read
whose pay - never what it said.

**Its holders give it, and an administrator only when nobody active holds it.**
`PUT /api/v1/users/{id}/finance` with `{"finance": bool}`. A holder gives it
and withdraws it, from anybody, themselves included. An administrator may
change it only while no active account holds it: the first setup of an
installation, and the day its last holder left. Were it the administrator's to
give at any time, the administrator would be the one person who can read the
money whenever they choose, and the separation would rest on the log alone.
Were it only the holders', an installation whose bookkeeper left without
handing over would need a command on the host to reach its own payroll. The
rule keeps both: while anybody holds it the administrator cannot elbow in,
and the money always has a way back through the same route.

**The last active holder keeps it; a leaver is never kept.** Withdrawing it
from the only active holder is `409` - handing over comes first. Deactivating
that holder is not refused: access ends the day somebody leaves (ADR 0007),
and the recovery rule is what follows. It is not given to a deactivated
account. The holders are locked for the length of a change, so two holders
withdrawing each other at once cannot both pass the last-holder rule.

**Read with the session, like the role.** A withdrawal takes effect on the
holder's next request.

**Every employee sees who holds it, by name.** The privacy manifest's lines on
money said "readable by you and by administrators"; they now say "by the
people given access to pay, each named here", and `pay_visible_to` names every
active holder, with the role beside a name when there is one ("Sam Whitfield,
an administrator"). "People given access" is a promise only a list keeps. The
same list is on the agent's copy of the manifest, which kasl prints.

**The upgrade changes nobody's access, and says so.** The migration gives the
privilege to every active administrator - whoever could read the money before
reads it after - and writes `finance.granted` with no actor for each, the way
the server's own acts are recorded. From there a holder hands it to whoever
keeps the pay and withdraws it from the administrators who do not.

**A holder's list of people is the money's, not the days'.**
`GET /api/v1/finance/people` lists everybody, the deactivated included - a
leaver is paid for their last month - with their department and whether they
hold the privilege, and nothing of their days. `GET /users` carries agents and
last-seen times, which belong to whoever sees the days.

## Consequences

- An administrator who keeps the payroll themselves holds the privilege
  explicitly, and the log shows since when.
- A backup taken before 0.36 restores with nobody holding it, and an
  administrator gives it as on a new installation. Restoring such a backup
  used to fail outright: its people carry no `finance` key, and
  `json_populate_record` read the absence as `NULL`. A restore now names only
  the columns a row carries, so every column a backup predates takes its
  default - the same rule the settings row already followed.
- The demo's pay is kept by a bookkeeper who is an employee by role, and its
  administrator does not hold it.
- A department-scoped privilege - a manager reading their departments' pay and
  nobody else's - is not built. The payroll metrics planned by department
  (v0.44) read with the whole installation's privilege; a narrower one is a
  scope this flag can grow into if a team asks for it.
- A read token reading money (v0.46) will be held by holders of this
  privilege, as the `hours` scope is held by the roles that read the days.
