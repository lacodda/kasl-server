# 0032. Bonuses, deductions and closing a pay period

Date: 2026-12-04

Status: Accepted

## Context

ADR 0027 to 0031 priced every basis and the first layer over it, and kept one
property throughout: money is derived on every read. A day uploaded late, a
version recorded back-dated, a calendar corrected - each simply changes the
answer, which is right while nobody has been paid. This version brings the
last layer of the first wave, money given or taken by hand, and the moment the
figures stop moving: the close of a pay period. ADR 0028 named it as the place
where "a period's figures become a fact", and ADR 0027 promised that a version
starting inside a closed period would be refused.

Six questions stood before the code.

**How a bonus is written down.** A signed amount, or a kind and an amount.
And what a bonus needs besides the money.

**What a schedule is.** Periods come in four shapes - a week, two weeks, half
a month, a month - and an installation may move from one to another.

**What closing does.** Refuse every write that would move a closed figure, or
write the figures down.

**What is refused once a period is closed.** The money's own histories, the
employment, the agent's days.

**What a close keeps.** The totals, or the parts the totals are made of.

**Whether a close can be undone.**

## Decision

**A bonus or a deduction is a kind and a positive amount, with a reason.**
`adjustments` holds one row per entry: the person, the date it counts on, the
kind (`bonus` or `deduction`), the amount, the currency, and a note that is
required - in the schema too, not only by the API. Money given or taken by hand
with no reason written down is the entry nobody can explain a month later. The
amount is positive and the kind says which way it goes, so the audit log can
name the kind and the currency without the amount (ADR 0027). An amount has at
most the places of its currency's minor unit; a fraction of a cent is refused,
not rounded. An entry is history the way piecework is (ADR 0031): never
rewritten, corrected by a later entry that names it and takes its place, and
withdrawn by a correction to an amount of nothing. In the accruals the entries
are a layer beside the pieces; each currency's total adds the bonuses, takes
away the deductions, and says both - and may go below zero, which is said, not
hidden.

**One schedule for the installation, and not a history.** The kind of period
and the first date of the first one live in `settings`. A close is for the
whole team at once, and a setting per person would be a second schedule
nobody can close. It is not a history because it does not need to be: a closed
period keeps its own dates, so changing the kind reshapes only the periods
still open, from the first date not closed - and open is exactly what may be
reshaped. The first date changes only while nothing is closed; after that it
is where the closed periods begin. A period ends where its kind ends one - a
Sunday, the 15th, the month's last day - and starts where its kind starts one
or at the first open date, whichever is later, so the first period after a
change of kind may be short. Two weeks have no calendar boundary, so they
count from the first open date. Two weeks are in the schedule although the
plan named three kinds: in the research behind the module they are the most
common period in the United States, and they cost one branch.

**Closing writes the figures down.** Refusing every write that could move a
closed figure is not possible: a kasl agent sends a day when it can, and the
ingest contract (ADR 0004) takes it; the calendar is corrected when a
government moves a holiday. A refusal at every door would still leave doors.
So a close stores what each person's money was made of, and from then on
every reader of the money - the person's own accruals and the administrator's
- answers the closed dates from what was stored. A late day lands, and the
closed money does not move: a drift that cannot happen rather than one that is
checked for.

**A close keeps the parts, not the totals.** For everybody with a stored day,
piecework or a bonus or deduction in the period, one document: every date with
its lines, every piece priced, every bonus and deduction - each amount an
exact decimal string, never a float. Any range inside a closed period then
adds up from its own parts exactly as an open range does from derived ones:
the first half of a closed month, the week that straddles a close. Totals
alone would answer only the period as a whole. The document names its format,
and a server that does not know the format refuses it rather than misreading
money. Task names are not in it: a piece keeps its task's number, and the name
is read when shown, as everywhere (ADR 0031).

**The money's histories refuse a date in a closed period; the rest is said.**
A version of the terms or of a piece rate starting on or before the last
closed date, piecework or a bonus dated there, and a correction of an entry
dated there are refused with `409`: they would change money already frozen, or
- for a unit of piecework - count in no period at all. What a closed period
missed is settled by an entry in one still open. The writers take a shared
lock and a close an exclusive one, so nothing slips in between the check and
the freezing. The employment is not refused: it is the norm, not money, and a
leaving date learnt late must still correct the team's hours, the timesheet
and the alerts; the money it would have moved is frozen already. Days are not
refused, for the agent's sake. What they change is said instead: a close shows
beside each person's frozen figures what the same dates come to now, and
whether the two differ.

**Periods close in order, once ended.** Only the next period closes - the one
starting the day after the last close - and only after its last date, by the
server's date. The closed dates are then one stretch, and "closed" is a single
date. A day still open is frozen as open and earns nothing in the period; what
it earns once it ends shows as a change since the close. The request names the
period in full, so a second click or a stale screen cannot close the next one
by accident.

**Only the last close can be reopened, and the history keeps both.** A close
reopened by mistake would otherwise be undone by adjustments forever. Reopening
needs a reason and is recorded; the close and what it froze stay readable as
reopened, and closing the dates again writes a new close beside it. The
database lets a close change exactly once - from in effect to reopened - and
its figures never.

**Who.** Administrators set the schedule, close, reopen, read a close, and
record bonuses and deductions, until the finance privilege exists; each person
reads their own entries with their reasons, and their accruals say which
closed periods they reach into. Recorded: `adjustment.recorded` and
`adjustments.viewed` without an amount, `pay_schedule.changed`,
`pay_period.closed` with the dates and how many people, `pay_period.reopened`
with the reason, and `pay_period.viewed` - reading a close reads everybody's
money.

## Consequences

- The first wave of the finance module is whole: every basis, both layers, and
  a period whose money is a fact. A payslip, an export to bookkeeping and an
  approval of the period all read a close.
- The money is now stored as well as derived. The privacy manifest says so:
  the pay terms and the piecework are "not stored until the pay period is
  closed", and closed pay periods are an entry of their own.
- A backup carries the closes and what they froze. Without them a restore would
  bring back money that moves under periods long since paid.
- Reading a range that reaches into a closed period reads its frozen document
  per person; reading a close derives every person's period again to say what
  changed. Bounded by the team and the period.
- A close reads the days through the pool while it holds the lock, so a day
  that lands between two people's reads is in one and not the other. It then
  shows as a change since the close, which is what any late day is.
- A schedule per group of people, or periods that close out of order, need a
  new decision and a migration, not a setting.
