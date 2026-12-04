//! Fonts and icons. The fonts are compiled in (see `assets/fonts/README.md`), so the window uses IBM Plex and
//! Phosphor Thin on a machine that has neither installed. Icons are glyphs of Phosphor Icons, thin weight
//! (`ph-thin`), drawn as text so the renderer antialiases them at every scale.

use taco_render::{Color, Family, Image, Rect, Scene, TextStyle, TextSystem};
use taco_ui::{Cx, Element, canvas, div};

const PLEX_SANS: &[u8] = include_bytes!("../assets/fonts/IBMPlexSans-Variable.ttf");
const PLEX_MONO: [&[u8]; 3] = [
    include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-Medium.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-SemiBold.ttf"),
];
const PHOSPHOR_THIN: &[u8] = include_bytes!("../assets/fonts/Phosphor-Thin.ttf");

const ICON_FAMILY: &str = "Phosphor-Thin";

/// Makes the fonts known to the text system. Call once, before the first frame.
pub fn register_fonts(cx: &mut Cx) {
    cx.text.register_font(PLEX_SANS.to_vec());
    for f in PLEX_MONO {
        cx.text.register_font(f.to_vec());
    }
    cx.text.register_font(PHOSPHOR_THIN.to_vec());
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Download,
    Update,
    Repair,
    Remove,
    Package,
    Notes,
    Back,
    Stop,
    Ok,
    Warning,
    Modify,
    Refresh,
    Settings,
    Tasks,
    Tablet,
}

impl Icon {
    /// The private-use code point of the `ph-thin` glyph (from the stylesheet of @phosphor-icons/web 2.1.1).
    pub fn glyph(self) -> char {
        match self {
            // ph-download-simple
            Icon::Download => '\u{e20c}',
            // ph-arrow-clockwise
            Icon::Update => '\u{e036}',
            // ph-wrench
            Icon::Repair => '\u{e5d4}',
            // ph-trash
            Icon::Remove => '\u{e4a6}',
            // ph-package
            Icon::Package => '\u{e390}',
            // ph-note-pencil
            Icon::Notes => '\u{e34c}',
            // ph-arrow-left
            Icon::Back => '\u{e058}',
            // ph-stop
            Icon::Stop => '\u{e46c}',
            // ph-check-circle
            Icon::Ok => '\u{e184}',
            // ph-warning
            Icon::Warning => '\u{e4e0}',
            // ph-squares-four
            Icon::Modify => '\u{e464}',
            // ph-arrows-clockwise is not needed; the refresh button uses the clockwise arrow too
            Icon::Refresh => '\u{e036}',
            // ph-gear
            Icon::Settings => '\u{e270}',
            // ph-list-checks
            Icon::Tasks => '\u{eadc}',
            // ph-device-tablet
            Icon::Tablet => '\u{e1e6}',
        }
    }
}

/// The family of the icon font as a text style of `size` logical pixels.
pub fn icon_style(size: f32) -> TextStyle {
    TextStyle { family: Family::Named(ICON_FAMILY.into()), ..TextStyle::sans(size) }.line_height(size)
}

/// A square element that draws `kind` in `color`, `size` logical pixels wide.
pub fn icon(kind: Icon, color: Color, size: f32) -> Element {
    canvas(move |rect, scene, cx| {
        let mut buf = [0u8; 4];
        let shaped = cx.text.shape(kind.glyph().encode_utf8(&mut buf), &icon_style(size), None);
        scene.text(&shaped, (rect.x + (rect.w - shaped.width) / 2.0, rect.y + (rect.h - size) / 2.0), color);
    })
    .size(size, size)
}

// ---- the window buttons and the mark ----

/// The glyphs of the window buttons of a window without a system title bar, as Windows 11 draws its own: 10 px wide
/// and high, lines one device pixel thick, in the ink. Where the system has Segoe Fluent Icons (Windows 11) or
/// Segoe MDL2 Assets (Windows 10) the glyph is the font's, which is what the system buttons use; elsewhere the
/// shapes are drawn with quads one device pixel thick. The same as the editor draws them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caption {
    Minimize,
    Maximize,
    Restore,
    Close,
}

/// Width and height of a window button glyph in logical pixels.
const GLYPH: f32 = 10.0;

impl Caption {
    fn code(self) -> char {
        match self {
            Caption::Minimize => '\u{e921}',
            Caption::Maximize => '\u{e922}',
            Caption::Restore => '\u{e923}',
            Caption::Close => '\u{e8bb}',
        }
    }
}

fn caption_style(family: &str) -> TextStyle {
    TextStyle { family: Family::Named(family.into()), ..TextStyle::sans(GLYPH) }.line_height(GLYPH)
}

/// The icon font of the system, when it has one: shaping with it must not fall back to the font that shaping with
/// a family that does not exist falls back to.
fn system_font(text: &mut TextSystem) -> Option<&'static str> {
    let probe = |text: &mut TextSystem, family: &str| text.shape("\u{e921}", &caption_style(family), None).font_ids();
    let missing = probe(text, "No Such Family 1c4f");
    ["Segoe Fluent Icons", "Segoe MDL2 Assets"].into_iter().find(|f| probe(text, f) != missing)
}

