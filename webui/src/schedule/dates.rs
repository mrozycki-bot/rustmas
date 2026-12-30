//! Dates and times as the backend gives them, `2027-01-02T16:30`, in its time zone.

use js_sys::{Date, Intl, Reflect};
use wasm_bindgen::JsValue;

use crate::i18n::Translator;

const MINUTES_PER_DAY: i64 = 24 * 60;

/// The day of a date, counted from 1 January 1970.
pub fn day(date: &str) -> Option<i64> {
    let mut parts = date_of(date)
        .split('-')
        .map(|part| part.parse::<i64>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    // From https://howardhinnant.github.io/date_algorithms.html (days_from_civil).
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    Some(era * 146_097 + day_of_era - 719_468)
}

/// The inverse of [`day`].
pub fn date(day: i64) -> String {
    let day = day + 719_468;
    let era = day.div_euclid(146_097);
    let day_of_era = day.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// The date of a date with a time.
pub fn date_of(time: &str) -> &str {
    time.split('T').next().unwrap_or_default()
}

/// The time of a date with a time.
pub fn time_of(time: &str) -> &str {
    time.split_once('T').map_or(time, |(_, time)| time)
}

/// The minutes since midnight of `16:30`.
pub fn minutes(time: &str) -> Option<i64> {
    let (hours, minutes) = time_of(time).split_once(':')?;
    Some(hours.parse::<i64>().ok()? * 60 + minutes.parse::<i64>().ok()?)
}

/// `16:30`, also from minutes before midnight or after the next one.
pub fn time(minutes: i64) -> String {
    let minutes = minutes.rem_euclid(MINUTES_PER_DAY);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// The day it is now in the time zone of the backend, given any moment as a timestamp and in that time
/// zone.
pub fn today(timestamp: i64, at: &str) -> Option<i64> {
    let local = day(at)? * MINUTES_PER_DAY + minutes(at)?;
    let offset = local - timestamp.div_euclid(60);
    let now = (Date::now() / 60_000.0) as i64;
    Some((now + offset).div_euclid(MINUTES_PER_DAY))
}

fn format(t: &Translator, day: i64, options: &[(&str, &str)]) -> String {
    let js_options = js_sys::Object::new();
    for (name, value) in [("timeZone", "UTC")].iter().chain(options) {
        let _ = Reflect::set(&js_options, &JsValue::from(*name), &JsValue::from(*value));
    }
    let date = Date::new(&JsValue::from(day as f64 * 86_400_000.0));
    let language = match t.locale().code() {
        // The day before the month.
        "en" => "en-GB",
        other => other,
    };
    date.to_locale_date_string(language, &js_options).into()
}

/// Such as `Sat`.
pub fn weekday(t: &Translator, day: i64) -> String {
    format(t, day, &[("weekday", "short")])
}

/// The names of the days from Monday, without a dot and with a capital letter, as on buttons.
pub fn weekday_buttons(t: &Translator) -> [String; 7] {
    // 5 January 1970 was a Monday.
    std::array::from_fn(|i| capitalized(weekday(t, 4 + i as i64).trim_end_matches('.')))
}

/// The names of the days from Monday, as in a text.
pub fn weekdays(t: &Translator) -> [String; 7] {
    std::array::from_fn(|i| weekday(t, 4 + i as i64))
}

/// Such as `2 Jan`.
pub fn short(t: &Translator, day: i64) -> String {
    format(t, day, &[("day", "numeric"), ("month", "short")])
}

pub fn day_of_month(t: &Translator, day: i64) -> String {
    format(t, day, &[("day", "numeric")])
}

pub fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The time zone of the backend, if the browser's is another one.
pub fn foreign_zone(zone: &str) -> Option<String> {
    let format = Intl::DateTimeFormat::new(&js_sys::Array::new(), &js_sys::Object::new());
    let browser = Reflect::get(&format.resolved_options(), &JsValue::from("timeZone"))
        .ok()?
        .as_string()?;
    (browser != zone).then(|| zone.replace('_', " "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_dates() {
        assert_eq!(day("1970-01-01"), Some(0));
        assert_eq!(day("2027-01-02T16:30"), Some(20_820));
        for date in [
            "2024-02-29",
            "2026-12-31",
            "2027-01-01",
            "2027-03-01",
            "2100-02-28",
        ] {
            assert_eq!(super::date(day(date).unwrap()), date);
        }
        assert_eq!(day("2027-03-01").unwrap() - day("2027-02-28").unwrap(), 1);
        assert_eq!(day(""), None);
    }

    #[test]
    fn times() {
        assert_eq!(minutes("16:30"), Some(990));
        assert_eq!(minutes("2027-01-02T00:05"), Some(5));
        assert_eq!(minutes(""), None);
        assert_eq!(
            (time(990), time(-15), time(1450)),
            ("16:30".into(), "23:45".into(), "00:10".into())
        );
    }
}
