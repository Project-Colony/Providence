//! The steps of the setup, drawn like the timeline they lead to.

use super::fit::measure;
use super::look::Look;
use super::pen::Pen;
use colony_ui::fonts::glyph_font;
use colony_ui::widgets::icons;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Tree, Widget};
use iced::advanced::{mouse, renderer};
use iced::{Element, Length, Point, Rectangle, Renderer, Size, Theme};
use std::cmp::Ordering;

pub struct Rail<'a> {
    pub look: Look,
    /// The names of the steps, the last one being where they lead: in full, and
    /// for a narrow window.
    pub steps: Vec<(&'a str, &'a str)>,
    pub current: usize,
}

const PILL: f32 = 30.0;

impl<Message> Widget<Message, Theme, Renderer> for Rail<'_> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let height = self.look.px(PILL) + self.look.gap(80.0);
        layout::atomic(limits, Length::Fill, height)
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let look = &self.look;
        let bounds = layout.bounds();
        let mut pen = Pen {
            look,
            renderer,
            clip: *viewport,
        };
        let size = look.typo.sz(13);
        let pill = look.px(PILL);
        let axis = bounds.y + pill + look.gap(26.0);

        // The first name starts at the left end and the last one stops at the
        // right end, so the knobs stand a little inside.
        let inset = look.gap(28.0);
        let pace = (bounds.width - 2.0 * inset) / (self.steps.len() - 1).max(1) as f32;
        let x = |step: usize| bounds.x + inset + pace * step as f32;
        let line = |to: f32, thick: f32| {
            Rectangle::new(
                Point::new(bounds.x, axis - thick / 2.0),
                Size::new(to - bounds.x, thick),
            )
        };
        let disc = |x: f32, radius: f32| {
            Rectangle::new(
                Point::new(x - radius, axis - radius),
                Size::new(2.0 * radius, 2.0 * radius),
            )
        };

        pen.quad(line(bounds.x + bounds.width, 1.0), look.line, 0.0);
        pen.quad(line(x(self.current), 2.0), look.safe, 0.0);
        let width = |name: &str| measure(name, look.typo.regular, size, f32::INFINITY).width;
        let is_tight = self
            .steps
            .iter()
            .any(|(full, _)| width(full) >= pace - look.gap(12.0));
        for (step, (full, short)) in self.steps.iter().enumerate() {
            let name = if is_tight { short } else { full }.to_string();
            let center = x(step);
            if step == self.current {
                let stem = 2.0 * look.zoom();
                pen.quad(
                    Rectangle::new(
                        Point::new(center - stem / 2.0, bounds.y + pill - 1.0),
                        Size::new(stem, axis - bounds.y - pill),
                    ),
                    look.ink,
                    0.0,
                );
                pen.quad(
                    disc(center, 11.0 * look.zoom()),
                    look.ink,
                    11.0 * look.zoom(),
                );
                pen.quad(
                    disc(center, 4.0 * look.zoom()),
                    look.surface,
                    4.0 * look.zoom(),
                );

                let text = measure(&name, look.typo.bold, size, f32::INFINITY);
                let width = text.width + look.px(38.0);
                let left = (center - width / 2.0).max(bounds.x);
                pen.quad(
                    Rectangle::new(Point::new(left, bounds.y), Size::new(width, pill)),
                    look.ink,
                    pill / 2.0,
                );
                pen.write(
                    name,
                    Point::new(
                        left + (width - text.width) / 2.0,
                        bounds.y + (pill - text.height) / 2.0,
                    ),
                    size,
                    look.typo.bold,
                    look.on(look.ink),
                );
                continue;
            }

            let radius = 7.0 * look.zoom();
            match step.cmp(&self.current) {
                Ordering::Less => {
                    pen.quad(disc(center, radius), look.safe, radius);
                    let size = 8.0 * look.zoom();
                    let tick = measure(icons::CHECK, glyph_font(), size, f32::INFINITY);
                    pen.write(
                        icons::CHECK.to_string(),
                        Point::new(center - tick.width / 2.0, axis - tick.height / 2.0),
                        size,
                        glyph_font(),
                        look.on(look.safe),
                    );
                }
                _ => pen.quad(disc(center, radius), look.line, radius),
            }
            // A name that would still touch the next one is left out. The
            // current one is always there.
            let taken = width(&name);
            if taken < pace - look.gap(4.0) {
                let right = bounds.x + bounds.width - taken;
                let left = (center - taken / 2.0).clamp(bounds.x, right.max(bounds.x));
                pen.write(
                    name,
                    Point::new(left, axis + look.gap(18.0)),
                    size,
                    look.typo.regular,
                    look.muted,
                );
            }
        }
    }
}

impl<'a, Message: 'a> From<Rail<'a>> for Element<'a, Message> {
    fn from(rail: Rail<'a>) -> Self {
        Self::new(rail)
    }
}
