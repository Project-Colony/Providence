//! The icon of the program, for its window and its notifications. `build.rs` gives it
//! to the Windows program.

use iced::window;
use image::ImageFormat;

/// The name of the entry that Colony writes in the menu of the desktop. On Wayland a
/// window brings no icon: the desktop takes the one of the entry of this name.
#[cfg(target_os = "linux")]
pub const DESKTOP_ENTRY: &str = "colony-providence";

pub const PNG: &[u8] = include_bytes!("../assets/icons/icon.png");

/// What Windows and X11 show for the window. It opens without one all the same.
pub fn of_the_window() -> Option<window::Icon> {
    /// Enough for a list of windows on a dense screen.
    const SIDE: u32 = 128;
    let icon = image::load_from_memory_with_format(PNG, ImageFormat::Png).ok()?;
    let icon = image::imageops::thumbnail(&icon.to_rgba8(), SIDE, SIDE);
    window::icon::from_rgba(icon.into_raw(), SIDE, SIDE).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_has_the_icon_of_the_program() {
        let (pixels, size) = of_the_window().unwrap().into_raw();
        let opacity = |x: u32, y: u32| pixels[((y * size.width + x) * 4 + 3) as usize];
        assert_eq!(opacity(0, 0), 0, "nothing in the corner");
        assert_eq!(opacity(size.width / 2, size.height / 2), 255);
    }
}
