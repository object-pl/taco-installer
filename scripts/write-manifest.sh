#!/usr/bin/env bash
# Writes the manifest that taco-editor's feed reads (docs/release.md): the `installer` block of the feed, with the
# URL, sha256 and size of each installer package archive found in <dist-dir>.
#
#   scripts/write-manifest.sh <repo> <tag> <version> <dist-dir> <out.json>
#
# <repo> is object-pl/taco-installer, <tag> the release the archives are uploaded to (`preview` or `v0.1.0`).
# Also writes <out.json>.sha256 ("<hash>  <file name>", as sha256sum prints it).
set -euo pipefail

repo="$1" tag="$2" version="$3" dist="$4" out="$5"
base="https://github.com/$repo/releases/download/$tag"
entries=""
for archive in "$dist"/taco-installer-"$version"-*.zip "$dist"/taco-installer-"$version"-*.tar.zst; do
    [ -e "$archive" ] || continue
    name="$(basename "$archive")"
    target="${name#taco-installer-"$version"-}"
    target="${target%.zip}"
    target="${target%.tar.zst}"
    sha="$(sha256sum "$archive" | cut -d' ' -f1)"
    size="$(stat -c %s "$archive")"
    entries="$entries$(jq -cn --arg t "$target" --arg u "$base/$name" --arg s "$sha" --argjson z "$size" \
        '{($t): {url: $u, sha256: $s, size: $z}}')"$'\n'
done
[ -n "$entries" ] || { echo "no installer archives for $version in $dist" >&2; exit 1; }
printf '%s' "$entries" | jq -s --arg v "$version" '{version: $v, packages: (add)}' > "$out"
(cd "$(dirname "$out")" && sha256sum "$(basename "$out")" > "$(basename "$out").sha256")
cat "$out"
