//! The drawings: shield, folder, file, disk and the small signs on them. Each
//! is a function of the box it fills, with the proportions of the design. The
//! frame is scaled to them, but not its strokes, whose width is in points.

use super::look::Look;
use super::press::Status;
use iced::widget::canvas::path::{Arc, Builder};
use iced::widget::canvas::{Fill, Frame, LineCap, LineDash, LineJoin, Path, Stroke};
use iced::{Color, Padding, Point, Radians, Rectangle, Size, Vector, border};

/// What the shield says, for eyes that do not tell the colours apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    Tick,
    /// Something to look at.
    Mark,
    /// Two bars: waiting.
    Pause,
    /// A plus: nothing is protected yet.
    Plus,
    Cross,
    /// A copy is under way.
    Arrow,
    /// A magnifier: the copies are being checked.
    Glass,
}

/// The size the shield is drawn for.
pub const SHIELD: Size = Size::new(68.0, 76.0);

pub fn shield(frame: &mut Frame, sign: Sign, fill: Color, ink: Color) {
    let scale = frame.width() / SHIELD.width;
    frame.scale(scale);
    let outline = Path::new(|path| {
        path.move_to(Point::new(34.0, 0.0));
        path.line_to(Point::new(68.0, 12.0));
        path.line_to(Point::new(68.0, 38.0));
        path.quadratic_curve_to(Point::new(68.0, 62.0), Point::new(34.0, 76.0));
        path.quadratic_curve_to(Point::new(0.0, 62.0), Point::new(0.0, 38.0));
        path.line_to(Point::new(0.0, 12.0));
        path.close();
    });
    frame.fill(&outline, fill);

    let line = |points: &[(f32, f32)]| polyline(points);
    let signs: Vec<Path> = match sign {
        Sign::Tick => vec![line(&[(20.0, 36.0), (31.0, 48.0), (51.0, 23.0)])],
        Sign::Mark => vec![
            line(&[(34.0, 18.0), (34.0, 40.0)]),
            line(&[(34.0, 53.0), (34.0, 53.1)]),
        ],
        Sign::Pause => vec![
            line(&[(27.0, 24.0), (27.0, 48.0)]),
            line(&[(41.0, 24.0), (41.0, 48.0)]),
        ],
        Sign::Plus => vec![
            line(&[(34.0, 23.0), (34.0, 49.0)]),
            line(&[(21.0, 36.0), (47.0, 36.0)]),
        ],
        Sign::Cross => vec![
            line(&[(24.0, 25.0), (44.0, 47.0)]),
            line(&[(44.0, 25.0), (24.0, 47.0)]),
        ],
        Sign::Arrow => vec![
            line(&[(34.0, 19.0), (34.0, 45.0)]),
            line(&[(24.0, 36.0), (34.0, 46.0), (44.0, 36.0)]),
            line(&[(24.0, 56.0), (44.0, 56.0)]),
        ],
        Sign::Glass => vec![
            Path::circle(Point::new(31.0, 32.0), 11.0),
            line(&[(39.5, 40.5), (48.0, 50.0)]),
        ],
    };
    for sign in &signs {
        frame.stroke(sign, round_stroke(ink, 6.0 * scale));
    }
}

