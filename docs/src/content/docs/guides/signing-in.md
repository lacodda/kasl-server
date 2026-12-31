---
title: Signing in
description: Email-and-password sessions for people, alongside the bearer tokens kasl agents keep using.
---

People sign in with an email and a password; kasl agents keep using their bearer
token and are unaffected by any of this.

```console
$ kasl-server admin --email boss@example.com --password '...'
admin boss@example.com is ready

$ curl -i -X POST http://127.0.0.1:8080/api/v1/auth/login \
    -H "Content-Type: application/json" \
    -d '{"email":"boss@example.com","password":"..."}'
HTTP/1.1 200 OK
set-cookie: kasl_session_1f0c9a3e=b7857303342e1a4b...; Path=/; HttpOnly; SameSite=Strict; Max-Age=1209600
{"status":"ok"}

$ curl -H "Cookie: kasl_session=b7857303342e1a4b..." http://127.0.0.1:8080/api/v1/auth/me
{"id":"de836432-5dce-4705-9344-a65b356fc662","email":"boss@example.com","display_name":"boss@example.com","role":"admin",
 "finance":true,"may_give_finance":true,"has_days":false}
```

`POST /auth/logout` ends this session, `POST /auth/logout-everywhere` ends all of
them, and `GET /auth/me` says who the caller is and whether any days are kept of
them.

Sessions are rows in the database, not signed tokens. The query per request buys
the thing a self-contained token cannot give: access ends when it is ended — the
afternoon someone leaves, not whenever their token happens to expire. A session
lasts a fortnight and each use pushes that out again; opening the page renews
the cookie with it.

An unknown email, a deactivated account and a wrong password all answer
`{"error":"wrong email or password"}`, so the login form cannot be used to find
out who works somewhere.

**The cookie names the installation.** A browser keeps cookies by host and pays
no attention to the port, so a demo beside the real server on one machine would
otherwise sign people out of it. In a script, plain `kasl_session` works as
well, as it did before 0.39, and the examples in these docs use it.

**Guessing is slow.** After ten wrong passwords in a row for one address, one
attempt is taken every half a minute and the rest are answered `429`:

```console
$ curl -i -X POST http://127.0.0.1:8080/api/v1/auth/login \
    -H "Content-Type: application/json" \
    -d '{"email":"boss@example.com","password":"..."}'
HTTP/1.1 429 Too Many Requests
retry-after: 27
{"error":"too many attempts to sign in to this account; try again in 27 seconds"}
```

Signing in clears it, and so does a quarter of an hour without attempts. Nobody
is locked out, whoever is signed in already notices nothing, and an address that
belongs to nobody is counted the same way. The
[audit log](/kasl-server/reference/the-audit-log/) has every wrong password, and
an `auth.login_slowed` for the moment the wait began.

**Another page cannot act for you.** A change that a browser says was asked for
by a page of another address - `Sec-Fetch-Site: cross-site`, or `same-site`,
which is the next application on the same machine - is refused with `403`.
Agents and scripts send no such header and are not affected.

**The first administrator** comes from `kasl-server admin` or
`KASL_ADMIN=email:password` in the environment. Running it again resets the
password and promotes the account, which is both the way back in after a
forgotten password and the way to make an admin of someone whose account already
exists because their agent has been reporting. Accounts created by `KASL_AGENTS`
have no password and cannot be signed into — they exist to own an agent's data.

Set `KASL_SECURE_COOKIES=false` when serving over plain `http://`. A `Secure`
cookie is silently dropped by the browser there, which looks exactly like login
doing nothing. The reasoning is in
[ADR 0007](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0007-sessions-and-the-first-admin.md)
and
[ADR 0042](https://github.com/lacodda/kasl-server/blob/main/docs/adr/0042-what-a-stranger-can-try.md).
