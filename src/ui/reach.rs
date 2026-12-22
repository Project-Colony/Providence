//! Tab, Enter and Space for the buttons colony-ui draws, which only know the
//! mouse. It finds them by asking the content where a pointer would click, and
//! presses them by sending it that click.
//!
//! It goes inside a scrollable area, not around one: what is scrolled out of
//! sight does not react to a pointer.

use super::focus::Focus;
use super::look::Look;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, mouse, overlay, renderer};
use iced::keyboard::{self, Key, Modifiers, key::Named};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, border};

pub struct Reach<'a, Message> {
    content: Element<'a, Message>,
    look: Look,
}

impl<'a, Message> Reach<'a, Message> {
    pub fn new(content: impl Into<Element<'a, Message>>, look: &Look) -> Self {
        Self {
            content: content.into(),
            look: *look,
        }
    }

    /// The boxes that react to a click over their whole surface, the outermost
    /// ones only, in the order they are drawn.
    fn targets(&self, tree: &Tree, layout: Layout<'_>, renderer: &Renderer) -> Vec<Rectangle> {
        let everything = layout.bounds();
        let reacts = |point: Point| {
            self.content.as_widget().mouse_interaction(
                tree,
                layout,
                mouse::Cursor::Available(point),
                &everything,
                renderer,
            ) == mouse::Interaction::Pointer
        };

        let mut found = Vec::new();
        let mut left = vec![layout];
        while let Some(node) = left.pop() {
            let bounds = node.bounds();
            let inner = bounds.shrink(2.0);
            let corners = [
                inner.position(),
                inner.center(),
                Point::new(inner.x + inner.width, inner.y + inner.height),
            ];
            // A row of buttons reacts too, except between them.
            let boxes: Vec<_> = node.children().map(|child| child.bounds()).collect();
            let gaps = boxes.windows(2).map(|pair| {
                let (a, b) = (pair[0], pair[1]);
                if b.y >= a.y + a.height {
                    Point::new(inner.center_x(), (a.y + a.height + b.y) / 2.0)
                } else {
                    Point::new((a.x + a.width + b.x) / 2.0, inner.center_y())
                }
            });
            if bounds.width > 4.0
                && bounds.height > 4.0
                && corners.into_iter().chain(gaps).all(reacts)
            {
                found.push(bounds);
            } else {
                left.extend(node.children().rev());
            }
        }
        found
    }
}

/// One entry for each target, kept from one frame to the next.
#[derive(Debug, Default)]
struct State {
    stops: Vec<Focus>,
}

impl<Message> Widget<Message, Theme, Renderer> for Reach<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let node = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        layout::Node::with_children(node.size(), vec![node])
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let targets = self.targets(&tree.children[0], layout.child(0), renderer);
        let state = tree.state.downcast_mut::<State>();
        state.stops.resize(targets.len(), Focus::default());
        for (bounds, stop) in targets.into_iter().zip(&mut state.stops) {
            operation.focusable(None, bounds, stop);
        }
        operation.traverse(&mut |operation| {
            self.content.as_widget_mut().operate(
                &mut tree.children[0],
                layout.child(0),
                renderer,
                operation,
            );
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let focused = tree
            .state
            .downcast_ref::<State>()
            .stops
            .iter()
            .position(|stop| stop.is_on());
        let as_mouse = match event {
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(key),
                modifiers,
                ..
            }) if modifiers.is_empty() => events_for(*key),
            _ => None,
        };
        if let (Some(index), Some(events)) = (focused, as_mouse) {
            let targets = self.targets(&tree.children[0], layout.child(0), renderer);
            if let Some(target) = targets.get(index) {
                for event in &events {
                    // Each with a shell of its own: once one is captured, the
                    // controls would ignore the next.
                    let mut messages = Vec::new();
                    let mut own = Shell::new(&mut messages);
                    self.content.as_widget_mut().update(
                        &mut tree.children[0],
                        event,
                        layout.child(0),
                        mouse::Cursor::Available(target.center()),
                        renderer,
                        clipboard,
                        &mut own,
                        &layout.bounds(),
                    );
                    shell.merge(own, |message| message);
                }
                shell.capture_event();
                return;
            }
        }

        if matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        ) {
            tree.state.downcast_mut::<State>().stops.clear();
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout.child(0),
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout.child(0),
            cursor,
            viewport,
        );
        let stops = &tree.state.downcast_ref::<State>().stops;
        let Some(index) = stops.iter().position(|stop| stop.shows_ring()) else {
            return;
        };
        let targets = self.targets(&tree.children[0], layout.child(0), renderer);
        if let Some(target) = targets.get(index) {
            use iced::advanced::Renderer as _;
            // A layer of its own, above the backgrounds of the content.
            renderer.with_layer(*viewport, |renderer| {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: *target,
                        border: border::rounded(8)
                            .color(self.look.ring(self.look.ground))
                            .width(2),
                        ..renderer::Quad::default()
                    },
                    iced::Color::TRANSPARENT,
                );
            });
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout.child(0),
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout.child(0),
            renderer,
            viewport,
            translation,
        )
    }
}

/// What the mouse would do for a key: a click, or the wheel over a drop-down
/// list, whose menu has no keyboard. The wheel does nothing elsewhere.
fn events_for(key: Named) -> Option<Vec<Event>> {
    let wheel = |y| {
        vec![
            Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::COMMAND)),
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Lines { x: 0.0, y },
            }),
            Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::empty())),
        ]
    };
    match key {
        Named::Enter | Named::Space => Some(vec![
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]),
        Named::ArrowUp => Some(wheel(1.0)),
        Named::ArrowDown => Some(wheel(-1.0)),
        _ => None,
    }
}

impl<'a, Message: 'a> From<Reach<'a, Message>> for Element<'a, Message> {
    fn from(reach: Reach<'a, Message>) -> Self {
        Self::new(reach)
    }
}
