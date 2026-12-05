# Releases

The installer publishes on GitHub Releases of `object-pl/taco-installer`. The workflow is
`.github/workflows/release.yml`.

| Channel | Trigger | Built from | Assets live in | Version |
|---|---|---|---|---|
| stable | a tag `v*` | the tagged commit | the release of the tag | the tag without `v`, e.g. `0.1.0` |
| preview | every night at 00:23 UTC, and `workflow_dispatch` | `develop` (a dispatch: the branch it is started from) | the rolling pre-release `preview`, whose tag moves to the built commit | `<next>-preview.<YYYYMMDD>.<run number>`, where `<next>` is the newer of the Cargo version and the latest stable release one patch up (with 0.1.0 released: `0.1.1-preview...`), so a preview sorts above the stable it follows |

GitHub runs a schedule and a dispatch only from the workflow file on the default branch (`main`), so the nightly
build starts once `develop` has been merged into `main`. The scheduled run checks out `develop`.

## What a user downloads

| System | Stable | Preview |
|---|---|---|
| Windows | `https://github.com/object-pl/taco-installer/releases/latest/download/TacoSetup.exe` | `https://github.com/object-pl/taco-installer/releases/download/preview/TacoSetup.exe` |
| Linux | `https://github.com/object-pl/taco-installer/releases/latest/download/taco-setup` (then `chmod +x taco-setup`) | `https://github.com/object-pl/taco-installer/releases/download/preview/taco-setup` |

The bootstrapper reads the signed feed of `taco-editor`, installs the installer package and opens the window. A
bootstrapper from the `preview` release was built with `TACO_DEFAULT_CHANNEL=preview` and follows the preview feed;
one from a stable release follows the stable feed. `--channel` and the Settings screen override both. `TacoSetup.exe`
is not code-signed yet: Windows SmartScreen warns once ("More info", "Run anyway").

## Assets

Per release, for each target `x86_64-pc-windows-msvc` and `x86_64-unknown-linux-gnu`:

| File | Contents |
|---|---|
| `TacoSetup.exe` / `taco-setup` | The bootstrapper (`taco-setup`). The Windows file is a GUI program: no console window opens. |
| `taco-installer-<version>-<target>.zip` / `.tar.zst` | The installer package: `taco-installer` and `taco-installer-window` (`.exe` on Windows) at the top level, with `LICENSE` and `licenses/`; the Linux archive also holds `share/icons/hicolor` (the icon of the launcher). |
| `installer-<channel>.json` | The manifest: the `installer` block of the feed (below). |
| `installer-<channel>.json.sha256` | `sha256sum` line of the manifest. |

Linux binaries are built on Ubuntu 22.04 and need glibc 2.35 or newer. Windows binaries link the C runtime
statically. The archives of the three newest preview versions stay on `preview`, because the feed of `taco-editor` names
the build it read, up to a day older than the newest; older ones are deleted after the new ones are uploaded. The
manifest is uploaded last, so it never names a file that is missing.

`scripts/package-release.sh` makes the archive and the bootstrapper file from a cargo `release` folder,
`scripts/write-manifest.sh` the manifest.

The programs carry the version of the release: the workflow writes it into `Cargo.toml` before it builds, so
`taco-installer --version` prints `0.1.0-preview.20261203.7` and a program updates itself when the feed's installer
block names a newer version (`DESIGN.md`, "The program").

## How the feed learns about the installer

The feed is written and signed in `taco-editor`; the signing key exists only there. The installer repository
publishes a manifest and `taco-editor`'s release workflow reads it:

```
https://github.com/object-pl/taco-installer/releases/download/preview/installer-preview.json
https://github.com/object-pl/taco-installer/releases/latest/download/installer-stable.json
```

```json
{
  "version": "0.1.0-preview.20261203.7",
  "packages": {
    "x86_64-pc-windows-msvc": { "url": "https://github.com/object-pl/taco-installer/releases/download/preview/taco-installer-0.1.0-preview.20261203.7-x86_64-pc-windows-msvc.zip", "sha256": "...", "size": 0 },
    "x86_64-unknown-linux-gnu": { "url": ".../taco-installer-...-x86_64-unknown-linux-gnu.tar.zst", "sha256": "...", "size": 0 }
  }
}
```

The manifest is the `installer` block as it appears in `preview.json` and `stable.json`. `taco-editor` fetches it and its
`.sha256`, checks the manifest against the checksum file, downloads each archive and compares sha256 and size, and passes
the file to `taco-feed build --installer`. A manifest that is missing (the channel has no installer release yet) leaves
the block out of the feed; a manifest that fails a check stops the workflow and publishes nothing. The installer
refuses a package whose checksum differs from the signed feed, so a replaced archive on this repository is caught.
The trust ends in the feed signature of `taco-editor`.

The installer workflow does not trigger the feed. The nightly order does the work: the installer is published at 00:23
UTC and the feed of `taco-editor` is written at 01:23 UTC. A change to the installer reaches the preview feed that night;
to have it sooner, run the `Release` workflow of `taco-editor` by hand (`gh workflow run release.yml --ref develop -R
object-pl/taco-editor`). A `repository_dispatch` from here would need a token with write access to `taco-editor` stored in
this repository, which is more reach than the saving is worth.

## Releasing

Stable: tag a commit with `v<version>` (the version in `Cargo.toml` and the tag should agree) and push the tag. The feed
of `taco-editor` picks the installer up the next time it publishes the stable channel.

Preview: nothing to do. `gh workflow run release.yml --ref <branch>` publishes the preview of a branch at once and
replaces the shared preview until the next night.

## Other packages in the feed

The feed that the installer reads has more than the installer block: `taco-editor`, `taco-node`, `taco-android`, and since phase I3
`rust-analyzer` and `taco-agent` (`node-runtime` and `agent-kilo` left on 2026-12-03). This repository publishes none of them. The release workflow of
`taco-editor` builds `rust-analyzer` from a pinned upstream artefact and publishes it as a Taco-built archive; the pin, its checksum,
the licences and the way to change a pin are in `docs/release.md` of `taco-editor`. The installer therefore always downloads from the
release of Taco and checks the checksum of the signed feed; it does not fetch anything from the upstream projects and does not run npm.

The version of such a package follows upstream and has to be semver, as every version in the feed (`rust-analyzer` uses the number that `rust-analyzer --version` prints, not the date tag of its release).

The installer supplies the system entries of these packages itself (`entries::default_entries`), because feeds of version 1 have a closed
list of entry kinds and an older installer fails on a kind it does not know: the launcher `rust-analyzer`, and the `agent` entries that
write `[agents.kinds.*]` into `machine.toml`.
