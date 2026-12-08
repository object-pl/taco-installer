# Taco Installer: design

The Taco Installer is a separate program that installs, updates, modifies, repairs and removes the parts
of Taco on a computer and on the devices paired with it. It works like the Visual Studio Installer: a small
bootstrapper downloads the installer, the installer shows what is installed and what can be added, and the
same program later updates everything. It is also a package manager with a command line, so a machine can
be set up from a script.

Decided with the owner on 2026-12-02:

- The installer has its own repository (this one), public, MIT like Taco.
- Packages come from GitHub Releases of `object-pl/taco-editor`.
- No code-signing certificate in the alpha. Windows SmartScreen warns once, when the bootstrapper is
  started. The packages are still signed with Taco's own release key, and the installer refuses a
  package whose signature or checksum does not match. A certificate (Azure Trusted Signing or OV)
  comes later.
- Platforms: Windows, Linux and Android in the first version. macOS, iPadOS and iOS are planned (see
  "Apple platforms"), but Taco itself does not run there yet.

## What gets installed

A **package** is one thing with a version, built for one platform:

| Package | Contents | Platforms |
|---|---|---|
| `taco-editor` | `taco.exe` / `taco` | Windows, Linux |
| `taco-node` | the node: `taco-tray` (`.exe` on Windows) and `taco-node` | Windows, Linux |
| `taco-android` | the APK, installed on a tablet or phone over `adb` (USB or wireless debugging) | Android, from a desktop |
| `rust-analyzer` | the language server (MIT or Apache-2.0); a launcher `rust-analyzer` on the `PATH` | Windows, Linux |
| `taco-agent` | Taco's own coding agent (MIT, one program, built from `crates/taco-agent` of `taco-editor`), with provider, endpoint and model asked during setup | Windows, Linux |
| module packs | `.taco` files of phase 11 (languages, modules with code) | wherever the module says |

A **workload** is a named set of packages, as in Visual Studio. The user ticks workloads and can then
change single packages on the "Individual components" tab:

- **Editor on this computer**: `taco-editor`, `taco-node`.
- **Build and agent machine**: `taco-node` only, without a window (a server, a desktop that builds for the
  laptop).
- **Rust**: `rust-analyzer`. After the install it looks for `cargo` (in the `PATH` and in `CARGO_HOME/bin`) and, when
  there is none, says how to get `rustup`. It does not install `rustup` or `cargo`.
- **Agents**: `taco-agent`. The installer writes the `[agents.kinds.taco]` entry of `machine.toml`, see
  "Agents" below. Kilo CLI and the Node.js runtime were in this workload until 2026-12-03; Kilo was replaced by
  `taco-agent`, and the installer and the feed carry no Node.js.
- **Tablet or phone**: `taco-android`, installed from the desktop over `adb` on a device that is connected, see
  "The Android app" below. The installer then says to open the pairing screen of the editor, so that the device
  joins the group with its QR code.

Packages declare their dependencies, and the installer resolves them.
It never removes a package another installed package needs.

### Upstream packages

`rust-analyzer` is not written by Taco. The release workflow of
`taco-editor` builds an archive of it for Windows x64 and Linux x64 from a pinned upstream artefact (the pin and
its sha256 are in `release/upstream.json`) and publishes it
with the other packages; the feed names that archive, so the installer downloads from the release of Taco and checks
the checksum of the feed. Taco builds the archive and does not link to the upstream address, because the upstream
format is not the one the installer reads (rust-analyzer ships `.gz` on Linux) and because the archive carries its
licences in `licenses/`. Nothing is installed with npm, and nothing runs npm on the user's machine.

The version follows upstream (`rust-analyzer` is the number its `--version` prints), not the version of Taco. `docs/release.md` of `taco-editor` says how a pin is changed.

### Agents

An agent package declares an entry, a system action of
the fixed list (kind `agent`): the installer writes `[agents.kinds.<name>]`, with `program`
set to the agent's binary and `args` from the entry (for `taco-agent` the options below), into two files: `machine.toml`
of the node (`<settings folder>/node/machine.toml`) and `machine.toml` of the editor (`<settings folder>/machine.toml`).
The file is edited with `toml_edit`, so comments, the order and every other table stay as the user wrote them. An
entry that points outside the install folder was written by the user; it is neither replaced nor removed, and the
installer says so. A file that is not valid TOML is not touched and the install fails with that message. Removing an agent removes its entry, and a file that
is empty afterwards. `[agents.repos]` is not written: a node hosts agents only when the user lists a repository.

