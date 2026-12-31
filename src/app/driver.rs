//! Runs the window without a display, for the tests: it draws, moves the
//! pointer, presses keys, and carries out the tasks as iced would.

use super::{App, Message};
use crate::i18n::{Locale, set_locale};
use crate::preferences::Prefs;
use iced::advanced::clipboard;
use iced::advanced::graphics::text::font_system;
use iced::advanced::renderer::{Headless, Style};
use iced::advanced::widget::Id;
use iced::advanced::widget::operation::{Focusable, Operation, Outcome};
use iced::futures::StreamExt;
use iced::futures::executor::block_on;
use iced::keyboard::{self, Key, Location, Modifiers, key};
use iced::mouse::{self, Cursor};
use iced::time::Instant;
use iced::{Event, Pixels, Point, Rectangle, Renderer, Size, Task, window};
use iced_runtime::user_interface::{Cache, UserInterface};
use iced_runtime::{Action, task};
use std::borrow::Cow;
use std::cell::RefCell;
use std::path::Path;
use std::sync::{Mutex, Once, PoisonError};

/// Runs `work` alone: the theme, the language and the fonts belong to the whole
/// process. They start as a new installation has them, in English, without
/// motion, which would depend on the clock.
pub(crate) fn with_globals(work: impl FnOnce()) {
    static ALONE: Mutex<()> = Mutex::new(());
    static FONTS: Once = Once::new();
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    FONTS.call_once(|| {
        let mut fonts = font_system().write().unwrap();
        for font in colony_ui::fonts::BYTES {
            fonts.load_font(Cow::Borrowed(font));
        }
    });

    Prefs::default().apply();
    colony_ui::set_reduced_motion(true);
    set_locale(Locale::En);
    work();
    // Vulkan cannot be left while the thread ends.
    drop(SPARE.take());
}

pub(crate) struct Driver {
    pub app: App,
    size: Size,
    cache: Option<Cache>,
    renderer: Drawer,
    cursor: Cursor,
}

/// A renderer that the next [`Driver`] of the same test takes over. A graphics
/// card gives about thirty of them to one process, and there are more pictures.
struct Drawer(Option<Renderer>);

thread_local! {
    static SPARE: RefCell<Option<Renderer>> = const { RefCell::new(None) };
}

impl Drawer {
    fn new() -> Self {
        let spare = SPARE.take();
        Self(Some(spare.unwrap_or_else(|| {
            // tiny-skia needs no graphics card, so every machine draws the same.
            let backend = std::env::var("PROVIDENCE_RENDERER").unwrap_or("tiny-skia".into());
            let renderer = Renderer::new(colony_ui::ui_font(), Pixels(16.0), Some(&backend));
            block_on(renderer).expect("this renderer works here")
        })))
    }
}

impl Drop for Drawer {
    fn drop(&mut self) {
        SPARE.set(self.0.take());
    }
}

/// These tests are about what a key means, wherever it is.
const NO_POSITION: key::Physical = key::Physical::Unidentified(key::NativeCode::Unidentified);

pub(crate) fn key_pressed(key: Key, modifiers: Modifiers, text: Option<&str>) -> Event {
    Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: NO_POSITION,
        location: Location::Standard,
        modifiers,
        text: text.map(Into::into),
        repeat: false,
    })
}

impl Driver {
    pub fn new(app: App, size: Size) -> Self {
        let mut driver = Self {
            app,
            size,
            cache: Some(Cache::new()),
            renderer: Drawer::new(),
            cursor: Cursor::Unavailable,
        };
        driver.redraw();
        driver
    }

    pub fn resize(&mut self, size: Size) {
        self.size = size;
        self.redraw();
    }

