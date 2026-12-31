#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use providence::engine::{Places, secret_clipboard};
use providence::{NAME, app, cli, i18n, logging, single_instance};
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    // The system's language until the preferences are read: --help uses it.
    i18n::set_locale(i18n::system_locale());

    // Before the log, the preferences and the window, so --version and --help
    // work without a display and leave nothing on the disk.
    let file = match cli::answer(std::env::args_os().skip(1)) {
        cli::Answer::Done(code) => return code,
        cli::Answer::Window(file) => file,
    };

    // The window library would stop with a stack trace.
    #[cfg(target_os = "linux")]
    if !has_display() {
        eprintln!("{}", i18n::t_with("no_display", &[("name", NAME)]));
        return ExitCode::FAILURE;
    }
    without_opengl();

    // Before the log, which belongs to the window that is open.
    let claim = Places::of_user()
        .ok()
        .map(|places| single_instance::claim(&places, file.as_deref()));
    if matches!(claim, Some(None)) {
        return ExitCode::SUCCESS;
    }

    logging::init(logging::Log::Window);
    tracing::info!("{}", cli::VERSION_LINE);

    let result = program(file).run();
    secret_clipboard::take_out_now();

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("cannot open the window: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The window, on the versions of `file` when there is one.
fn program(
    file: Option<PathBuf>,
) -> iced::Application<impl iced::Program<Message = app::Message, Theme = iced::Theme>> {
    // The Colony fonts: JetBrainsMono Nerd Font for the interface and its
    // glyphs, OpenDyslexic for the accessibility swap, Font Awesome.
    colony_ui::fonts::BYTES
        .into_iter()
        .fold(
            iced::application(
                move || app::App::boot(file.clone()),
                app::App::update,
                app::App::view,
            ),
            |application, font| application.font(font),
        )
        .title(NAME)
        // The folders are shapes, whose slopes need smoothing.
        .antialiasing(true)
        .window(iced::window::Settings {
            // The window closes itself, after a restore has cleaned up. This has to
            // be said here: these settings replace all that was said before them.
            exit_on_close_request: false,
            size: iced::Size::new(1160.0, 560.0),
            min_size: Some(iced::Size::new(380.0, 320.0)),
            ..iced::window::Settings::default()
        })
        .theme(app::App::theme)
        .subscription(app::App::subscription)
        .default_font(colony_ui::ui_font())
}

/// Whether a Wayland or X11 session is there, by the names its programs read.
#[cfg(target_os = "linux")]
fn has_display() -> bool {
    ["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

/// Through OpenGL, iced shows only the last shape of a layer: the folders are
/// invisible. A computer without Vulkan gets iced's software renderer instead.
fn without_opengl() {
    const CHOICE: &str = "WGPU_BACKEND";
    if std::env::var_os(CHOICE).is_none() {
        // SAFETY: called at the start of main, before any other thread.
        unsafe { std::env::set_var(CHOICE, "vulkan,metal,dx12") };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// iced would close it at once, in the middle of a restore.
    #[test]
    fn the_window_is_asked_before_it_closes() {
        let window = iced::Program::window(&program(None)).unwrap();
        assert!(!window.exit_on_close_request);
    }
}
