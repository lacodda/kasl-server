---
title: Every endpoint
description: All of /api/v1 on one page - who may call each route and which page explains it.
---

The whole of `/api/v1`. This page is held to the server by a test: a route that
is not here, or a row that is wrong about who gets in, does not build.

## What is promised

A path keeps its meaning for as long as anybody calls it. Within `v1` an answer
may gain a field and a request may gain one that need not be sent. Nothing is
taken out of an answer, no field changes its type, and none that could be left
out becomes required; anything else would be `/api/v2`. So read the fields you
know and ignore the rest. The reasoning is in
[ADR 0043](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0043-what-the-api-promises.md).

Two more contracts are versioned apart: [`/api/bi/v1`](/kasl-server/reference/the-bi-api/)
for dashboard tools and [`/metrics`](/kasl-server/reference/server-metrics/) for
Prometheus. `GET /health` answers anybody with the version and whether the
database is there.

## Who is asking

| In the tables | Means |
| --- | --- |
| anybody | No sign-in |
| an agent | `Authorization: Bearer <token>`, the token of one [kasl](/kasl-server/reference/api/); it reads and writes its owner's days and nobody else's |
| signed in | A [session](/kasl-server/guides/signing-in/), whatever the role; the answer is about the person asking |
| a manager | A manager, about the people of the departments they run, or an administrator, about everybody |
| an administrator | The administrator's role |
| access to pay | The [finance privilege](/kasl-server/reference/access-to-pay/), which no role gives - an administrator's neither |

Every refusal is `{"error": "..."}`, in words a person can act on.

| Status | Means |
| --- | --- |
| `400`, `422` | The request is wrong; sending it again changes nothing |
| `401` | Nobody is signed in, or the token is not one |
| `403` | Somebody is, and may not |
| `404` | There is none - or it is not yours to know of |
| `409` | It was already done, or something stands in its way |
| `413` | More than the server takes at once |
| `429` | Not now; `Retry-After` says when |
| `5xx` | The server's own trouble; try again later |

## For an agent

| Route | Who | What it does |
| --- | --- | --- |
| `GET /api/v1/agent/whoami` | an agent | [Whose token this is](/kasl-server/reference/api/), and which server answers |
| `POST /api/v1/days` | an agent | [Uploads a day](/kasl-server/reference/api/); the last upload wins |
| `POST /api/v1/days/batch` | an agent | [Uploads a backlog](/kasl-server/reference/api/), answering for each day |
| `DELETE /api/v1/days/{date}` | an agent | [Takes a day back](/kasl-server/reference/api/) |
| `POST /api/v1/agent/heartbeat` | an agent | Says the person is [working, on a break or away](/kasl-server/reference/who-is-working-now/) |
| `POST /api/v1/agent/reports` | an agent | [Reports a day](/kasl-server/reference/reports-and-approval/) as finished |
| `GET /api/v1/agent/calendar` | an agent | The [calendar and the norm](/kasl-server/reference/the-calendar-and-the-norm/) of a year |
| `GET /api/v1/agent/notifications` | an agent | [What the person has not been told yet](/kasl-server/reference/what-you-are-told/) |
| `POST /api/v1/agent/notifications/ack` | an agent | Those up to one have [reached the machine](/kasl-server/reference/what-you-are-told/) |
| `POST /api/v1/agent/notifications/read` | an agent | Those up to one have [been read](/kasl-server/reference/what-you-are-told/) |
| `GET /api/v1/privacy/agent` | an agent | [What the server keeps](/kasl-server/concepts/what-the-server-stores-about-you/) about the person |

## Signing in

