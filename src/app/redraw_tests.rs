//! From one view to the next, the processor only draws again the places that iced says
//! have changed. What is on the screen then has to be what drawing everything gives: no
//! line of the view before and no missing word.

use super::driver::{Driver, with_globals};
use super::home::{HomeMessage, Panel};
use super::sample::of_the_design;
use super::*;
use iced::{Rectangle, Size};
use iced_tiny_skia::Layer;
use iced_tiny_skia::graphics::{Viewport, damage};
use tiny_skia::{Mask, PixmapMut};

const SIZE: Size<u32> = Size::new(1160, 560);

struct Screen {
    driver: Driver,
    /// Two pictures that take turns, as in a window: the next one to be drawn still shows
    /// the view before the last.
    pictures: [(Vec<u8>, Vec<Layer>); 2],
}

impl Screen {
    fn new(app: App) -> Self {
        let mut driver = Driver::new(app, Size::new(SIZE.width as f32, SIZE.height as f32));
        let layers = driver.on_the_processor().layers().to_vec();
        let picture = (whole(&mut driver), layers);
        Self {
            driver,
            pictures: [picture.clone(), picture],
        }
    }

    /// Draws the window again as `present` of iced_tiny_skia does.
    fn go_on(&mut self, told: &str) {
        let (mut pixels, before) = std::mem::take(&mut self.pictures[0]);
        let layers = self.driver.on_the_processor().layers().to_vec();
        let changed = damage::diff(&before, &layers, |layer| vec![layer.bounds], Layer::damage);
        let places = damage::group(changed, everything());
        draw_in(&mut self.driver, &mut pixels, &places);
        let whole = whole(&mut self.driver);
        let wrong = pixels.iter().zip(&whole).filter(|(one, two)| one != two);
        assert_eq!(wrong.count(), 0, "after {told}");
        self.pictures[0] = (pixels, layers);
        self.pictures.swap(0, 1);
    }
}

fn everything() -> Rectangle {
    Rectangle::with_size(Size::new(SIZE.width as f32, SIZE.height as f32))
}

fn whole(driver: &mut Driver) -> Vec<u8> {
    let mut pixels = vec![0; (SIZE.width * SIZE.height * 4) as usize];
    draw_in(driver, &mut pixels, &[everything()]);
    pixels
}

fn draw_in(driver: &mut Driver, pixels: &mut [u8], places: &[Rectangle]) {
    let ground = driver.app.theme().palette().background;
    driver.on_the_processor().draw(
        &mut PixmapMut::from_bytes(pixels, SIZE.width, SIZE.height).unwrap(),
        &mut Mask::new(SIZE.width, SIZE.height).unwrap(),
        &Viewport::with_physical_size(SIZE, 1.0),
        places,
        ground,
    );
}

#[test]
fn nothing_of_the_view_before_stays_on_the_screen() {
    with_globals(|| {
        let mut screen = Screen::new(of_the_design());
        let proof = || Message::Home(HomeMessage::Panel(Panel::Proof));
        for message in [
            Message::Home(HomeMessage::Step(-1)),
            Message::Home(HomeMessage::Last),
            proof(),
            proof(),
            Message::Focus(true),
            Message::TogglePreferences,
            Message::TogglePreferences,
        ] {
            let told = format!("{message:?}");
            screen.driver.send(message);
            screen.go_on(&told);
        }
    });
}