**Licence rule.** Taco, its release and its feed contain only code under a permissive licence (MIT, Apache-2.0, BSD, ISC
and similar). A proprietary agent is neither packaged nor installed by this installer. Claude Code is the case in point:
its adapter depends on packages under Anthropic's terms, so a user who wants it installs the adapter from npm and adds the
`[agents.kinds.claude]` entry to `machine.toml` by hand, as `docs/agents.md` of `taco-editor` describes. The installer leaves
such an entry alone (an entry outside the install folder is the user's).

**Old installs.** Before 2026-12-03 the Agents workload held `agent-kilo` and `node-runtime`. An install that still has them
keeps working as a set of packages: `modify --remove agent-kilo` (which takes `node-runtime` with it, a dependency
nothing else needs), `modify --remove node-runtime` after that, and `uninstall` remove the packages by what `state.json`
recorded and need no feed entry for them. The recorded `[agents.kinds.kilo]` entries leave both `machine.toml` files
(an entry that points outside the install folder stays) and so does `agents/kilo/kilo.json`; the sessions and caches
under `agents/kilo` are the user's and stay. `tests/features/agents.feature` has the scenarios.

`taco-agent` needs neither Node.js nor a configuration file (no installer entry needs Node.js at all). The entry's `program` is the binary of the package and its
`args` are `--endpoint`, `--model`, `--context-tokens` and, for the provider `anthropic`, `--provider anthropic`. The
window and the command line (`--taco-provider`, `--taco-endpoint`, `--taco-model`, `--taco-context-tokens`) ask for
them; the provider is `openai` unless told, and an `openai` endpoint and model have no default. A key (`--taco-key-env`,
`--taco-key-file`, or the key field) goes into the `env` table of the entry only, as `TACO_AGENT_KEY` or, for
`anthropic`, `ANTHROPIC_API_KEY`, and is not carried over to another provider. `taco-installer taco-agent` changes the
choice later.

### The Android app

`taco-android` is an APK, installed from the desktop with `adb`. Taco does not bundle adb: the licence of Google
for platform-tools is not permissive. The installer uses `TACO_ADB`, `ANDROID_HOME`, `ANDROID_SDK_ROOT`, the `PATH` or
the usual SDK folders, and says where to get platform-tools when it finds none. `taco-installer android install
[--device <serial>]` lists the devices, installs the APK of the feed (`adb install -r`, so an update keeps the data)
and tells the person to open the pairing screen of the editor; `android list` shows the devices and the version of
the app on each. The window has a card "Android devices" on the Installed screen, with a row for each connected device and Install or Update.
An old debug build is signed with another key, so Android refuses the update. The installer detects that, explains
that uninstalling deletes the app's data on the device (it has to be paired again), and asks; only after a yes (or
`--allow-uninstall`) it runs `adb uninstall pl.taco.editor` and installs again. No other package is touched.

## The feed

Every release of `taco-editor` (a `v*` tag, the **stable** channel) and every night build of `develop` (the
**preview** channel) publishes a signed feed with its packages:

```
https://github.com/object-pl/taco-editor/releases/download/feed/stable.json
https://github.com/object-pl/taco-editor/releases/download/feed/stable.json.sig
https://github.com/object-pl/taco-editor/releases/download/feed/preview.json
https://github.com/object-pl/taco-editor/releases/download/feed/preview.json.sig
```

The `feed` release is a fixed release whose assets are replaced on each publish; the package archives
belong to the release of their version.

```json
{
  "format": 1,
  "channel": "stable",
  "published": "2026-12-02T12:00:00Z",
  "expires": "2027-01-02T12:00:00Z",
  "installer": { "version": "0.1.0", "packages": { "x86_64-pc-windows-msvc": { "url": "...", "sha256": "...", "size": 0 } } },
  "packages": [
    {
      "id": "taco-editor",
      "version": "0.1.0",
      "title": "Taco editor",
      "license": "MIT",
      "depends": [],
      "targets": {
        "x86_64-pc-windows-msvc": { "url": "https://github.com/.../taco-editor-0.1.0-x86_64-pc-windows-msvc.zip", "sha256": "...", "size": 0 },
        "x86_64-unknown-linux-gnu": { "url": "...tar.zst", "sha256": "...", "size": 0 }
      },
      "notes": "https://github.com/object-pl/taco-editor/releases/tag/v0.1.0"
    }
  ],
  "workloads": [
    { "id": "editor", "title": "Editor on this computer", "packages": ["taco-editor", "taco-node"] }
  ]
}
```

