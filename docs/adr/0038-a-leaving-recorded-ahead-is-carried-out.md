# 0038. A leaving recorded ahead is carried out on its day

Date: 2026-12-31

Status: Accepted

## Context

ADR 0030 kept two facts apart: whether somebody owes hours on a date is
history, and whether their account may sign in and send days is a switch,
`users.active`. Throwing the switch writes the history. The other way round
nothing happened, and the consequences named it: a leaving recorded two weeks
ahead stopped the norm on its day and left the account on until an
administrator remembered.

Notice is how most people leave, and the day it runs out is the one day nobody
is thinking about it. What stays on is the dangerous half: a session in a
browser at home, and an agent on a laptop that may be somebody else's by then.

Four questions.

**Which leavings.** ADR 0030 also names the person who left and keeps their
account for a while, to read their last pay. A rule that closed every account
whose person is not employed would undo that every few minutes, and undo a
recovery command that let an administrator back in.

**When the day has come.** The server knows no time zone per person
(ADR 0003), and answers "today" by the database's clock. A leaving from the
20th closed at the server's midnight locks somebody in Lisbon out of a server in
Tokyo in the afternoon of the 19th: their last day is refused, because the
account that would send it is off.

**What if it was taken back.** People stay a week longer, or stay.

**What if the server was down.**

## Decision

**The version says whether it closes the account**: `close_account`. Left out, a
leaving whose date is after today closes it, and one recorded today or after
the fact does not - by then the account is whatever the administrator made it.
Said outright, it is what was said. It is on the version so that the history
shows what will happen before it does.

**A pass throws the switch**, every five minutes, for the version that is **in
force** and asks for it. Not for a version whose date has arrived: a leaving
corrected or moved is no longer in force on its old date, and a server that was
down for a week reads what is true when it comes back. Which version is in
force is `history::in_force`, as everywhere.

**It waits until the date has begun everywhere** - noon UTC on the day. By then
the day before is over in every time zone, and the hours of the last day have
been sent. An account outlives its person by some hours of the first day they
are gone; one that has to go at a given minute is what the switch is for.

**Once.** What was carried out is kept in `account_closures`, beside the
history because a version is never rewritten. An account let back in stays in.
An account already off when its day comes counts as carried out.

**It does what the switch does**: sessions end, agents and read tokens are
refused, and when the person held the finance privilege everybody is told that
one reader of their pay is gone (ADR 0034). Agents are not revoked, as the
switch does not revoke them: somebody who returns goes on with the same laptop.
It is `user.left` in the audit log, with no actor; the version it names says
who decided it.

**The only administrator is not locked out.** Recording such a leaving is
refused with `409`, while somebody is there to read why. If they became the only
one since, the pass leaves the account on, says so in the server's log, and
carries the leaving out once there is another.

**Leavings already recorded at the upgrade close nothing.** Whoever recorded
them was told to throw the switch by hand. Recording one again hands it to the
server.

## Consequences

- The account closes without anybody; and on the day it does, not when somebody
  remembers.
- Hours still in the agent's queue at noon UTC on the day after the last one -
  a laptop that was offline all evening - are refused like any deactivated
  person's. Switching the account on for a minute lets them in, and records a
  return that a version from the same date takes back.
- A hire is not the mirror of this. An account for somebody who has not started
  is created when somebody creates it, with a password to hand over: there is
  nothing for a pass to do.
