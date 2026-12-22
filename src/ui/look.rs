//! The colours and the sizes of one frame, worked out from the active palette,
//! the text size and the size of the window.

use colony_ui::theme::{
    ColorExt, ThemePalette, active_palette, contrast_on, contrast_ratio, effective_accent,
    is_high_contrast,
};
use colony_ui::{Typography, is_dyslexia_font};
use iced::{Color, Size};

/// The window the sizes below are written for.
const DRAWN_FOR: Size = Size::new(1160.0, 560.0);
/// How much a larger window enlarges everything. Beyond that, the extra room
/// shows more folders and more days.
const LARGEST: f32 = 1.5;

/// The least contrast a quieter text starts from: the white on the green of EVE
/// and what is stronger.
const SOFTENED: f32 = 3.2;

/// The size of a card in the design.
const CARD: Size = Size::new(120.0, 80.0);
/// How much of its width a narrower card keeps.
const TIGHT: f32 = 112.0 / 120.0;

#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub typo: Typography,
    /// The enlargement that comes from the window alone.
    zoom: f32,
    pub strong: bool,
    /// The cards are a little narrower, for one more in a row.
    tight: bool,
    /// The least contrast of a small text with what is behind it.
    legible: f32,

    /// Behind the folders.
    pub ground: Color,
    /// Behind the timeline, and the inside of a card.
    pub surface: Color,
    pub heading: Color,
    pub muted: Color,
    pub line: Color,
    /// All is well: the banner, the days with a copy, what is chosen.
    pub safe: Color,
    pub warning: Color,
    pub error: Color,
    /// The main button and the handle: the strongest colour of the window.
    pub ink: Color,
    /// The banner when there is nothing good or bad to say.
    pub calm: Color,
}

impl Look {
    pub fn current(window: Size) -> Self {
        let palette = active_palette();
        let strong = is_high_contrast();
        let light = palette.bg_primary.is_light();
        // EVE keeps the pale greens of the design. No other theme was drawn by
        // hand for this window, so they follow the usual rule.
        let legible = if strong {
            7.0
        } else if palette == ThemePalette::STELLAR_EVE {
            3.0
        } else {
            4.5
        };
        let zoom = (window.width / DRAWN_FOR.width)
            .min(window.height / DRAWN_FOR.height)
            .clamp(1.0, LARGEST);
        let mut typo = Typography::current();
        typo.scale *= zoom;
        if is_dyslexia_font() {
            // OpenDyslexic has one weight. Asked for a bold one, the text
            // engine takes the bold of another font.
            typo.medium = typo.regular;
            typo.bold = typo.regular;
        }

        // A theme whose accent is orange or red would say "in danger" with
        // the colour that must say "safe".
        let accent = effective_accent();
        let safe = if is_green(accent) {
            accent
        } else {
            palette.success
        };
        Self {
            typo,
            zoom,
            strong,
            tight: false,
            legible,
            ground: palette.bg_primary,
            surface: palette.bg_card,
            heading: palette.text_primary,
            muted: readable(
                palette.text_muted,
                palette.bg_primary,
                palette.text_primary,
                legible,
            ),
            line: if strong {
                palette.text_muted
            } else {
                palette.border_subtle
            },
            safe,
            warning: palette.warning,
            error: palette.error,
            ink: if light {
                mix(palette.text_primary, Color::BLACK, 0.4)
            } else {
                palette.text_primary
            },
            calm: if light {
                mix(palette.text_primary, palette.text_muted, 0.5)
            } else {
                mix(palette.bg_primary, palette.text_muted, 0.35)
            },
        }
    }

    /// A length that follows the text: whatever holds words.
    pub fn px(&self, length: f32) -> f32 {
        length * self.typo.scale
    }

    /// Empty space. Large text makes it grow less, or nothing would be left of
    /// a small window.
    pub fn gap(&self, length: f32) -> f32 {
        let text = self.typo.scale / self.zoom;
        length * self.zoom * (1.0 + (text - 1.0) * 0.4)
    }

    /// The size of a card. OpenDyslexic is much wider than the font the design
    /// is drawn with.
    pub fn card(&self) -> Size {
        let width = if is_dyslexia_font() {
            150.0
        } else {
            CARD.width
        };
        let part = if self.tight { TIGHT } else { 1.0 };
        Size::new(self.px(width * part), self.px(CARD.height))
    }

    /// The space between two cards.
    pub fn card_gap(&self) -> f32 {
        self.px(if self.tight { 12.5 } else { 20.0 })
    }

    /// The empty space on the left of the words of a card.
    pub fn card_margin(&self) -> f32 {
        self.px(if self.tight { 11.0 } else { 14.0 })
    }

