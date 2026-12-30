# 0036. Currencies and exchange rates

Date: 2026-12-30

Status: Accepted

## Context

ADR 0027 gave every rate its currency and ADR 0028 never adds two of them: a
team paid in three currencies reads three totals. That is what each person is
paid, and it is right; it is not an answer to "what does the team cost this
month". And the currency is an ISO 4217 code, so a person paid in a stablecoin
has no terms at all - `USDT` is refused.

Five questions stood before the code.

**Where a currency ISO does not list comes from.** A longer list in the
program, or something an installation says itself.

**What a base currency is.** A unit amounts are stored in, or a way to read
them.

**Which date's rate converts an amount.** The day of the work, the end of the
period, or today.

**What happens to an amount no rate covers.**

**Who says what a currency is worth.** Somebody by hand, or a bank's published
table; and what asking a bank tells it.

## Decision

**ISO's codes come with the program, and an installation adds its own.** The
table `currencies` holds a code, a name and the number of places it is counted
in; ISO's are not copied into it. A code ISO knows cannot be added: `EUR`
meaning something else on one server is a mistake waiting to be read by
another. The places decide how every amount in the currency is rounded, so
they do not change once anything is written in it, and a currency something is
written in cannot be removed. The name can always change.

**A base currency is a reading, never a unit of account.**
`settings.base_currency` is empty until somebody who keeps the pay chooses
one. With it, every total carries `in_base` beside the amounts in their own
currencies. Nothing is stored in it, and nothing is frozen in it: a close
keeps what was earned, in the currency it was earned in (ADR 0032). So the
base can be changed on any day, and a rate can be entered for a day long
closed, and neither moves anybody's money.

**Each amount is converted at its own date's rate**, and the sum is rounded
once. A day in November is worth November's rate whenever it is asked about,
so a month comes to the sum of its weeks. Converting a total at today's rate
would give last year's payroll another figure every morning. A person's
monthly figure on a closed period still reads the rates of its dates, not the
day it was paid: which rate the payment itself was made at is the
bookkeeper's to know, and not something the server is told.

**What has no rate is listed, not dropped.** `in_base.without_rate` names each
currency that could not be converted and how much of it there is. A total that
quietly left the guaranies out would be a smaller number that looks complete.

**A rate is kept as it was stated.** The European Central Bank prices one euro
in every other currency; the Bank of Russia prices every other currency in
roubles. Turning the figures round before storing them would add digits nobody
published. A rate is found by the pair either way round, or through one
currency both sides have a rate with - through one, and no further: a longer
chain finds a figure where nobody gave one. The newest rate that had started
by the date wins, and of two for one date the one somebody entered, since they
had the bank's before them when they did.

An entered rate therefore holds until the bank's next table. That is what
entering one is for: a day the bank said nothing about, or a currency it does
not price. An installation that settles on its own rates leaves the bank off.

**A bank is asked only where the operator named one.** `KASL_RATES` is `ecb`
or `cbr`, and unset means the server asks nobody for anything. What it asks
for is a table for some dates, whole. Asking for the currencies in use would
tell a bank what this team is paid in; asking for all of them tells it that a
server exists. The variable is in the environment and not on a screen, like
the webhook destinations: whether a server calls out is its operator's
decision, not a bookkeeper's.

What a bank said for a day is kept and never asked for again. The gaps are
found from what is kept: from the newest table to today, and back from the
oldest to the first day anybody's money is dated, two years at most. A stretch
is written whole or not at all, newest first, so an interrupted fetch leaves
no hole behind it.

**Nobody is told about a rate.** An entered rate is in the audit log with its
figure. It is not anybody's pay, which is what the log leaves out (ADR 0027).

## Consequences

- Every answer with a total grows an `in_base`, absent while no base is set,
  so an installation that never sets one reads what it read before.
- The rates are read once for a request and only for the currencies in use: a
  team of two hundred is not two hundred readings.
- A backup carries the currencies and the rates, the bank's included: a
  restored server reads the same totals before it has asked anybody.
- Restoring a backup from before 0.38 leaves both empty and no base set.
- An amount in a currency added here is as good as any other: it is raised by
  a percent, closed with a period and totalled like the rest.
- A currency ISO retires goes on being read as before, in the places it had.
- Reports and metrics that compare departments (v0.44) read `in_base` and
  need no conversion of their own.
