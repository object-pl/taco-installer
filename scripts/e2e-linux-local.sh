#!/usr/bin/env bash
# The Linux desktop install from end to end, against a feed made on this machine: package the programs the way
# the release workflow does, write and sign a feed with `taco-feed`, serve it on 127.0.0.1, and run the real
# programs through bootstrap, install, update, `--channel preview update` and uninstall.
#
#   scripts/e2e-linux-local.sh <taco-editor repo> <editor bin dir> <installer bin dir>
#
# <editor bin dir> holds `taco`, `taco-tray`, `taco-node` and `taco-feed` (target/debug or target/release of taco-editor),
# <installer bin dir> holds `taco-setup`, `taco-installer`, `taco-installer-window` and `examples/serve_dir`
# (cargo build --workspace --examples). It needs `jq`, `zstd`, `desktop-file-validate` (optional) and a display only
# for the screenshot, which is not part of this script.
#
# E2E_NODE_SERVICE=systemd runs the same cycle for a machine without a graphical session: the node is the systemd user
# unit `taco-node.service` of the real user manager (the unit file goes to the real ~/.config/systemd/user, the rest stays
# in the throwaway HOME). It refuses to run when that unit already exists, and it removes it again.
#
# Everything happens below $E2E_DIR (default ~/work/e2e-linux-local): the user's HOME is replaced by a folder
# there, so the real launchers, autostart files and settings are not touched. Prints PASS or FAIL.
set -uo pipefail

editor_repo="$(cd "$1" && pwd)" editor_bin="$(cd "$2" && pwd)" installer_bin="$(cd "$3" && pwd)"
repo="$(cd "$(dirname "$0")/.." && pwd)"
target=x86_64-unknown-linux-gnu
base="${E2E_DIR:-$HOME/work/e2e-linux-local}"
port="${E2E_PORT:-18765}"
mode="${E2E_NODE_SERVICE:-autostart}"
real_config="$(getent passwd "$(id -un)" | cut -d: -f6)/.config"
fail=0
check() { # description command...
    local what="$1"; shift
    if "$@" >/dev/null 2>&1; then echo "ok: $what"; else echo "FAIL: $what"; fail=1; fi
}

rm -rf "$base"; mkdir -p "$base/serve" "$base/home" "$base/feed"
export HOME="$base/home"
unset XDG_DATA_HOME XDG_CONFIG_HOME TACO_CONFIG_DIR
data="$HOME/.local/share" config="$HOME/.config" root="$HOME/.local/share/taco"
if [ "$mode" = systemd ]; then
    export XDG_CONFIG_HOME="$real_config" TACO_CONFIG_DIR="$config/taco"
    unit="$real_config/systemd/user/taco-node.service"
    if systemctl --user cat taco-node.service >/dev/null 2>&1 || [ -e "$unit" ]; then
        echo "FAIL: taco-node.service exists on this machine; not touching it"; exit 1
    fi
    entry="$unit" tray=taco-node
    trap 'systemctl --user disable --now taco-node.service >/dev/null 2>&1; rm -f "$unit"' EXIT
else
    entry="$config/autostart/taco-tray.desktop" tray=taco-tray
fi

echo "== archives, feed and server"
# Debug builds are hundreds of megabytes; the archives hold stripped copies.
stripped() { # source-dir dest-dir program...
    local src="$1" dest="$2"; shift 2
    mkdir -p "$dest"
    for b in "$@"; do cp "$src/$b" "$dest/$b" && strip --strip-debug "$dest/$b" 2>/dev/null; done
}
stripped "$editor_bin" "$base/editor-bin" taco taco-tray taco-node
stripped "$installer_bin" "$base/installer-bin" taco-setup taco-installer taco-installer-window
feed="$editor_bin/taco-feed"
[ -x "$feed" ] || { echo "FAIL: $feed is missing (cargo build -p taco-feed)"; exit 1; }
"$feed" keygen --private "$base/key" --public "$base/key.pub" >/dev/null || { echo "FAIL: keygen"; exit 1; }
pub_hex="$(base64 -d "$base/key.pub" | od -An -tx1 | tr -d ' \n')"

