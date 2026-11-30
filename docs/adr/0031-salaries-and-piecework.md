# 0031. Salaries and piecework

Date: 2026-11-30

Status: Accepted

## Context

ADR 0028 priced the hourly and daily bases and left two things for this
version: salaries, answered until now as `salaried` and never priced, and
piecework, the first layer over a basis (ADR 0027). The research behind the
finance module set the position: a salary is prorated by the norm that has come
due - a month worked in full is the salary whatever its number of working days
- and leave and illness are not accrued by the tracker, because the law prices
them otherwise. Salaries could not be prorated by the norm before the norm had
a history (ADR 0030): a share changed back-dated would have moved last month's
money.

Five questions stood before the code.

**A month or a date.** A salary is agreed per month, and a month is the obvious
unit to price it in. Every other accrual is priced a date at a time, and the
pay periods of the next version - a week, two, half a month, a month - cut a
ribbon of dates.

**What a date covers.** Twenty minutes of a working day is not the day, and
eleven hours are not more of the month than eight.

**How the month adds up.** A salary of 5000 over twenty-one working days is
238.0952... a day. Rounded date by date, the month comes to 5000.10.

**What a unit of piecework is.** kasl has no such thing: a task carries a name,
a comment and a percentage. Its tags never reach the server - the agent's
upload does not carry them.

**How a mistake in the units is undone.** Units are entered as work is
delivered, and entered wrong as often as anything typed.

## Decision

**A salary is priced date by date, like the other bases.** Each date earns the
share of its month that its covered norm is: the seconds of the date's norm
worked, at most the norm, over the norm of its calendar month - at the share of
a full day the person owed on that date. A month worked in full is the whole
salary whether it has twenty working days or twenty-three; a person taken on
on the 16th, or gone from it, earns the part they were there for; a day of
leave owes nothing and earns nothing, which is the tracker saying it accrues no
holiday pay. A short day earns less of the month and a long one no more of it:
the hours past the norm are overtime's to pay, at the salary's hourly
equivalent (the salary over the month's hours of norm), with an overtime hour
inside the norm earning only what its multiplier adds - the day rate's rule,
because a salary is a day rate whose day is worth a share of a month.

**The month is rounded as a running total.** A date earns the month so far
rounded, less the month before it rounded; the running total is kept per month
and per version, so a raise in the middle of a month rounds each part on its
own. The dates of a month worked in full add up to exactly the salary, and the
dates of any range add up to the range. The price is that a salary line can
differ from its own product - seconds over the month's seconds times the
salary - by one minor unit, which the line's documentation says. A date earns
the same whichever range asks, because the handler reads every range from the
first of its month, as it reads whole weeks for the weekly threshold.

**Piecework is a layer of two histories.** Piece rates: what one unit of a kind
- "page", "illustration" - pays a person, version by version, under the rule
every history here follows. Piece work: units done on a date, entered by an
administrator, optionally under one of the person's kasl tasks. An entry is
priced on its own - its quantity times the rate in force for its unit on its
date, rounded once - and an entry dated before any rate of its kind is
`no_rate`, not zero.

**Units are entered, and tied to the tracker by the task.** A completed task as
a unit, priced by its tag, was the other option; it needs tags the agent does
not send, and treats a two-hour task and a two-week one as the same unit. The
administrator enters how many, and names the task chain the work was done
under. The entry keeps the chain's number and not its name: the name is read
from the task whenever it is shown, so a privacy level that stops keeping tasks
takes the names away from the piecework as well, rather than leaving copies
behind (ADR 0011).

**An entry is history too.** A mistake is corrected by a later entry naming the
one it corrects and taking its place; a correction to a quantity of nothing
withdraws it. An entry is corrected once - a second correction corrects the
first - so a chain never forks into two answers. The database refuses an
update or a direct delete, as it does for every history here.

**Guards against what nobody meant.** A unit must be one the person has a rate
for on some date - a unit nobody ever priced is a typo. A task must be one of
the person's own. A quantity carries at most four decimal places; a fifth is
refused rather than rounded by the column.

**The answer keeps the basis and the layer apart.** The accruals answer the days
as before and the pieces beside them; each currency's total adds both and says
what the pieces came to. `salaried` is gone: a salaried date is `accrued`.

**The same readers as the money.** The person reads their own rates and work; an
administrator anybody's, recorded as `piece_rates.viewed` and
`piece_work.viewed`; a department's manager nothing. Recording is
`piece_rate.recorded` and `piece_work.recorded`, naming the unit, the date and
the entry corrected - never the rate or the quantity, which with each other
are the money.

## Consequences

- Every basis is priced, and a pay period can be cut from any range of dates.
- Reading a range reads from the first of its month, up to a month of days
  more than before. Bounded, and the price of a salary that adds up.
- A salary line is checked against the month so far rather than alone; the
  test that holds every line to its own product allows it the one minor unit.
- Overtime of a salary arrives with salaries, at the hourly equivalent of the
  month; an installation whose law prices it otherwise needs a rule, not a
  setting.
- Units are as honest as whoever enters them. A unit counted by the agent -
  from tags, once kasl sends them - would be the tracker's word rather than an
  administrator's; it is a later decision, and these entries are where it
  would land.
