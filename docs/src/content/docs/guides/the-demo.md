---
title: The demo
description: Seed a fictional team so the dashboards can be seen before an agent is installed on anybody's machine.
---

A fresh server has nothing on it, and an empty dashboard is where most trials
end. `KASL_DEMO=true` fills an empty database with a fictional team — three
departments, twelve people, eight weeks of days — so the dashboards can be seen
before an agent is installed on anybody's machine:

```console
$ KASL_DEMO=true docker compose up -d        # or: KASL_DEMO=true cargo run
$ docker compose logs server
2026-08-29T18:14:37.667958Z  INFO kasl_server: database schema is up to date version=20260830000001
2026-08-29T18:14:39.401685Z  INFO kasl_server: seeded the demo team people=12 departments=3 days=386

  This is a demo: a fictional team, nothing here is real. Sign in as

      manager     priya.raman@example.com          Priya Raman
      employee    tomas.verhoeven@example.com      Tomas Verhoeven
      bookkeeper  ana.lindqvist@example.com        Ana Lindqvist
      admin       sam.whitfield@example.com        Sam Whitfield

  with the password `kasl-demo`. The same password opens every account.

$ curl http://127.0.0.1:8080/health
{"database":"ok","demo":true,"status":"ok","version":"0.20.0"}
```

The login screen offers the same four accounts as buttons, and every screen
carries a banner saying the data is invented.

The days are shaped so that everything the dashboard knows how to show is on
it at once: someone steady, someone working ten-hour days, someone whose hours
shrink week by week, a day open right now, an agent that went silent a week
ago, one that never reported, and an administrator with no agent at all. The
history ends yesterday whenever you start it, and two demos started on the same
day show the same numbers, so a screenshot can be reproduced.

The [live status](/kasl-server/reference/who-is-working-now/) is on it too: somebody working, somebody
on a break, agents idle between days, and two machines that have stopped
answering. A demo is seeded once but a pulse is believed for three minutes, so
the demo re-stamps its own — keeping the stopped agents stopped, and leaving
alone any real kasl pointed at it.

**Managers have written a few notes.** Signed in as the employee, the bell holds
two: thanks for a review last week, and a day off approved for Friday of next
week - a day nothing has been recorded for yet, which is where such a note
belongs. The notice opens that week.

**Days are approved on the demo.** Three of the manager's people report their
days; the last few working days wait in the band on her dashboard, the older
ones are approved, and one of the employee's days came back with a reason - so
both notices are behind the employee's bell, and the day shows what to do.
Each report is filed minutes after its day ended, except that one person sends
two the next morning and another forgets one - so the
[timesheet's](/kasl-server/reference/the-timesheet/) matrix of reports shows a
late day and a missing one - and one person took three days of vacation the
week before last. The team rests on the calendar's holiday and works the
Saturday it moved into the week.

**The team is paid.** Nine people have [pay terms](/kasl-server/reference/pay-terms/)
in seven currencies: by the hour and by the day, with overtime past the norm,
past fixed hours a day and a week, and on rest days - and one salary, prorated
by the norm date by date, with a fee for each illustration on top
([piecework](/kasl-server/reference/piecework/)): six of the design lead's
finished tasks carry an entry, and one entry was corrected. The employee was
raised three weeks ago, in the middle of a week; the part-timer's share is a
version of her [employment](/kasl-server/reference/employment/). Signed in as anybody, `GET /api/v1/me/accruals` answers what
their hours earned ([accruals](/kasl-server/reference/accruals/)); three people
have no terms, and worked time with none in force is said to be unpriced rather
than priced at zero. The employee has a release bonus, typed as 25 and
corrected to 250, and another engineer a deduction for an advance
([bonuses and deductions](/kasl-server/reference/bonuses-and-deductions/)).
The seven currencies are also added up in euros, at invented rates entered by the
bookkeeper ([currencies and rates](/kasl-server/reference/currencies-and-rates/)),
and the employee has said what share of the pay they take home, so
`GET /api/v1/me/earnings` answers with a forecast and a take-home
([your earnings](/kasl-server/reference/earnings/)).

**Pay periods are closed.** The schedule is half a month, and every period of
the history is closed but the last one that has ended - so
`GET /api/v1/pay-periods` shows closed periods, one waiting to be closed, and
the current one ([pay periods](/kasl-server/reference/pay-periods/)). The
employee's bonus sits in a closed period, frozen with it.

**The pay is kept by somebody the role does not explain.** Ana Lindqvist
(`ana.lindqvist@example.com`, the same password) is the outside bookkeeper: an
employee by role, in no department and with no agent, holding the
[finance privilege](/kasl-server/reference/access-to-pay/). Every version of the
terms, every piece and bonus and every close is recorded as hers. The
administrator gave it to her when nobody held it and does not hold it himself:
signed in as Sam, every route of everybody's money answers `403`, while the
audit log still tells him that she read it. Everybody's privacy page names her
as the one person who can see their pay. She is the bookkeeper among the
accounts offered to try: her home is
[the Pay section](/kasl-server/guides/the-web-ui/#the-pay), with a raise for the
design lead recorded and not yet in force, and the last ended period waiting to
be closed.

**The team keeps reaching today.** The history is generated from the day it
is seeded, and nothing moves it afterwards — so a stand left running for a
fortnight would show a team that stopped working a fortnight ago, every row
reading "no days recorded for 16 days". That is a truthful description of the
data and a false one of the product. When the newest day falls more than two
days behind, the next start throws the fictional team away and generates it
again from today. Two days rather than one, so an ordinary weekend is not
staleness: this team works weekdays, and on a Sunday its newest day is rightly
Friday's.

**A new version starts a new team.** The demo records which version
generated it, and a start by any other version - an upgraded image -
generates it again the same way. Whatever a later version adds to the seed
appears on the stand with the image, because the stand is not mended field by
field, it is born again.

Regenerating loses whatever a visitor clicked — an alert they dismissed, a
password they changed. On a demo that is not a loss.

**The demo refuses a database that already holds accounts.** Thirteen invented
people alongside a real team, with nothing to say which rows are which, is the
one outcome worse than no demo — so a flag left in a file after a trial stops
the server with a message rather than turning the installation into one. A
database the demo itself seeded starts normally, with or without the flag, and
keeps its banner: the mark lives in the database, not in the environment.

The agents' tokens are `demo-<firstname>` — `demo-tomas`, for instance — so a
real kasl can be pointed at the demo and its days appear next to the invented
ones. Every address is under `example.com`, which is reserved: the names are
made up, and the domain guarantees the addresses are too.
