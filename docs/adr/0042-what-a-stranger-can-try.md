# 0042. What a stranger can try, and what a browser is told

Date: 2026-12-31

Status: Accepted

Extends [ADR 0007](0007-sessions-and-the-first-admin.md).

## Context

An audit of the server before its API is promised for good. What it holds is
hours and pay, and it is often one of several things on one machine. Sessions,
tokens and passwords were stored as they should be. What was missing was what
happens before anybody is signed in, and around the page:

- A password could be guessed as fast as the server answered, and its floor is
  eight characters.
- Each guess cost nineteen megabytes and some tens of milliseconds, on the
  threads that answer everybody else.
- `SameSite=Strict` was taken to leave no other page a way in (ADR 0007). A
  site is a host, whatever the port: the next application on the same machine
  is the same site, and its page could send a change with this one's cookie.
- For the same reason two installations on one machine shared one cookie, and
  signing in to the demo signed a person out of the real one.
- The page never said what it may do, so a browser held it to nothing.

## Decision

**A guess waits, and nobody is locked out.** Ten wrong passwords for an address
are free. After them one attempt is taken every thirty seconds and the rest are
answered `429` with `Retry-After`, unread, until the address has been left
alone for fifteen minutes or somebody signs in. A lock would let anybody who
knows a colleague's address keep them out; a wait of half a minute is an
annoyance to a person and three thousand guesses a day to a machine.

Counted by the address typed, not by where the request came from: the server
usually stands behind a proxy, and the header naming the caller is the caller's
to write. An address nobody has is counted the same, so the wait does not say
who works here. The current password, asked for when changing it, is counted
apart from the login form: a stranger there cannot keep a person from changing
theirs.

In memory. Two servers over one database would count apart, and there are not
two; a restart forgets, and a guesser cannot ask for one.

**Hashes are taken aside and in turn**, four at once.

**A change is not taken from another page.** A request that is not a `GET` and
that the browser marks `Sec-Fetch-Site: cross-site` or `same-site` is refused
with `403`. The header is the browser's own, no script can set it, and it says
exactly what is being asked. Comparing `Origin` with `Host` instead would break
behind every proxy that rewrites the second. A request without the header is
let through: kasl, `curl`, and a browser that reached the server over plain
HTTP by a name - they send it only to an address they trust, which is one more
reason to put the server behind HTTPS.

**The session cookie carries the installation's name**, `kasl_session_` and the
first eight characters of a number each installation gives itself. The old name
is still read, so nobody is signed out by the upgrade. A restored backup keeps
the number of the server it was restored into: a copy beside the original is
another installation.

**The page may load from its own server and from nowhere else.** The policy
goes with every answer. No script written into the page runs, no other page
frames it. Styles in the page are allowed: the opening screen is painted by
some before the stylesheet arrives, and the components place themselves with
others. A style can spoil a page and cannot read it.

**What the API answers is not kept on the disk** of the computer that asked.

**The manifest names what the audit found missing from it**: the sign-ins with
the audit log, and the alerts. Both are about a person and read by somebody
else, and the page that promises to say everything stored did not say them. A
test now holds every table that names a person to a line of the manifest.

## Consequences

- Nothing here is a setting. Each is either right for every installation, or
  wrong.
- The refused attempts are not in the audit log, or it would be as long as the
  guesser is patient. The moment the wait begins is, as `auth.login_slowed`.
- A tool that embeds the web UI in a frame no longer can.
- A session is now as long in the browser as on the server: opening the page
  renews the cookie, where before it ended a fortnight after signing in however
  often it had been used.
