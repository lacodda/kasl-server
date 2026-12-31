#!/bin/sh
# Says which moving names an image takes beside its own version. The versions
# released so far come on stdin, one a line, this one among them:
#
#   git tag -l 'v*' | sh tools/image-tags.sh 0.39.0
#
# `latest` is the newest finished release and `alpha` the newest of anything,
# so whoever follows `latest` never wakes up on an alpha, and an old release
# published again moves nobody back.
set -eu

version=${1#v}

# A dash sorts after nothing at all, so 2.0.0-alpha.1 would come out newer than
# 2.0.0; a tilde sorts before it, which is the order releases have.
newest() { sed 's/-/~/' | sort -V | tail -n 1 | sed 's/~/-/'; }

released=$(sed -n 's/^v\{0,1\}\([0-9][0-9.]*\)$/\1/p; s/^v\{0,1\}\([0-9][0-9.]*-[0-9A-Za-z.]*\)$/\1/p')
[ "$(printf '%s\n' "$released" | grep -v - | newest)" != "$version" ] || echo latest
[ "$(printf '%s\n' "$released" | newest)" != "$version" ] || echo alpha
