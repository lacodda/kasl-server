# 0044. Two channels, and a server moves within its own

Date: 2026-12-31

Status: Accepted

## Context

The next major version will be made in the open, as alphas beside a stable
line that goes on. Three places in the release would have treated an alpha as
the newest release there is: the image workflow gave `latest` to whatever was
tagged last, the release page would have been the project's latest, and a
stand moved every installation it has to the version being deployed.

An installation that follows `latest` upgrades when its image is pulled, and an
upgrade migrates the database. There is no way back from that but a backup
restored into an empty one, so a team could have found itself on an alpha for
having typed `docker compose pull`.

## Decision

- **`latest` is the newest finished release, `alpha` the newest of anything.**
  `tools/image-tags.sh` decides from the versions released, not from the moment
  of the run: an older release published again takes neither name. A finished
  release newer than every alpha takes both, so whoever follows `alpha` arrives
  at the version it led to.
- **The page of an alpha is marked a pre-release**, which is what keeps "latest
  release" pointing at a finished one.
- **A stand names the channel of each installation** - `stable:/srv/kasl`,
  `alpha:/srv/kasl-demo` - and `tools/stand/stand.sh` moves only those the
  version is for. None is moved to an older version than it runs.
- **`--check` asks each one for what its channel should have it run**, so a
  deploy that brought an alpha to the demo is a success with the team's server
  still on the stable release, and a failure if it moved.

## Consequences

- Until there is an alpha nothing changes: a finished release is for both
  channels, and `latest` and `alpha` name the same image.
- The server never asks what channel it is on, and never upgrades itself.
- Versions are ordered by `sort -V`, with the dash of a pre-release turned to a
  tilde. That is GNU's order, which the runner and a Debian stand have; the
  `sort` of busybox does not know the tilde, so neither script belongs inside an
  Alpine container.
