#!/usr/bin/env bash
# Runs the tests of the installer on the Windows VM `taco-win11`. Meant for LAPTOP-MZ1 (see
# scripts/windows-vm/README.md in taco-editor for the VM and its ssh key).
#
#   scripts/windows-vm-test.sh [--keep-running] [--screenshots] [--only engine|cli|window] [--e2e]
#
# Cross-builds the Windows programs and test executables with cargo xwin, starts the VM when it is off,
# copies them with the feature files to C:\taco\installer-test, and runs the engine tests, the Gherkin features
# of the programs and the Gherkin features of the window there. The features write only below a temporary
# folder, plus the HKCU Run, Uninstall and Path values that they remove again. With --screenshots the window's
# screenshot feature runs too and the pictures are copied to docs/screenshots. With --e2e one real run follows
# against the preview feed on GitHub, with the release key compiled into the installer. Results are printed; the exit code is 0 when all pass.
set -uo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
vm="${WINVM_NAME:-taco-win11}"
port="${WINVM_SSH_PORT:-2223}"
key="${WINVM_KEY:-$HOME/.ssh/taco-win-vm}"
keep=0; shots=0; only=""; e2e=0
while [ $# -gt 0 ]; do
    case "$1" in
        --keep-running) keep=1 ;;
        --screenshots) shots=1 ;;
        --only) shift; only="$1" ;;
        --e2e) e2e=1 ;;
    esac
    shift
done
export LIBVIRT_DEFAULT_URI=qemu:///session
export PATH="$HOME/app2-bin:$HOME/.cargo/bin:$PATH"
export PKG_CONFIG_PATH="$HOME/fc-prefix/pkgconfig:${PKG_CONFIG_PATH:-}"
target="${CARGO_TARGET_DIR:-$repo/target}"
triple=x86_64-pc-windows-msvc
sshopts=(-i "$key" -p "$port" -o BatchMode=yes -o ConnectTimeout=5 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR)
vmssh() { ssh "${sshopts[@]}" taco@127.0.0.1 "$@"; }
vmscp() { scp -q -r -i "$key" -P "$port" -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR "$@"; }
started=0
finish() {
    if [ "$started" = 1 ] && [ "$keep" != 1 ]; then
        vmssh 'shutdown /s /t 0' >/dev/null 2>&1 || virsh shutdown "$vm" >/dev/null 2>&1
    fi
}
trap finish EXIT

cd "$repo"
export RUSTFLAGS="${RUSTFLAGS:-} -C target-feature=+crt-static -C link-arg=/IGNORE:4099"
cargo xwin build -j4 --target "$triple" -p taco-installer -p taco-installer-window -p taco-setup || { echo "FAIL: build"; exit 1; }
# The stand-in for adb that the scenarios of the Android app run against.
cargo xwin build -j4 --target "$triple" -p taco-installer --example fake_adb || { echo "FAIL: build fake_adb"; exit 1; }

# The executable of one test target, from cargo's JSON messages.
test_exe() { # cargo test arguments...
    cargo xwin test -j4 --target "$triple" "$@" --no-run --message-format json 2>/dev/null \
        | sed -n 's/.*"executable":"\([^"]*\)".*/\1/p' | sort -u | head -1
}
engine_unit=$(test_exe -p taco-installer-engine --lib)
engine_flow=$(test_exe -p taco-installer-engine --test flow)
cli_acceptance=$(test_exe -p taco-installer --test acceptance)
window_acceptance=$(test_exe -p taco-installer-window --test acceptance)
for t in "$engine_unit" "$engine_flow" "$cli_acceptance" "$window_acceptance"; do
    [ -n "$t" ] || { echo "FAIL: a test executable is missing"; exit 1; }
done

if [ "$(virsh domstate "$vm" 2>/dev/null)" != "running" ]; then
    virsh start "$vm" >/dev/null || { echo "FAIL: cannot start $vm"; exit 1; }
    started=1
fi
for _ in $(seq 1 90); do vmssh 'exit 0' 2>/dev/null && break; sleep 5; done
vmssh 'exit 0' 2>/dev/null || { echo "FAIL: no ssh to the VM"; exit 1; }
vmssh 'while (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Sleep -Seconds 2 }' || true

vmssh 'Remove-Item -Recurse -Force C:\taco\installer-test -ErrorAction SilentlyContinue; New-Item -ItemType Directory -Force C:\taco\installer-test | Out-Null' >/dev/null
for exe in taco-installer.exe taco-installer-window.exe taco-setup.exe; do
    vmscp "$target/$triple/debug/$exe" "taco@127.0.0.1:C:/taco/installer-test/" || { echo "FAIL: scp $exe"; exit 1; }
done
vmscp "$repo/tests/features" "taco@127.0.0.1:C:/taco/installer-test/features" || { echo "FAIL: scp features"; exit 1; }
vmscp "$target/$triple/debug/examples/fake_adb.exe" "taco@127.0.0.1:C:/taco/installer-test/" || { echo "FAIL: scp fake_adb.exe"; exit 1; }
vmscp "$engine_unit" "taco@127.0.0.1:C:/taco/installer-test/engine-unit.exe" || { echo "FAIL: scp"; exit 1; }
vmscp "$engine_flow" "taco@127.0.0.1:C:/taco/installer-test/flow.exe" || { echo "FAIL: scp"; exit 1; }
vmscp "$cli_acceptance" "taco@127.0.0.1:C:/taco/installer-test/acceptance.exe" || { echo "FAIL: scp"; exit 1; }
vmscp "$window_acceptance" "taco@127.0.0.1:C:/taco/installer-test/window-acceptance.exe" || { echo "FAIL: scp"; exit 1; }

