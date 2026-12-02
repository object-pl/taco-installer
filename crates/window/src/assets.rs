//! Fonts and icons. The fonts are compiled in (see `assets/fonts/README.md`), so the window uses IBM Plex and
//! Phosphor Thin on a machine that has neither installed. Icons are glyphs of Phosphor Icons, thin weight
//! (`ph-thin`), drawn as text so the renderer antialiases them at every scale.

use taco_render::{Color, Family, TextStyle};
use taco_ui::{Cx, Element, canvas};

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
        ] {
            let mut buf = [0u8; 4];
            let shaped = text.shape(kind.glyph().encode_utf8(&mut buf), &icon_style(20.0), None);
            assert!(shaped.width > 4.0, "{kind:?} has no glyph of width: {}", shaped.width);
        }
    }
}
