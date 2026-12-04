# Screenshots of the installer window

Taken on the Windows VM `taco-win11` (dark theme, 100%) by `scripts/windows-vm-test.sh --screenshots`, which runs the `@screenshots` scenario of `tests/features/window_screenshots.feature` with the real renderer (wgpu on DirectX 12, the software adapter WARP). The data is a fake feed served from the test: two packages at 1.0.0 installed from it, 1.1.0 offered, 6 MB each.

| File | Screen |
|---|---|
| `installed.png` | Installed: a row for each package, with Update, Modify, Repair, Uninstall and Release notes. |
| `confirm.png` | Installed, with the question that Uninstall asks first. |
| `available.png` | Available: packages of the feed that are not installed. |
| `modify-workloads.png` | Modify, the Workloads tab, with the download and disk size and the install location. |
| `modify-components.png` | Modify, the Individual components tab. |
| `progress-downloading.png` | Progress while a package downloads, with its bar and Cancel. |
| `progress-finished.png` | Progress after an update. |
| `settings.png` | Settings: channel, proxy, keeping downloads, Remove everything. |

`bootstrapper-window.png` is a different kind of picture: the window that `TacoSetup.exe` opened in the Windows VM, after it was downloaded from GitHub Releases (`preview`) and started with no options. It shows the real preview feed (publish time in the header), the channel `preview` and the installer version `0.1.0-preview.20261202.3` in the footer. `scripts/e2e-published.sh --windows` takes it.

`TACO_SCREENSHOT_THEME` (an id of the editor's themes) and `TACO_SCREENSHOT_SCALE` (1, 1.5, 2) make the same scenario draw another theme or scale, for example `light` at 1.5.
