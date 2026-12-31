---
title: Getting Started
description: From an empty machine to a person's first day on the screen - the server, an administrator, a token, and kasl pointed at it.
---

Four steps: the server, a person, their token, their kasl. The server needs
Docker and nothing else. To look around before that, run
[the demo](/kasl-server/guides/the-demo/) instead.

## 1. Start the server

```console
$ curl -o docker-compose.yml \
    https://raw.githubusercontent.com/lacodda/kasl-server/main/docker-compose.install.yml
$ printf 'POSTGRES_PASSWORD=%s\n' "$(openssl rand -base64 24)" > .env
$ docker compose up -d
$ curl http://127.0.0.1:8080/health
{"database":"ok","demo":false,"status":"ok","version":"0.38.1"}
```

The first run makes an administrator and prints the password once:

```console
$ docker compose logs server
  An administrator account was created, because this installation had none:

      email:    admin@kasl.local
      password: jdyq8ktxe5dc9y8h3s5w

  This is the only time it is shown. Sign in and change it.
```

Open `http://127.0.0.1:8080` and sign in with it. There is nothing to see yet:
an account nobody's kasl reports for has no days.

## 2. Add a person and issue their token

People and tokens are managed over the API, so this step is a terminal's. Sign
in once and keep the cookie in a file:

```console
$ curl -c admin.txt http://127.0.0.1:8080/api/v1/auth/login \
    -H "Content-Type: application/json" \
    -d '{"email":"admin@kasl.local","password":"jdyq8ktxe5dc9y8h3s5w"}'
{"status":"ok"}

$ curl -b admin.txt http://127.0.0.1:8080/api/v1/users \
    -H "Content-Type: application/json" \
    -d '{"email":"ivan@example.com","display_name":"Ivan Petrov","password":"one to hand over"}'
{"id":"40d5c46a-18f3-4b3f-8478-37d747e57260"}

$ curl -b admin.txt http://127.0.0.1:8080/api/v1/users/40d5c46a-18f3-4b3f-8478-37d747e57260/agents \
    -H "Content-Type: application/json" \
    -d '{"name":"ivan-laptop"}'
{"id":"60a1bfa4-62a8-4b4a-84af-8da523698f75","name":"ivan-laptop","token":"kasl_...",
 "notice":"this token is shown once; the server keeps only its hash"}
```

The password is what Ivan signs in with, and changes. The token is what their
kasl uses. Hand both over the way you would hand over a password, and delete
`admin.txt`.

## 3. Point their kasl at it

On Ivan's machine, where [kasl](https://github.com/lacodda/kasl) already keeps
their days:

```console
$ kasl server connect --url http://192.0.2.10:8080
$ kasl server status
Configured server: http://192.0.2.10:8080
http://192.0.2.10:8080 is kasl-server 0.38.1
Connected as Ivan Petrov (agent 'ivan-laptop')
server 0.38.1 · api v1 · ok
privacy level full: This server stores your working hours, every interruption with the reason you gave
for it, and the tasks you logged with their comments. `kasl server manifest` has the whole of it.
Pulse: off - the server is not told whether you are working right now. `kasl server pulse enable` turns it on.
```

`connect` asks for the token at a prompt and keeps it in the system's keyring.
The days recorded so far go up once:

```console
$ kasl server backfill
Sent 2026-12-29 to the server: 1 pauses, 3 tasks
Sent 2026-12-30 to the server: 1 pauses, 2 tasks
Sent 2026-12-31 to the server: 1 pauses, 3 tasks
39 sent, 0 refused, 0 still waiting
```

From then on `kasl server push` sends today, and whatever could not be sent
before it. kasl does not send a day unasked: put the command after `kasl end`, or
in the system's scheduler.

## 4. Look

Ivan signs in at the same address and sees their week. The administrator sees
everybody's. A manager is a person with the manager's role and
[a department](/kasl-server/guides/managing-the-team/) to run.

## Where to go next

- **[Installing it](/kasl-server/guides/installing-it/)** - before this holds a
  team's hours: HTTPS, a pinned version, backups.
- **[Managing the team](/kasl-server/guides/managing-the-team/)** - roles,
  departments, somebody leaving.
- **[Who sees what](/kasl-server/concepts/who-sees-what/)** - what each role
  reads, and what no role does.
- **[How a day gets here](/kasl-server/concepts/how-a-day-gets-here/)** - what
  happens between kasl and the screen.
- **[Every endpoint](/kasl-server/reference/every-endpoint/)** - the API, on one
  page.
