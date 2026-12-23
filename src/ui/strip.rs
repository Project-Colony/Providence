//! The timeline: one bar for each day, and a handle to go back in time.

use super::fit::measure;
use super::focus::Focus;
use super::look::{Look, mix};
use super::pen::Pen;
use colony_ui::effects_enabled;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, mouse, renderer};
use iced::keyboard::{self, Key, key::Named};
use iced::time::{Duration, Instant};
use iced::{Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme};
use iced::{touch, window};

/// What happened on a day.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Tone {
    #[default]
    Nothing,
    Good,
    Warning,
    Failed,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Day {
    pub tone: Tone,
    /// From 0 to 1, for a day with a copy. Only these days can be chosen.
    pub height: Option<f32>,
}

/// The words of the timeline, asked for the days it draws.
pub trait Words {
    /// The month, or the date when the month would say little.
    fn start(&self, day: usize) -> String;
    /// The name of the month that begins on this day.
    fn month(&self, day: usize) -> Option<String>;
    /// Under the last bar.
    fn end(&self, day: usize) -> String;
    /// On the handle.
    fn chosen(&self) -> String;
    /// Over the bar under the pointer.
    fn hovered(&self, day: usize) -> String;
    /// Under the bar of a day that calls for a look.
    fn note(&self, day: usize) -> Option<String>;
}

pub struct Strip<'a, Message> {
    look: Look,
    days: &'a [Day],
    chosen: Option<usize>,
    /// How far the copy under way has come.
    growing: Option<f32>,
    words: Box<dyn Words + 'a>,
    on_choose: Box<dyn Fn(usize) -> Message + 'a>,
    on_ask: Option<Message>,
    /// Sent when a day is pressed and the pointer has not moved to another one, or by
    /// Enter, in the place of `on_ask`.
    on_press: Option<Box<dyn Fn(usize) -> Message + 'a>>,
    /// The days whose copies are to go, drawn as an outline.
    hollow: Vec<bool>,
    /// The days that never go, with a mark over them.
    kept: Vec<bool>,
    /// The days that count, the others are pale. `None` when all of them do.
    lit: Option<Vec<bool>>,
    /// The names of the days give their place to something else.
    has_labels: bool,
    /// Beyond the height of the design.
    extra: f32,
    /// How far the date on the handle may go beyond the ends.
    margin: f32,
}

/// The height the design gives to the timeline.
pub const HEIGHT: f32 = 230.0;
/// The room above the tallest bar.
pub const ABOVE: f32 = 82.0;
const BAR: f32 = 10.0;
const PITCH: f32 = 16.4;
const SLIDE: Duration = Duration::from_millis(220);
const RISE: Duration = Duration::from_millis(420);

impl<'a, Message> Strip<'a, Message> {
    pub fn new(
        look: &Look,
        days: &'a [Day],
        chosen: Option<usize>,
        words: impl Words + 'a,
        on_choose: impl Fn(usize) -> Message + 'a,
    ) -> Self {
        Self {
            look: *look,
            days,
            chosen,
            growing: None,
            words: Box::new(words),
            on_choose: Box::new(on_choose),
            on_ask: None,
            on_press: None,
            hollow: Vec::new(),
            kept: Vec::new(),
            lit: None,
            has_labels: true,
            extra: 0.0,
            margin: 0.0,
        }
    }

    pub fn growing(mut self, part: Option<f32>) -> Self {
        self.growing = part;
        self
    }

    /// Sent when a day was chosen with the pointer and the button is up again, and
    /// by Enter: the user wants to know more about it.
    pub fn on_ask(mut self, message: Message) -> Self {
        self.on_ask = Some(message);
        self
    }

    pub fn on_press_maybe(mut self, message: Option<impl Fn(usize) -> Message + 'a>) -> Self {
        self.on_press = message.map(|message| Box::new(message) as Box<dyn Fn(usize) -> Message>);
        self
    }

    pub fn hollow(mut self, days: Vec<bool>) -> Self {
        self.hollow = days;
        self
    }

    pub fn kept(mut self, days: Vec<bool>) -> Self {
        self.kept = days;
        self
    }

