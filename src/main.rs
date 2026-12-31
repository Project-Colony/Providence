#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use providence::engine::Places;
use providence::{NAME, app, cli, i18n, logging, single_instance};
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

    // The Colony fonts: JetBrainsMono Nerd Font for the interface and its
    // glyphs, OpenDyslexic for the accessibility swap, Font Awesome.
    let result = colony_ui::fonts::BYTES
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
        // The window closes itself, after a restore has cleaned up.
        .exit_on_close_request(false)
        // The folders are shapes, whose slopes need smoothing.
        .antialiasing(true)
        .window(iced::window::Settings {
            size: iced::Size::new(1160.0, 560.0),
            min_size: Some(iced::Size::new(380.0, 320.0)),
            icon: providence::icon::of_the_window(),
            #[cfg(target_os = "linux")]
            platform_specific: iced::window::settings::PlatformSpecific {
                application_id: providence::icon::DESKTOP_ENTRY.to_string(),
                ..Default::default()
            },
            ..iced::window::Settings::default()
        })
        .theme(app::App::theme)
        .subscription(app::App::subscription)
        .default_font(colony_ui::ui_font())
        .run();

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("cannot open the window: {error}");
            ExitCode::FAILURE
        }
    }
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
