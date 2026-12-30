# 0037. A person's own earnings

Date: 2026-12-30

Status: Accepted

## Context

A person has been able to read their own accruals since 0.32: every day, every
line, every total. That answers "how was Friday priced". It does not answer the
question people open a payslip with - what does this month come to - nor the one
no payslip can answer, what it will come to by the end.

They have also asked for the money to reach somewhere else: a home ledger that
proposes the salary as an entry, instead of having it typed in. The BI API
(ADR 0025) lets a tool read the team's hours; there is no way to let one read a
single person's pay.

Four questions stood before the code.

**What a forecast assumes** about days nobody has worked yet.

**What a person takes home**, on a server that knows no taxes.

**Who can read that number.**

**Which credential lets a tool read one person's pay**, and who may hold it.

## Decision

**A month, told as so many hours at such a rate.** `GET /api/v1/me/earnings`
answers the accruals added up the way somebody checks them by hand: the hours
at each rate, the overtime at each multiplier, the pieces by unit, and every
bonus and deduction with its reason. It is computed by the accruals' own code
from the accruals' own lines, so it cannot come to another figure. It also says
whether the whole month is closed, because until it is the figure can move.

**The forecast works the days left at the pace of the last four weeks.** Pace is
hours worked over hours owed. The days still owed are filled in at that pace and
priced by the code that prices a finished day, so overtime, a salary's share and
a raise next week all come out as they will. Four whole weeks, so that no
weekday counts more than another; leave owes nothing and so changes nothing; a
day owed with nothing recorded lowers it, since that is what happened. Under
five days owed there is no pace, and the norm stands in for it - and the answer
says which it was.

The month's own days were the other candidate. They make a forecast that swings
on the 3rd and barely moves on the 28th, which is the opposite of when it is
wanted.

Bonuses, deductions and pieces are those recorded. Nobody can foresee a bonus,
and extrapolating six illustrations into twenty would be a promise somebody
else has to keep. A person with no terms in force on the days left has no
forecast rather than a forecast of nothing.

**Take-home is a number the person gives.** `PUT /api/v1/me/take-home` keeps one
percent, and the answers multiply by it. The module is not bookkeeping
(ADR 0028): the real figure depends on where somebody lives, how much they
earned since January and what they have deducted, and a server that worked it out
would be wrong with authority. A share read off last month's payslip is right
enough to plan by and obviously a guess.

**It is theirs alone.** No other route answers it, the finance privilege's
included, it is not in the audit log, and the privacy manifest says both. What
share of a salary reaches somebody says things about their life - maintenance, a
loan, a second job - that whoever keeps the pay has not been told.

**A read token of scope `earnings`, held by anybody, for themselves.** It reads
`GET /api/bi/v1/earnings` and nothing else, and that dataset has no way to name
a person: it answers about the token's owner. So unlike `hours` it asks for no
role, and a holder of the finance privilege gets their own pay from it, not the
team's. `hours` does not read money and `earnings` does not read days; the
`payroll` scope ADR 0025 foresees for a team's money stays a third thing.

**One row per date and currency.** The rows add up: a pay period, a month or a
year is the sum of its dates, so a tool groups them as it likes and the server
does not guess which. Each carries the pay period that closed it, when one has,
because a ledger should enter what is final and only propose the rest. The
dataset is under the BI API's promise: within `v1` its columns only grow.

An agent's token does not read it. It sits in a file on a work machine, was
issued to write hours, and is often issued by somebody else.

## Consequences

- Every total gains `basis_amount` and `overtime_amount`, so that a sum can be
  told apart into its parts wherever one is shown. They are read from the lines
  a close froze, so periods closed before 0.38 have them too.
- Employees reach `/api/v1/read-tokens`, which only managers and administrators
  could. They list and revoke their own tokens, and may issue only the scope
  their role holds.
- A forecast is not stored, not audited and not shown to anybody else.
- A currency's rate for a day to come is the newest known today.
- The forecast is of the calendar month, whatever the pay period: a schedule of
  half-months still has people planning by the month.
