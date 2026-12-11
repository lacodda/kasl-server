# 0034. The team's pay on screen

Date: 2026-12-11

Status: Accepted

## Context

Five versions of the finance milestone have no screen: terms, overtime,
piecework, bonuses, deductions and pay periods are all API only. This one
gives them to whoever keeps the pay. Two things the API could not do come with
the screens. Reading the team costs two requests per person. And a raise for
twenty people is twenty requests, any of which can fail.

Four questions stood before the code.

**Who is shown the screens.** The web UI decides what to draw by role, and the
finance privilege is apart from every role (ADR 0033).

**How the team is read at once.** The per-person routes write an audit entry
each, so a list built on them would write two per person every time it opens.

**What a change for several people is.** A thing of its own with a name and an
undo, or the same versions and entries a holder would have recorded one by
one. And what happens to the people it does not fit.

**Who hears that somebody can read their pay.** The manifest lists the holders
(ADR 0033), but only to a person who opens it.

## Decision

**The screens follow the privilege, not the role.** The section is drawn from
`identity.finance`, so a bookkeeper who is an employee gets it and an
administrator without the privilege does not. The one exception is the access
screen: `/auth/me` also answers `may_give_finance`, computed by the rule the
route enforces, which is true for an administrator while nobody active holds
the privilege. The UI does not restate the rule; it would be a second copy free
to disagree with the first.

**One read for the team, one audit entry for the read.**
`GET /api/v1/finance/overview?from&to` answers each person's terms in force,
the version that takes over next, their totals over the range, and the range's
totals for everybody. The figures come from the functions the per-person
routes use. The entry is `pay_overview.viewed`, with the range and how many
people it covered. The log keeps answering "who looked at my pay": an overview
is everybody's pay, and an entry per person per page load would bury the
entries that mean somebody opened one person.

**Totals are added on the server.** Money is a decimal string on the wire
because a JSON number is a float in a browser (ADR 0027). A browser adding the
strings up would have to make them floats first. So the overview and the
detail of a closed period carry the sums, currency by currency.

**A change for several people writes what a change for one writes.**
`POST /api/v1/finance/pay-terms` and `/finance/adjustments` record a version or
an entry per person, with an audit entry per person. No batch is stored:
nobody's pay is a property of a group, and a correction is always of one
person's version. A raise starts from the version in force on its date and
keeps that version's basis, currency and overtime.

**All of them or none.** One transaction. A person the change does not fit - no
terms to raise, a hundred a month for somebody paid by the hour - refuses the
whole request, naming them. Recording the rest would leave somebody to work
out who was missed.

**It cannot be made twice.** A percent compounds, and a request is sent twice
more easily than a decision is made twice. Anybody with a version starting on
that date already is refused, and the people are locked while it is checked, so
two requests at once end the same way. A bonus equal in date, kind, amount,
currency and reason to one that counts already is refused too; two bonuses
really meant differ in their reason. The one-person routes keep no such rule:
there a second version on the same date is how a mistake is corrected.

**The preview is the same code.** `dry_run` runs the change and stops before
writing. It answers everybody's rate before and after, the reason beside each
person it does not fit, and the date a version recorded already takes over.

**An amount names its currency and basis.** "Raise by 100" is a sentence about
one kind of pay. A percent needs neither.

**Everybody is told when the list of holders changes.** A new notification
kind, `pay_access.changed`, goes to every active person: somebody can now read
your pay, or no longer can, with the names of everybody who can after it. The
person concerned is told it as theirs. It is written from the list before and
after, inside the transaction of every writer that can change it: the route
that gives and withdraws the privilege, the switch that deactivates an account
or brings it back, and the two provisioning paths that activate one. A holder
brought back by `KASL_AGENTS` reads the pay again as surely as one given it by
hand, and a notice tied to one route would have missed that.

## Consequences

- The log cannot be filtered by person to find overview reads: they have no
  target. The audit log's documentation says to look at `pay_overview.viewed`
  as well.
- The overview derives open dates for each person with anything in the range.
  People with nothing there are answered without it.
- A raise for people of several bases or currencies by an amount is several
  requests, one per kind of pay.
- The section is a sixth destination for a manager who also keeps the pay. Six
  cells fit the phone's bar at 320px, 53px each, with **The month** shortened
  to **Month** there; a seventh would not. In the header six tabs fit from
  768px, so the bar now stays until then instead of 640px.
- An upgrade tells nobody about holders they already had: the notice is about
  a change, and the manifest is where the standing list is.
- A notice about a person's own new terms is not here. It belongs with the
  screen a person reads their own pay on (v0.38).
