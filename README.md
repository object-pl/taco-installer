# Taco Installer

Installer and package manager for [Taco](https://github.com/object-pl/taco-editor): the editor, its node, the agents, rust-analyzer, the Android app and modules. It installs, updates, modifies, repairs and removes them from the command line; the window is planned (phase I2). The design is in [DESIGN.md](DESIGN.md).

Phase I1 is implemented: the engine and the command line, for `taco-editor` and `taco-node` on Windows and Linux. The other packages and `android install` come in phase I3.

## Build

```
cargo build --release -p taco-installer
```

The program is `target/release/taco-installer` (`taco-installer.exe` on Windows). Rust 1.91 or newer.

The release key is not built in yet (see `RELEASE_PUBLIC_KEY_HEX` in `crates/engine/src/keys.rs`). Until it is, every command that reads the feed needs `--feed-key <64 hex digits>`.

## Use

```
taco-installer list [--available]
taco-installer install --workload editor [--workload <id>] [--package <id>]
taco-installer install --config taco.installconfig --quiet
taco-installer update [--all | <package>]
taco-installer modify --remove <package>
taco-installer rollback <package>
taco-installer repair
taco-installer uninstall [--all] [--remove-settings]
taco-installer export taco.installconfig
taco-installer android install      # not available yet, phase I3
```

Options that every command takes:

| Option | Meaning |
|---|---|
| `--root <dir>` | Install folder. Default: `%LOCALAPPDATA%\Programs\Taco` on Windows, `~/.local/share/taco` on Linux. |
| `--channel stable\|preview` | Feed channel. Default: the channel of the last install, then `stable`. |
| `--feed-url <url>` | Address of the feed. The signature is read from the same address plus `.sig`. Default: `https://github.com/object-pl/taco-editor/releases/download/feed/<channel>.json`. |
| `--feed-key <hex>` | Ed25519 public key that replaces the compiled-in release key. |
| `--keep-downloads` | Keep the downloaded archives in `<root>/cache`. |
| `--no-activate` | Do not start or stop the node and do not run `systemctl --user`. |
| `--quiet` | Print only notes and errors. |

### What a command does

- `install` fetches the feed, checks it, resolves workloads and dependencies, downloads each package that is not installed at the feed's version, checks its sha256, unpacks it into `packages/<id>/<version>`, makes the system entries and then writes `state.json`. The feed has to pass four checks first: the Ed25519 signature, the format, the expiry time and the age (a feed older than the newest one seen on the channel is refused).
- `update` does the same for packages that are installed and have a newer version in the feed. The new version is unpacked next to the old one and the switch is the replacement of `state.json`. A failure before that (wrong checksum, broken archive, no network) leaves the installed version as it was. The version before the switch stays as the rollback; the one before that is deleted.
- `rollback <package>` switches back to the version before the last update. Calling it again goes forward.
- `modify --remove <id>` removes a package and the dependencies that nothing else needs. It refuses to remove a package that another installed package depends on.
- `repair` compares every file of the installed versions with the checksums kept at install time, downloads again what differs and makes the system entries again.
- `uninstall` removes all packages and their system entries. The settings (`%APPDATA%\Taco`, `~/.config/taco`, or `TACO_CONFIG_DIR`) and the keys of the group stay unless `--remove-settings` is given.
- `export` writes the workloads, the single packages and the channel as JSON. `install --config` reads that file.

### System entries

Per user, without administrator rights. The installer makes them from the feed's declaration; no program of a package runs during an install.

| | Windows | Linux |
|---|---|---|
| Editor | Start menu shortcut `Taco.lnk` | `~/.local/bin/taco`, `~/.local/share/applications/taco.desktop` |
| Node | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, value `TacoNode` (`taco-tray.exe`) | `~/.local/bin/taco-node`, `~/.config/systemd/user/taco-node.service` |
| Product | `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Taco` | none |

A package target in the feed can carry an `entries` list (`kind` is `shortcut`, `launcher` or `autostart`; `name`; `exe` relative to the package folder; optional `title` and `args`). Without it the installer uses the defaults for `taco-editor` and `taco-node` shown above.

### Archives

A package archive is a `.zip` (Windows) or a `.tar.zst` (Linux) with the files at the top level. Entries that point outside the package folder, and links, are refused.

## Tests

```
cargo test --workspace
```

- Unit tests in `crates/engine/src`.
- `crates/engine/tests/flow.rs` runs the engine against a feed that a local HTTP server serves, including a download that breaks half way and resumes with a `Range` request.
- `tests/features/*.feature` are Gherkin scenarios that run the real `taco-installer` binary against a signed local feed (`crates/cli/tests/acceptance`). Scenarios tagged `@linux` or `@windows` run on that system only. On Windows they read and write the real `HKCU` keys of the user and remove them again.

`scripts/windows-vm-test.sh` cross-builds the tests with `cargo xwin` and runs them on the Windows VM `taco-win11` (from LAPTOP-MZ1).

## Licence

MIT.
