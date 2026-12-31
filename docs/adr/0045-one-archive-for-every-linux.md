# 0045. One archive for every Linux

Date: 2026-12-31

Status: Accepted

## Context

An installation is a container, and most never see the archives on the release
page. Those who do have a reason: a server with no Docker, a package of their
own. The archives were built on GitHub's newest Ubuntu and asked for its glibc,
so they did not start on Debian 12 or Ubuntu 22.04, and nothing here would have
said so: they were built on a tag alone, and started by nobody.

## Decision

- **The Linux archives are linked statically**, `x86_64-unknown-linux-musl` and
  `aarch64-unknown-linux-musl`. They ask for a kernel and nothing else.
- **One workflow builds them**, `build.yml`, on every push and on a tag. It
  starts each one on an old Debian, an old Ubuntu, Fedora and Alpine, against a
  database, and asks for `/health` and for the page.
- **They take their memory from mimalloc.** musl's own allocator holds one lock
  for every thread, and a server is all threads; a neighbour of the line
  measured a third less processor time a request on a Raspberry Pi.
- **The container keeps its Debian.** It brings its own glibc and is built for
  itself.

## Consequences

- The names on the release page change, `-gnu` to `-musl`. Nothing downloads
  them by name: the server does not update itself, and the upgrade script pulls
  an image.
- musl looks names up in `/etc/hosts` and DNS by itself, without what glibc
  loads for it: a database named over mDNS (`.local`) or by a directory service
  is not found by the archive, and is by a build with `cargo install`.
