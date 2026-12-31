---
title: Who sees what
description: Three roles, one privilege beside them, and what each of them reads - with the reason for every line that is not obvious.
sidebar:
  order: 1
---

A person has one of three roles. A fourth thing, access to pay, stands beside
the roles and comes with none of them.

| | The person | Their manager | An administrator | Access to pay |
| --- | --- | --- | --- | --- |
| Their days, pauses and tasks | yes | yes | yes | no |
| Notes on their days, their reports | yes | yes | yes | no |
| Whether they are working now | no | yes | yes | no |
| Alerts and signals about them | told of an alert | yes | yes | no |
| Their share of a full day, and when they left | yes | yes | yes | with the pay |
| Their pay, and everything it is made of | yes | **no** | **no** | yes |
| What share of their pay reaches them | yes | no | no | **no** |
| Their notices | yes | no | no | no |
| Sign-ins and the audit log | no | no | yes | no |
| Who may read their pay, by name | yes | yes | yes | yes |

**A manager sees the people of the departments they run, and themselves.** Not
the team at large. Somebody in no department is seen by administrators alone: a
person nobody filed is missing from a manager's list, which is noticed the same
day, while a person shown to every manager would be noticed by nobody.

**A manager changes nothing about a person.** They answer reports, write notes
and acknowledge alerts. Accounts, tokens, departments and the calendar are the
administrator's.

**An administrator does not see pay.** Running the server and knowing what
everybody earns are two different kinds of trust, and most installations give
them to different people. The privilege is
[given by somebody who holds it](/kasl-server/reference/access-to-pay/); an
administrator may give it only while nobody does. Whoever holds it is named to
every person on their own page.

**A person reads whatever is kept about them that says something of their work.**
The two exceptions are in the table: they are not shown the audit log, whose
subject is the administrators, and they are told of an alert instead of reading
the team's list. What is kept, in full, is
[the manifest's to say](/kasl-server/concepts/what-the-server-stores-about-you/).

**A token sees no more than the person behind it.** An agent's token reads and
writes one person's days. A [read token](/kasl-server/reference/the-bi-api/)
reads with its owner's eyes, and stops when they lose the role.

What this comes to route by route is on
[one page](/kasl-server/reference/every-endpoint/), which a test compares with
the server.
