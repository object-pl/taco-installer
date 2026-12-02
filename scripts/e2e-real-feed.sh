#!/usr/bin/env bash
# One real run against the preview feed on GitHub, on Linux, with activation on: install the editor workload,
# check that the node service runs, start the editor once, uninstall and check that nothing is left.
#
#   scripts/e2e-real-feed.sh [path to taco-installer]
#
# It uses its own install folder and its own settings folder (TACO_CONFIG_DIR) below ~/work/e2e-real-feed, so
# the node of the machine and its group are not touched. It needs `systemctl --user` and, for the editor, a
# Wayland or X11 session (set WAYLAND_DISPLAY or DISPLAY); without a display the editor step is skipped.
# The installer must have the release public key compiled in.
set -uo pipefail

installer="${1:-$(cd "$(dirname "$0")/.." && pwd)/target/debug/taco-installer}"
base="$HOME/work/e2e-real-feed"
root="$base/root"
export TACO_CONFIG_DIR="$base/config"
fail=0
check() { # description command...
    local what="$1"; shift
    if "$@" >/dev/null 2>&1; then echo "ok: $what"; else echo "FAIL: $what"; fail=1; fi
}

"$installer" --root "$root" uninstall --all >/dev/null 2>&1
rm -rf "$base"; mkdir -p "$TACO_CONFIG_DIR"

echo "== install with no group: the unit is made and waits"
"$installer" --root "$root" --channel preview --quiet install --workload editor || { echo "FAIL: install"; exit 1; }
"$installer" --root "$root" list
check "the unit is enabled and not running without a group" bash -c '! systemctl --user is-active --quiet taco-node.service'
node="$(ls "$root"/packages/taco-node/*/taco-node)"
"$node" init --group-dir "$TACO_CONFIG_DIR/node" --name e2e >/dev/null || { echo "FAIL: taco-node init"; exit 1; }

echo "== install again with a group: the node starts"
"$installer" --root "$root" uninstall --all >/dev/null
"$installer" --root "$root" --channel preview --quiet install --workload editor || { echo "FAIL: second install"; exit 1; }
for _ in $(seq 1 20); do systemctl --user is-active --quiet taco-node.service && break; sleep 0.5; done
check "the node service is active" systemctl --user is-active --quiet taco-node.service
# The bracket keeps pgrep from matching the shell that runs this very check.
check "its program is from the install" bash -c "pgrep -f '$root/[p]ackages/taco-node/' >/dev/null"

echo "== start the editor once"
# Over ssh there is no display in the environment; the session of the user may still have one.
if [ -z "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ] && [ -S "/run/user/$(id -u)/wayland-0" ]; then
    export WAYLAND_DISPLAY=wayland-0 XDG_RUNTIME_DIR="/run/user/$(id -u)"
fi
if [ -n "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ]; then
    TACO_EXIT_AFTER=40 timeout 90 "$HOME/.local/bin/taco" 2>&1 | tail -2
    [ "${PIPESTATUS[0]}" = 0 ] && echo "ok: the editor ran 40 frames and ended" || { echo "FAIL: the editor"; fail=1; }
else
    echo "skipped: no display"
fi

echo "== uninstall"
"$installer" --root "$root" uninstall --all
check "the node service is not running" bash -c '! systemctl --user is-active --quiet taco-node.service'
check "the unit file is gone" test ! -e "$HOME/.config/systemd/user/taco-node.service"
check "the launchers are gone" bash -c '! ls "$HOME/.local/bin" | grep -q "^taco"'
check "no program of the install runs" bash -c "! pgrep -f '$root/[p]ackages/' >/dev/null"
rm -rf "$base"
[ "$fail" = 0 ] && echo PASS || echo FAIL
exit "$fail"
