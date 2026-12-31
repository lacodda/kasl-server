# 0040. A day can be taken back

Date: 2026-12-31

Status: Accepted

## Context

An upload replaces the day it names (ADR 0004), and an authoritative task list
removes the tasks it leaves out (ADR 0005). Between them an agent can say
anything about a date but one thing: that there was no day.

It did not need to while a day meant somebody at a keyboard. Since kasl records
leave ahead, it does. A day off entered by mistake and taken back has nothing to
be corrected to: what arrives is a day of `work` that starts and ends at the
same noon, and the person reads as having come in and done nothing on a date
they were never away from.

## Decision

**`DELETE /api/v1/days/{date}`, with the agent's token.** The agent is the
source of truth about its own days, and that includes having none. It answers
`200` with `removed` true or false: a retry after a lost answer finds the day
gone, which is what it asked for, and is not an error.

**Any day, not only leave.** A token can already overwrite each of its owner's
days with an empty one, so a rule that let it remove some and not others would
protect nothing and be one more thing for kasl to know. A route rather than a
field in the upload, because a batch from an agent that means "remove" must not
be read as an empty day by a server that does not know the field: an older
server answers this route with `404`.

**The day goes with its pauses and that date's tasks.** What other people said about the date is
theirs, and stays: a report reads as one whose day changed, a manager's note
stands until its author withdraws it, and a closed pay period keeps the figures
it froze (ADR 0032).

**It is on the audit log**, `day.removed`, which no upload is. A corrected day is
there to be looked at; a removed one is not, and somebody who saw it yesterday
will ask.

**Leave is not announced.** `day.closed` is for a day somebody worked: a day off
with no length is left out of it, so a fortnight's leave recorded on a Monday
is not ten messages about days that have not come.

## Consequences

- kasl can take back leave without leaving a trace on the person's norm.
- The calendar the norm is counted from is readable with an agent's token too,
  `GET /api/v1/agent/calendar`, so the two programs count one holiday without
  anybody carrying a file between them.
