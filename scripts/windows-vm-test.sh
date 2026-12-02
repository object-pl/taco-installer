#!/usr/bin/env bash
# Runs the tests of the installer on the Windows VM `taco-win11`. Meant for LAPTOP-MZ1 (see
# scripts/windows-vm/README.md in taco-editor for the VM and its ssh key).
#
#   scripts/windows-vm-test.sh [--keep-running]
#
# Cross-builds the Windows binaries and test executables with cargo xwin, starts the VM when it is off,
# copies them with the feature files to C:\taco\installer-test, and runs the engine tests and the
# Gherkin features there. The features write only below a temporary folder, plus the HKCU Run and
# Uninstall values that they remove again. Results are printed; the exit code is 0 when all pass.
set -uo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
vm="${WINVM_NAME:-taco-win11}"
port="${WINVM_SSH_PORT:-2223}"
key="${WINVM_KEY:-$HOME/.ssh/taco-win-vm}"
keep=0; [ "${1:-}" = "--keep-running" ] && keep=1
export LIBVIRT_DEFAULT_URI=qemu:///session
export PATH="$HOME/app2-bin:$HOME/.cargo/bin:$PATH"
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
cargo xwin build -j4 --target "$triple" -p taco-installer --bin taco-installer || { echo "FAIL: build"; exit 1; }
tests=$(cargo xwin test -j4 --target "$triple" --workspace --no-run --message-format json 2>/dev/null \
    | sed -n 's/.*"executable":"\([^"]*\)".*/\1/p' | grep -E "/(flow|acceptance)-[0-9a-f]+.exe$|/taco_installer_engine-[0-9a-f]+.exe$" | sort -u)
[ -n "$tests" ] || { echo "FAIL: no test executables"; exit 1; }

if [ "$(virsh domstate "$vm" 2>/dev/null)" != "running" ]; then
    virsh start "$vm" >/dev/null || { echo "FAIL: cannot start $vm"; exit 1; }
    started=1
fi
for _ in $(seq 1 90); do vmssh 'exit 0' 2>/dev/null && break; sleep 5; done
vmssh 'exit 0' 2>/dev/null || { echo "FAIL: no ssh to the VM"; exit 1; }
vmssh 'while (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Sleep -Seconds 2 }' || true

vmssh 'Remove-Item -Recurse -Force C:\taco\installer-test -ErrorAction SilentlyContinue; New-Item -ItemType Directory -Force C:\taco\installer-test | Out-Null' >/dev/null
vmscp "$target/$triple/debug/taco-installer.exe" "taco@127.0.0.1:C:/taco/installer-test/" || { echo "FAIL: scp"; exit 1; }
vmscp "$repo/tests/features" "taco@127.0.0.1:C:/taco/installer-test/features" || { echo "FAIL: scp features"; exit 1; }
for t in $tests; do
    vmscp "$t" "taco@127.0.0.1:C:/taco/installer-test/$(basename "$t" | sed 's/-[0-9a-f]*\.exe$/.exe/')" || { echo "FAIL: scp $t"; exit 1; }
done

fail=0
run() { # name exe
    echo "== $1"
    vmssh "\$env:TACO_INSTALLER_EXE='C:\taco\installer-test\taco-installer.exe'; \$env:TACO_FEATURES='C:\taco\installer-test\features'; cd C:\taco\installer-test; & C:\taco\installer-test\\${2}; if (\$LASTEXITCODE -ne 0) { exit 1 }" || { echo "FAIL: $1"; fail=1; }
}
run "engine unit tests" taco_installer_engine.exe
run "engine flow tests" flow.exe
run "acceptance features" acceptance.exe
[ "$fail" = 0 ] && echo PASS || echo FAIL
exit "$fail"
