# Taco Installer

Installer and package manager for [Taco](https://github.com/object-pl/taco-editor): the editor, its node, the agents, rust-analyzer, the Android app and modules. It installs, updates, modifies, repairs and removes them, from a window and from the command line. The design is in [DESIGN.md](DESIGN.md).

Phases I1, I2 and I3 are implemented: the engine, the command line, the window and the bootstrappers, for `taco-editor`, `taco-node`, `rust-analyzer` and `taco-agent` on Windows and Linux, and the Android app over adb. Modules (`.taco` files) come in phase I4.

| Program | What it is |
|---|---|
| `taco-setup` (`TacoSetup.exe` on Windows) | The bootstrapper. Reads the signed feed, installs the installer package into the install folder and opens the window. |
| `taco-installer-window` | The window. On Windows a GUI program, so no console window opens. |
| `taco-installer` | The command line. Without a command it starts `taco-installer-window` from the same folder. |

## Download

| System | File |
|---|---|
| Windows | [TacoSetup.exe](https://github.com/object-pl/taco-installer/releases/latest/download/TacoSetup.exe) |
| Linux | [taco-setup](https://github.com/object-pl/taco-installer/releases/latest/download/taco-setup), then `chmod +x taco-setup` |

On Linux the bootstrapper installs per user, without root, into `~/.local/share/taco`, and the result is a desktop application: the launcher "Taco" with its icon in the application menu, "Open with Taco" for folders in file managers, the commands `taco` and `taco-node` in `~/.local/bin`, and the tray, which starts after the install and at every login. `taco-setup update` (or `taco-installer update`), `--channel preview` and `taco-installer uninstall --all` work as on Windows; uninstall removes exactly what the install made and keeps the settings and the keys of the group. What is made where: "System entries" below.

There is no stable release yet, so the two links work from the first `v*` tag on. The nightly preview is at `https://github.com/object-pl/taco-installer/releases/tag/preview` (same file names, built to follow the preview feed). `TacoSetup.exe` is not code-signed yet, so Windows SmartScreen warns once. What the releases contain and how the feed of Taco learns about the installer: [docs/release.md](docs/release.md).

## Build

```
cargo build --release
```

The programs are in `target/release`. Rust 1.91 or newer. On Linux the window needs the development files of fontconfig (`libfontconfig1-dev`, `fontconfig-devel`); the programs load X11, Wayland and Vulkan at run time.

The published name of the Windows bootstrapper is `TacoSetup.exe`: the release workflow copies `taco-setup.exe` under that name. Setting `TACO_DEFAULT_CHANNEL=preview` while building makes `preview` the channel used when nothing else names one (the preview release is built that way).

The release public key is compiled in (`RELEASE_PUBLIC_KEY_HEX` in `crates/engine/src/keys.rs`). `--feed-key <64 hex digits>` replaces it, for tests and for a mirror with its own key.

## The window

`taco-installer` with no command, the Start menu entry "Taco Installer" and the bootstrapper open it. It takes the options of the table below. It is built from the UI crates of Taco (`taco-ui`, `taco-render`, `taco-platform-winit`, pinned by commit in `crates/window/Cargo.toml`) and looks like the editor (`docs/look.md` of `taco-editor`): square corners, no shadows, a grid of 4 px, 1 px lines, IBM Plex and Phosphor Thin icons (all compiled in, see `crates/window/assets/fonts`), and an AccessKit tree for NVDA and Orca.

On Windows the window has no system title bar. Its top bar, 40 px high, is the title bar: the installer mark (the taco with the gear badge) in the corner, "Taco Installer", the feed it reads as muted text, the status line, a Refresh button and the window buttons of Windows (minimize, maximize, close; 46 by 38 px). The outer corners follow the rounded corners that Windows 11 gives the window. Linux keeps the frame of the system. Below the bar a strip of tabs names the screens and the screen is a column of cards, each with a 32 px header.

The theme is the one of the editor: `theme` in `machine.toml` (or `group.toml`) in the settings folder, one of `light`, `dark`, `ember`, `tidewater`, `contrast-night`, `dune`, `parchment` and `contrast-day`; Dark without one. It is read when the window opens.

| Screen | What it shows |
|---|---|
| Installed | A list in one card, a row of 32 px per installed package: version, size on the disk, whether the feed has a newer version, and the buttons Update, Modify, Repair, Uninstall and Release notes. With several updates the header has Update all. Uninstall asks first. A notice appears while the editor runs. Below the list a card shows the Android devices that adb sees. |
| Available | A row per package of the feed that is not installed and has a build for this platform: version, download size, licence, dependencies, and Install. |
| Modify | Tabs Workloads and Individual components with a switch each. Below them: the download size, the size on the disk (an estimate of three times the download unless the feed gives `unpacked`), the packages that would be added, installed as dependencies or removed, and the install location. The location can be typed while nothing is installed. |
| Progress | One row per package with its own bar (waiting, downloading, unpacking, done), Cancel while a job runs, and the result. A job that finds the editor running ends with Retry. |
| Settings | Channel (Stable or Preview), proxy, keeping downloaded archives, and Remove everything with the option to remove settings and keys. |

Everything that reads the network or the disk runs on a worker thread through `taco_installer_engine::job`, the code the command line runs. On start the window reads the feed; when the feed's `installer` block names a newer version than the running program, the installer package is installed first and the new window takes over.

Screenshots of each screen, taken on the Windows VM, are in [docs/screenshots](docs/screenshots).

## Use

```
taco-setup [--no-start] [options]
taco-installer                       # opens the window
taco-installer list [--available]
taco-installer install --workload editor [--workload <id>] [--package <id>]
taco-installer install --config taco.installconfig --quiet
taco-installer update [--all | <package>]
taco-installer modify --remove <package>
taco-installer rollback <package>
taco-installer repair
taco-installer uninstall [--all] [--remove-settings]
taco-installer export taco.installconfig
taco-installer install --package taco-agent --taco-endpoint <url> --taco-model <id> [--taco-provider anthropic] [--taco-context-tokens <n>] [--taco-key-file <file>]
taco-installer taco-agent [--taco-endpoint <url>] [--taco-model <id>] [--taco-key-file <file>]
taco-installer android list
taco-installer android install [--device <serial>] [--allow-uninstall]
```

Options that every command, the window and the bootstrapper take:

| Option | Meaning |
|---|---|
| `--root <dir>` | Install folder. Default: `%LOCALAPPDATA%\Programs\Taco` on Windows, `~/.local/share/taco` on Linux. |
| `--channel stable\|preview` | Feed channel. Default: the channel set in the window, then the channel of the last install, then `stable`. |
| `--feed-url <url>` | Address of the feed. The signature is read from the same address plus `.sig`; `{channel}` in the address is replaced by the channel in use. Default: `https://github.com/object-pl/taco-editor/releases/download/feed/<channel>.json`. |
| `--feed-key <hex>` | Ed25519 public key that replaces the compiled-in release key. |
| `--proxy <url>` | HTTP proxy for the feed and the downloads, `http://host:port`. Default: the one saved in the window, then `HTTPS_PROXY` and `HTTP_PROXY`. |
| `--keep-downloads` | Keep the downloaded archives in `<root>/cache`. Also set by the Settings screen. |
| `--no-activate` | Do not start or stop the node. |
| `--node-service auto\|systemd\|autostart\|none` | Linux: what starts the node at login or boot. Default `auto`: a systemd user unit on a machine without a graphical session, the autostart file of the tray on any other. |
| `--quiet` | Print only notes and errors. |

The window saves the channel, the proxy and keeping downloads in `installer.json` in the settings folder of Taco (`%APPDATA%\Taco`, `~/.config/taco`, or `TACO_CONFIG_DIR`). The command line reads that file for what its options leave open.

### What a command does

- `install` fetches the feed, checks it, resolves workloads and dependencies, downloads each package that is not installed at the feed's version, checks its sha256, unpacks it into `packages/<id>/<version>`, makes the system entries and then writes `state.json`. The feed has to pass four checks first: the Ed25519 signature, the format, the expiry time and the age (a feed older than the newest one seen on the channel is refused).
- `update` first installs a newer installer package when the feed has one and continues in it. Then it does the same as `install` for packages that are installed and have a newer version in the feed. The new version is unpacked next to the old one and the switch is the replacement of `state.json`. A failure before that (wrong checksum, broken archive, no network) leaves the installed version as it was. The version before the switch stays as the rollback; the one before that is deleted.
- `rollback <package>` switches back to the version before the last update. Calling it again goes forward.
- `modify --remove <id>` removes a package and the dependencies that nothing else needs. It refuses to remove a package that another installed package depends on.
- `repair` compares every file of the installed versions with the checksums kept at install time, downloads again what differs and makes the system entries again.
- `uninstall` removes all packages, their system entries and the installer package. The settings (`%APPDATA%\Taco`, `~/.config/taco`, or `TACO_CONFIG_DIR`) and the keys of the group stay unless `--remove-settings` is given.
- `export` writes the workloads, the single packages, the channel and the provider, endpoint and model of the Taco agent (never a key) as JSON. `install --config` reads that file.

### The editor is closed first

Switching, repairing, rolling back or removing `taco-editor` needs its files. When a program of the installed editor runs (any file under `packages/taco-editor`), the operation stops before it changes anything and says `taco-editor is running (pid 1234); close it and try again`. At a terminal the command line then asks whether to try again; in a script it exits with an error. The window shows the same message on the Progress screen with a Retry button.

### System entries

Per user, without administrator rights. The installer makes them from the feed's declaration; no program of a package runs during an install.

| | Windows | Linux |
|---|---|---|
| Editor | Start menu shortcut `Taco.lnk`, command shim `<root>\bin\taco.cmd` | `~/.local/share/applications/pl.taco.editor.desktop` with the icons `~/.local/share/icons/hicolor/<size>x<size>/apps/taco.png`, link `~/.local/bin/taco` |
| Node | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, value `TacoNode` (`taco-tray.exe`) | `~/.config/autostart/taco-tray.desktop` (`taco-tray`) in a desktop session, or `~/.config/systemd/user/taco-node.service` (`taco-node run`) without one; link `~/.local/bin/taco-node` |
| Installer | Start menu shortcut `Taco Installer.lnk`, `taco-installer.cmd` | `~/.local/share/applications/taco-installer.desktop` with its icon `taco-installer.png`, link `~/.local/bin/taco-installer` |
| Product | `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Taco` ("Apps and features") | none; the launcher "Taco Installer" opens the window with Uninstall, and `taco-installer uninstall --all` works from a terminal |
| Path | `<root>\bin` added to `Path` in `HKCU\Environment`, announced with `WM_SETTINGCHANGE`; removed with the last shim | none; a note says when `~/.local/bin` is not on the `PATH` and which line to add to `~/.profile` |

A command shim starts a GUI program without waiting for it (it reads the PE subsystem of the program) and a console program with waiting. A package target in the feed can carry an `entries` list (`kind` is `shortcut`, `launcher` or `autostart`; `name`; `exe` relative to the package folder; optional `title`, `args` and `when_exists`; `{config}` in `args` and `when_exists` is the settings folder of Taco; for a Linux shortcut also `wm_class`, the `StartupWMClass`, and `mime`, the `MimeType` list that makes the command take files or folders as arguments). Without it the installer uses the defaults for `taco-editor`, `taco-node` and `taco-installer`.

Activation: an install or update of `taco-node` starts it (a detached start of the autostart program, on Windows and on Linux), a removal stops it. On Linux the installer stops only programs of the same name that run from `<root>/packages` (a SIGTERM, a SIGKILL after five seconds), so a build of the user's own is never touched. `--no-activate` leaves that out.

### The Linux launcher

The shortcut entry of the editor makes a desktop entry named after the application id of the editor window, `pl.taco.editor`: the editor window sets that id (the Wayland `app_id`, the X11 class), and shells match a window to its launcher by it. The file has `Name=Taco`, `Exec=<root>/stable/taco %F` (a hard link or copy of the installed version's binary), `Icon=taco`, `Categories=Development;IDE;`, `StartupWMClass=pl.taco.editor` and `MimeType=inode/directory;`, so that file managers offer "Open with Taco" for folders (the editor opens the folders it is given). The installer does not set Taco as the default handler of folders. The icons come from the package: every `share/icons/hicolor/<size>x<size>/apps/*.png` or `scalable/apps/*.svg` of an archive is copied to `$XDG_DATA_HOME/icons/hicolor` and the name of the first one is the `Icon`. A new version updates `<root>/stable/taco` and leaves the `.desktop` file untouched when its fields did not change, as on Windows. `update-desktop-database` runs afterwards when the file changed and the tool exists. The launcher of the installer itself is `taco-installer.desktop` with `Icon=taco-installer` and `StartupWMClass=taco-installer`, the id that the installer window sets; its category is `System;Settings;`.

The autostart program of the node is `taco-tray`, as on Windows, which finds its group by itself (`<settings folder>/node`), and its autostart file has the name `taco-tray.desktop` that the tray's own menu entry "Start at login" writes too, so the installer and the menu switch one file. The installer writes it on every install and update, as it writes the `Run` value on Windows. A machine without a graphical session (an install over ssh, a build server) has no desktop that reads the autostart folder, so there the installer writes the systemd user unit `~/.config/systemd/user/taco-node.service` instead: it runs `taco-node run --group-dir ~/.config/taco/node`, restarts on failure, and starts only when the group exists. It is enabled with `systemctl --user enable`, restarted on an update and removed with `systemctl --user disable --now` on an uninstall, and the installer prints the hint `loginctl enable-linger $USER` for a start at boot without a login. The unit is chosen when `WAYLAND_DISPLAY` and `DISPLAY` are both unset and `XDG_SESSION_TYPE` is neither `wayland` nor `x11`; `--node-service systemd|autostart|none` sets it by hand. A machine never has both entries: a change of the mode removes the entry of the other one at the next update.

The editor does not host a node on a desktop: it looks for this program (the `taco-tray(.exe)` of the installed `taco-node` package, found through `state.json`, or the start-at-login entry), starts it when it is not running and talks to it over a local link, so a device has one node and one group (`<settings folder>/node`).

### The installer package

The feed may have an `installer` block with a version and, per platform, an archive holding `taco-installer`, `taco-installer-window` and nothing else that matters (`.exe` on Windows). The bootstrapper and `update` install it into `<root>/installer/<version>`, next to the running version, so a running program is never overwritten. The previous folder is removed on the next change; Windows keeps a running program's folder until it ends. A feed without the block is fine: nothing is updated and the bootstrapper reports it.

### Archives

A package archive is a `.zip` (Windows) or a `.tar.zst` (Linux) with the files at the top level. Entries that point outside the package folder, and links, are refused.

## Packages

The feed of `taco-editor` has these packages and workloads. `rust-analyzer` is an archive that the release workflow of `taco-editor` builds from a pinned upstream artefact (pin and checksum in `release/upstream.json` there), with its licences in `licenses/`. Kilo CLI and the Node.js runtime were replaced by `taco-agent` on 2026-12-03; the installer and the feed carry no Node.js, and nothing runs npm on the user's machine.

| Workload | Packages | What the installer does besides unpacking |
|---|---|---|
| `editor` | `taco-editor`, `taco-node` | Shortcut, launchers, autostart of the node. |
| `node` | `taco-node` | Autostart of the node only. |
| `rust` | `rust-analyzer` | A launcher `rust-analyzer` on the `PATH` (a link in `~/.local/bin`; on Windows `rust-analyzer.exe` in `<root>\bin`, because the editor and the node start it by name and Windows finds only `.exe`). Then it looks for `cargo` and says how to get `rustup` when there is none; it never installs them. |
| `agents` | `taco-agent` | The `[agents.kinds.taco]` entry of `machine.toml`, see below. |
| `tablet` | `taco-android` | Installed on a device with `taco-installer android install`, not unpacked. |

### Agents and machine.toml

An agent package declares an agent kind. The installer writes `[agents.kinds.<name>]` with `program` set to the agent's binary and `args` from the entry, into `<settings folder>/node/machine.toml` (read by the node program) and `<settings folder>/machine.toml` (read by the editor for the node it hosts). It edits the files with `toml_edit`, so comments, key order and every other table stay as written. An entry whose program is outside the install folder is the user's: it is kept, with a note, and never removed. A file that is not valid TOML is left alone and the install fails. Removing an agent removes only its entry (and a file that is empty afterwards). A node hosts agents only when `[agents.repos]` lists a repository; the installer does not write that table.

Taco's own agent (`taco-agent`, built in `taco-editor` and listed in the feed like `taco-editor`) is one program and needs no Node.js. Its entry has `program` set to the binary in the package folder and `args` made from the choice: `--endpoint <url> --model <id>`, `--context-tokens <n>` when given, and `--provider anthropic` for that provider. The choice is asked with `--taco-provider` (`openai`, the default, or `anthropic`), `--taco-endpoint`, `--taco-model` and `--taco-context-tokens` (a terminal is asked for provider, endpoint and model when they are missing; the window shows the fields when `taco-agent` is ticked, with the provider `openai` and the rest empty). For `openai` the endpoint and the model have no default and nothing is installed without them; `anthropic` needs neither, the agent has its own defaults. A key comes from `--taco-key-env <VAR>` or `--taco-key-file <file>`, never from an argument, and is written only to the `env` table of the entry, as `TACO_AGENT_KEY` (`ANTHROPIC_API_KEY` for `anthropic`); a key is not carried over to another provider. `taco-installer taco-agent ...` changes the choice of an installed agent. An install made before 2026-12-03 that still holds `agent-kilo` and `node-runtime` is removed with `modify --remove agent-kilo` or `uninstall`: both packages, the `[agents.kinds.kilo]` entries of both `machine.toml` files and `agents/kilo/kilo.json` go, and the feed does not have to list them. The choice (without the key) is in `state.json` and in `taco.installconfig`. The installer carries no proprietary agent (Taco and its feed contain only permissive code). Claude Code is set up by the user: the adapter from npm and an `[agents.kinds.claude]` entry in `machine.toml`, described in `docs/agents.md` of `taco-editor`; the installer keeps such an entry as it is.

### The Android app

```
taco-installer android list
taco-installer android install [--device <serial>] [--allow-uninstall]
```

adb is not bundled (the platform-tools licence of Google does not allow it). The installer looks at `TACO_ADB`, `ANDROID_HOME`, `ANDROID_SDK_ROOT`, the `PATH`, `%LOCALAPPDATA%\Android\Sdk` and `~/Android/Sdk`, and says where to get platform-tools when it finds none (`https://developer.android.com/tools/releases/platform-tools`; Windows: `winget install Google.PlatformTools`). With one ready device the command uses it; with several, `--device` names one. It downloads the APK of the feed, checks its sha256, runs `adb install -r` (an update keeps the app's data) and says to open the pairing screen of the editor. A device that has not allowed the computer, or is offline, is explained. A debug build with another signature cannot be updated: the installer explains that uninstalling deletes the app's data on the device, asks (or takes `--allow-uninstall`), and then runs `adb uninstall pl.taco.editor` and installs again. No other package is ever uninstalled or cleared. The window shows a card per device on the Installed screen.

## Tests

```
cargo test --workspace
```

- Unit tests in `crates/engine/src`.
- `crates/engine/tests/flow.rs` runs the engine against a feed that a local HTTP server serves, including a download that breaks half way and resumes with a `Range` request.
- `tests/features/*.feature` are Gherkin scenarios that run the real programs against a signed local feed (`crates/cli/tests/acceptance`): install, update, rollback, repair, uninstall, system entries, the editor-running check, the Windows Path entry, activation with a stand-in node (systemd on Linux, the autostart program on Windows), the installer's self-update and the bootstrapper, the Agents workload with its `machine.toml` entries (`agents.feature`), the Rust workload (`rust.feature`) and the Android app against a stand-in adb (`android.feature`, `crates/cli/examples/fake_adb.rs`). Scenarios tagged `@linux` or `@windows` run on that system only, `@systemd` ones where `systemctl --user` works. On Windows they read and write the real `HKCU` keys of the user and remove them again.
- Features tagged `@window` (`window_*.feature`) drive the window without a GPU or a screen, through its accessibility tree, the way the acceptance tests of Taco drive the editor (`crates/window/tests/acceptance`). They press buttons, tick switches, type, wait for the worker thread, and check `state.json`, the saved settings, the accessibility audit of `taco-ui` and the fonts and shapes of the scene.
- `window_screenshots.feature` runs only when `TACO_SCREENSHOTS` names a folder, and needs a GPU. `scripts/windows-vm-test.sh --screenshots` runs it on the VM and copies the pictures to `docs/screenshots`.

`scripts/windows-vm-test.sh` cross-builds the tests with `cargo xwin` and runs them on the Windows VM `taco-win11` (from LAPTOP-MZ1). `scripts/sync-mz1.sh` copies the tree to `~/work/<branch>` on LAPTOP-MZ1; build there with `PKG_CONFIG_PATH=$HOME/fc-prefix/pkgconfig`.

## Licence

MIT. The window embeds IBM Plex (SIL Open Font License 1.1) and Phosphor Icons (MIT); see `crates/window/assets/fonts`.