# One folder of archives per version of the editor and node, one for the installer.
package() { # version
    for p in taco-editor taco-node; do
        "$editor_repo/scripts/package-release.sh" "$p" $target "$1" "$base/editor-bin" "$base/dist-$1" >/dev/null || exit 1
    done
    cp "$base/dist-$1"/*.tar.zst "$base/serve/"
}
for v in 1.0.0 2.0.0 2.1.0-preview.1; do package "$v" || { echo "FAIL: package $v"; exit 1; }; done
"$repo/scripts/package-release.sh" $target 0.1.0 "$base/installer-bin" "$base/dist-installer" >/dev/null || { echo "FAIL: package installer"; exit 1; }
cp "$base/dist-installer"/taco-installer-0.1.0-$target.tar.zst "$base/serve/"
"$repo/scripts/write-manifest.sh" local/test v0.1.0 0.1.0 "$base/dist-installer" "$base/installer.json" >/dev/null

publish() { # channel version published
    local out="$base/feed/$1.json"
    "$feed" build --channel "$1" --version "$2" --repo local/test --manifest "$editor_repo/release/packages.json" \
        --dir "$base/dist-$2" --out "$out" --published "$3" --installer "$base/installer.json" >/dev/null || return 1
    sed -i "s#https://github.com/local/test/releases/download/[^/]*/#http://127.0.0.1:$port/#g" "$out"
    "$feed" sign --key "$base/key" "$out" >/dev/null || return 1
    cp "$out" "$out.sig" "$base/serve/"
}
publish stable 1.0.0 2026-12-05T10:00:00Z || { echo "FAIL: feed"; exit 1; }
"$installer_bin/examples/serve_dir" "$base/serve" "$port" &
server=$!
trap 'kill $server 2>/dev/null; pkill -f "$root/[p]ackages/" 2>/dev/null; [ "$mode" = systemd ] && { systemctl --user disable --now taco-node.service >/dev/null 2>&1; rm -f "$unit"; }' EXIT
sleep 1

opts=(--feed-url "http://127.0.0.1:$port/{channel}.json" --feed-key "$pub_hex" --node-service "$mode" --quiet)
setup() { "$base/installer-bin/taco-setup" "${opts[@]}" "$@"; }
installer() { "$root"/installer/0.1.0/taco-installer "${opts[@]}" "$@"; }
launcher="$data/applications/pl.taco.editor.desktop"
autostart="$entry"

echo "== bootstrap: the installer installs itself"
setup --no-start || { echo "FAIL: taco-setup"; exit 1; }
check "the installer launcher exists" test -f "$data/applications/taco-installer.desktop"
check "the installer icon is in the icon theme" test -f "$data/icons/hicolor/256x256/apps/taco-installer.png"
check "taco-installer is on the launcher path" test -L "$HOME/.local/bin/taco-installer"

echo "== install the editor workload"
# A device in a group, so that the headless tray of this build has something to run; the keys must survive the uninstall.
"$editor_bin/taco-node" init --group-dir "$config/taco/node" --name e2e >/dev/null || { echo "FAIL: taco-node init"; exit 1; }
installer install --workload editor || { echo "FAIL: install"; exit 1; }
check "the editor launcher exists" test -f "$launcher"
check "the launcher names the icon" grep -qx 'Icon=taco' "$launcher"
check "the launcher has the window class of the editor" grep -qx 'StartupWMClass=pl.taco.editor' "$launcher"
check "the launcher opens folders" grep -q 'MimeType=inode/directory;' "$launcher"
check "its Exec program exists" bash -c "test -x \"\$(sed -n 's/^Exec=\\([^ ]*\\) .*/\\1/p' '$launcher')\""
for s in 16 24 32 48 64 128 256; do check "the icon $s px is installed" test -f "$data/icons/hicolor/${s}x${s}/apps/taco.png"; done
if command -v desktop-file-validate >/dev/null && [ "$mode" = autostart ]; then
    check "the editor launcher is a valid desktop file" desktop-file-validate "$launcher"
    check "the installer launcher is a valid desktop file" desktop-file-validate "$data/applications/taco-installer.desktop"
    check "the autostart file is a valid desktop file" desktop-file-validate "$autostart"
