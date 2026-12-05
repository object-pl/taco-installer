#!/usr/bin/env bash
# Makes the release files of one target from a cargo `release` folder (docs/release.md).
#
#   scripts/package-release.sh <target> <version> <release-dir> <out-dir>
#
# <target> is x86_64-pc-windows-msvc or x86_64-unknown-linux-gnu. Writes to <out-dir>:
#   taco-installer-<version>-<target>.zip (Windows) or .tar.zst (Linux)
#       the installer package of the feed's `installer` block: taco-installer and taco-installer-window at the top
#       level, with LICENSE and licenses/ (the font and icon licences of the window); the Linux one also holds
#       share/icons/hicolor (the icon of the launcher)
#   TacoSetup.exe (Windows) or taco-setup (Linux)
#       the bootstrapper, a copy of taco-setup
set -euo pipefail

target="$1" version="$2" release="$3" out="$4"
repo="$(cd "$(dirname "$0")/.." && pwd)"

case "$target" in
    *windows*) ext=.exe; archive=zip; setup=TacoSetup.exe ;;
    *) ext=""; archive=tar.zst; setup=taco-setup ;;
esac

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
for f in taco-installer taco-installer-window; do cp "$release/$f$ext" "$stage/$f$ext"; done
cp "$repo/LICENSE" "$stage/LICENSE"
mkdir "$stage/licenses"
cp "$repo"/crates/window/assets/fonts/LICENSE-*.txt "$stage/licenses/"
# The Linux package also carries the icon of the installer for the icon theme (assets/hicolor, made with `make-icon`);
# the installer copies it to ~/.local/share/icons. Windows has the icon inside the .exe.
if [ -z "$ext" ]; then
    mkdir -p "$stage/share/icons"
    cp -r "$repo/assets/hicolor" "$stage/share/icons/hicolor"
fi

mkdir -p "$out"
out="$(cd "$out" && pwd)"
name="taco-installer-$version-$target.$archive"
rm -f "$out/$name"
if [ "$archive" = zip ]; then
    (cd "$stage" && 7z a -tzip -bso0 "$out/$name" .)
else
    tar -C "$stage" -I 'zstd -19 -T0' -cf "$out/$name" .
fi
cp "$release/taco-setup$ext" "$out/$setup"
echo "$out/$name"
echo "$out/$setup"
