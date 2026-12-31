---
title: The web UI
description: The same binary that answers the API serves the dashboards, on the same port - and every screen works on a phone.
---

The same binary that answers the API serves the web app, on the same port:
`http://127.0.0.1:8080` is the sign-in screen, and `/api/v1/...` is the API. A
self-hosted install is one file - there is no web server to configure, and no
way for the UI to be from a different build than the API it calls.

**My day** is the employee's own history: a day, a week or a month of days,
each drawn as a timeline of gold stretches broken by the pauses in them, and any
day opens to its pauses and the tasks logged on it. **The team** is the
manager's dashboard - a row per person with their hours, a bar against their own
norm, and a status that says what the server knows, under a band naming the
people the server thinks are worth a look; clicking a row opens that person's
twelve-week chart and their days, in the same component the personal page uses.
**The month** is the same team a date at a time, three ways over one
[timesheet](/kasl-server/reference/the-timesheet/). **Timesheet** shows the
hours of each day worked in tenths, a letter for each day away, `?` where a
date was owed and nothing was recorded, and what is still to come at each
person's norm, with the month's totals against what has come due - and
**Download timesheet** files it as a workbook. **Reports** is the matrix of
whether each day was reported in time: ✓ before the next working day began, L
after it, ✗ not at all, filled green where a manager approved it. **Shape** is
the heatmap - a square per person per day, shaded by hours, with rest days
marked from the calendar and nothing recorded drawn as an empty square rather
than as a worked day of zero. Its five shades come from the design system
rather than from this product's own gold: mixed from the accent, the faintest
step cleared the empty square by 1.49:1, which made "barely worked" and "nobody
reported" the same square to anyone scanning the grid - and the empty square is
the one a manager is scanning for. The system's ramp clears it by 2.1:1. The
month and the view are in the address, so either can be linked. **My data** renders the
manifest from what the server actually enforces ([ADR 0011](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0011-the-privacy-manifest.md))
rather than describing it again in the page, so the two cannot disagree.

The team screens are hidden from an employee's navigation, but that is tidiness
rather than security: the endpoints behind them refuse an employee outright.

Where the installation's privacy level withheld something, the page says so in
that spot. A `coarse` day draws no timeline and states how many interruptions
there were and how long they came to, because an unbroken gold bar would be a
claim about the day that the server did not keep the evidence for.

The bell in the header is everybody's: what the server has
[told you](/kasl-server/reference/what-you-are-told/) - an alert about your
days, a note on one of them, a day approved or sent back, a machine added to or
removed from your account, a change to what is stored. Its number is what is unread and still true, so a day
that has since closed does not keep it lit; opening the list is reading it, and
kasl stops toasting what you read there. A notice about one day opens that day.

A manager's [notes](/kasl-server/reference/notes-on-a-day/) sit on the line of
the day they are written on - the newest one's words under the day, all of
them when the day is opened - including a day nothing was recorded for, which
is where approved leave usually is. The drill-down into a person's days is
where a manager writes them: open any day, and the form is under its notes.
Whoever wrote a note, or an administrator, can withdraw it; a note cannot be
edited, so a correction is withdraw and write again.

Where the installation approves days, a finished day opens to **Report this
day** on the person's own page, and its line then says where the
[report](/kasl-server/reference/reports-and-approval/) stands - waiting,
approved, returned, or changed since it was reported - with a mark beside the
word, never colour alone. A day sent back shows the reason and offers to report
it again. A manager answers on the drill-down (approve, or send back with a
reason) and, for everything at once, in the band under the alerts on the
dashboard: the days waiting, oldest first, each approved with a click and all
of them with one. An administrator turns approval on or off on the calendar
screen, beside the full day; everyone else reads there whether it is on.

The version in the header comes from `/health` - the server's, not the
bundle's. One product, one number.

## The pay

**Pay** is there for whoever holds
[access to pay](/kasl-server/reference/access-to-pay/), whatever their role: a
bookkeeper who is an employee here has the tab, and an administrator without
the privilege does not.

It opens on the [pay period](/kasl-server/reference/pay-periods/) waiting to be
closed, or on the running one when nothing waits, and the arrows go to its
neighbours. Above the list is what the period comes to, a figure for each
currency; amounts in two currencies are never added. Below it is everybody, by
name and never in the order of what they earn: the terms in force, the version
that takes over next, what the period came to, and why when something in it
earned nothing - hours worked with no terms, a day still open, piecework with no
rate. Somebody who left is listed while a period still owes them. Until a
schedule is set the figures go by the calendar month, and the screen offers to
set one.