/// A square element of the glyph size that draws the window button glyph `kind`.
pub fn caption_glyph(kind: Caption, color: Color) -> Element {
    canvas(move |rect, scene, cx| {
        let origin = (rect.x + ((rect.w - GLYPH) / 2.0).floor(), rect.y + ((rect.h - GLYPH) / 2.0).floor());
        if let Some(family) = system_font(&mut cx.text) {
            let mut buf = [0u8; 4];
            let shaped = cx.text.shape(kind.code().encode_utf8(&mut buf), &caption_style(family), None);
            scene.text(&shaped, origin, color);
        } else {
            draw_lines(scene, kind, origin, color, 1.0 / cx.scale.max(1.0));
        }
    })
    .size(GLYPH, GLYPH)
    .no_shrink()
}

/// The shapes with quads `line` logical px thick (one device pixel).
fn draw_lines(scene: &mut Scene, kind: Caption, (x, y): (f32, f32), color: Color, line: f32) {
    let q = |scene: &mut Scene, dx: f32, dy: f32, w: f32, h: f32| scene.quad(Rect::new(x + dx, y + dy, w, h), color);
    let frame = |scene: &mut Scene, dx: f32, dy: f32, size: f32| {
        q(scene, dx, dy, size, line);
        q(scene, dx, dy + size - line, size, line);
        q(scene, dx, dy, line, size);
        q(scene, dx + size - line, dy, line, size);
    };
    match kind {
        Caption::Minimize => q(scene, 0.0, GLYPH / 2.0, GLYPH, line),
        Caption::Maximize => frame(scene, 0.0, 0.0, GLYPH),
        Caption::Restore => {
            // The front square at the bottom left, the back one showing above and to the right.
            frame(scene, 0.0, 2.0, 8.0);
            q(scene, 2.0, 0.0, 8.0, line);
            q(scene, GLYPH - line, 0.0, line, 8.0);
            q(scene, 2.0, 0.0, line, 2.0);
            q(scene, 8.0, 8.0 - line, 2.0, line);
        }
        Caption::Close => {
            // The cross: a diagonal of single device pixels in each direction.
            let steps = (GLYPH / line).round() as usize;
            for i in 0..steps {
                let d = i as f32 * line;
                q(scene, d, d, line, line);
                q(scene, GLYPH - line - d, d, line, line);
            }
        }
    }
}

/// Logical size of the installer mark in the corner of the top bar: square, as the frames of the icon are.
pub const MARK: f32 = 24.0;

const ICO: &[u8] = include_bytes!("../../../assets/taco-installer.ico");

/// The PNG frame of `side` px of `assets/taco-installer.ico`.
pub fn ico_frame(side: u32) -> Option<Image> {
    let le16 = |at: usize| u16::from_le_bytes([ICO[at], ICO[at + 1]]) as usize;
    let le32 = |at: usize| u32::from_le_bytes([ICO[at], ICO[at + 1], ICO[at + 2], ICO[at + 3]]) as usize;
    let dir = (0..le16(4)).map(|i| 6 + 16 * i).find(|d| ICO[*d] as u32 == side)?;
    let png = ICO.get(le32(dir + 12)..)?.get(..le32(dir + 8))?;
    Image::from_png(png).ok()
}

/// The mark of the installer (the taco with the gear badge) for the corner of the top bar: the 48 px frame, drawn at
/// 24 logical px, so the GPU samples it down at 100% and keeps it sharp at 200%.
pub fn mark() -> Element {
    static FRAME: std::sync::OnceLock<Option<Image>> = std::sync::OnceLock::new();
    let image = FRAME.get_or_init(|| ico_frame(48)).clone();
    match image {
        Some(image) => canvas(move |rect: Rect, scene, _| scene.image(rect, &image)),
        None => div(),
    }
    .size(MARK, MARK)
    .no_shrink()
}

#[cfg(test)]
mod tests {
    use super::*;
    use taco_render::TextSystem;

    #[test]
    fn the_fonts_register_and_every_icon_has_a_glyph() {
        let mut text = TextSystem::new();
        assert!(text.register_font(PHOSPHOR_THIN.to_vec()) >= 1);
        assert!(text.register_font(PLEX_SANS.to_vec()) >= 1);
        for kind in [
            Icon::Download,
            Icon::Update,
            Icon::Repair,
            Icon::Remove,
            Icon::Package,
            Icon::Notes,
            Icon::Back,
            Icon::Stop,
            Icon::Ok,
            Icon::Warning,
            Icon::Modify,
            Icon::Refresh,
            Icon::Settings,
            Icon::Tasks,
            Icon::Tablet,
        ] {
            let mut buf = [0u8; 4];
            let shaped = text.shape(kind.glyph().encode_utf8(&mut buf), &icon_style(20.0), None);
            assert!(shaped.width > 4.0, "{kind:?} has no glyph of width: {}", shaped.width);
        }
    }
}
