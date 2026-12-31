---
title: What the server stores about you
description: The privacy manifest the server enforces and can recite - three levels, and what each keeps.
---

An employee is asked to run an agent that notices when they stop typing. The
honest answer to "what does it send" is one the server enforces and can recite,
so it is an endpoint rather than a paragraph:

```console
$ curl -H "Authorization: Bearer $KASL_TOKEN" http://127.0.0.1:8080/api/v1/privacy/agent
{"level":"full",
 "summary":"This server stores your working hours, every interruption with the reason you gave for it, and the tasks you logged with their comments.",
 "stored":[{"what":"workdays","detail":"the date, when the day started, when it ended, and whether you marked it as leave, sick or a day off"},
           {"what":"pauses","detail":"each interruption: when it began, how long it lasted, ..."},
           {"what":"tasks","detail":"what you logged: the name, your comment, and how complete you marked it"},
           {"what":"pause reasons","detail":"the text you type when you take a break by hand"},
           {"what":"account","detail":"your email, display name, role, department, ..."},
           {"what":"sign-ins","detail":"when you signed in to the web page and last used it, every attempt with your address that failed - never the password, nor where it came from - ...; readable by administrators"},
           {"what":"alerts about you","detail":"each time a rule of this installation noticed something about your days - ..."},
           {"what":"live status","detail":"whether your agent currently reports you as working, on a break, ..."},
           {"what":"notes on your days","detail":"what a manager wrote on one of your days, who wrote it and when - ..."},
           {"what":"reports","detail":"each day you report as finished, with the hours as they stood when you reported it, ..."},
           {"what":"notifications","detail":"what this server has told you - ... - and how far you have read; readable by you alone"},
           {"what":"take-home share","detail":"what share of your pay reaches you, if you have said so - ...; readable by you alone, and not by the people given access to pay"},
           {"what":"pay terms","detail":"how you are paid - by the hour, by the day or by the month - at what rate, ...; readable by you and by the people given access to pay, each named here - not by an administrator or the manager of your department for being one"}],
 "never_collected":["keystrokes or what you type","window titles","which applications you run",
                    "screenshots or camera images","web pages you visit","file names or paths","your location"],
 "visible_to":["you, in your own account","the manager of your department","administrators of this installation"],
 "pay_visible_to":["Ana Lindqvist"],
 "sent_elsewhere":[{"to":"a Slack channel (team)","about":"everyone",
                    "what":["alerts about you as they are raised and cleared: your name, your department, and the figure behind each one - ...",
                            "the name of whoever answered an alert about you"]}],
 "read_elsewhere":[{"through":"Team Grafana","by":"Priya Raman, a manager","about":"people in Engineering",
                    "what":["your name, email, department and share of a full day",
                            "your days, date by date: when each began and ended, the hours worked and paused, ..."]}],
 "retention":"Kept for as long as the installation keeps it: there is no automatic deletion. ...",
 "on_change":"Changing this setting affects what arrives from now on. ..."}
```

An agent reads it with its own token, so kasl can show it in the CLI - where the
employee already is - instead of requiring a login to the server that watches
them. Anyone signed in reads the same manifest at `GET /api/v1/privacy`.

**What leaves the server is listed too.** `sent_elsewhere` names every chat or
system the installation sends messages about people to - by the label the
operator gave it, never by its address - with whom it is about and what each
message carries. It is built from the same configuration the server sends
through, so it cannot list a channel that is not there or miss one that is.
Nothing configured, and the list is empty rather than absent: an empty list is
a promise, a missing one is not. See
[Sending alerts to a chat](/kasl-server/guides/sending-alerts-to-a-chat/).

