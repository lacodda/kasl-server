#!/bin/sh
# Moves the installations named onto the version VERSION names, each by the
# channel it follows, one after another, stopping at the first that fails.
#
#   sh stand.sh stable:/srv/kasl alpha:/srv/kasl-demo
#   sh stand.sh --check stable:/srv/kasl alpha:/srv/kasl-demo
#
# `stable` takes finished releases and `alpha` whatever is newest, so a team's
# own server never runs an alpha and the demo beside it does. Neither is moved
# back: an alpha has migrated its database, and an older server does not start
# on a newer schema. A path without a channel is stable.
#
# --check asks each one whether it answers as what its channel should have it
# run: VERSION, or what it was left on because VERSION is not for it.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
version=$(cat "$here/VERSION")
check=
[ "${1:-}" != --check ] || {
    check=1
    shift
}
[ "$#" -gt 0 ] || {
    echo "usage: sh stand.sh [--check] [stable:|alpha:]INSTALLATION..." >&2
    exit 2
}

setting() { sed -n "s/^$2=//p" "$1/.env" | tail -n 1; }
# A tilde sorts before nothing at all, where a dash sorts after it: this is
# what puts 2.0.0-alpha.1 before 2.0.0.
newest() { sed 's/-/~/' | sort -V | tail -n 1 | sed 's/~/-/'; }

# Whether VERSION is for an installation of this channel that runs that.
takes() {
    case "$1:$version" in stable:*-*) return 1 ;; esac
    case "$2" in [0-9]*) ;; *) return 0 ;; esac
    [ "$(printf '%s\n%s\n' "$2" "$version" | newest)" = "$version" ]
}

for named in "$@"; do
    case "$named" in
        stable:* | alpha:*) channel=${named%%:*} installation=${named#*:} ;;
        *) channel=stable installation=$named ;;
    esac
    running=$(setting "$installation" KASL_VERSION)
    if [ -n "$check" ]; then
        port=$(setting "$installation" KASL_PORT)
        expected=$running
        ! takes "$channel" "$running" || expected=$version
        curl -fsS --max-time 5 "http://127.0.0.1:${port:-8080}/health" | grep -q "\"version\":\"$expected\"" || {
            echo "stand: $installation does not answer as $expected ($channel)" >&2
            exit 1
        }
    elif takes "$channel" "$running"; then
        sh "$here/upgrade.sh" "$version" "$installation"
    else
        echo "stand: $installation stays on $running; $version is not for its channel, $channel"
    fi
done
