# Assets

| File | What | Source | Licence |
|---|---|---|---|
| `taco-installer.ico` | The Rustaco mark (a smiling taco) with a round dark badge holding a gear at the bottom right, so the installer is told apart from the editor; PNG frames of 16, 24, 32, 48, 64, 128 and 256 px, the 4:3 image centred in a transparent square | `assets/icons/rustaco.png` of https://github.com/object-pl/taco-editor, made with `cargo run -p make-icon -- rustaco.png assets/taco-installer.ico --gear` (`tools/make-icon`; without `--gear` it makes the editor's `taco.ico`) | MIT, the licence of the Rustaco repository |
| `icon_res.rs` | Build-script helper that turns the .ico into a Windows `.res` file for the linker | this repository | MIT |
| `hicolor/<size>x<size>/apps/taco-installer.png` | The same icon as `taco-installer.ico` as the PNG files of the Linux icon theme (16, 24, 32, 48, 64, 128 and 256 px); the Linux installer package carries them and the installer copies them to `~/.local/share/icons/hicolor` | `cargo run -p make-icon -- rustaco.png assets/hicolor --hicolor taco-installer --gear` | MIT, the licence of the Rustaco repository |
