#!/usr/bin/env bash
# End to end with the files that GitHub Releases serve, as a user gets them: download taco-setup (Linux) or
# TacoSetup.exe (Windows VM), run it, install the editor workload, start the editor once, uninstall. Run on LAPTOP-MZ1.
#
#   scripts/e2e-published.sh [--release preview|latest] [--linux] [--windows]
#
# --release  preview (default) or latest, the stable release.
# Without --linux and --windows both run. The Windows part uses the VM `taco-win11` (see windows-vm-test.sh) and leaves
# a picture of the window in docs/screenshots/bootstrapper-window.png.
# Both parts use their own install folder and settings folder (TACO_CONFIG_DIR); the node and the group of the machine
# are not touched. The programs come from the published release, so nothing is built here.
set -uo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
release=preview; linux=0; windows=0
while [ $# -gt 0 ]; do
    case "$1" in
        --release) shift; release="$1" ;;
        --linux) linux=1 ;;
        --windows) windows=1 ;;
    esac
    shift
done
[ "$linux$windows" = 00 ] && { linux=1; windows=1; }
fail=0
check() { # description command...
    local what="$1"; shift
    if "$@" >/dev/null 2>&1; then echo "ok: $what"; else echo "FAIL: $what"; fail=1; fi
}
if [ "$release" = latest ]; then base=https://github.com/object-pl/taco-installer/releases/latest/download
else base="https://github.com/object-pl/taco-installer/releases/download/$release"; fi