    /// The user wants to know more about the chosen day, or to change it. `pressed` is a
    /// day that was pressed, and not only passed on the way.
    fn ask(&self, pressed: Option<usize>, shell: &mut Shell<'_, Message>)
    where
        Message: Clone,
    {
        match (&self.on_press, &self.on_ask) {
            (Some(press), _) => {
                if let Some(day) = pressed {
                    shell.publish(press(day));
                }
            }
            (None, Some(ask)) => shell.publish(ask.clone()),
            (None, None) => {}
        }
    }

    pub fn lit(mut self, lit: Option<Vec<bool>>) -> Self {
        self.lit = lit;
        self
    }

    pub fn labels(mut self, has_labels: bool) -> Self {
        self.has_labels = has_labels;
        self
    }

    /// How far below its top the names of the days are, and how far they reach.
    pub fn labels_at(&self) -> (f32, f32) {
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(1000.0, HEIGHT));
        let top = self.places(bounds, 0).labels;
        (top, top + self.look.typo.sz(13) * 1.3)
    }

    /// Room beyond the height of the design. Taller bars take most of it.
    pub fn extra(mut self, extra: f32) -> Self {
        self.extra = extra;
        self
    }

    pub fn margin(mut self, margin: f32) -> Self {
        self.margin = margin;
        self
    }

    /// The larger empty space beside the date on the handle, over the bars: where
    /// it starts and how wide it is, in a timeline of this `width` that shows its
    /// last days. The bars begin [`ABOVE`] lower than the timeline.
    pub fn beside_handle(&self, width: f32) -> (f32, f32) {
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(width, HEIGHT));
        let places = self.places(bounds, 0);
        let Some(day) = self.chosen else {
            return (0.0, width);
        };
        let (left, pill) = self.pill(&places, places.center(day as f32));
        let gap = self.look.gap(16.0);
        let (before, after) = (left - gap, width - left - pill - gap);
        if before >= after {
            (0.0, before)
        } else {
            (width - after, after)
        }
    }

    /// Where the date on the handle starts, and how wide it is.
    fn pill(&self, places: &Places, center: f32) -> (f32, f32) {
        let look = &self.look;
        let size = look.typo.sz(13);
        let text = measure(&self.words.chosen(), look.typo.bold, size, f32::INFINITY);
        let width = text.width + look.px(38.0);
        let left = (center - width / 2.0).clamp(
            places.left - self.margin,
            (places.right + self.margin - width).max(places.left - self.margin),
        );
        (left, width)
    }

    fn places(&self, bounds: Rectangle, scroll: usize) -> Places {
        let look = &self.look;
        let (bar, pitch) = (BAR * look.zoom(), PITCH * look.zoom());
        let shown = (((bounds.width - bar) / pitch).max(0.0) as usize + 1).max(2);
        let hidden = self.days.len().saturating_sub(shown);
        let pill = 30.0;
        let top = bounds.y + look.gap(14.0) + self.extra * 0.1;
        let bars_top = top + look.px(pill) + look.gap(ABOVE - 44.0);
        let bars_bottom = bars_top + look.gap(58.0) + self.extra * 0.7;
        Places {
            left: bounds.x,
            right: bounds.x + bounds.width,
            bar,
            pitch: (bounds.width - bar) / (shown - 1) as f32,
            first: hidden as i64
                - scroll.min(hidden) as i64
                - shown.saturating_sub(self.days.len()) as i64,
            shown,
            pill_top: top,
            pill_height: look.px(pill),
            bars_top,
            bars_bottom,
            axis: bars_bottom + look.gap(6.0),
            knob: bars_bottom + look.gap(22.0),
            labels: bars_bottom + look.gap(39.0),
        }
    }

    /// The day with a copy closest to the pointer.
    fn nearest(&self, places: &Places, x: f32) -> Option<usize> {
        let position = places.day_at(x);
        self.days
            .iter()
            .enumerate()
            .filter(|(_, day)| day.height.is_some())
            .map(|(index, _)| index)
            .min_by(|a, b| {
                let far = |index: usize| (index as f32 - position).abs();
                far(*a).total_cmp(&far(*b))
            })
    }

    fn color(&self, tone: Tone) -> Color {
        match tone {
            Tone::Nothing => mix(self.look.line, self.look.muted, 0.5),
            Tone::Good => self.look.safe,
            Tone::Warning => self.look.warning,
            Tone::Failed => self.look.error,
        }
    }
}

