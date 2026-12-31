# 0039. One provider of cryptography, and it is aws-lc-rs

Date: 2026-12-31

Status: Accepted

## Context

rustls leaves the arithmetic to a provider. This server had one, `ring`, chosen
in 0.27 because it is what sqlx linked and because the other, `aws-lc-rs`, brings a C library
to compile (ADR 0019). rustls 0.23.48 deprecated `ring`: it has no
post-quantum key exchange. A connection recorded today and kept until somebody
can break elliptic curves is read then, and what this server sends is names,
hours and - to a database on another machine - pay.

Two providers in one process is not a middle way. rustls names its default only
when exactly one is linked; with both, the first connection that did not choose
panics, at run time, in whichever crate forgot.

## Decision

**`aws-lc-rs` for everything**: the database, webhooks, and the banks' tables.
`prefer-post-quantum` puts X25519MLKEM768 first in what is offered, and a peer
that does not know it answers with X25519 as before.

**`ring` is refused in `deny.toml`**, so a dependency that brings it back is a
red audit rather than a panic on somebody's server.

**The roots stay compiled in**, as they were: what the server trusts does not
depend on what the host has installed.

**The image is built on every architecture without being published**, by running
its workflow from a branch. Only a tag publishes. Before this, running it by
hand from `main` moved `latest` to an unreleased build.

## Consequences

- A build needs a C compiler: every image and runner used here has one, and
  Windows takes assembled objects that ship with the crate.
- The first message of a TLS connection grows from some 250 bytes to about 1500.
  A middlebox that cannot take a handshake in two packets will show itself as a
  timeout, as it does to every current browser.