/// A disk drawn for `size`, small enough to stand in a line of text, with
/// a sign on it.
pub fn drive(frame: &mut Frame, size: Size, sign: Sign, ink: Color) {
    let scale = frame.width() / size.width;
    frame.scale(scale);
    let line = |width: f32| round_stroke(ink, width * scale);
    let body = Path::rounded_rectangle(
        Point::new(0.75, 0.75),
        Size::new(size.width - 1.5, size.height - 1.5),
        border::radius(3.5),
    );
    frame.stroke(&body, line(1.5));
    frame.fill(&Path::circle(Point::new(5.0, size.height / 2.0), 1.3), ink);
    let (x, y) = (size.width - 10.0, size.height / 2.0);
    let signs: Vec<Path> = match sign {
        Sign::Tick => vec![polyline(&[
            (x - 4.0, y + 0.2),
            (x - 1.0, y + 3.0),
            (x + 4.0, y - 3.0),
        ])],
        Sign::Mark => vec![
            polyline(&[(x, y - 3.6), (x, y + 0.6)]),
            polyline(&[(x, y + 3.5), (x, y + 3.6)]),
        ],
        Sign::Pause => vec![
            polyline(&[(x - 2.0, y - 2.8), (x - 2.0, y + 2.8)]),
            polyline(&[(x + 2.0, y - 2.8), (x + 2.0, y + 2.8)]),
        ],
        Sign::Plus => vec![
            polyline(&[(x - 3.5, y), (x + 3.5, y)]),
            polyline(&[(x, y - 3.5), (x, y + 3.5)]),
        ],
        Sign::Cross => vec![
            polyline(&[(x - 2.8, y - 2.8), (x + 2.8, y + 2.8)]),
            polyline(&[(x + 2.8, y - 2.8), (x - 2.8, y + 2.8)]),
        ],
        Sign::Arrow => vec![
            polyline(&[(x, y - 3.6), (x, y + 3.2)]),
            polyline(&[(x - 3.0, y + 0.6), (x, y + 3.6), (x + 3.0, y + 0.6)]),
        ],
        Sign::Glass => vec![
            Path::circle(Point::new(x - 0.8, y - 0.8), 2.7),
            polyline(&[(x + 1.4, y + 1.4), (x + 3.6, y + 3.6)]),
        ],
    };
    for sign in &signs {
        frame.stroke(sign, line(1.7));
    }
}

/// The sign of a search, this large around `center`.
pub fn magnifier(frame: &mut Frame, center: Point, radius: f32, ink: Color) {
    let glass = Path::circle(
        center - Vector::new(radius * 0.2, radius * 0.2),
        radius * 0.8,
    );
    let handle = Path::line(
        center + Vector::new(radius * 0.4, radius * 0.4),
        center + Vector::new(radius, radius),
    );
    for line in [&glass, &handle] {
        frame.stroke(line, round_stroke(ink, radius * 0.32));
    }
}

/// A plus in the middle of the box.
pub fn plus(frame: &mut Frame, ink: Color) {
    let (x, y) = (frame.width() / 2.0, frame.height() / 2.0);
    let (arm, width) = (frame.height() * 0.24, frame.height() * 0.08);
    for line in [
        polyline(&[(x - arm, y), (x + arm, y)]),
        polyline(&[(x, y - arm), (x, y + arm)]),
    ] {
        frame.stroke(&line, round_stroke(ink, width));
    }
}

/// How a card looks: chosen, plain, or something apart from the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Card {
    Plain,
    Chosen,
    /// Dashed: not in the copy, or a place to add something.
    Apart,
    /// Dashed in the colour of a warning.
    Missing,
    /// Chosen, and not on this computer: dashed, with the tick.
    ChosenAway,
}

/// What the card is the picture of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Folder,
    File,
    Disk,
}