/// Where everything goes for one width and one scroll position.
#[derive(Debug, Clone, Copy)]
struct Places {
    left: f32,
    right: f32,
    bar: f32,
    pitch: f32,
    /// The day of the leftmost bar. Negative while the history is shorter than
    /// the window.
    first: i64,
    shown: usize,
    pill_top: f32,
    pill_height: f32,
    bars_top: f32,
    bars_bottom: f32,
    axis: f32,
    knob: f32,
    labels: f32,
}

impl Places {
    /// The left edge of the bar of a day, which may be a position between two.
    fn x(&self, day: f32) -> f32 {
        self.left + (day - self.first as f32) * self.pitch
    }

    fn center(&self, day: f32) -> f32 {
        self.x(day) + self.bar / 2.0
    }

    fn day_at(&self, x: f32) -> f32 {
        (x - self.left - self.bar / 2.0) / self.pitch + self.first as f32
    }

    fn shows(&self, day: usize) -> bool {
        let day = day as i64;
        day >= self.first && day < self.first + self.shown as i64
    }

    fn last(&self) -> i64 {
        self.first + self.shown as i64 - 1
    }
}

#[derive(Debug, Default)]
struct State {
    focus: Focus,
    /// How many days are out of sight on the right.
    scroll: usize,
    hovered: Option<usize>,
    /// Where the pointer drags the handle.
    drag: Option<f32>,
    sent: Option<usize>,
    /// The day whose bar was pressed, until the pointer goes to another one.
    pressed: Option<usize>,
    /// The day the handle rests on or goes to, and where it started.
    target: Option<usize>,
    from: f32,
    left_at: Option<Instant>,
    /// When the first bars appeared.
    born: Option<Instant>,
    now: Option<Instant>,
}

impl State {
    fn part(&self, since: Option<Instant>, lasts: Duration) -> f32 {
        let (Some(since), Some(now), true) = (since, self.now, effects_enabled()) else {
            return 1.0;
        };
        let part = (now.saturating_duration_since(since).as_secs_f32() / lasts.as_secs_f32())
            .clamp(0.0, 1.0);
        1.0 - (1.0 - part).powi(3)
    }

    /// The position of the handle, in days.
    fn handle(&self, places: &Places) -> Option<f32> {
        if let Some(x) = self.drag {
            let day = places.day_at(x.clamp(places.left, places.right));
            return Some(day.clamp(places.first.max(0) as f32, places.last() as f32));
        }
        let target = self.target? as f32;
        Some(self.from + (target - self.from) * self.part(self.left_at, SLIDE))
    }

    fn is_moving(&self) -> bool {
        self.part(self.left_at, SLIDE) < 1.0 || self.part(self.born, RISE) < 1.0
    }
}

impl<Message: Clone> Widget<Message, Theme, Renderer> for Strip<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        _renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if self.chosen.is_some() {
            let state = tree.state.downcast_mut::<State>();
            operation.focusable(None, layout.bounds(), &mut state.focus);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        let places = self.places(bounds, state.scroll);