    fn with_window<T>(
        &mut self,
        work: impl FnOnce(&mut UserInterface<'_, Message, iced::Theme, Renderer>, &mut Renderer) -> T,
    ) -> T {
        let cache = self.cache.take().unwrap_or_default();
        let renderer = self.renderer.0.as_mut().expect("kept until the end");
        let mut window = UserInterface::build(self.app.view(), self.size, cache, renderer);
        let result = work(&mut window, renderer);
        self.cache = Some(window.into_cache());
        result
    }

    /// Hands one event to the controls, and does what follows from it.
    fn event(&mut self, event: Event) {
        self.events(&[event]);
    }

    /// The same for events that came together, as they do after a moment without an
    /// answer.
    pub fn events(&mut self, events: &[Event]) {
        let cursor = self.cursor;
        let mut messages = Vec::new();
        self.with_window(|window, renderer| {
            window.update(
                events,
                cursor,
                renderer,
                &mut clipboard::Null,
                &mut messages,
            );
        });
        for message in messages {
            self.send(message);
        }
    }

    pub fn send(&mut self, message: impl Into<Message>) {
        let task = self.app.update(message.into());
        self.carry_out(task);
        self.redraw();
    }

    /// Runs a task to its end, with the threads it started.
    pub fn carry_out(&mut self, task: Task<Message>) {
        let Some(mut actions) = task::into_stream(task) else {
            return;
        };
        while let Some(action) = block_on(actions.next()) {
            match action {
                Action::Output(message) => self.send(message),
                Action::Widget(operation) => self.operate(operation),
                _ => {}
            }
        }
    }

    fn operate(&mut self, operation: Box<dyn Operation>) {
        let mut next = Some(operation);
        while let Some(mut operation) = next.take() {
            self.with_window(|window, renderer| window.operate(renderer, operation.as_mut()));
            if let Outcome::Chain(then) = operation.finish() {
                next = Some(then);
            }
        }
    }

    pub fn redraw(&mut self) {
        self.event(Event::Window(
            window::Event::RedrawRequested(Instant::now()),
        ));
    }

    pub fn point_at(&mut self, position: Point) {
        self.cursor = Cursor::Available(position);
        self.event(Event::Mouse(mouse::Event::CursorMoved { position }));
        self.redraw();
    }

    pub fn click(&mut self, position: Point) {
        self.point_at(position);
        self.press(true);
        self.press(false);
    }

    pub fn press(&mut self, down: bool) {
        let button = mouse::Button::Left;
        self.event(Event::Mouse(if down {
            mouse::Event::ButtonPressed(button)
        } else {
            mouse::Event::ButtonReleased(button)
        }));
        self.redraw();
    }

    /// Clicks on the first text that starts with `words`.
    pub fn click_on(&mut self, words: &str) {
        let found = self.find(words);
        let bounds = found.unwrap_or_else(|| panic!("{words:?} is not on the screen"));
        self.click(bounds.center());
    }

    /// Where a text is, before any scrolling.
    pub fn find(&mut self, words: &str) -> Option<Rectangle> {
        struct Find<'a>(&'a str, Option<Rectangle>);
        impl Operation for Find<'_> {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
                operate(self);
            }
            fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, text: &str) {
                if self.1.is_none() && text.starts_with(self.0) {
                    self.1 = Some(bounds);
                }
            }
        }
        let mut find = Find(words, None);
        self.with_window(|window, renderer| window.operate(renderer, &mut find));
        find.1
    }

    /// The controls the keyboard can reach, and the one it is on.
    pub fn stops(&mut self) -> (Vec<Rectangle>, Option<usize>) {
        #[derive(Default)]
        struct Stops(Vec<Rectangle>, Option<usize>);
        impl Operation for Stops {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
                operate(self);
            }
            fn focusable(
                &mut self,
                _id: Option<&Id>,
                bounds: Rectangle,
                state: &mut dyn Focusable,
            ) {
                if state.is_focused() {
                    self.1 = Some(self.0.len());
                }
                self.0.push(bounds);
            }
        }
        let mut stops = Stops::default();
        self.with_window(|window, renderer| window.operate(renderer, &mut stops));
        (stops.0, stops.1)
    }

    pub fn key(&mut self, named: key::Named) {
        self.key_with(Key::Named(named), Modifiers::empty(), None);
    }

    pub fn key_with(&mut self, key: Key, modifiers: Modifiers, text: Option<&str>) {
        // Text fields learn of Ctrl from this event only.
        self.event(Event::Keyboard(keyboard::Event::ModifiersChanged(
            modifiers,
        )));
        self.event(key_pressed(key.clone(), modifiers, text));
        self.event(Event::Keyboard(keyboard::Event::KeyReleased {
            key: key.clone(),
            modified_key: key,
            physical_key: NO_POSITION,
            location: Location::Standard,
            modifiers,
        }));
        self.event(Event::Keyboard(keyboard::Event::ModifiersChanged(
            Modifiers::empty(),
        )));
        self.redraw();
    }

    /// The list of what to draw, for the processor.
    pub fn on_the_processor(&mut self) -> &mut iced_tiny_skia::Renderer {
        self.redraw();
        let theme = self.app.theme();
        let text_color = iced::theme::Base::base(&theme).text_color;
        let cursor = self.cursor;
        self.with_window(|window, renderer| {
            window.draw(renderer, &theme, &Style { text_color }, cursor);
        });
        match &mut self.renderer.0 {
            Some(Renderer::Secondary(renderer)) => renderer,
            _ => panic!("the tests draw with the processor"),
        }
    }

    /// The window as RGBA pixels, `scale` for each point.
    pub fn picture(&mut self, scale: f32) -> (Size<u32>, Vec<u8>) {
        self.redraw();
        let theme = self.app.theme();
        let base = iced::theme::Base::base(&theme);
        let style = Style {
            text_color: base.text_color,
        };
        let size = Size::new(
            (self.size.width * scale).round() as u32,
            (self.size.height * scale).round() as u32,
        );
        let cursor = self.cursor;
        let pixels = self.with_window(|window, renderer| {
            window.draw(renderer, &theme, &style, cursor);
            renderer.screenshot(size, scale, base.background_color)
        });
        (size, pixels)
    }

    pub fn save(&mut self, path: &Path, scale: f32) {
        let (size, pixels) = self.picture(scale);
        let file = std::fs::File::create(path).unwrap();
        let mut encoder = png::Encoder::new(file, size.width, size.height);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&pixels).unwrap();
    }
}