| Route | Who | What it does |
| --- | --- | --- |
| `POST /api/v1/auth/login` | anybody | [Signs in](/kasl-server/guides/signing-in/) with an email and a password |
| `GET /api/v1/auth/me` | signed in | [Who is signed in](/kasl-server/guides/signing-in/), and renews the cookie |
| `POST /api/v1/auth/password` | signed in | [Changes one's own password](/kasl-server/guides/managing-the-team/) and ends the other sessions |
| `POST /api/v1/auth/logout` | signed in | Ends [this session](/kasl-server/guides/signing-in/) |
| `POST /api/v1/auth/logout-everywhere` | signed in | Ends [all of one's sessions](/kasl-server/guides/signing-in/) |
| `GET /api/v1/demo/accounts` | anybody | The accounts of [a demo](/kasl-server/guides/the-demo/); `404` everywhere else |

## One's own

| Route | Who | What it does |
| --- | --- | --- |
| `GET /api/v1/me/days` | signed in | [One's days](/kasl-server/reference/reading-your-own-days/) in a range, with their pauses, tasks and notes |
| `POST /api/v1/me/reports` | signed in | [Reports a day](/kasl-server/reference/reports-and-approval/) as finished |
| `GET /api/v1/me/timesheet` | signed in | One's month as a [timesheet](/kasl-server/reference/the-timesheet/) |
| `GET /api/v1/me/timesheet.xlsx` | signed in | The same as [a workbook to print](/kasl-server/reference/the-timesheet/) |
| `GET /api/v1/me/export.xlsx` | signed in | One's hours as [a workbook](/kasl-server/reference/exporting-hours/) |
| `GET /api/v1/me/export/summary.csv` | signed in | One's totals as [CSV](/kasl-server/reference/exporting-hours/) |
| `GET /api/v1/me/export/days.csv` | signed in | One's days as [CSV](/kasl-server/reference/exporting-hours/) |
| `GET /api/v1/me/notifications` | signed in | [What one was told](/kasl-server/reference/what-you-are-told/) |
| `POST /api/v1/me/notifications/read` | signed in | Those up to one have [been read](/kasl-server/reference/what-you-are-told/) |
| `GET /api/v1/me/employment` | signed in | One's [share and dates of employment](/kasl-server/reference/employment/) |
| `GET /api/v1/me/pay-terms` | signed in | One's [pay terms](/kasl-server/reference/pay-terms/), and those before them |
| `GET /api/v1/me/accruals` | signed in | One's [pay in a range](/kasl-server/reference/accruals/), with how it was worked out |
| `GET /api/v1/me/earnings` | signed in | One's [pay in a month](/kasl-server/reference/earnings/), so far and at this pace |
| `GET /api/v1/me/earnings/months` | signed in | One's pay [over a year of months](/kasl-server/reference/earnings/) |
| `PUT /api/v1/me/take-home` | signed in | The share of it that [reaches one's pocket](/kasl-server/reference/earnings/), which nobody else reads |
| `GET /api/v1/me/piece-rates` | signed in | One's [rates by the piece](/kasl-server/reference/piecework/) |
| `GET /api/v1/me/piece-work` | signed in | One's [work by the piece](/kasl-server/reference/piecework/) in a range |
| `GET /api/v1/me/adjustments` | signed in | One's [bonuses and deductions](/kasl-server/reference/bonuses-and-deductions/) in a range |

## The team's hours

| Route | Who | What it does |
| --- | --- | --- |
| `GET /api/v1/team/days` | a manager | The [team's hours](/kasl-server/reference/the-teams-hours/) in a range |
| `GET /api/v1/users/{id}/days` | a manager | [One person's days](/kasl-server/reference/the-teams-hours/) in a range |
| `GET /api/v1/team/live` | a manager | [Who is working now](/kasl-server/reference/who-is-working-now/) |
| `GET /api/v1/team/signals` | a manager | [Where to look](/kasl-server/reference/where-to-look/): whose weeks have changed |
| `GET /api/v1/users/{id}/trend` | a manager | [One person's weeks](/kasl-server/reference/where-to-look/) behind that |
| `GET /api/v1/team/heatmap` | a manager | The [month as a shape](/kasl-server/reference/the-month-as-a-shape/) |
| `GET /api/v1/team/timesheet` | a manager | The team's month as a [timesheet](/kasl-server/reference/the-timesheet/) |
| `GET /api/v1/team/timesheet.xlsx` | a manager | The same as [a workbook to print](/kasl-server/reference/the-timesheet/) |
| `GET /api/v1/team/export.xlsx` | a manager | The team's hours as [a workbook](/kasl-server/reference/exporting-hours/) |
| `GET /api/v1/team/export/summary.csv` | a manager | Everybody's totals as [CSV](/kasl-server/reference/exporting-hours/) |
| `GET /api/v1/team/export/days.csv` | a manager | Everybody's days as [CSV](/kasl-server/reference/exporting-hours/) |
| `POST /api/v1/users/{id}/notes` | a manager | [Writes a note](/kasl-server/reference/notes-on-a-day/) on somebody's day |
| `DELETE /api/v1/notes/{id}` | a manager | [Withdraws a note](/kasl-server/reference/notes-on-a-day/) |
| `GET /api/v1/team/reports` | a manager | The [reports waiting](/kasl-server/reference/reports-and-approval/) for an answer |
| `POST /api/v1/reports/approve` | a manager | [Approves reports](/kasl-server/reference/reports-and-approval/), several at once |
| `POST /api/v1/reports/{id}/return` | a manager | [Sends a report back](/kasl-server/reference/reports-and-approval/) with a reason |
| `GET /api/v1/alerts` | a manager | [What needs attention](/kasl-server/reference/what-needs-attention/) |
| `POST /api/v1/alerts/{id}/acknowledge` | a manager | [Somebody has seen it](/kasl-server/reference/what-needs-attention/) |
| `GET /api/v1/read-tokens` | signed in | One's [read tokens](/kasl-server/reference/the-bi-api/), never their values |
| `POST /api/v1/read-tokens` | a manager | [Issues a read token](/kasl-server/reference/the-bi-api/), shown once; one for [one's own pay](/kasl-server/reference/earnings/) anybody signed in may issue |
| `DELETE /api/v1/read-tokens/{id}` | signed in | [Revokes a read token](/kasl-server/reference/the-bi-api/) of one's own; an administrator, anybody's |

## People and settings

| Route | Who | What it does |
| --- | --- | --- |
| `GET /api/v1/users` | a manager | [The people](/kasl-server/guides/managing-the-team/) |
| `POST /api/v1/users` | an administrator | [Adds somebody](/kasl-server/guides/managing-the-team/) |
| `PATCH /api/v1/users/{id}` | an administrator | Changes a [name, a role, a password](/kasl-server/guides/managing-the-team/), or switches the account off |
| `GET /api/v1/users/{id}/agents` | a manager | [Somebody's agents](/kasl-server/guides/managing-the-team/), and when each was last heard |
| `POST /api/v1/users/{id}/agents` | an administrator | [Issues an agent's token](/kasl-server/guides/managing-the-team/), shown once |
| `DELETE /api/v1/agents/{id}` | an administrator | [Revokes it](/kasl-server/guides/managing-the-team/); the days stay |
| `GET /api/v1/users/{id}/employment` | a manager | Somebody's [share and dates of employment](/kasl-server/reference/employment/) |
| `POST /api/v1/users/{id}/employment` | an administrator | [Records a change of them](/kasl-server/reference/employment/), or a leaving |
| `GET /api/v1/departments` | a manager | [The departments](/kasl-server/guides/managing-the-team/) and who runs each |
| `POST /api/v1/departments` | an administrator | [Adds a department](/kasl-server/guides/managing-the-team/) |
| `PATCH /api/v1/departments/{id}` | an administrator | [Renames it](/kasl-server/guides/managing-the-team/), or gives it to another manager |
| `DELETE /api/v1/departments/{id}` | an administrator | [Removes it](/kasl-server/guides/managing-the-team/); its people stay, in none |
| `PUT /api/v1/users/{id}/department` | an administrator | [Puts somebody into one](/kasl-server/guides/managing-the-team/), or out of any |
| `GET /api/v1/calendar` | signed in | The [calendar](/kasl-server/reference/the-calendar-and-the-norm/) of a year |
| `PUT /api/v1/calendar` | an administrator | [Replaces a year](/kasl-server/reference/the-calendar-and-the-norm/) of it |
| `PUT /api/v1/calendar/standard-hours` | an administrator | [What a full day is](/kasl-server/reference/the-calendar-and-the-norm/) |
| `PUT /api/v1/alerts/thresholds` | an administrator | [When to alert](/kasl-server/reference/what-needs-attention/) |
| `GET /api/v1/reports/approval` | signed in | Whether [days are approved](/kasl-server/reference/reports-and-approval/) here |
| `PUT /api/v1/reports/approval` | an administrator | [Turns that on or off](/kasl-server/reference/reports-and-approval/) |
| `GET /api/v1/privacy` | signed in | [What the server keeps](/kasl-server/concepts/what-the-server-stores-about-you/) about the person asking |
| `PUT /api/v1/privacy` | an administrator | [How much detail](/kasl-server/concepts/what-the-server-stores-about-you/) the server keeps |
| `GET /api/v1/webhooks` | an administrator | [Where events are sent](/kasl-server/reference/webhooks/), and how that is going |
| `POST /api/v1/webhooks/{name}/test` | an administrator | [Sends one a message](/kasl-server/guides/sending-alerts-to-a-chat/) to see it arrive |
| `GET /api/v1/audit` | an administrator | [Who did what](/kasl-server/reference/the-audit-log/), to whom, and when |

## Pay

| Route | Who | What it does |
| --- | --- | --- |
| `GET /api/v1/finance/overview` | access to pay | The [team's pay](/kasl-server/reference/the-teams-pay/) in a range |
| `GET /api/v1/finance/people` | access to pay | [Who may read pay](/kasl-server/reference/access-to-pay/) |
| `PUT /api/v1/users/{id}/finance` | access to pay | [Gives that access, or takes it](/kasl-server/reference/access-to-pay/); an administrator may while nobody holds it |
| `GET /api/v1/users/{id}/pay-terms` | access to pay | Somebody's [pay terms](/kasl-server/reference/pay-terms/) and those before them |
| `POST /api/v1/users/{id}/pay-terms` | access to pay | [Records new terms](/kasl-server/reference/pay-terms/), or a correction |
| `POST /api/v1/finance/pay-terms` | access to pay | [Changes several people's](/kasl-server/reference/the-teams-pay/) at once, or shows what it would do |
| `GET /api/v1/users/{id}/accruals` | access to pay | Somebody's [pay in a range](/kasl-server/reference/accruals/), with how it was worked out |
| `GET /api/v1/users/{id}/piece-rates` | access to pay | Somebody's [rates by the piece](/kasl-server/reference/piecework/) |
| `POST /api/v1/users/{id}/piece-rates` | access to pay | [Records a rate](/kasl-server/reference/piecework/) for a unit of work |
| `GET /api/v1/users/{id}/piece-work` | access to pay | Somebody's [work by the piece](/kasl-server/reference/piecework/) in a range |
| `POST /api/v1/users/{id}/piece-work` | access to pay | [Records some](/kasl-server/reference/piecework/), or a correction |
| `GET /api/v1/users/{id}/adjustments` | access to pay | Somebody's [bonuses and deductions](/kasl-server/reference/bonuses-and-deductions/) in a range |
| `POST /api/v1/users/{id}/adjustments` | access to pay | [Records one](/kasl-server/reference/bonuses-and-deductions/), or a correction |
| `POST /api/v1/finance/adjustments` | access to pay | [Records one for several people](/kasl-server/reference/the-teams-pay/) at once |
| `GET /api/v1/pay-periods` | access to pay | The [pay periods](/kasl-server/reference/pay-periods/) in a range, and the next to close |
| `GET /api/v1/pay-periods/{id}` | access to pay | [A close](/kasl-server/reference/pay-periods/) with the figures it froze |
| `POST /api/v1/pay-periods/close` | access to pay | [Closes a period](/kasl-server/reference/pay-periods/) |
| `POST /api/v1/pay-periods/{id}/reopen` | access to pay | [Opens it again](/kasl-server/reference/pay-periods/), with a reason |
| `GET /api/v1/pay-periods/schedule` | access to pay | [How often people are paid](/kasl-server/reference/pay-periods/) |
| `PUT /api/v1/pay-periods/schedule` | access to pay | [Changes that](/kasl-server/reference/pay-periods/) from a date |
| `GET /api/v1/finance/currencies` | access to pay | The [currencies](/kasl-server/reference/currencies-and-rates/) in use and those added here |
| `PUT /api/v1/finance/currencies/{code}` | access to pay | [Adds one](/kasl-server/reference/currencies-and-rates/) the world has no code for |
| `DELETE /api/v1/finance/currencies/{code}` | access to pay | [Removes it](/kasl-server/reference/currencies-and-rates/), while nothing is written in it |
| `PUT /api/v1/finance/base-currency` | access to pay | The [currency totals are counted in](/kasl-server/reference/currencies-and-rates/) |
| `GET /api/v1/finance/rates` | access to pay | The [exchange rates](/kasl-server/reference/currencies-and-rates/), entered and from a bank |
| `POST /api/v1/finance/rates` | access to pay | [Enters a rate](/kasl-server/reference/currencies-and-rates/) from a date |