if [ "$linux" = 1 ]; then
    echo "== Linux: $base/taco-setup"
    dir="$HOME/work/e2e-published"
    # A home of its own: the launchers, the autostart file, the install folder and the settings of the user stay as they are.
    home="$dir/home"; root="$home/.local/share/taco"

    rm -rf "$dir"; mkdir -p "$home"
    curl -fsSL --retry 3 -o "$dir/taco-setup" "$base/taco-setup" || { echo "FAIL: download"; exit 1; }
    chmod +x "$dir/taco-setup"
    echo "downloaded $(stat -c %s "$dir/taco-setup") bytes, sha256 $(sha256sum "$dir/taco-setup" | cut -d' ' -f1)"
    # No --channel: the program follows the channel it was built for. --no-start: the window needs a display.
    env -u XDG_DATA_HOME -u XDG_CONFIG_HOME -u TACO_CONFIG_DIR HOME="$home" "$dir/taco-setup" --no-start || { echo "FAIL: taco-setup"; exit 1; }
    installer="$(ls -d "$root"/installer/*/ | head -1)taco-installer"
    check "the installer package is installed" test -x "$installer"
    "$installer" --version
    env -u XDG_DATA_HOME -u XDG_CONFIG_HOME -u TACO_CONFIG_DIR HOME="$home" "$installer" --quiet install --workload editor || { echo "FAIL: install"; exit 1; }
    env -u XDG_DATA_HOME -u XDG_CONFIG_HOME -u TACO_CONFIG_DIR HOME="$home" "$installer" list
    for _ in $(seq 1 20); do [ -x "$home/.local/bin/taco" ] && break; sleep 0.5; done
    check "the editor launcher exists" test -x "$home/.local/bin/taco"
    echo "== Linux: start the editor once"
    if [ -z "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ] && [ -S "/run/user/$(id -u)/wayland-0" ]; then
        export WAYLAND_DISPLAY=wayland-0 XDG_RUNTIME_DIR="/run/user/$(id -u)"
    fi
    if [ -n "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ]; then
        HOME="$home" TACO_EXIT_AFTER=40 timeout 90 "$home/.local/bin/taco" 2>&1 | tail -2
        [ "${PIPESTATUS[0]}" = 0 ] && echo "ok: the editor ran 40 frames and ended" || { echo "FAIL: the editor"; fail=1; }
    else
        echo "skipped: no display"
    fi
    echo "== Linux: uninstall"
    env -u XDG_DATA_HOME -u XDG_CONFIG_HOME -u TACO_CONFIG_DIR HOME="$home" "$installer" uninstall --all
    check "the launchers are gone" bash -c "! ls \"$home/.local/bin\" | grep -q ^taco"
    check "no program of the install runs" bash -c "! pgrep -f '$root/[p]ackages/' >/dev/null"
    check "the install folder holds no package" bash -c "! ls '$root/packages' 2>/dev/null | grep -q ."
    rm -rf "$dir"
fi

if [ "$windows" = 1 ]; then
    echo "== Windows VM: $base/TacoSetup.exe"
    export LIBVIRT_DEFAULT_URI=qemu:///session
    vm="${WINVM_NAME:-taco-win11}"; port="${WINVM_SSH_PORT:-2223}"; key="${WINVM_KEY:-$HOME/.ssh/taco-win-vm}"
    sshopts=(-i "$key" -p "$port" -o BatchMode=yes -o ConnectTimeout=5 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR)
    vmssh() { ssh "${sshopts[@]}" taco@127.0.0.1 "$@"; }
    vmscp() { scp -q -r -i "$key" -P "$port" -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR "$@"; }
    started=0
    if [ "$(virsh domstate "$vm" 2>/dev/null)" != "running" ]; then
        virsh start "$vm" >/dev/null || { echo "FAIL: cannot start $vm"; exit 1; }
        started=1
    fi
    for _ in $(seq 1 90); do vmssh 'exit 0' 2>/dev/null && break; sleep 5; done
    vmssh 'exit 0' 2>/dev/null || { echo "FAIL: no ssh to the VM"; exit 1; }
    vmssh 'while (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Sleep -Seconds 2 }' || true
    tmp="$(mktemp -d)"; sed 's/$/\r/' "$repo/scripts/windows-e2e/e2e-published.cmd" > "$tmp/e2e-published.cmd"  # batch files want CRLF
    vmscp "$tmp/e2e-published.cmd" "taco@127.0.0.1:C:/taco/e2e-published.cmd" || { echo "FAIL: scp"; exit 1; }; rm -rf "$tmp"
    vmscp "$repo/scripts/windows-e2e/e2e-screenshot.ps1" "taco@127.0.0.1:C:/taco/e2e-screenshot.ps1" || { echo "FAIL: scp"; exit 1; }
    vmssh "Remove-Item -Force C:\\taco\\e2e-pub-result.txt -ErrorAction SilentlyContinue; schtasks /Create /TN taco-e2e-pub /TR \"C:\\taco\\e2e-published.cmd $release\" /SC ONCE /ST 00:00 /RU taco /IT /F | Out-Null; schtasks /Run /TN taco-e2e-pub | Out-Null" >/dev/null 2>&1
    finished=0
    for _ in $(seq 1 300); do
        vmssh 'if ((Test-Path C:\taco\e2e-pub-result.txt) -and (Select-String -Path C:\taco\e2e-pub-result.txt -Pattern "^done" -Quiet)) { exit 0 } else { exit 1 }' 2>/dev/null && { finished=1; break; }
        sleep 2
    done
    vmssh 'schtasks /Delete /TN taco-e2e-pub /F | Out-Null' >/dev/null 2>&1
    result="$(vmssh 'Get-Content C:\taco\e2e-pub-result.txt' 2>/dev/null | tr -d '\r')"
    echo "$result"
    vmssh 'Get-Content C:\taco\e2e-pub-editor.txt' 2>/dev/null | head -5
    mkdir -p "$repo/docs/screenshots"
    vmscp "taco@127.0.0.1:C:/taco/e2e-pub-window.png" "$repo/docs/screenshots/bootstrapper-window.png" || { echo "FAIL: no screenshot"; fail=1; }
    [ "$finished" = 1 ] || { echo "FAIL: the Windows run did not finish"; fail=1; }
    for want in "window started" "install=0" "editor=0" "uninstall=0" "running taco-tray"; do
        echo "$result" | grep -q "^$want" || { echo "FAIL: Windows: no '$want'"; fail=1; }
    done
    echo "$result" | grep -qE "still running|left over|FAIL" && { echo "FAIL: Windows: see the lines above"; fail=1; }
    [ "$started" = 1 ] && { vmssh 'shutdown /s /t 0' >/dev/null 2>&1 || virsh shutdown "$vm" >/dev/null 2>&1; }
fi

[ "$fail" = 0 ] && echo PASS || echo FAIL
exit "$fail"