/// The background of a card, with the tick of a chosen one in its right corner.
/// `crowded` when the words take more than two lines: the tick is then smaller,
/// above them.
pub fn card(frame: &mut Frame, look: &Look, kind: Kind, card: Card, crowded: bool, status: Status) {
    let scale = look.typo.scale;
    let size = Size::new(frame.width() / scale, frame.height() / scale);
    frame.scale(scale);

    let resting = match card {
        Card::Chosen => look.safe,
        Card::Plain => look.surface,
        Card::Apart | Card::Missing | Card::ChosenAway => look.ground,
    };
    let strength = if status.pressed {
        0.16
    } else {
        0.07 * status.hover
    };
    let fill = super::look::mix(resting, look.ink, strength);
    let edge = match card {
        Card::Chosen => fill,
        Card::ChosenAway => look.safe,
        Card::Missing => look.warning,
        // Dashes need more colour than a line to be seen as much.
        Card::Apart => super::look::mix(look.line, look.muted, 0.6 + 0.4 * status.hover),
        Card::Plain => super::look::mix(look.line, look.safe, status.hover * 0.8),
    };
    let width = look.zoom() * if look.strong { 2.0 } else { 1.0 };

    let outline = outline(kind, size, 0.5);
    frame.fill(&outline, fill);
    frame.stroke(
        &outline,
        Stroke {
            line_dash: match card {
                Card::Apart | Card::Missing | Card::ChosenAway => LineDash {
                    segments: &[6.0, 5.0],
                    offset: 0,
                },
                _ => LineDash::default(),
            },
            ..Stroke::default()
                .with_color(edge)
                .with_width(width)
                .with_line_join(LineJoin::Round)
        },
    );
    match kind {
        Kind::File => {
            let fold = polyline(&[
                (size.width - 18.0, 0.5),
                (size.width - 18.0, 18.0),
                (size.width - 0.5, 18.0),
            ]);
            let color = if card == Card::Chosen {
                look.on(fill)
            } else {
                edge
            };
            frame.stroke(&fold, round_stroke(color, width));
        }
        Kind::Disk if !crowded => {
            let slot = Path::rounded_rectangle(
                Point::new(14.0, 14.0),
                Size::new(26.0, 5.0),
                border::radius(2.5),
            );
            let lamp = Path::circle(Point::new(size.width - 18.0, 16.5), 3.0);
            let color = if card == Card::Chosen {
                look.on(fill)
            } else {
                look.safe
            };
            frame.fill(&slot, Color { a: 0.55, ..color });
            if card != Card::Chosen {
                frame.fill(&lamp, color);
            }
        }
        Kind::Disk | Kind::Folder => {}
    }

    if matches!(card, Card::Chosen | Card::ChosenAway) {
        let ink = if card == Card::Chosen {
            look.on(fill)
        } else {
            look.safe
        };
        let (y, part) = if crowded { (21.0, 0.6) } else { (22.0, 1.0) };
        let x = size.width - 8.0 - 20.0 * part;
        let tick = polyline(&[
            (x, y + 8.0 * part),
            (x + 7.0 * part, y + 16.0 * part),
            (x + 20.0 * part, y),
        ]);
        frame.stroke(
            &tick,
            Stroke::default()
                .with_color(ink)
                .with_width(3.5 * part.sqrt() * scale),
        );
    }
    if status.focused {
        // Inside the card, so its neighbour or the edge of the list cannot
        // hide a part of it.
        let ring = self::outline(kind, size, 4.0);
        frame.stroke(&ring, round_stroke(look.ring(fill), 2.0));
    }
}

/// The outline of a card, `inset` inside its box.
fn outline(kind: Kind, size: Size, inset: f32) -> Path {
    let (left, top) = (inset, inset);
    let (right, bottom) = (size.width - inset, size.height - inset);
    let radius = (8.0 - inset * 0.5).max(3.0);
    let corner = |path: &mut Builder, corner: (f32, f32), next: (f32, f32)| {
        path.arc_to(
            Point::new(corner.0, corner.1),
            Point::new(next.0, next.1),
            radius,
        );
    };
    match kind {
        // A tab at the left, and a slope down to the body.
        Kind::Folder => Path::new(|path| {
            path.move_to(Point::new(left + radius, top));
            path.line_to(Point::new(40.0, top));
            path.line_to(Point::new(52.0, 12.0 + top));
            path.line_to(Point::new(right - radius, 12.0 + top));
            corner(path, (right, 12.0 + top), (right, bottom));
            path.line_to(Point::new(right, bottom - radius));
            corner(path, (right, bottom), (left, bottom));
            path.line_to(Point::new(left + radius, bottom));
            corner(path, (left, bottom), (left, top));
            path.line_to(Point::new(left, top + radius));
            corner(path, (left, top), (right, top));
            path.close();
        }),
        // A sheet of paper with a folded corner.
        Kind::File => Path::new(|path| {
            path.move_to(Point::new(left + radius, top));
            path.line_to(Point::new(right - 17.5, top));
            path.line_to(Point::new(right, top + 17.5));
            path.line_to(Point::new(right, bottom - radius));
            corner(path, (right, bottom), (left, bottom));
            path.line_to(Point::new(left + radius, bottom));
            corner(path, (left, bottom), (left, top));
            path.line_to(Point::new(left, top + radius));
            corner(path, (left, top), (right, top));
            path.close();
        }),
        Kind::Disk => Path::rounded_rectangle(
            Point::new(left, top),
            Size::new(right - left, bottom - top),
            border::radius(radius + 2.0),
        ),
    }
}

/// A line under the words of a control, from 0 to 1, to say that they can be
/// pressed.
pub fn underline(frame: &mut Frame, around: Padding, color: Color, strength: f32) {
    if strength <= 0.0 {
        return;
    }
    let size = Size::new(frame.width() - around.left - around.right, 1.0);
    let at = Point::new(around.left, frame.height() - around.bottom);
    let color = Color {
        a: strength,
        ..color
    };
    frame.fill_rectangle(at, size, color);
}

