//! Days and moments, as one says them.

use super::amount::{count, count_in_words};
use crate::engine::due::days_since;
use crate::i18n::{Locale, locale, t, t_with};
use jiff::civil::Date;
use jiff::{Timestamp, ZonedDateTime};

/// `octobre`.
pub fn month(date: Date) -> &'static str {
    t("months")
        .split(' ')
        .nth(usize::from(date.month().unsigned_abs()) - 1)
        .unwrap_or_default()
}

/// `12 décembre`, with the year when it is not the one of `today`.
pub fn day(date: Date, today: Date) -> String {
    let number = match (locale(), date.day()) {
        (Locale::Fr, 1) => "1er".to_string(),
        (_, day) => day.to_string(),
    };
    let day = format!("{number} {}", month(date));
    if date.year() == today.year() {
        day
    } else {
        format!("{day} {}", date.year())
    }
}

/// `12 déc. 2026`, for a place with little room.
pub fn short(date: Date, today: Date) -> String {
    let months = t("months_short").split(' ').collect::<Vec<_>>();
    let month = months
        .get(usize::from(date.month().unsigned_abs()) - 1)
        .copied()
        .unwrap_or_default();
    if date.year() == today.year() {
        format!("{} {month}", date.day())
    } else {
        format!("{} {month} {}", date.day(), date.year())
    }
}

/// `le 12 décembre`, `hier` or `aujourd’hui`.
pub fn on_day(date: Date, today: Date) -> String {
    match today.duration_since(date).as_hours().div_euclid(24) {
        0 => t("today").to_string(),
        1 => t("yesterday").to_string(),
        _ => t_with("on_day", &[("day", &day(date, today))]),
    }
}

/// `aujourd’hui`, or the day itself.
pub fn end(date: Date, today: Date) -> String {
    if date == today {
        t("today").to_string()
    } else {
        day(date, today)
    }
}

/// `14 h 05`.
pub fn clock(at: Timestamp, now: &ZonedDateTime) -> String {
    let at = at.to_zoned_datetime(now.time_zone().clone());
    match locale() {
        Locale::Fr => format!("{}\u{a0}h\u{a0}{:02}", at.hour(), at.minute()),
        Locale::En => format!("{}:{:02}", at.hour(), at.minute()),
    }
}

/// `cette nuit`, `hier`, `il y a neuf jours`. A moment in the future comes from
/// a clock that was wrong, and is given as a date.
pub fn ago(at: Timestamp, now: &ZonedDateTime) -> String {
    let local = at.to_zoned_datetime(now.time_zone().clone());
    let seconds = now.timestamp().as_second() - at.as_second();
    match days_since(at, now) {
        days if days < 0 || seconds < -60 => {
            t_with("on_day", &[("day", &day(local.date(), now.date()))])
        }
        0 if seconds < 120 => t("just_now").to_string(),
        0 if seconds < 3600 => count_in_words("minutes_ago", seconds.unsigned_abs() / 60),
        0 => t(match local.hour() {
            0..6 => "this_night",
            6..12 => "this_morning",
            12..18 => "this_afternoon",
            _ => "this_evening",
        })
        .to_string(),
        1 if local.hour() >= 22 && now.hour() < 12 => t("this_night").to_string(),
        1 => t("yesterday").to_string(),
        days => count_in_words("days_ago", u64::from(days.unsigned_abs())),
    }
}

/// `encore 4 min`, for the time a copy still takes.
pub fn left(seconds: u64) -> String {
    match seconds {
        0..60 => t("less_than_a_minute").to_string(),
        60..5400 => count("minutes_left", seconds.div_ceil(60)),
        _ => count("hours_left", (seconds + 1800) / 3600),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::driver::with_globals;
    use crate::i18n::set_locale;

    #[test]
    fn a_moment_is_said_the_way_people_say_it() {
        with_globals(|| {
            set_locale(Locale::Fr);
            let now: ZonedDateTime = "2026-12-22T09:30[Europe/Brussels]".parse().unwrap();
            let ago = |at: &str| {
                let at: ZonedDateTime = format!("{at}[Europe/Brussels]").parse().unwrap();
                ago(at.timestamp(), &now)
            };
            assert_eq!(ago("2026-12-22T09:29:30"), "à l’instant");
            assert_eq!(ago("2026-12-22T09:20"), "il y a dix minutes");
            assert_eq!(ago("2026-12-22T02:14"), "cette nuit");
            assert_eq!(ago("2026-12-21T23:14"), "cette nuit");
            assert_eq!(ago("2026-12-22T07:00"), "ce matin");
            assert_eq!(ago("2026-12-21T12:00"), "hier");
            assert_eq!(ago("2026-12-13T12:00"), "il y a neuf jours");
            assert_eq!(ago("2027-01-01T12:00"), "le 1er janvier 2027");

            let date = |text: &str| text.parse::<Date>().unwrap();
            assert_eq!(on_day(date("2026-12-12"), now.date()), "le 12 décembre");
            assert_eq!(on_day(now.date(), now.date()), "aujourd’hui");
            assert_eq!(left(200), "encore 4 min");
            assert_eq!(left(2 * 3600), "encore 2 h");
        });
    }
}