- `feed.json.sig` is an Ed25519 signature over the exact bytes of `feed.json`. The public key is compiled
  into the installer; the installer also accepts the next key, which is named in the feed signed by the
  current one, so the key can be rotated without a reinstall.
  The signature file holds the 64 raw bytes, or the same bytes as hex or base64 text. The next keys are the
  feed field `next_keys` (hex public keys). Implementation detail: `--feed-key <hex>` replaces the compiled-in key
  for tests and mirrors.
- The private key is a GitHub Actions secret of `taco-editor` (`TACO_RELEASE_KEY`) and has an offline copy
  in the company vault. It never appears in a log.
- `expires` stops an old feed from being replayed: the installer refuses an expired feed and a feed older
  than the newest one it has seen.
- Packages that are not written by Taco (rust-analyzer) are archives that the release
  workflow built from pinned upstream artefacts; the feed names them like any other package, with the checksum of
  that archive (see "Upstream packages").
- A package target may carry `entries`, the system entries it needs, from the fixed list `shortcut`, `launcher`,
  `autostart` (each with `name`, `exe` relative to the package folder, optional `title`, `args` and
  `when_exists`, a path that has to exist for the program to start; `{config}` in them is the settings folder
  of Taco). Without it the installer uses built-in defaults for `taco-editor`, `taco-node` and `taco-installer`;
  on Linux the node's default autostart program is `taco-tray`, as on Windows, with the file `taco-tray.desktop`
  in `$XDG_CONFIG_HOME/autostart`. Where the machine has no graphical session (no `WAYLAND_DISPLAY` and no `DISPLAY`, and an `XDG_SESSION_TYPE` that is neither `wayland` nor `x11`) the same entry becomes a systemd user unit `taco-node.service` in `$XDG_CONFIG_HOME/systemd/user` that runs `taco-node run` on the group of the device; `--node-service systemd|autostart|none` overrides the choice, and a machine never has both. A Linux shortcut may also carry `wm_class` (`StartupWMClass`) and `mime` (`MimeType`).
  An archive holds its files at the top level (a leading `./` folder entry is ignored): `.zip` on
  Windows, `.tar.zst` on Linux. A target may also carry `unpacked`, the size of the
  unpacked files in bytes, which the window shows as the disk size.

## Installing

- Per user, without administrator rights. Windows: `%LOCALAPPDATA%\Programs\Taco`. Linux:
  `~/.local/share/taco` with launchers in `~/.local/bin`, `.desktop` files and the icons of the packages in
  `~/.local/share/icons/hicolor` (README, "System entries").
- Each package version goes into its own folder, `packages/<id>/<version>`. `state.json` names the current
  version of each package, so an update writes the new version next to the old one and switches over
  only when it is complete. The previous version stays until the next update, as a rollback.
- The installer runs no code from inside a package. What a package needs from the system is declared in
  the feed and done by the installer itself, from a fixed list: a Start-menu or `.desktop` shortcut, the
  autostart of the node (the `Run` key on Windows, an XDG autostart file on Linux), an entry in "Apps and
  features" (`HKCU\...\Uninstall\Taco`), a folder on the `PATH`, the `[agents]` entries of `machine.toml`.
  The `PATH` entry on Windows is `<root>\bin` in the `Path` value of `HKCU\Environment`; each `launcher` entry
  is a `.cmd` shim in that folder, and the folder leaves the `Path` with its last shim.
- Programs launched by system entries that should keep a stable path across updates run from `<root>/stable/<name>`,
  a hard link (or a copy) of the current version's file that every install, update, rollback and repair updates:
  on Windows this covers both autostart programs (the tray of the node, so the firewall's approval bound to its path
  stays) and Start-menu shortcuts (so Windows does not treat every update's new target path as a newly installed
  "Recently added" app); on Linux it covers `.desktop` launchers. A program that cannot be linked or copied there is
  started from its version folder, with a note. Uninstall removes the folder.
- A Windows Start-menu shortcut starts its program with the Desktop as the working directory
  (`SHGetKnownFolderPath(FOLDERID_Desktop)`, so a Desktop that OneDrive moved is found), or the profile folder when
  the Desktop cannot be resolved; the Taco shortcut has no arguments. When an existing `.lnk` already matches the
  target, arguments, working directory and name it is left untouched (so Windows sees no change); repair and update
  rewrite it only when something differs (which also migrates shortcuts made by older installers). The same no-rewrite
  rule applies to `.desktop` launchers on Linux.
