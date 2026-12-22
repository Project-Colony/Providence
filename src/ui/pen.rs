//! Boxes and words, drawn one by one at a given place. The timeline and the
//! steps of the setup are made of these alone.

use super::look::Look;
use iced::advanced::text::Renderer as _;
use iced::advanced::{Renderer as _, renderer, text};
use iced::{Color, Pixels, Point, Rectangle, Renderer, Size, alignment, border};

pub struct Pen<'a> {
    pub look: &'a Look,
    pub renderer: &'a mut Renderer,
    pub clip: Rectangle,
}

impl Pen<'_> {
    pub fn quad(&mut self, bounds: Rectangle, color: Color, radius: f32) {
        self.renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: border::rounded(radius),
                ..renderer::Quad::default()
            },
            color,
        );
    }

    pub fn ring(&mut self, bounds: Rectangle, radius: f32) {
        self.renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: border::rounded(radius)
                    .color(self.look.ring(self.look.surface))
                    .width(2),
                ..renderer::Quad::default()
            },
            Color::TRANSPARENT,
        );
    }

    pub fn write(&mut self, content: String, at: Point, size: f32, font: iced::Font, color: Color) {
        // A finite box: an infinite one breaks the text at every letter.
        let bounds = Size::new(self.clip.width.max(1.0), size * 2.0);
        self.renderer.fill_text(
            text::Text {
                content,
                bounds,
                size: Pixels(size),
                line_height: text::LineHeight::default(),
                font,
                align_x: text::Alignment::Default,
                align_y: alignment::Vertical::Top,
                shaping: text::Shaping::Advanced,
                wrapping: text::Wrapping::None,
            },
            at,
            color,
            self.clip,
        );
    }
}
