//! Providence: encrypted, scheduled copies of personal files.
//!
//! [`engine`] does the work and knows nothing of the window; [`app`] is the
//! window; [`cli`] is `providence run`, started every hour, and `providence
//! status`.

pub mod app;
pub mod background;
pub mod cli;
pub mod engine;
pub mod i18n;
pub mod logging;
pub mod preferences;
pub mod wording;

/// The program's name: a proper noun, the same in every language, and the
/// folder its files live in.
pub const NAME: &str = "Providence";