    /// The width of the words of a card.
    pub fn card_room(&self) -> f32 {
        let spare = if self.tight { 8.0 } else { 10.0 };
        self.card().width - self.card_margin() - self.px(spare)
    }

    /// The same with narrower cards.
    pub fn tight(self) -> Self {
        Self {
            tight: true,
            ..self
        }
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// The colour of a text over `fill`: white as long as it can be read, as on
    /// the signs this window imitates, otherwise the better of black and white.
    pub fn on(&self, fill: Color) -> Color {
        if !self.strong && contrast_ratio(Color::WHITE, fill) >= 2.9 {
            Color::WHITE
        } else {
            contrast_on(fill)
        }
    }

    /// A quieter text over `fill`, where there is contrast to spare.
    pub fn quiet_on(&self, fill: Color) -> Color {
        let color = self.on(fill);
        let spare = !self.strong && contrast_ratio(color, fill) >= SOFTENED;
        mix(color, fill, if spare { 0.12 } else { 0.0 })
    }

    /// Text in a signal colour on a plain background, darkened or lightened
    /// until it can be read.
    pub fn text_in(&self, color: Color, background: Color) -> Color {
        readable(color, background, self.ink, self.legible)
    }

    /// The outline of a control. Some palettes have a line that disappears on one
    /// of their two backgrounds.
    pub fn edge(&self, background: Color) -> Color {
        if contrast_ratio(self.line, background) >= 1.25 {
            self.line
        } else {
            mix(background, self.ink, 0.3)
        }
    }

    /// The colour of the ring around the control the keyboard is on.
    pub fn ring(&self, background: Color) -> Color {
        if contrast_ratio(self.ink, background) >= 3.0 {
            self.ink
        } else {
            contrast_on(background)
        }
    }
}

/// `color` mixed with a part of `other`, from 0 to 1.
pub fn mix(color: Color, other: Color, part: f32) -> Color {
    let blend = |a: f32, b: f32| a + (b - a) * part;
    Color {
        r: blend(color.r, other.r),
        g: blend(color.g, other.g),
        b: blend(color.b, other.b),
        a: blend(color.a, other.a),
    }
}

fn is_green(color: Color) -> bool {
    color.g > color.r * 1.15 && color.g > color.b * 1.15
}

/// Some palettes have pale secondary colours. They move towards `strong`, and
/// then towards black or white, until a small text in them has the contrast
/// `floor` with the background.
fn readable(color: Color, background: Color, strong: Color, floor: f32) -> Color {
    let last = contrast_on(background);
    let steps = |from, to| (0u8..=5).map(move |step| mix(from, to, f32::from(step) / 5.0));
    steps(color, strong)
        .chain(steps(strong, last))
        .find(|color| contrast_ratio(*color, background) >= floor)
        .unwrap_or(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::driver::with_globals;
    use colony_ui::theme::{THEME_FAMILIES, set_active_theme};

    /// Every theme, with and without high contrast: the banner, the button, the
    /// cards and the notes keep readable texts, and good never looks like bad.
    #[test]
    fn every_theme_stays_readable() {
        with_globals(|| {
            for (family, variant) in THEME_FAMILIES
                .iter()
                .flat_map(|family| family.variants.iter().map(move |v| (family.key, v.key)))
            {
                set_active_theme(family, variant);
                let look = Look::current(DRAWN_FOR);
                let name = format!("{family} {variant}");
                for fill in [look.safe, look.warning, look.error, look.ink, look.calm] {
                    let contrast = contrast_ratio(look.on(fill), fill);
                    assert!(contrast >= 2.9, "{name}: {contrast} on {fill:?}");
                    let quiet = contrast_ratio(look.quiet_on(fill), fill);
                    assert!(quiet >= 2.7, "{name}: {quiet} on {fill:?}");
                }
                for background in [look.ground, look.surface] {
                    for color in [look.muted, look.safe, look.warning, look.error] {
                        let text = look.text_in(color, background);
                        let contrast = contrast_ratio(text, background);
                        let least = if variant == "eve" { 3.0 } else { 4.49 };
                        assert!(contrast >= least, "{name}: {contrast} for {color:?}");
                    }
                }
                assert_ne!(look.safe, look.warning, "{name}");
                assert_ne!(look.safe, look.error, "{name}");
            }
        });
    }

    #[test]
    fn a_large_window_enlarges_up_to_a_limit() {
        with_globals(|| {
            let zoom = |width, height| Look::current(Size::new(width, height)).zoom();
            assert_eq!(zoom(1160.0, 560.0), 1.0);
            assert_eq!(zoom(500.0, 400.0), 1.0);
            assert_eq!(zoom(1920.0, 1080.0), LARGEST);
            assert_eq!(zoom(3000.0, 600.0), 600.0 / 560.0);
        });
    }
}
