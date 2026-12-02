//! Dates as the list and the reading pane show them, in local time.

use std::cell::Cell;

use js_sys::Date;

use crate::i18n::is_italian;

const DAY_MS: f64 = 24.0 * 60.0 * 60.0 * 1000.0;
const EN_MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const IT_MONTHS: [&str; 12] = [
    "gennaio",
    "febbraio",
    "marzo",
    "aprile",
    "maggio",
    "giugno",
    "luglio",
    "agosto",
    "settembre",
    "ottobre",
    "novembre",
    "dicembre",
];
const IT_MONTHS_SHORT: [&str; 12] = [
    "gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic",
];
const EN_WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const IT_WEEKDAYS: [&str; 7] = ["dom", "lun", "mar", "mer", "gio", "ven", "sab"];

thread_local! {
    static TWELVE_HOUR: Cell<bool> = const { Cell::new(false) };
}

/// Show times as "3:05 PM" (true) or "15:05" (false), from the "Time format" setting.
pub fn use_twelve_hour_clock(on: bool) {
    TWELVE_HOUR.with(|c| c.set(on));
}

/// A moment from Unix seconds.
pub fn from_seconds(seconds: i64) -> Date {
    Date::new(&wasm_bindgen::JsValue::from_f64(seconds as f64 * 1000.0))
}

pub fn now() -> Date {
    Date::new_0()
}

pub fn now_seconds() -> i64 {
    (Date::now() / 1000.0).floor() as i64
}

fn start_of_day(d: &Date) -> f64 {
    Date::new_with_year_month_day(d.get_full_year(), d.get_month() as i32, d.get_date() as i32)
        .get_time()
}

/// Whole calendar days between `date` and `now` (0 = today, 1 = yesterday).
pub fn days_ago(date: &Date, now: &Date) -> i64 {
    ((start_of_day(now) - start_of_day(date)) / DAY_MS).round() as i64
}

/// "14 Sep 2025", or "14 set 2025".
fn day_month_year(d: &Date) -> String {
    let month = d.get_month() as usize;
    let name = if is_italian() {
        IT_MONTHS_SHORT[month].to_string()
    } else {
        EN_MONTHS[month][..3].to_string()
    };
    format!("{} {} {}", d.get_date(), name, d.get_full_year())
}

/// Section heading for the message list.
pub fn group_label(date: &Date, now: &Date) -> String {
    let it = is_italian();
    match days_ago(date, now) {
        d if d <= 0 => (if it { "Oggi" } else { "Today" }).into(),
        1 => (if it { "Ieri" } else { "Yesterday" }).into(),
        d if d < 7 => (if it { "Questa settimana" } else { "This week" }).into(),
        _ if date.get_full_year() == now.get_full_year() => {
            let month = date.get_month() as usize;
            (if it {
                IT_MONTHS[month]
            } else {
                EN_MONTHS[month]
            })
            .into()
        }
        _ => date.get_full_year().to_string(),
    }
}

/// The time of day: "15:05", or "3:05 PM" with the 12-hour clock.
pub fn clock(date: &Date) -> String {
    let (hours, minutes) = (date.get_hours(), date.get_minutes());
    if !TWELVE_HOUR.with(Cell::get) {
        return format!("{hours}:{minutes:02}");
    }
    let twelve = if hours % 12 == 0 { 12 } else { hours % 12 };
    format!(
        "{twelve}:{minutes:02} {}",
        if hours < 12 { "AM" } else { "PM" }
    )
}

/// Short time for a list row: "11:58", "Wed 15:55" or "14 Sep 2025".
pub fn short_time(date: &Date, now: &Date) -> String {
    let d = days_ago(date, now);
    if d <= 0 {
        return clock(date);
    }
    if d < 7 {
        let day = date.get_day() as usize;
        return format!(
            "{} {}",
            if is_italian() {
                IT_WEEKDAYS[day]
            } else {
                EN_WEEKDAYS[day]
            },
            clock(date)
        );
    }
    day_month_year(date)
}

/// Full time for the reading pane.
pub fn long_time(date: &Date, now: &Date) -> String {
    let it = is_italian();
    match days_ago(date, now) {
        d if d <= 0 => format!("{} {}", if it { "Oggi" } else { "Today" }, clock(date)),
        1 => format!("{} {}", if it { "Ieri" } else { "Yesterday" }, clock(date)),
        _ => format!("{}, {}", day_month_year(date), clock(date)),
    }
}

/// Unix seconds of the start of a local "yyyy-mm-dd" day plus `add_days`; None when empty or invalid.
pub fn day_to_seconds(day: &str, add_days: i32) -> Option<i64> {
    let mut parts = day.split('-').map(|p| p.parse::<i32>().ok());
    let (year, month, date) = (parts.next()??, parts.next()??, parts.next()??);
    let d = Date::new_with_year_month_day(year as u32, month - 1, date + add_days);
    let ms = d.get_time();
    (!ms.is_nan()).then(|| (ms / 1000.0).floor() as i64)
}

/// The date shown in full for a forwarded message ("14 Sep 2025, 15:05").
pub fn full_date(date: &Date) -> String {
    format!("{}, {}", day_month_year(date), clock(date))
}
