//! A panel that slides down the first time it is drawn, and simply stands
//! there when the user asked for less motion.

use colony_ui::effects_enabled;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Renderer as _, Shell, mouse, overlay, renderer};
use iced::time::{Duration, Instant};
use iced::{
    Background, Color, Element, Event, Length, Radians, Rectangle, Renderer, Size, Theme, Vector,
    gradient, window,
};

const LASTS: Duration = Duration::from_millis(200);
/// The height of the shadow under the panel.
const SHADOW: f32 = 8.0;

pub struct Unfold<'a, Message> {
    content: Element<'a, Message>,
}

impl<'a, Message> Unfold<'a, Message> {
    pub fn new(content: impl Into<Element<'a, Message>>) -> Self {
        Self {
            content: content.into(),
        }
    }
}

#[derive(Debug, Default)]
struct State {
    born: Option<Instant>,
    /// What is still hidden, from 1 to 0.
    left: f32,
}

impl<Message> Widget<Message, Theme, Renderer> for Unfold<'_, Message> {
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
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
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
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let state = tree.state.downcast_mut::<State>();
            let born = *state.born.get_or_insert(*now);
            let part = now.saturating_duration_since(born).as_secs_f32() / LASTS.as_secs_f32();
            state.left = if effects_enabled() {
                (1.0 - part.min(1.0)).powi(3)
            } else {
                0.0
            };
            if state.left > 0.0 {
                shell.request_redraw();
            }
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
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
        let left = tree.state.downcast_ref::<State>().left;
        let bounds = layout.bounds();
        let visible = Rectangle {
            height: bounds.height * (1.0 - left),
            ..bounds
        };
        let draw = |renderer: &mut Renderer| {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                layout,
                cursor,
                viewport,
            );
        };
        // The shadow under its lower edge, which moves with it. Not the shadow
        // of a container: the software renderer draws that one outside of any
        // layer, so all the room the panel will take turned grey at once.
        let edge = Rectangle {
            y: bounds.y + visible.height,
            height: SHADOW,
            ..bounds
        };
        let fade = gradient::Linear::new(Radians(std::f32::consts::PI))
            .add_stop(0.0, Color::from_rgba(0.0, 0.0, 0.0, 0.16))
            .add_stop(1.0, Color::TRANSPARENT);
        renderer.fill_quad(
            renderer::Quad {
                bounds: edge,
                ..renderer::Quad::default()
            },
            Background::Gradient(fade.into()),
        );
        if left == 0.0 {
            draw(renderer);
        } else {
            renderer.with_layer(visible, draw);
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
            layout,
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
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: 'a> From<Unfold<'a, Message>> for Element<'a, Message> {
    fn from(unfold: Unfold<'a, Message>) -> Self {
        Self::new(unfold)
    }
}