pub fn disc(frame: &mut Frame, center: Point, radius: f32, color: Color) {
    frame.fill(&Path::circle(center, radius), color);
}

/// A plain rounded box, for the buttons.
pub fn rounded(frame: &mut Frame, radius: f32, fill: impl Into<Fill>) {
    let size = frame.size();
    frame.fill(
        &Path::rounded_rectangle(Point::ORIGIN, size, border::radius(radius)),
        fill,
    );
}

/// The edge of a rounded box, `width` thick and inside it.
pub fn rim(frame: &mut Frame, radius: f32, color: Color, width: f32) {
    let half = width / 2.0;
    let bounds = Rectangle::with_size(frame.size()).shrink(half);
    frame.stroke(
        &Path::rounded_rectangle(
            bounds.position(),
            bounds.size(),
            border::radius((radius - half).max(0.0)),
        ),
        Stroke::default().with_color(color).with_width(width),
    );
}

/// A ring `inset` inside a rounded box: on a dark button, one on the edge
/// would not be seen.
pub fn inner_ring(frame: &mut Frame, radius: f32, inset: f32, color: Color) {
    let bounds = Rectangle::with_size(frame.size()).shrink(inset);
    frame.stroke(
        &Path::rounded_rectangle(
            bounds.position(),
            bounds.size(),
            border::radius((radius - inset).max(0.0)),
        ),
        Stroke::default().with_color(color).with_width(2.0),
    );
}

/// The left part of a pill, from 0 to 1: how far a restore has come. Drawn as a
/// path of its own, since what a clip holds goes under the rest on some
/// graphics cards.
pub fn pill_part(frame: &mut Frame, part: f32, color: Color) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let (width, radius) = (frame.width(), frame.height() / 2.0);
    let end = width * part.clamp(0.0, 1.0);
    if end < 0.5 {
        return;
    }
    let arc = |x: f32, from: f32, to: f32| Arc {
        center: Point::new(x, radius),
        radius,
        start_angle: Radians(from),
        end_angle: Radians(to),
    };
    let path = Path::new(|path| {
        if end < radius {
            // Not further than the first round end.
            let half = ((radius - end) / radius).acos();
            path.arc(arc(radius, PI - half, PI + half));
        } else {
            path.arc(arc(radius, FRAC_PI_2, 3.0 * FRAC_PI_2));
            let past = end - (width - radius);
            if past <= 0.0 {
                path.line_to(Point::new(end, 0.0));
                path.line_to(Point::new(end, 2.0 * radius));
            } else {
                // By short lines: a second arc would begin a shape of its own.
                const STEPS: u8 = 32;
                let cut = (past / radius).min(1.0).acos();
                let mut follow = |from: f32, to: f32| {
                    for step in 0..=STEPS {
                        let angle = from + (to - from) * f32::from(step) / f32::from(STEPS);
                        let (sin, cos) = angle.sin_cos();
                        let x = width - radius + radius * cos;
                        path.line_to(Point::new(x, radius + radius * sin));
                    }
                };
                follow(-FRAC_PI_2, -cut);
                follow(cut, FRAC_PI_2);
            }
        }
        path.close();
    });
    frame.fill(&path, color);
}

/// Four dots in a row that take turns: work whose end nobody knows.
pub fn dots(frame: &mut Frame, color: Color, step: usize) {
    let radius = frame.height() / 2.0;
    let pace = (frame.width() - 2.0 * radius) / 3.0;
    for dot in 0u8..4 {
        let alpha = if usize::from(dot) == step % 4 {
            1.0
        } else {
            0.35
        };
        frame.fill(
            &Path::circle(Point::new(radius + pace * f32::from(dot), radius), radius),
            Color { a: alpha, ..color },
        );
    }
}

fn polyline(points: &[(f32, f32)]) -> Path {
    Path::new(|path| {
        for (index, (x, y)) in points.iter().enumerate() {
            let point = Point::ORIGIN + Vector::new(*x, *y);
            if index == 0 {
                path.move_to(point);
            } else {
                path.line_to(point);
            }
        }
    })
}

fn round_stroke(color: Color, width: f32) -> Stroke<'static> {
    Stroke::default()
        .with_color(color)
        .with_width(width)
        .with_line_cap(LineCap::Round)
        .with_line_join(LineJoin::Round)
}
