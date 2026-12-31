---
title: The data model
description: The tables migrations create, and the two deliberate differences from kasl's own schema.
---

Migrations live in `migrations/` and are applied on startup. The shape follows
kasl's own model, so a reader who knows the agent recognizes it:

| Table | Holds |
| --- | --- |
| `users` | People, their role - admin, manager, employee - whether they hold the [finance privilege](/kasl-server/reference/access-to-pay/) that reads everybody's pay, which no role gives ([ADR 0033](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0033-the-finance-privilege.md)), and whether their account is in use |
| `sessions` | Browser sign-ins; a token hash each, never the token |
| `departments` | Groups of people, each naming the manager who runs it |
| `audit_log` | Who did what, to whom, and when; append-only |
| `settings` | One row: the installation's own settings - how much detail it stores, what a full day is, when to alert, whether days are approved - and the number that tells it from another installation on the same machine |
| `agents` | Installed kasl instances; a token hash each, never the token |
| `workdays` | One row per person per date: when the day started and ended, and - under a coarse privacy level - how much of it was paused |
| `pauses` | Idle stretches and manual breaks inside a day |
| `tasks`, `tags`, `task_tags` | What was worked on, and how it is labelled |
| `reports` | That a day was reported as finished, when, at which figures, and what a manager answered - one row per report, never edited |
| `day_notes` | What a manager wrote on somebody's day |
| `calendar_days` | The production calendar: only the dates unlike their weekday |
| `alerts` | What the server noticed, when it began, and who answered it |
| `webhook_deliveries` | What was sent to a chat or another system, and whether it arrived |
| `notifications` | What each person was told |
| `read_tokens` | Tokens a dashboard or Prometheus reads with; a hash each, never the token |
| `pay_terms` | How each person is paid - basis, rate, currency, from which date, what overtime pays - every version, appended and never rewritten ([ADR 0027](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0027-pay-terms-and-their-history.md), [ADR 0028](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0028-accruals-and-overtime.md)). What the hours earned under them is derived on every read until its pay period is closed |
| `employment` | The share of a full day each person owes, from which date, and when they were not employed - every version, appended and never rewritten; a version may start "from the start", and a date none covers owes a full day ([ADR 0030](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0030-the-employment-history.md)). Every norm reads it. `close_account` says a leaving switches the account off on its day |
| `account_closures` | The leavings the server has carried out, each once: the version, and when the account was switched off ([ADR 0038](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0038-a-leaving-recorded-ahead-is-carried-out.md)) |
| `piece_rates` | What one unit of a kind of piecework pays each person, from which date - every version ([ADR 0031](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0031-salaries-and-piecework.md)) |
| `piece_work` | Units of work entered for a person on a date, optionally under a kasl task chain by number; a correction names the entry it replaces, and nothing is rewritten |
| `adjustments` | Bonuses and deductions by an administrator's hand: a date, a kind, a positive amount, a currency and a required reason; a correction names the entry it replaces, and nothing is rewritten ([ADR 0032](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0032-bonuses-deductions-and-closing-a-pay-period.md)) |
| `pay_period_closes` | Each pay period closed: its dates, who closed it and when - and, once, who reopened it and why. The schedule that cuts the dates is two settings |
| `pay_period_figures` | What each person's money in a closed period was made of, frozen at the close - every date with its lines, every piece, every bonus and deduction, each amount an exact decimal string. Never changed; the money of a closed period is read from here |
| `currencies` | The currencies ISO 4217 does not list, added here: code, name, and how many places each is counted in ([ADR 0036](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0036-currencies-and-exchange-rates.md)) |
| `exchange_rates` | What one currency is worth in another from a date on, entered by somebody or published by a bank, appended and never rewritten. Amounts are converted on every read and never stored converted |

Two differences from the agent's database are deliberate: instants are stored
with a time zone (the agent stores bare wall-clock text, which does not survive
a team spread across zones), and rows are tied together by foreign keys rather
than by comparing dates. Both are recorded in [ADR 0003](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0003-time-and-identity-in-the-schema.md).