        match event {
            Event::Window(window::Event::RedrawRequested(now)) => {
                state.now = Some(*now);
                if state.born.is_none() && !self.days.is_empty() {
                    state.born = Some(*now);
                }
                if state.target != self.chosen {
                    let from = state.handle(&places);
                    state.target = self.chosen;
                    state.from = from.or(self.chosen.map(|day| day as f32)).unwrap_or(0.0);
                    state.left_at = from.map(|_| *now);
                    if let Some(chosen) = self.chosen.filter(|day| !places.shows(*day)) {
                        // A few days of context around it.
                        let after = self.days.len() - 1 - chosen;
                        state.scroll = if (chosen as i64) < places.first {
                            (after + 3).saturating_sub(places.shown)
                        } else {
                            after.saturating_sub(2)
                        };
                    }
                }
                if state.is_moving() {
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => {
                let over = cursor.position_over(bounds);
                state.focus.clicked(over.is_some());
                if let Some(position) = over.filter(|position| position.y < places.labels)
                    && let Some(day) = self.nearest(&places, position.x)
                {
                    let is_on = (places.day_at(position.x) - day as f32).abs() <= 0.5;
                    state.pressed = is_on.then_some(day);
                    state.drag = Some(position.x);
                    state.sent = Some(day);
                    shell.publish((self.on_choose)(day));
                    shell.capture_event();
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. })
            | Event::Touch(touch::Event::FingerMoved { .. }) => {
                if let (Some(_), Some(position)) = (state.drag, cursor.land().position()) {
                    state.drag = Some(position.x);
                    let day = self.nearest(&places, position.x);
                    if let Some(day) = day.filter(|_| day != state.sent) {
                        state.sent = Some(day);
                        state.pressed = None;
                        shell.publish((self.on_choose)(day));
                    }
                    shell.capture_event();
                    shell.request_redraw();
                    return;
                }
                let hovered = cursor
                    .position_over(bounds)
                    .filter(|at| at.y > places.bars_top - places.pitch && at.y < places.labels)
                    .map(|at| places.day_at(at.x).round())
                    .filter(|day| *day >= 0.0)
                    .map(|day| day as usize)
                    .filter(|day| {
                        self.days
                            .get(*day)
                            .is_some_and(|day| day.tone != Tone::Nothing)
                    });
                if hovered != state.hovered {
                    state.hovered = hovered;
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. })
                if state.drag.is_some() =>
            {
                state.from = state.handle(&places).unwrap_or(0.0);
                state.drag = None;
                state.left_at = state.now.map(|_| Instant::now());
                self.ask(state.pressed.take(), shell);
                shell.capture_event();
                shell.request_redraw();
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Enter),
                modifiers,
                repeat: false,
                ..
            }) if state.focus.is_on() && modifiers.is_empty() && !shell.is_event_captured() => {
                self.ask(self.chosen, shell);
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if cursor.is_over(bounds) => {
                let hidden = self.days.len().saturating_sub(places.shown);
                let steps = match delta {
                    mouse::ScrollDelta::Lines { x, y } => (x + y) * 5.0,
                    mouse::ScrollDelta::Pixels { x, y } => (x + y) / places.pitch,
                };
                let scroll = (state.scroll as f32 + steps).clamp(0.0, hidden as f32) as usize;
                if scroll != state.scroll {
                    state.scroll = scroll;
                    shell.capture_event();
                    shell.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let bounds = layout.bounds();
        let places = self.places(bounds, state.scroll);
        let handle = state.handle(&places).filter(|_| self.chosen.is_some());
        let mut pen = Pen {
            look: &self.look,
            renderer,
            clip: *viewport,
        };

        self.draw_bars(
            &mut pen,
            &places,
            state.part(state.born, RISE),
            handle.is_some(),
        );
        // The line starts with the first copy: before it there is no past.
        let from = if self.days.iter().all(|day| day.tone == Tone::Nothing) {
            places.left
        } else {
            places.x(self.first_shown(&places) as f32)
        };
        pen.quad(
            Rectangle::new(
                Point::new(from, places.axis),
                Size::new(places.right - from, 1.0),
            ),
            self.look.line,
            0.0,
        );
        self.draw_arrows(&mut pen, &places);
        if self.has_labels {
            self.draw_labels(&mut pen, &places);
        }
        if let Some(day) = state
            .hovered
            .filter(|day| state.drag.is_none() && self.chosen != Some(*day) && places.shows(*day))
        {
            self.draw_hovered(&mut pen, &places, day);
        }
        if let Some(handle) = handle
            .filter(|day| *day >= places.first as f32 - 0.5 && *day <= places.last() as f32 + 0.5)
        {
            self.draw_handle(&mut pen, &places, handle, state.focus.shows_ring());
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        let places = self.places(layout.bounds(), state.scroll);
        if state.drag.is_some() {
            mouse::Interaction::Grabbing
        } else if self.chosen.is_some()
            && cursor
                .position_over(layout.bounds())
                .is_some_and(|position| position.y < places.labels)
        {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::None
        }
    }
}

impl<Message> Strip<'_, Message> {
    fn draw_bars(&self, pen: &mut Pen<'_>, places: &Places, rise: f32, has_handle: bool) {
        let radius = 3.0 * self.look.zoom();
        let tallest = places.bars_bottom - places.bars_top;
        let first_copy = self.days.iter().position(|day| day.tone != Tone::Nothing);

        for (index, day) in self.days.iter().enumerate() {
            if !places.shows(index) || first_copy.is_none_or(|first| index < first) {
                continue;
            }
            let x = places.x(index as f32);
            let color = self.color(day.tone);
            let is_lit = self
                .lit
                .as_ref()
                .is_none_or(|lit| lit.get(index) == Some(&true));
            let color = match self.chosen {
                Some(chosen) if has_handle && index == chosen => self.look.ink,
                // With a selection, only the days that have it stand out.
                _ if self.lit.is_some() && is_lit => color,
                _ if !is_lit => mix(
                    self.look.surface,
                    self.look.muted,
                    if self.look.strong { 0.5 } else { 0.25 },
                ),
                Some(chosen) if has_handle && index > chosen => mix(
                    self.look.surface,
                    color,
                    if self.look.strong { 0.6 } else { 0.39 },
                ),
                _ => color,
            };
            if day.tone == Tone::Nothing {
                let size = 3.0 * self.look.zoom();
                let left = x + (places.bar - size) / 2.0;
                pen.quad(
                    Rectangle::new(
                        Point::new(left, places.bars_bottom - size),
                        Size::new(size, size),
                    ),
                    color,
                    size / 2.0,
                );
                continue;
            }
            // The shortest bar of the design is 16 for 58.
            let part = day.height.map_or(0.16, |height| 0.28 + 0.72 * height);
            let height = tallest * part * rise;
            let bar = Rectangle::new(
                Point::new(x, places.bars_bottom - height),
                Size::new(places.bar, height),
            );
            pen.quad(bar, color, radius);
            let is = |days: &[bool]| days.get(index) == Some(&true);
            if is(&self.hollow) {
                let line = 1.7 * self.look.zoom();
                let inside = bar.shrink(line);
                pen.quad(inside, self.look.surface, (radius - line).max(0.0));
            }
            if is(&self.kept) {
                let size = 5.0 * self.look.zoom();
                let mark = Rectangle::new(
                    Point::new(x + (places.bar - size) / 2.0, bar.y - 1.8 * size),
                    Size::new(size, size),
                );
                pen.quad(mark, self.look.ink, size / 2.0);
            }
        }

        if let (Some(part), Some(today)) = (self.growing, self.days.len().checked_sub(1))
            && places.shows(today)
        {
            let whole = Rectangle::new(
                Point::new(places.x(today as f32), places.bars_top),
                Size::new(places.bar, tallest),
            );
            pen.quad(whole, mix(self.look.surface, self.look.safe, 0.25), radius);
            let height = tallest * part.clamp(0.04, 1.0);
            pen.quad(
                Rectangle {
                    y: places.bars_bottom - height,
                    height,
                    ..whole
                },
                self.look.safe,
                radius,
            );
        }
    }

    fn draw_labels(&self, pen: &mut Pen<'_>, places: &Places) {
        let look = &self.look;
        let size = look.typo.sz(13);
        let space = look.gap(18.0);
        let mut taken: Vec<(f32, f32)> = Vec::new();
        let width = |words: &str| measure(words, look.typo.regular, size, f32::INFINITY).width;
        let mut place = |words: String, x: f32, color: Color, pen: &mut Pen<'_>| {
            let width = width(&words);
            let x = x.clamp(places.left, (places.right - width).max(places.left));
            let free = taken
                .iter()
                .all(|(from, to)| x + width + space <= *from || x >= *to + space);
            if free {
                taken.push((x, x + width));
                pen.write(
                    words,
                    Point::new(x, places.labels),
                    size,
                    look.typo.regular,
                    color,
                );
            }
        };

        let visible = |day: &usize| places.shows(*day);
        let note = |day: usize| {
            let words = self.words.note(day)?;
            let color = look.text_in(self.color(self.days[day].tone), look.surface);
            let half = width(&words) / 2.0;
            Some((words, places.center(day as f32) - half, color))
        };
        // What went wrong comes first: where the handle is, then the last days
        // before the first. The names of the days take the room that is left.
        let others = (0..self.days.len()).rev();
        for day in self.chosen.into_iter().chain(others).filter(visible) {
            if let Some((words, x, color)) = note(day) {
                place(words, x, color, pen);
            }
        }
        let Some(last) = usize::try_from(places.last()).ok() else {
            return;
        };
        if self.days.is_empty() {
            return;
        }
        let words = self.words.end(last.min(self.days.len() - 1));
        let x = places.right - width(&words);
        place(words, x, look.muted, pen);
        let first = self.first_shown(places);
        if places.shows(first) {
            let x = places.x(first as f32);
            place(self.words.start(first), x, look.muted, pen);
        }
        for day in (first + 1..self.days.len()).filter(visible) {
            if let Some(month) = self.words.month(day) {
                place(month, places.x(day as f32), look.muted, pen);
            }
        }
    }

    /// The first day on the screen that is not before the first copy.
    fn first_shown(&self, places: &Places) -> usize {
        let first = self.days.iter().position(|day| day.tone != Tone::Nothing);
        first.unwrap_or(0).max(places.first.max(0) as usize)
    }

    /// Says that there are days out of sight, on the left or on the right.
    fn draw_arrows(&self, pen: &mut Pen<'_>, places: &Places) {
        let look = &self.look;
        let size = look.typo.sz(20);
        let font = look.typo.regular;
        let y = places.bars_bottom - size * 1.3;
        let last = places.last() + 1;
        let arrows = [
            (places.first > 0, "‹", places.left - look.gap(16.0)),
            (
                last < self.days.len() as i64,
                "›",
                places.right + look.gap(4.0),
            ),
        ];
        for (_, arrow, x) in arrows.into_iter().filter(|(more, ..)| *more) {
            pen.write(arrow.to_string(), Point::new(x, y), size, font, look.muted);
        }
    }

    fn draw_hovered(&self, pen: &mut Pen<'_>, places: &Places, day: usize) {
        let look = &self.look;
        let size = look.typo.sz(11);
        let words = self.words.hovered(day);
        let needed = measure(&words, look.typo.regular, size, f32::INFINITY);
        let pad = look.gap(8.0);
        let width = needed.width + 2.0 * pad;
        let x = (places.center(day as f32) - width / 2.0)
            .clamp(places.left, (places.right - width).max(places.left));
        let y = places.bars_top - needed.height - look.gap(12.0);
        let bubble = Rectangle::new(
            Point::new(x, y),
            Size::new(width, needed.height + look.gap(6.0)),
        );
        pen.quad(
            bubble,
            mix(look.surface, look.ink, 0.10),
            bubble.height / 2.0,
        );
        pen.write(
            words,
            Point::new(x + pad, y + look.gap(3.0)),
            size,
            look.typo.regular,
            look.heading,
        );
    }

    fn draw_handle(&self, pen: &mut Pen<'_>, places: &Places, day: f32, ring: bool) {
        let look = &self.look;
        let center = places.center(day);
        let size = look.typo.sz(13);
        let words = self.words.chosen();
        let text = measure(&words, look.typo.bold, size, f32::INFINITY);
        let (left, width) = self.pill(places, center);
        let stem = 2.0 * look.zoom();
        let radius = 11.0 * look.zoom();
        let disc = |radius: f32| {
            Rectangle::new(
                Point::new(center - radius, places.knob - radius),
                Size::new(2.0 * radius, 2.0 * radius),
            )
        };

        pen.quad(
            Rectangle::new(
                Point::new(
                    center - stem / 2.0,
                    places.pill_top + places.pill_height - 1.0,
                ),
                Size::new(stem, places.knob - places.pill_top - places.pill_height),
            ),
            look.ink,
            0.0,
        );
        let pill = Rectangle::new(
            Point::new(left, places.pill_top),
            Size::new(width, places.pill_height),
        );
        if ring {
            pen.ring(pill.expand(4.0), places.pill_height / 2.0 + 4.0);
            pen.ring(disc(radius + 4.0), radius + 4.0);
        }
        pen.quad(pill, look.ink, places.pill_height / 2.0);
        pen.write(
            words,
            Point::new(
                left + (width - text.width) / 2.0,
                places.pill_top + (places.pill_height - text.height) / 2.0,
            ),
            size,
            look.typo.bold,
            look.on(look.ink),
        );
        pen.quad(disc(radius), look.ink, radius);
        let hole = 4.0 * look.zoom();
        pen.quad(disc(hole), look.surface, hole);
    }
}

impl<'a, Message: Clone + 'a> From<Strip<'a, Message>> for Element<'a, Message> {
    fn from(strip: Strip<'a, Message>) -> Self {
        Self::new(strip)
    }
}
