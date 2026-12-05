//! Builds the icons of this repository from the Rustaco mark (`assets/icons/rustaco.png` of taco-editor).
//!
//! The mark is 4:3; as in the editor's window icon it fills the width and sits in the middle of a transparent
//! square. With `--gear` a round badge with a gear sits at the bottom right, which tells the installer apart
//! from the editor in the taskbar and the Start menu. Frames: 16, 24, 32, 48, 64, 128 and 256 px, each a PNG
//! inside the .ico.
//!
//!     cargo run -p make-icon -- <rustaco.png> assets/taco-installer.ico --gear
//!
//! With `--hicolor <name>` the output is a folder, and the frames are written as the PNG files of the Linux icon
//! theme, `<folder>/<size>x<size>/apps/<name>.png`:
//!
//!     cargo run -p make-icon -- <rustaco.png> assets/hicolor --hicolor taco-installer --gear

use std::f32::consts::PI;
use std::process::ExitCode;

const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

/// The badge: its centre and radius as fractions of the side, its fill and the gear's colour.
const BADGE_CENTRE: f32 = 0.78;
const BADGE_RADIUS: f32 = 0.21;
const BADGE_FILL: [u8; 3] = [0x1e, 0x1e, 0x1e];
const GEAR: [u8; 3] = [0xf0, 0xf0, 0xf0];
/// Gear measures relative to the badge radius.
const GEAR_BODY: f32 = 0.56;
const GEAR_TOOTH: f32 = 0.78;
const GEAR_HOLE: f32 = 0.24;
const GEAR_TEETH: f32 = 8.0;
/// The share of each tooth period the tooth takes.
const TOOTH_SHARE: f32 = 0.5;
/// Samples per pixel along each axis, for the antialiased edges of the badge.
const SUPER: u32 = 4;

struct Rgba {
    w: u32,
    h: u32,
    px: Vec<u8>,
}

fn read_png(path: &str) -> Result<Rgba, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{path}: {e}"))?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().map_err(|e| format!("{path}: {e}"))?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or("image too large")?];
    let info = reader.next_frame(&mut buf).map_err(|e| format!("{path}: {e}"))?;
    if info.bit_depth != png::BitDepth::Eight {
        return Err(format!("{path}: only 8-bit images"));
    }
    let px = match info.color_type {
        png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
        png::ColorType::GrayscaleAlpha => {
            buf[..info.buffer_size()].chunks(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect()
        }
        other => return Err(format!("{path}: colour type {other:?}")),
    };
    Ok(Rgba { w: info.width, h: info.height, px })
}