**Choose people to change several at once.** **New terms** raises each person's
own rate by a percent or by an amount, or sets the same terms for all of them.
It shows first what each person's rate becomes and who the change does not fit,
with the reason; **Leave them out** goes on without them, and nothing is
recorded until you press **Record**. **Bonus or deduction** gives each of them
the same amount with the same reason, which they read. Either is recorded for
all of them or for nobody. See [the team's pay](/kasl-server/reference/the-teams-pay/).

**A person's name opens their pay**, in two views. **The period** is what is
dated: their bonuses and deductions, their
[piecework](/kasl-server/reference/piecework/), and each day with the sum it was
worked out by - so many hours at such a rate, so many of them overtime. An
entry is corrected or withdrawn there, and the one it replaces stays in the
list, struck through. **Terms and rates** is what stands: every version of the
[pay terms](/kasl-server/reference/pay-terms/), overtime included, and the
piece rates. Opening somebody's pay is recorded in
[the audit log](/kasl-server/reference/the-audit-log/).

**Close the period** shows the totals about to be frozen and names whoever has
work in it that earns nothing, because afterwards neither can be put right on
its own date. A closed period has a page of its own - **What was frozen** -
with each person's frozen figure beside what the same dates would come to now.
Where the two differ, a day came in late or the terms changed since, and the
difference is settled in a period still open. The last closed period can be
reopened there, with a reason that is kept.

**Who has access** lists the people who can read and change everybody's pay;
those on the list give access and withdraw it. While nobody holds it, an
administrator gives it, from a link under **Who can see your pay** on **My
data** - the same place where everybody reads who is on the list. The whole
team is told of every change to it.

Figures are typed with a point before the decimals and nothing between the
thousands. `6,200` is refused rather than read, because it is six thousand to
one person and six and a fifth to another.

## Periods, comparison and export

Both the personal page and the team screen show **a day, a week or a month**,
picked above the arrows. The period is in the address - `?period=month&from=2026-09-01`
- so it can be linked, and it survives a visit to a person's page and back.

**Everyone is measured against their own norm**, never against each other's
hours: the share of norm is already adjusted for part time and for leave, so
somebody on half time who worked their half reads as 100%. **A period is
compared with the one before** - this week with last week, September with
August - as shares, because two months with different working days would
otherwise compare calendars. The team table sorts by name, by share of norm,
or by how the share moved, and an administrator who sees several departments
gets a line per department. There is no sort by hours: that order is a
scoreboard, which this product does not draw.

**A period still running is measured against what has come due**: the days
before today, and today once its day is closed. On the 10th of a month the
norm shown is ten days' worth, with the whole month's beside it, so somebody on
track reads as on track rather than as a third done.

**Export** downloads what is on the screen: an Excel workbook with a summary
sheet and a sheet of days, or either table as CSV. The team screen exports the
team, the personal page exports your own hours; a period still running is
exported to today. See [exporting hours](/kasl-server/reference/exporting-hours/).

The team's export menu ends with **Read from a dashboard tool…**: the screen
where a manager or an administrator issues a read token for Grafana, Power
Query or a script, sees which tokens are being read with, and revokes the ones
that are not. A token reads exactly what its owner sees on these screens. See
[the BI API](/kasl-server/reference/the-bi-api/). An administrator chooses
there what a token reads: **Team hours**, or **Server metrics** - the server's
own health, for Prometheus, with the scrape job to paste. See
[watching the server with Prometheus](/kasl-server/guides/watching-the-server-with-prometheus/).

## On a phone

Every screen works at 320px, and none of them is a cut-down version of itself:
a manager reading the dashboard on the way to work sees the same rows, the same
bars and the same signals.

What changes is the arrangement. The header's tabs move to a bar along the
bottom, where the thumb already is - a bar rather than a menu behind a button,
because three to six destinations fit across a phone as they are and a menu
would bring state, a focus trap and a way to be left open across a route
change. Both navigations are drawn from one list, so a screen cannot appear in
one and not the other.

Rows stack: on the personal week a day's name and its total share the top line
and the timeline takes the full width beneath them, because the desktop's three
columns would leave the bar about eighty pixels wide, which is a smudge rather
than a drawing of a day. The team's rows do the same. The month keeps its grid
and scrolls sideways inside its own box, with the names frozen at the left -
a month of dates is wider than a phone at any arrangement, and the alternative
is a grid that is no longer a month.

The trend chart drops the per-column week labels, which do not fit - twelve
columns is eighteen pixels each, and `Jun 22` needs twenty-eight - and names
the span under the chart instead. Every column still says its own week and
hours on touch.

The sign-in fields are 16px on a phone. Anything smaller and iOS Safari zooms
the page in on focus and does not zoom back out, which leaves someone signing
in at 130% with the password field off the side of the screen.

## On paper

Any screen prints, and **the month prints as a report**: press your browser's
print command (Ctrl+P, ⌘P) on **The month**, in whichever view is open. The
month comes out on landscape A4 sheets - thirty-one dates beside the names and
the totals do not fit across a portrait page - with the figures sized to fit
the sheet and nothing to scroll. A big team runs on over as many sheets as it
takes, the dates repeating at the top of each and no person's row cut in two.

Whatever is on screen, paper gets the light theme on white with its fills
printed, so a heatmap square or a `?` keeps its colour. What is for getting
somewhere is left off: the header and its tabs, the phone's bottom bar, the
period controls, the export and download buttons, the sort, and the approve
and acknowledge buttons on the team screen. On a demo the line saying the team
is fictional stays on the sheet, as it does on a screenshot.

## Loading a screen

Signing in opens **My day**, or the team for somebody who runs the server and
tracks no time of their own. The way in and **My day** come with the first load;
every other screen is fetched the first time you open it, so an employee's
browser never downloads the manager's screens. The files are sent compressed to
any browser that takes them so, with nothing to configure in front of the
server ([ADR 0035](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0035-compressed-copies-of-the-web-ui.md)).
If one cannot be fetched - the
connection dropped, or the server was upgraded while the page stood open - the
screen says so in its place, with the header still there, and **Reload the
page** fetches the current version.
