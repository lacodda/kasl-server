---
title: How a day gets here
description: What happens to a day between kasl on somebody's machine and the hours on a manager's screen.
sidebar:
  order: 2
---

kasl keeps a person's days in a file on their own machine. That file stays the
original; the server holds a copy, and everything it shows is worked out from
the copy when it is asked.

1. **`kasl server push` sends the day** whole: when it began and ended, its
   pauses, its tasks, and the date it belongs to. The person runs it, or their
   scheduler does; kasl sends no day unasked. The date is the agent's to
   say - near midnight, or in another time zone, the server would guess wrong.
2. **What cannot be sent waits.** A day that found no server goes into kasl's
   queue and travels with the next one. In a backlog
   [each day is answered for on its own](/kasl-server/reference/api/), so one
   that can never be accepted does not hold up the rest.
3. **The server drops what the privacy level leaves out**, before anything is
   written, and [says in its answer what it dropped](/kasl-server/concepts/what-the-server-stores-about-you/).
4. **The last upload wins.** The same day sent again replaces what was there. A
   correction made in kasl lands with the next upload, and a retry after a lost
   connection changes nothing. A day that was not one is
   [taken back](/kasl-server/reference/api/).
5. **Everything else is arithmetic.** Hours against
   [the calendar and the norm](/kasl-server/reference/the-calendar-and-the-norm/),
   signals, the timesheet, [what the hours earned](/kasl-server/reference/accruals/):
   none of it is stored, so a corrected day corrects all of it, back to the
   first screen that ever showed it.

Three things are kept as they stood, because a promise was made about them:

- **A report** keeps the figures it was made with. A day changed after it was
  approved says so, instead of
  [staying approved in silence](/kasl-server/reference/reports-and-approval/).
- **A closed pay period** keeps its money. What has been paid does not move, and
  the screen shows
  [what the same dates would come to now](/kasl-server/reference/pay-periods/)
  beside it.
- **The audit log** keeps what was done.

**Two things are not days.** The [pulse](/kasl-server/reference/who-is-working-now/)
says what is happening this minute; the server keeps the latest and no history.
[Alerts](/kasl-server/reference/what-needs-attention/) are raised by the server
itself, every few minutes, from what has and has not arrived.
