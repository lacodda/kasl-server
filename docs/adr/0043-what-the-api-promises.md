# 0043. What the API promises, and what holds it to that

Date: 2026-12-31

Status: Accepted

## Context

`/api/v1` has been called a promise since the first agent shipped, and kasl
relies on it: an agent is updated when its owner decides to. In 1.0 the promise
is everybody's, for every route and not only the agents'.

Nothing checked it. Each route has tests of what it does, and those say `body[
"worked_seconds"]` where they need it; a field nobody's test names could be
renamed with the struct it sits in, and the first to notice would be somebody's
script. Who may call a route was written in the handler, in its tests and
nowhere a reader could find it. The reference described a route on the page of
the subject it belongs to, and there was no list to miss it from.

## Decision

**Within `v1`, answers and requests only grow.** An answer may gain a field. A
request may gain a field that can be left out. Nothing is removed, renamed or
given another type, a status keeps its meaning, and nobody who was let in is
turned away. A new value of an enumeration - a kind of notice, a state of a
period - is an addition, so a reader has to have something to do with one it
does not know. Anything else is `/api/v2`, beside this one for as long as
released agents call it.

**One test asks every route.** It reads the routes out of the router's source,
sends each a request over the demo's data as each kind of caller - nobody, an
agent, an employee, a manager, a person with access to pay, an administrator -
and compares three things with what is written down:

- the routes, with the rows of the reference page `every-endpoint.md`;
- who was let in, with that page's words for it;
- the shape of the answer - every field, its type, the status - with
  `tests/fixtures/api-v1.json`.

A field gone, or of another type, fails with its name. A new one fails too, and
is recorded by running the test with `KASL_BLESS=1`: adding to a promise is
done on purpose. The command adds and never removes.

**The list of routes is a page, not a generated file.** What a route is for has
to be written by somebody. An OpenAPI document was considered: it would describe
types nobody here consumes a generator for, from attributes that are one more
thing to keep in step, and it would still need this test to be true.

## Consequences

- Whether a field may be `null` is not checked. It depends on the day the demo
  is seeded, and a test that fails on some Mondays is worse than none; that a
  field may be empty is said on the page of its subject.
- What the demo never fills is known by its name and not by its type. The test
  makes some of it itself; what is left is 81 fields of 1940.
- `/api/bi/v1` keeps its own rule, its columns only added at the end (ADR
  0025), and `/metrics` its own (ADR 0026).
