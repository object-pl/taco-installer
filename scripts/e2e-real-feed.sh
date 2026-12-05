#!/usr/bin/env bash
# One real run against the preview feed on GitHub, on Linux, with activation on: install the editor workload,
# check the launcher, its icons and the tray (started, and registered for login), start the editor once, uninstall
# and check that nothing is left.
#
#   scripts/e2e-real-feed.sh [path to taco-installer]
#
# It replaces HOME by a folder below ~/work/e2e-real-feed, so the launchers, the autostart file, the install folder
# and the settings (the node of the machine and its group) are not touched. For the editor it needs a Wayland or X11
# session (set WAYLAND_DISPLAY or DISPLAY); without a display the editor step is skipped. The installer must have
# the release public key compiled in. `scripts/e2e-linux-local.sh` does the same against a feed made on this
# machine, which also covers update and the preview channel.
set -uo pipefail

installer="${1:-$(cd "$(dirname "$0")/.." && pwd)/target/debug/taco-installer}"
base="$HOME/work/e2e-real-feed"
runtime="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
# Over ssh there is no display in the environment; the session of the user may still have one.
if [ -z "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ] && [ -S "$runtime/wayland-0" ]; then
    export WAYLAND_DISPLAY=wayland-0 XDG_RUNTIME_DIR="$runtime"
fi
rm -rf "$base"; mkdir -p "$base/home"
export HOME="$base/home"
unset XDG_DATA_HOME XDG_CONFIG_HOME TACO_CONFIG_DIR
root="$HOME/.local/share/taco"
fail=0
check() { # description command...
    local what="$1"; shift
    if "$@" >/dev/null 2>&1; then echo "ok: $what"; else echo "FAIL: $what"; fail=1; fi
}

echo "== install"
"$installer" --channel preview --quiet install --workload editor || { echo "FAIL: install"; exit 1; }
"$installer" list
check "the editor launcher exists" test -f "$HOME/.local/share/applications/pl.taco.editor.desktop"
check "the icon is in the icon theme" test -f "$HOME/.local/share/icons/hicolor/256x256/apps/taco.png"
check "the tray starts at login" test -f "$HOME/.config/autostart/taco-tray.desktop"
check "the command taco is linked" test -L "$HOME/.local/bin/taco"
# The bracket keeps pgrep from matching the shell that runs this very check.
check "the tray runs from the install" bash -c "for _ in \$(seq 1 20); do pgrep -f '$root/[p]ackages/taco-node/' >/dev/null && exit 0; sleep 0.5; done; exit 1"

echo "== start the editor once"
if [ -n "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ]; then
    TACO_EXIT_AFTER=40 timeout 90 "$HOME/.local/bin/taco" 2>&1 | tail -2
    [ "${PIPESTATUS[0]}" = 0 ] && echo "ok: the editor ran 40 frames and ended" || { echo "FAIL: the editor"; fail=1; }
else
    echo "skipped: no display"
fi

echo "== uninstall"
"$installer" uninstall --all
check "the launcher is gone" test ! -e "$HOME/.local/share/applications/pl.taco.editor.desktop"
check "the autostart file is gone" test ! -e "$HOME/.config/autostart/taco-tray.desktop"
check "the launchers are gone" bash -c '! ls "$HOME/.local/bin" | grep -q "^taco"'
check "no program of the install runs" bash -c "! pgrep -f '$root/[p]ackages/' >/dev/null"
rm -rf "$base"
[ "$fail" = 0 ] && echo PASS || echo FAIL
exit "$fail"
