#!/bin/sh
# Signs the test fixtures with a new throwaway key. Needs minisign.
set -eu
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -r "$work"' EXIT
minisign -G -W -f -p test.pub -s "$work/key" >/dev/null
{
    echo "NARu-paint update 1"
    echo "channel test"
    echo "version 1.2.0"
    echo "file any $(wc -c <payload.sh) $(sha256sum payload.sh | cut -d' ' -f1) payload.sh"
} >"$work/body"
minisign -S -W -s "$work/key" -m "$work/body" -x "$work/sig" -t "test fixture" >/dev/null
cat "$work/sig" "$work/body" >update.txt