**So is what is read from outside.** `read_elsewhere` names every dashboard
tool that reads people's hours from here with a
[read token](/kasl-server/reference/the-bi-api/): what its owner called it, whose
access it reads with, whom that reaches, and what it can read - never a task or
the reason for a pause, which the BI API does not serve. A token whose owner
may no longer read the team reads nothing, and is not listed; nor is one that
reaches only its own owner, nor a token for
[the server's metrics](/kasl-server/reference/server-metrics/), which name
nobody. Empty, like `sent_elsewhere`, rather than absent.

## Three levels

How much detail an installation keeps is a setting, and the server enforces it
on the way in. A field a level excludes is dropped before the day is written: it
never reaches the database, never reaches a backup, and no later change of mind
can recover it.

| Level | Workdays | Pauses | Tasks | Free text |
| --- | --- | --- | --- | --- |
| `full` (default) | hours | each one, timed | name and comment | kept |
| `moderate` | hours | each one, timed | name only | dropped |
| `coarse` | hours | how many, how long in total | not stored | dropped |

The [live status](/kasl-server/reference/who-is-working-now/) sits outside this table on purpose. The
levels govern what is stored about a day; the pulse is the agent saying what is
happening right now, and the server keeps only the latest one - replaced each
time it arrives, never accumulated into a record of when you were at your desk.
It is named in the manifest at every level, because a manifest that listed only
days would describe a quieter server than the one running.

Your sign-ins and the [alerts](/kasl-server/reference/what-needs-attention/)
about you are outside it too: the agent sends neither, and somebody else reads
both. A test compares the manifest with the database, so a table that names a
person cannot appear without a line that says so.

So are [pay terms](/kasl-server/reference/pay-terms/): somebody with access
to pay types them in, the agent sends nothing of them, and the level does not
govern them. The line naming them says who reads them, because it is not the
same people as for the days - you and the people given
[access to pay](/kasl-server/reference/access-to-pay/), and not the manager of
your department, who sees your hours but not your pay, nor an administrator
for running the server. [Piecework](/kasl-server/reference/piecework/) is the
same: the units entered for you and what each kind pays. An entry names the
kasl task the work was done under by its number only, and the name is read
from the task - so under `coarse`, where tasks are not stored, no name is
either. [Bonuses and deductions](/kasl-server/reference/bonuses-and-deductions/)
too: each with the reason given for it, which you read beside the amount.

Who those people are is not left to a description: `pay_visible_to` names
every one of them, with their role beside the name when they have one that
might be mistaken for the reason - "Sam Whitfield, an administrator". An empty
list means nobody but you reads your pay.

What your hours earned is worked out whenever it is read, and stored only once
its [pay period is closed](/kasl-server/reference/pay-periods/): then it is
kept as it stood at the close - every date with its lines, every piece, every
bonus and deduction - so that the money already paid does not move. That is a
line of its own in the manifest, read by you and the people with access to
pay.

Your [employment](/kasl-server/reference/employment/) - the share of a full day
you owe from which date, and the day you left - is typed in by an
administrator too, outside the levels. It is what your norm is made of, so the
manager who sees your days reads it as well.

Under `coarse` a day still records how much of it was paused, as a count and a
total. Without that the day would claim uninterrupted work, which is a more
flattering picture than the truth and a false one.

`full` is the default because the alternative is a breaking change disguised as
a virtue: a timid default would silently start discarding data in installations
already running. Narrowing is the deliberate act, and it is one request:

```console
$ curl -X PUT -H "Cookie: kasl_session=..." -H "Content-Type: application/json"        -d '{"level":"moderate"}' http://127.0.0.1:8080/api/v1/privacy
```

Only an administrator may set it, and the change goes into the audit log with
both ends of it - a policy that can be quietly loosened is not a policy.

**An upload says what it dropped.** The response to `POST /api/v1/days` carries
the level that applied, and a `discarded` object when the level left something
out:

```json
{"workday_id":"...","date":"2026-08-24","pauses":0,"tasks":0,"deleted_tasks":0,
 "privacy_level":"coarse","discarded":{"pauses":2,"tasks":1}}
```

Told "5 pauses accepted" by a server that stored none, an agent would report a
break as recorded when it was not.

**Changing the level does not rewrite history.** Narrowing it stops new detail
from arriving and leaves what is already stored; widening it does not bring back
what was dropped. A day the agent re-sends, though, is stored under the level in
force now.

There is no per-employee opt-out. It was considered and rejected: a manager
comparing a team where one person's pauses are missing gets a dashboard that
lies by omission. The unit of the promise is the installation. The reasoning is
in [ADR 0011](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0011-the-privacy-manifest.md).
