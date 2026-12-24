#!/bin/sh
# Signs a published release and offers it to installed copies as an update.
# Usage: scripts/publish-update.sh v0.0.4
#
# Only files that GitHub Actions built from the commit tagged in this clone are signed.
set -eu

tag=${1:?usage: $0 vX.Y.Z}
key=${NARU_UPDATE_KEY:-$HOME/.minisign/naru-paint.key}
repo=ALEX-gena/NARu-paint
channel=update-test
root=$(cd "$(dirname "$0")/.." && pwd)
public=$(sed -n 's/^const PUBLIC_KEY: &str = "\(.*\)";$/\1/p' "$root/apps/naru-paint/src/update.rs")

commit=$(git -C "$root" rev-parse --verify "$tag^{commit}")
git --no-pager -C "$root" log -1 --format="%h %ad %an: %s" "$commit"

work=$(mktemp -d)
trap 'rm -r "$work"' EXIT
cd "$work"

gh release download "$tag" --repo "$repo" --dir assets
(cd assets && sha256sum --check --strict SHA256SUMS)

{
    echo "NARu-paint update 1"
    echo "channel test"
    echo "version ${tag#v}"
    for target in x86_64-pc-windows-msvc x86_64-unknown-linux-gnu; do
        asset=naru-paint-$tag-$target
        case $target in *windows*) asset=$asset.exe ;; esac
        gh attestation verify "assets/$asset" --repo "$repo" \
            --signer-workflow "$repo/.github/workflows/release.yml" \
            --source-ref "refs/tags/$tag" --source-digest "$commit" \
            --deny-self-hosted-runners >&2
        size=$(stat -c %s "assets/$asset")
        hash=$(sha256sum "assets/$asset" | cut -d' ' -f1)
        echo "file $target $size $hash $asset"
    done
} >body
test "$(grep -c "^file " body)" -eq 2

echo
cat body
echo
minisign -S -s "$key" -m body -x signature -t "NARu-paint $tag"
minisign -V -q -P "$public" -m body -x signature
cat signature body >update.txt

if ! gh release view "$channel" --repo "$repo" >/dev/null 2>&1; then
    gh release create "$channel" --repo "$repo" --prerelease --title "Update information" \
        --notes "Read by installed copies of NARu-paint. Download the program from a versioned release."
fi
gh release upload "$channel" update.txt --repo "$repo" --clobber
echo "$tag is now offered as an update."
