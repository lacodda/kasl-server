---
title: Which kasl works with which server
description: The floor is set by whoami, not by the ingest endpoints - and a newer server is always safe for an older agent.
---

The two products ship on their own schedules, so the question "will this agent
talk to that server" has to have an answer that is not "try it". Each kasl
feature below names the endpoint it calls and the server version that first
answered it.

| kasl | What it does | Endpoint | Needs server |
| --- | --- | --- | --- |
| v1.7.0 | `kasl server connect`, `status` | `GET /health`, `GET /api/v1/agent/whoami` | **0.14.1** |
| v1.8.0 | `kasl server push` — one day | `POST /api/v1/days` | **0.14.1** |
| v1.9.0 | `queue`, `flush`, `backfill` — a backlog in one request | `POST /api/v1/days/batch` | **0.14.1** |
| v1.13.0 | `manifest` — what the server keeps about you | `GET /api/v1/privacy/agent` | **0.14.1** |
| v1.14.0 | `pulse enable` — the live status, once a minute | `POST /api/v1/agent/heartbeat` | **0.17.0** |
| v1.30.0 | `day off` — a day away, sent with its kind | `POST /api/v1/days` | **0.21.0**; an older one reads it as a day of work |

The floor is 0.14.1 across the board, and it is set by `whoami` rather than by
uploading: ingest has answered since 0.3.0 and batch since 0.4.0, but every
version of kasl that can send anything checks whose token it holds first, and
refuses to store a connection the check did not pass. An older server is not
half-usable — it is unreachable from a released agent.

**What an agent sees on a server that is too old.** The `/api` routes answer an
unknown path with `{"error":"no such endpoint"}` and `404` rather than letting
the web UI's fallback return a page, so kasl reports a refusal naming the
endpoint instead of hanging or reading HTML as success. A `404` is classified as
rejected, not retryable: the agent does not queue days against a server that
will never take them.

**A newer server is always safe.** `/api/v1` only grows: an answer may gain a
field and a request one that can be left out, and nothing is removed, renamed or
given another type. A change that could not be made that way would be `/api/v2`,
with `/api/v1` beside it for as long as released agents call it. A test asks
every route and compares the answer with the recorded one, so a break of this is
caught before it is released
([ADR 0043](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0043-what-the-api-promises.md)).
Everything people read through the web UI - departments, the audit log, signals,
the heatmap, pay - changes nothing an agent sends.

What an agent has to do for its part is to ignore a field it does not know and to
have something to say about a value it does not know. For a notice of an unknown
kind that is the sentence the server wrote, which for a note is the note and for
a returned day is the reason.

**What the server has that kasl does not use yet.** An addition arrives before
its client, since the server goes first:

| Endpoint | Since server | What it is for |
| --- | --- | --- |
| [`GET /api/v1/agent/notifications`](/kasl-server/reference/what-you-are-told/), `ack`, `read` | 0.24.0 | Saying in kasl what the web UI's bell says; the pulse's answer counts them |
| [`POST /api/v1/agent/reports`](/kasl-server/reference/reports-and-approval/) | 0.26.0 | Reporting a finished day from the machine it was worked on |
| [`DELETE /api/v1/days/{date}`](/kasl-server/reference/api/) | 0.39.0 | Taking back a day that was not one |
| [`GET /api/v1/agent/calendar`](/kasl-server/reference/the-calendar-and-the-norm/) | 0.39.0 | The team's holidays and norm, in place of a file on every machine |

Every route there is, and who may call it, is on
[one page](/kasl-server/reference/every-endpoint/).

**Dashboards have a contract of their own.** `/api/bi/v1`, which Grafana and
other BI tools read with a read token (0.29.0), is versioned apart from
`/api/v1`: within `v1` a dataset only gains columns at its end, and anything
else is `/api/bi/v2`. No agent calls it. See
[the BI API](/kasl-server/reference/the-bi-api/).

**So do the metrics.** `/metrics` (0.30.0) is read by Prometheus, and an alert
rule written against a renamed series does not fail - it goes quiet. Within
this major version a figure, a label or a label's value is only ever added. See
[server metrics](/kasl-server/reference/server-metrics/).

**Releasing a contract change.** A change to the shape of what agents send or
receive lands in both products before either is tagged: the server's endpoint
and the docs here, then kasl's client and this table's new row. The order
matters — the server goes first and stays backward compatible, because an agent
updates when its owner decides to, and a server that requires a version of kasl
nobody is running yet is a server nobody can send to.