/// Box filter down to `w` by `h`, in premultiplied alpha so transparent edges do not darken.
fn downscale(src: &Rgba, w: u32, h: u32) -> Vec<u8> {
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let (y0, y1) = (y as f32 * src.h as f32 / h as f32, (y + 1) as f32 * src.h as f32 / h as f32);
        for x in 0..w {
            let (x0, x1) = (x as f32 * src.w as f32 / w as f32, (x + 1) as f32 * src.w as f32 / w as f32);
            let mut acc = [0f32; 4];
            let mut area = 0f32;
            for sy in y0.floor() as u32..(y1.ceil() as u32).min(src.h) {
                let wy = (y1.min(sy as f32 + 1.0) - y0.max(sy as f32)).max(0.0);
                for sx in x0.floor() as u32..(x1.ceil() as u32).min(src.w) {
                    let wx = (x1.min(sx as f32 + 1.0) - x0.max(sx as f32)).max(0.0);
                    let wgt = wx * wy;
                    let i = ((sy * src.w + sx) * 4) as usize;
                    let a = src.px[i + 3] as f32 / 255.0;
                    for c in 0..3 {
                        acc[c] += src.px[i + c] as f32 * a * wgt;
                    }
                    acc[3] += a * wgt;
                    area += wgt;
                }
            }
            let o = ((y * w + x) * 4) as usize;
            if area > 0.0 && acc[3] > 0.0 {
                for c in 0..3 {
                    out[o + c] = (acc[c] / acc[3]).round().clamp(0.0, 255.0) as u8;
                }
                out[o + 3] = (acc[3] / area * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// What the badge paints at a point (in units of the side): `None` outside it, else the colour.
fn badge_at(x: f32, y: f32) -> Option<[u8; 3]> {
    let (dx, dy) = (x - BADGE_CENTRE, y - BADGE_CENTRE);
    let r = (dx * dx + dy * dy).sqrt() / BADGE_RADIUS;
    if r > 1.0 {
        return None;
    }
    // Angle within one tooth period, 0 at the middle of a tooth.
    let period = 2.0 * PI / GEAR_TEETH;
    let a = dy.atan2(dx).rem_euclid(period);
    let in_tooth = (a - period / 2.0).abs() >= period * (1.0 - TOOTH_SHARE) / 2.0;
    let outer = if in_tooth { GEAR_TOOTH } else { GEAR_BODY };
    Some(if r <= outer && r >= GEAR_HOLE { GEAR } else { BADGE_FILL })
}

/// Paints the badge over a `side` square, antialiased by supersampling.
fn paint_badge(px: &mut [u8], side: u32) {
    let n = (SUPER * SUPER) as f32;
    for y in 0..side {
        for x in 0..side {
            let mut cover = 0f32;
            let mut col = [0f32; 3];
            for sy in 0..SUPER {
                for sx in 0..SUPER {
                    let fx = (x as f32 + (sx as f32 + 0.5) / SUPER as f32) / side as f32;
                    let fy = (y as f32 + (sy as f32 + 0.5) / SUPER as f32) / side as f32;
                    if let Some(c) = badge_at(fx, fy) {
                        cover += 1.0;
                        for i in 0..3 {
                            col[i] += c[i] as f32;
                        }
                    }
                }
            }
            if cover == 0.0 {
                continue;
            }
            let a = cover / n;
            let o = ((y * side + x) * 4) as usize;
            let under_a = px[o + 3] as f32 / 255.0;
            let out_a = a + under_a * (1.0 - a);
            for i in 0..3 {
                let top = col[i] / cover;
                let under = px[o + i] as f32;
                px[o + i] = ((top * a + under * under_a * (1.0 - a)) / out_a).round().clamp(0.0, 255.0) as u8;
            }
            px[o + 3] = (out_a * 255.0).round() as u8;
        }
    }
}

fn frame(src: &Rgba, side: u32, gear: bool) -> Result<Vec<u8>, String> {
    let h = ((side as f32 * src.h as f32 / src.w as f32).round() as u32).max(1);
    let scaled = downscale(src, side, h);
    let mut px = vec![0u8; (side * side * 4) as usize];
    let top = ((side - h) / 2) as usize;
    px[top * side as usize * 4..][..scaled.len()].copy_from_slice(&scaled);
    if gear {
        paint_badge(&mut px, side);
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, side, side);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::High);
        let mut w = enc.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(&px).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

fn ico(frames: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(&[0, 0, 1, 0]);
    data.extend_from_slice(&(frames.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * frames.len() as u32;
    for (side, png) in frames {
        let dim = if *side >= 256 { 0 } else { *side as u8 };
        data.extend_from_slice(&[dim, dim, 0, 0]);
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&32u16.to_le_bytes());
        data.extend_from_slice(&(png.len() as u32).to_le_bytes());
        data.extend_from_slice(&offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for (_, png) in frames {
        data.extend_from_slice(png);
    }
    data
}

fn run() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let gear = args.iter().any(|a| a == "--gear");
    // `--hicolor <name>`: write `<out-dir>/<size>x<size>/apps/<name>.png` for the icon theme of Linux instead of an .ico.
    let hicolor = args.iter().position(|a| a == "--hicolor").map(|i| {
        let name = args.get(i + 1).cloned().unwrap_or_default();
        args.drain(i..(i + 2).min(args.len()));
        name
    });
    let paths: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let [src, dst] = paths[..] else {
        return Err("usage: make-icon <rustaco.png> <out.ico> [--gear] | make-icon <rustaco.png> <out-dir> --hicolor <name> [--gear]".into());
    };
    let image = read_png(src)?;
    let frames = SIZES.iter().map(|&s| frame(&image, s, gear).map(|p| (s, p))).collect::<Result<Vec<_>, _>>()?;
    let Some(name) = hicolor else {
        return std::fs::write(dst, ico(&frames)).map_err(|e| format!("{dst}: {e}"));
    };
    if name.is_empty() {
        return Err("--hicolor needs the name of the icon".into());
    }
    for (side, png) in frames {
        let dir = std::path::Path::new(dst).join(format!("{side}x{side}")).join("apps");
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let file = dir.join(format!("{name}.png"));
        std::fs::write(&file, png).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("make-icon: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_badge_has_a_gear_with_a_hole_and_teeth() {
        let c = BADGE_CENTRE;
        let r = BADGE_RADIUS;
        assert_eq!(badge_at(c, c), Some(BADGE_FILL), "the hole shows the badge fill");
        assert_eq!(badge_at(c + r * 0.4, c), Some(GEAR), "the body of the gear");
        assert_eq!(badge_at(0.1, 0.1), None, "outside the badge");
        // Along a tooth the gear reaches further than between two teeth.
        let period = 2.0 * PI / GEAR_TEETH;
        let at = |angle: f32, rr: f32| badge_at(c + r * rr * angle.cos(), c + r * rr * angle.sin());
        assert_eq!(at(period / 2.0 + period / 2.0, 0.7), Some(GEAR), "a tooth");
        assert_eq!(at(period / 2.0, 0.7), Some(BADGE_FILL), "the gap between teeth");
    }

    #[test]
    fn an_ico_lists_every_frame_with_its_offset() {
        let frames = vec![(16, vec![1, 2, 3]), (256, vec![4, 5])];
        let data = ico(&frames);
        assert_eq!(&data[..6], &[0, 0, 1, 0, 2, 0]);
        assert_eq!(data[6], 16);
        assert_eq!(data[22], 0, "256 px is written as 0");
        assert_eq!(u32::from_le_bytes(data[18..22].try_into().unwrap()), 38);
        assert_eq!(&data[38..], &[1, 2, 3, 4, 5]);
    }
}