- The programs carry the installer icon (`assets/taco-installer.ico`, 16 to 256 px). `assets/icon_res.rs`, called from each
  `build.rs`, writes the `.res` file and passes it to the linker on MSVC targets, so a cross build with
  `cargo xwin` needs no resource compiler. The window sets the 32 px frame as its title-bar icon.
- An update of `taco-editor` waits until the editor is closed; an update of `taco-node` stops the node,
  switches and starts it again. The tray node shows that an update is available and opens the installer.
- Repair checks every file of the installed versions against the checksums the installer kept, and
  downloads again what differs.
- Uninstall removes the packages and their system entries. The user's settings (`%APPDATA%\Taco`) and the
  group's keys stay, unless the user ticks "Also remove settings and keys".

## The program

Three programs, built from one engine crate (`crates/engine`) that all of them call:

- `taco-installer` is the command line. Without a command it starts `taco-installer-window` from the same
  folder, with the same options. On Windows the two are separate files: a console program that scripts can wait
  for, and a GUI program that opens no console window. (One file cannot be both: a GUI program is not waited for
  by `cmd` and has no console of its own.)
- `taco-installer-window` is the window.
- `taco-setup` (`TacoSetup.exe` on Windows) is the bootstrapper: a few MB. It fetches the feed, checks it,
  installs the installer package into `<root>/installer/<version>`, makes the Start menu and "Apps and
  features" entries and starts the window. It installs nothing else; the packages are chosen in the window.
  Without a console it reports problems in a message box.

The installer package is the `installer` block of the feed: a version and, per platform, an archive with
`taco-installer` and `taco-installer-window`. The block is optional. The bootstrapper refuses a feed without
it ("no installer"); the other programs ignore its absence. The installer updates itself before it updates
anything else: when the block names a newer version than the running program, the package is unpacked next to
the running one (a running program is never overwritten) and the work goes on in the new program. The command
line runs it with the same arguments and returns its exit code; the window starts the new window and closes. A
program that an update started carries `TACO_INSTALLER_UPDATED` in its environment and does not update again.

- The window is built from `taco-ui` (pinned by commit of `object-pl/taco-editor`) and looks like the editor
  today (`docs/look.md` there): a grid of 4 px, 1 px lines in the `line` colour, square corners, no shadows, IBM Plex
  and Phosphor Thin, 12 px text, controls and rows of 24 px, headers of 32 px with mono 11 px capitals. It has the same
  accessibility as the editor (AccessKit, keyboard, NVDA, Orca). The fonts are compiled in. Updated on 2026-12-04.
  - **Frame.** On Windows the window has no system title bar. The top bar (40 px, a card) is the title bar: the mark of
    the installer (the taco with the gear badge, the 48 px frame of `assets/taco-installer.ico` drawn at 24 px), the
    name, the feed as muted mono text, the status line (a polite live region), Refresh as an icon button and the
    window buttons of Windows (46 by 38 px, glyphs of Segoe Fluent Icons, close red under the pointer). Pressing
    the free space of the bar moves the window and a double press maximizes it. The outermost corners of the top
    bar follow the rounded corners of Windows 11 (`WindowChrome::outer_radius`). Elsewhere the window keeps the frame
    of the system. The title in the task bar is "Taco Installer", with no graphics adapter in it (the adapter is logged).
  - **Navigation** is a strip of tabs in a card of its own under the top bar, as the tabs of the editor look: the
    open tab has the ink and the colour of the sheet, the others the muted ink, no line and no frame. Left, Right,
    Home and End move between the tabs. A rail of icons was not chosen: the screens are five and rarely used, so
    their names stay in view.
  - **Cards** (`panel_with` and `PanelHeader` of `taco-ui`): a 1 px frame, a 32 px header with a 12 px icon, the title in
    mono capitals, a counter and the actions. The lists are rows of 32 px (the buttons in them are 24 px) in a card
    that scrolls, with the names of the columns above. Only the action the screen is for is drawn in the accent colour:
    Update (when it is the only update), Update all, Apply changes, Install, Show available. Other buttons have a 1 px
    frame in the ink or none. A state is told by an icon and a word, never by a colour alone; the owner reads red and
    green alike, and the only red is the close button.
  - **Theme.** The window uses the theme of the editor: `theme` in `machine.toml` (then `group.toml`) of the settings
    folder, one of the eight themes of the editor, Dark without one. It is read when the window opens.