fi
check "the mime cache lists the editor for folders" grep -q 'inode/directory=.*pl.taco.editor.desktop' "$data/applications/mimeinfo.cache"
check "the node entry exists" test -f "$autostart"
if [ "$mode" = systemd ]; then
    check "no autostart file is written next to the unit" test ! -e "$config/autostart/taco-tray.desktop"
    check "the unit is enabled" systemctl --user is-enabled taco-node.service
    check "the unit is active" bash -c "for _ in 1 2 3 4 5 6 7 8 9 10; do systemctl --user is-active taco-node.service && exit 0; sleep 0.5; done; exit 1"
    check "the unit runs the node on the group of the device" grep -q "run --group-dir $config/taco/node" "$autostart"
fi
check "the entry names the program of version 1.0.0" grep -q "taco-node/1.0.0/$tray" "$autostart"
check "taco is a link to version 1.0.0" bash -c "readlink '$HOME/.local/bin/taco' | grep -q 'taco-editor/1.0.0/taco'"
check "the tray was started from version 1.0.0" bash -c "for _ in 1 2 3 4 5 6 7 8 9 10; do pgrep -f '$root/[p]ackages/taco-node/1.0.0/$tray' && exit 0; sleep 0.5; done; exit 1"

echo "== update"
publish stable 2.0.0 2026-12-05T11:00:00Z || { echo "FAIL: feed 2.0.0"; exit 1; }
installer update --all || { echo "FAIL: update"; exit 1; }
check "taco is a link to version 2.0.0" bash -c "readlink '$HOME/.local/bin/taco' | grep -q 'taco-editor/2.0.0/taco'"
check "the launcher points at version 2.0.0" grep -q 'taco-editor/2.0.0/taco' "$launcher"
check "the entry points at version 2.0.0" grep -q "taco-node/2.0.0/$tray" "$autostart"
check "the tray runs from version 2.0.0" bash -c "for _ in 1 2 3 4 5 6 7 8 9 10; do pgrep -f '$root/[p]ackages/taco-node/2.0.0/$tray' && exit 0; sleep 0.5; done; exit 1"
check "no tray of version 1.0.0 is left" bash -c "! pgrep -f '$root/[p]ackages/taco-node/1.0.0/$tray'"

echo "== preview channel"
publish preview 2.1.0-preview.1 2026-12-05T12:00:00Z || { echo "FAIL: feed preview"; exit 1; }
installer --channel preview update --all || { echo "FAIL: preview update"; exit 1; }
check "taco is a link to the preview version" bash -c "readlink '$HOME/.local/bin/taco' | grep -q 'taco-editor/2.1.0-preview.1/taco'"
check "the launcher points at the preview version" grep -q 'taco-editor/2.1.0-preview.1/taco' "$launcher"

echo "== uninstall keeps the user's data"
installer uninstall --all || { echo "FAIL: uninstall"; exit 1; }
check "the editor launcher is gone" test ! -e "$launcher"
check "the installer launcher is gone" test ! -e "$data/applications/taco-installer.desktop"
check "the node entry is gone" test ! -e "$autostart"
[ "$mode" = systemd ] && check "the unit is not enabled any more" bash -c "! systemctl --user is-enabled taco-node.service"
check "no taco link is left in bin" bash -c "! ls '$HOME/.local/bin' 2>/dev/null | grep -q '^taco'"
check "no icon is left" bash -c "! find '$data/icons' -name 'taco*.png' | grep -q ."
check "the install folder is gone" test ! -e "$root/packages"
check "no program of the install runs" bash -c "! pgrep -f '$root/[p]ackages/'"
check "the device key stays" test -f "$config/taco/node/device.key"
check "the group state stays" test -f "$config/taco/node/group.state"

[ "$fail" = 0 ] && echo PASS || echo FAIL
exit "$fail"
