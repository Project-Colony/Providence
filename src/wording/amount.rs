//! Numbers, counts and sizes, written the way each language writes them.

use crate::i18n::{Locale, locale, t, t_with};

/// `2 104` in French, `2,104` in English.
pub fn number(value: u64) -> String {
    let digits = value.to_string();
    let separator = match locale() {
        Locale::Fr => '\u{a0}',
        Locale::En => ',',
    };
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(separator);
        }
        text.push(digit);
    }
    text
}

/// A number and its noun, from the keys `<key>_one` and `<key>_many`. French
/// has a singular for zero, English does not.
pub fn count(key: &str, value: u64) -> String {
    let one = match locale() {
        Locale::Fr => value < 2,
        Locale::En => value == 1,
    };
    let key = format!("{key}_{}", if one { "one" } else { "many" });
    t_with(&key, &[("n", &number(value))])
}

/// The same with the first ten numbers in letters, inside a sentence.
pub fn count_in_words(key: &str, value: u64) -> String {
    let words = usize::try_from(value)
        .ok()
        .and_then(|value| t("small_numbers").split(' ').nth(value));
    let digits = number(value);
    count(key, value).replacen(&digits, words.unwrap_or(&digits), 1)
}

/// A size with the units a file manager shows, in thousands.
pub fn size(bytes: u64) -> String {
    let units = t("size_units").split(' ');
    let mut value = bytes as f64;
    let mut unit = "";
    for name in units {
        unit = name;
        // What would be written "1000" goes to the next unit.
        if value < 999.5 {
            break;
        }
        value /= 1000.0;
    }
    let decimals = usize::from(value < 9.95 && bytes >= 1000);
    let text = format!("{value:.decimals$}");
    let text = match locale() {
        Locale::Fr => text.replace('.', ","),
        Locale::En => text,
    };
    format!("{text}\u{a0}{unit}")
}

/// A part from 0 to 1. Never 100 before the end.
pub fn percent(part: f32) -> String {
    let value = (part.clamp(0.0, 1.0) * 100.0) as u8;
    match locale() {
        Locale::Fr => format!("{value}\u{a0}%"),
        Locale::En => format!("{value}%"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::driver::with_globals;
    use crate::i18n::set_locale;

    #[test]
    fn each_language_has_its_own_numbers() {
        with_globals(|| {
            set_locale(Locale::Fr);
            assert_eq!(number(1_234_567), "1\u{a0}234\u{a0}567");
            assert_eq!(count("files", 0), "0 fichier");
            assert_eq!(count("files", 2104), "2\u{a0}104 fichiers");
            assert_eq!(count_in_words("days_ago", 9), "il y a neuf jours");
            assert_eq!(count_in_words("days_ago", 40), "il y a 40 jours");
            assert_eq!(size(2_140_000_000), "2,1\u{a0}Go");
            assert_eq!(size(999_999), "1,0\u{a0}Mo");
            assert_eq!(size(512), "512\u{a0}o");

            set_locale(Locale::En);
            assert_eq!(number(999), "999");
            assert_eq!(count("files", 0), "0 files");
            assert_eq!(count("files", 1), "1 file");
            assert_eq!(count_in_words("days_ago", 9), "nine days ago");
            assert_eq!(size(41_000_000_000), "41\u{a0}GB");
            assert_eq!(percent(0.999), "99%");
        });
    }
}