- Screens:
  - **Installed**: the card "Installed" with a row per installed package (Taco on this computer, the node, the other
    packages): version, size on the disk, the state ("Up to date" or "Update available: x"), "Update" when the feed has a
    newer one, "Modify", "Repair", "Uninstall" (after a question) and "Release notes"; with more than one update the
    header of the card has "Update all". Below it the card "Android devices" has a row for each device that adb sees, with
    the version of the app on it and Install or Update, or the message about a missing adb.
  - **Available**: the packages of the feed that are not installed, a row each with "Install".
  - **Modify**: the "Workloads" and "Individual components" tabs, the download and disk size, the packages
    that come in as dependencies, and the install location (editable until the first install). The disk size
    is the feed's optional `unpacked` field, or three times the download as an estimate.
  - **Progress**: a row for each package (waiting, downloading, unpacking, done), cancellable while a download
    runs. A cancelled job leaves what was installed as it was and keeps partly downloaded archives.
  - **Settings**: the channel (stable or preview), the proxy, keeping the downloaded archives, and "Remove
    everything". The settings are saved in `installer.json` in the settings folder of Taco; the command line
    reads them for what its options leave open.
- The window runs jobs on a worker thread. `engine::job::Job` is the one description of an operation (install,
  update, modify, remove, rollback, repair, uninstall); the command line builds a `Job` from its arguments, the
  window from its ticked boxes, and both call `job::run`.
- The editor is replaced only when it is closed: before it switches, repairs, rolls back or removes
  `taco-editor`, the engine looks for a running program whose file is inside `packages/taco-editor` and, if
  there is one, stops with an error that names it. The command line offers to try again at a terminal; the
  window shows a Retry button.
- The command line uses the same engine:

  ```
  taco-installer list [--available]
  taco-installer install --workload editor --workload rust [--quiet]
  taco-installer install --package taco-agent --taco-endpoint http://192.0.2.10:8000/v1 --taco-model demo
  taco-installer update [--all | <package>]
  taco-installer modify --remove taco-agent
  taco-installer rollback <package>
  taco-installer repair
  taco-installer uninstall [--all] [--remove-settings]
  taco-installer export taco.installconfig
  taco-installer install --config taco.installconfig --quiet
  taco-installer taco-agent --taco-key-file key.txt
  taco-installer android list
  taco-installer android install [--device <serial>] [--allow-uninstall]
  ```

  `taco.installconfig` lists the workloads, the packages, the channel and the provider, endpoint and model of the Taco agent (never a key), like `.vsconfig`. One file sets
  up every machine of a team the same way.

## Apple platforms

The installer itself is portable: it is Rust on `taco-ui`, which runs on winit and wgpu (Metal on Apple).
What blocks macOS, iPadOS and iOS is Taco: it has no Apple platform layer (`taco-platform-macos`, `-ios`)
yet. When it has one:

- **macOS**: the installer and Taco as `.app` bundles in `~/Applications`, the node as a launchd agent.
  Without a notarized Developer ID signature Gatekeeper blocks the app, so macOS needs the Apple Developer
  Program (99 USD a year) and a Mac to build and notarize on.
- **iPadOS and iOS**: Apple allows no installer to put apps on these devices. Taco reaches them through
  the App Store or TestFlight, under the same developer account. The desktop installer can only show a link
  and a QR code to it, and then pair the device like the Android one.

These are later decisions for the owner: the developer account, a Mac for the CI, and whether the
iPad gets the editor or only the browser client (phase 9 already runs in Safari).

## Phases

- **I1, engine and feed.** The feed format, its signing and checking, the engine (resolve, download, verify,
  install into versioned folders, switch, roll back, uninstall) and the command line on Windows and Linux,
  for `taco-editor` and `taco-node`. The release workflow in `taco-editor` that builds the archives and
  publishes the preview feed every night.
- **I2, the window.** The `taco-ui` window with the screens above, the bootstrappers, the "Apps and features"
  entry, the autostart, self-update, waiting for the editor to close, the Windows `PATH` entry and tests of
  activation. Done (see README).
- **I3, the other packages.** rust-analyzer and the agents with their `machine.toml` entries (Kilo CLI and Node.js until 2026-12-03, then `taco-agent` only);
  `taco-android` over `adb`. Done (see README). What the installer does not do yet: it does not open the pairing
  screen of the editor (it says to open it), and it does not check that an agent answers.
- **I4, modules.** `.taco` files from phase 11 of Taco, once that phase has its format; the
  `taco.installconfig` export and import.
- **I5, Apple**, when Taco runs there and the owner has decided on the account.

Each phase is finished when its Gherkin scenarios in `tests/features` pass on the Windows VM and on Linux
(LAPTOP-MZ1), as in Taco. The window's scenarios are the features tagged `@window`; they drive the accessibility
tree without a screen.
