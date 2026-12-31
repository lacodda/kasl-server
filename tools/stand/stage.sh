#!/bin/sh
# Assembles what `turnout deploy` uploads to a stand: the upgrade script, the
# version the stand is to run, and the one command that puts them to work.
# On the stand, naming the installations to move and the channel of each:
#
#   sh stand.sh stable:/path/to/installation alpha:/path/to/another
#
# Nothing is built here and no source travels: an installation runs the
# release's image from the registry, which the release has published before
# the deploy starts. The upload lands in a directory of its own rather than
# in an installation, so a deploy rolled back restores these three files and
# never an installation's .env.
#
# Taken from HEAD, not the working tree: what reaches a stand is a committed
# state, and the version is the one the manifest names - a released one.
set -eu

out=${1:-deploy}
rm -rf "$out"
mkdir -p "$out"
out=$(cd "$out" && pwd)
# git is asked from inside the repository rather than handed its path: on
# Windows a path given to git.exe from a POSIX shell is not always translated.
cd "$(dirname "$0")/../.."

git show HEAD:tools/upgrade.sh >"$out/upgrade.sh"
git show HEAD:tools/stand/stand.sh >"$out/stand.sh"
version=$(git show HEAD:Cargo.toml | sed -n 's/^version = "\(.*\)"$/\1/p' | head -n 1)
case "$version" in
    [0-9]*) ;;
    *)
        echo "Cannot read the version from HEAD:Cargo.toml" >&2
        exit 1
        ;;
esac
echo "$version" >"$out/VERSION"
echo "staged kasl-server $version into $out/"
