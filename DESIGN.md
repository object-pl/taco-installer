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
| `taco-node` | the node: `taco-tray.exe` on Windows, `taco-node` as a systemd user service on Linux | Windows, Linux |
| `taco-android` | the APK, installed on a tablet or phone over `adb` (USB or wireless debugging) | Android, from a desktop |
| `rust-analyzer` | the language server, taken from rust-lang/rust-analyzer releases (MIT or Apache-2.0) | Windows, Linux |
| `node-runtime` | Node.js (MIT), needed by the agents that are npm packages | Windows, Linux |
| `agent-claude-code` | `@agentclientprotocol/claude-agent-acp` (Apache-2.0). The user signs in to Claude Code; the installer never asks for an account. | Windows, Linux |
| `agent-kilo` | `@kilocode/cli` (MIT), with the address of an OpenAI-compatible server asked during setup | Windows, Linux |
| module packs | `.taco` files of phase 11 (languages, modules with code) | wherever the module says |

A **workload** is a named set of packages, as in Visual Studio. The user ticks workloads and can then
change single packages on the "Individual components" tab:

- **Editor on this computer**: `taco-editor`, `taco-node`.
- **Build and agent machine**: `taco-node` only, without a window (a server, a desktop that builds for the
  laptop).
- **Rust**: `rust-analyzer`. It checks for `rustup` and `cargo` and says how to install them, but does
  not install them.
- **Agents**: `node-runtime` plus the agents the user picks; it writes the `[agents.kinds.*]` entries of
  `machine.toml`.
- **Tablet or phone**: `taco-android` on a device connected over `adb`; the installer then opens the
  pairing screen of the editor so the device joins the group with its QR code.

Packages declare their dependencies (`agent-kilo` needs `node-runtime`), and the installer resolves them.
It never removes a package another installed package needs.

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
- Packages that are not built by Taco (rust-analyzer, Node.js, agents from npm) are named in the feed with
  their upstream URL and the checksum that the release workflow computed. The installer downloads them
  from upstream and checks that checksum.
- A package target may carry `entries`, the system entries it needs, from the fixed list `shortcut`, `launcher`,
  `autostart` (each with `name`, `exe` relative to the package folder, optional `title`, `args` and
  `when_exists`, a path that has to exist for the program to start; `{config}` in them is the settings folder
  of Taco). Without it the installer uses built-in defaults for `taco-editor`, `taco-node` and `taco-installer`;
  on Linux the node's default is `taco-node run --group-dir {config}/node`, started once `{config}/node/group.state`
  exists. An archive holds its files at the top level (a leading `./` folder entry is ignored): `.zip` on
  Windows, `.tar.zst` on Linux. A target may also carry `unpacked`, the size of the
  unpacked files in bytes, which the window shows as the disk size.

## Installing

- Per user, without administrator rights. Windows: `%LOCALAPPDATA%\Programs\Taco`. Linux:
  `~/.local/share/taco` with launchers in `~/.local/bin` and `.desktop` files.
- Each package version goes into its own folder, `packages/<id>/<version>`. `state.json` names the current
  version of each package, so an update writes the new version next to the old one and switches over
  only when it is complete. The previous version stays until the next update, as a rollback.
- The installer runs no code from inside a package. What a package needs from the system is declared in
  the feed and done by the installer itself, from a fixed list: a Start-menu or `.desktop` shortcut, the
  autostart of the node (the `Run` key on Windows, a systemd user unit on Linux), an entry in "Apps and
  features" (`HKCU\...\Uninstall\Taco`), a folder on the `PATH`, the `[agents]` entries of `machine.toml`.
  The `PATH` entry on Windows is `<root>\bin` in the `Path` value of `HKCU\Environment`; each `launcher` entry
  is a `.cmd` shim in that folder, and the folder leaves the `Path` with its last shim.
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

- The window is built from `taco-ui` (pinned by commit of `object-pl/taco-editor`), so it follows the Object
  design system (square corners, no shadows, IBM Plex, Phosphor Thin icons) and has the same accessibility as
  the editor (AccessKit, keyboard, NVDA, Orca). The fonts are compiled in. Each screen is a tab, so the tab
  strip is the navigation.
- Screens:
  - **Installed**: one card per installed package (Taco on this computer, the node; each paired Android device
    comes with phase I3), with the version, "Update" when the feed has a newer one, "Modify", "Repair",
    "Uninstall" (after a question) and "Release notes".
  - **Available**: the packages of the feed that are not installed, each with "Install".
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
  taco-installer install --package agent-kilo
  taco-installer update [--all | <package>]
  taco-installer modify --remove agent-claude-code
  taco-installer rollback <package>
  taco-installer repair
  taco-installer uninstall [--all] [--remove-settings]
  taco-installer export taco.installconfig
  taco-installer install --config taco.installconfig --quiet
  taco-installer android install [--device <serial>]
  ```

  `taco.installconfig` lists the workloads, the packages and the channel, like `.vsconfig`. One file sets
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
- **I3, the other packages.** rust-analyzer, Node.js and the two agents with their `machine.toml` entries;
  `taco-android` over `adb`, with pairing.
- **I4, modules.** `.taco` files from phase 11 of Taco, once that phase has its format; the
  `taco.installconfig` export and import.
- **I5, Apple**, when Taco runs there and the owner has decided on the account.

Each phase is finished when its Gherkin scenarios in `tests/features` pass on the Windows VM and on Linux
(LAPTOP-MZ1), as in Taco. The window's scenarios are the features tagged `@window`; they drive the accessibility
tree without a screen.