fail=0
run() { # name exe [env assignments in PowerShell syntax]
    echo "== $1"
    vmssh "\$env:TACO_INSTALLER_EXE='C:\taco\installer-test\taco-installer.exe'; \$env:TACO_SETUP_EXE='C:\taco\installer-test\taco-setup.exe'; \$env:TACO_FEATURES='C:\taco\installer-test\features'; \$env:TACO_FAKE_ADB='C:\taco\installer-test\fake_adb.exe'; $3 cd C:\taco\installer-test; & C:\taco\installer-test\\${2}; if (\$LASTEXITCODE -ne 0) { exit 1 }" || { echo "FAIL: $1"; fail=1; }
}
if [ -z "$only" ] || [ "$only" = engine ]; then
    run "engine unit tests" engine-unit.exe ""
    run "engine flow tests" flow.exe ""
fi
if [ -z "$only" ] || [ "$only" = cli ]; then
    run "program features (taco-installer, taco-setup)" acceptance.exe ""
fi
if [ -z "$only" ] || [ "$only" = window ]; then
    run "window features" window-acceptance.exe ""
fi
if [ "$shots" = 1 ]; then
    vmssh 'Remove-Item -Recurse -Force C:\taco\installer-test\shots -ErrorAction SilentlyContinue; New-Item -ItemType Directory -Force C:\taco\installer-test\shots | Out-Null' >/dev/null
    run "window screenshots" window-acceptance.exe "\$env:TACO_SCREENSHOTS='C:\taco\installer-test\shots';"
    mkdir -p "$repo/docs/screenshots"
    vmscp "taco@127.0.0.1:C:/taco/installer-test/shots/*.png" "$repo/docs/screenshots/" || { echo "FAIL: copying the screenshots"; fail=1; }
fi
if [ "$e2e" = 1 ]; then
    # One real run against the preview feed on GitHub, in the interactive session of the VM (a window cannot be
    # made from an ssh session): install the editor workload with activation on, which starts the tray; start
    # taco.exe once, with TACO_EXIT_AFTER so that it ends by itself; uninstall. Uses this build of the installer,
    # which has the release public key compiled in.
    echo "== end to end: the preview feed on GitHub"
    work="$(mktemp -d)"
    cat > "$work/e2e.cmd" <<'EOF'
@echo off
set R=C:\taco\e2e-root
set I=C:\taco\installer-test\taco-installer.exe
del C:\taco\e2e-result.txt C:\taco\e2e-editor.txt 2>nul
%I% --root %R% uninstall --all >nul 2>&1
%I% --root %R% --channel preview --quiet install --workload editor > C:\taco\e2e-install.txt 2>&1
echo install=%errorlevel% > C:\taco\e2e-result.txt
%I% --root %R% list >> C:\taco\e2e-result.txt 2>&1
timeout /t 5 /nobreak >nul
powershell -NoProfile -Command "Get-Process | Where-Object { $_.Path -like 'C:\taco\e2e-root\packages\*' } | ForEach-Object { 'running ' + $_.ProcessName } | Add-Content C:\taco\e2e-result.txt"
for /d %%V in (%R%\packages\taco-editor\*) do set EDITORDIR=%%V
set TACO_EXIT_AFTER=40
"%EDITORDIR%\taco.exe" 2> C:\taco\e2e-editor.txt
echo editor=%errorlevel% >> C:\taco\e2e-result.txt
%I% --root %R% uninstall --all >> C:\taco\e2e-result.txt 2>&1
echo uninstall=%errorlevel% >> C:\taco\e2e-result.txt
timeout /t 3 /nobreak >nul
powershell -NoProfile -Command "Get-Process | Where-Object { $_.Path -like 'C:\taco\e2e-root\*' } | ForEach-Object { 'still running ' + $_.ProcessName } | Add-Content C:\taco\e2e-result.txt"
if exist %R% echo left over: %R% >> C:\taco\e2e-result.txt
echo done >> C:\taco\e2e-result.txt
EOF
    sed -i 's/$/\r/' "$work/e2e.cmd"
    vmscp "$work/e2e.cmd" "taco@127.0.0.1:C:/taco/e2e.cmd" || { echo "FAIL: scp e2e.cmd"; fail=1; }
    rm -rf "$work"
    vmssh 'Remove-Item -Force C:\taco\e2e-result.txt -ErrorAction SilentlyContinue; schtasks /Create /TN taco-e2e /TR "C:\taco\e2e.cmd" /SC ONCE /ST 00:00 /RU taco /IT /F | Out-Null; schtasks /Run /TN taco-e2e | Out-Null' >/dev/null 2>&1
    done_e2e=0
    for _ in $(seq 1 300); do
        vmssh 'if ((Test-Path C:\taco\e2e-result.txt) -and (Select-String -Path C:\taco\e2e-result.txt -Pattern "^done" -Quiet)) { exit 0 } else { exit 1 }' 2>/dev/null && { done_e2e=1; break; }
        sleep 2
    done
    vmssh 'schtasks /Delete /TN taco-e2e /F | Out-Null' >/dev/null 2>&1
    result="$(vmssh 'Get-Content C:\taco\e2e-result.txt' 2>/dev/null | tr -d '\r')"
    echo "$result"
    vmssh 'Get-Content C:\taco\e2e-editor.txt' 2>/dev/null | head -5
    [ "$done_e2e" = 1 ] || { echo "FAIL: the end to end run did not finish"; fail=1; }
    for want in "install=0" "editor=0" "uninstall=0" "running taco-tray"; do
        echo "$result" | grep -q "^$want" || { echo "FAIL: end to end: no '$want'"; fail=1; }
    done
    echo "$result" | grep -qE "still running|left over" && { echo "FAIL: end to end: something stayed after the uninstall"; fail=1; }
fi
[ "$fail" = 0 ] && echo PASS || echo FAIL
exit "$fail"
