//! Time and dates.

use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::System::{SystemInformation::GetLocalTime, Time::{FileTimeToSystemTime, SystemTimeToFileTime}};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};

/// A new day starts at this hour, so a late evening still belongs to the day before.
const MORNING: u64 = 4;
pub const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
pub const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// Milliseconds since 1970.
pub fn now() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0) }

pub fn local() -> SYSTEMTIME { unsafe { GetLocalTime() } }

/// The day that something done now belongs to.
pub fn today() -> String {
    let (mut file, mut time) = (FILETIME::default(), SYSTEMTIME::default());
    unsafe {
        let _ = SystemTimeToFileTime(&local(), &mut file);
        let ticks = ((file.dwHighDateTime as u64) << 32 | file.dwLowDateTime as u64).saturating_sub(MORNING * 36_000_000_000);
        let _ = FileTimeToSystemTime(&FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 }, &mut time);
    }
    format!("{:04}-{:02}-{:02}", time.wYear, time.wMonth, time.wDay)
}

pub fn date(t: &SYSTEMTIME) -> String { format!("{} {} {}", DAYS[t.wDayOfWeek as usize % 7], t.wDay, MONTHS[(t.wMonth as usize + 11) % 12]) }

/// The same in short, such as Fri 25 Dec.
pub fn short(t: &SYSTEMTIME) -> String { format!("{} {} {}", &DAYS[t.wDayOfWeek as usize % 7][..3], t.wDay, &MONTHS[(t.wMonth as usize + 11) % 12][..3]) }

/// The hour as it is shown.
pub fn hour(hour: u16, whole: bool) -> String { if whole { format!("{hour:02}") } else { format!("{}", (hour + 11) % 12 + 1) } }

/// The year and month so many months from another one.
pub fn month(year: i32, month: i32, by: i32) -> (i32, i32) { let n = year * 12 + month - 1 + by; (n.div_euclid(12), n.rem_euclid(12) + 1) }

pub fn length(year: i32, month: i32) -> i32 {
    match month { 2 => if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) { 29 } else { 28 }, 4 | 6 | 9 | 11 => 30, _ => 31 }
}

/// 0 is Sunday.
pub fn weekday_of(y: i32, m: i32, d: i32) -> i32 { count(y, m, d).rem_euclid(7) }

/// Days since a Sunday long ago.
fn count(y: i32, m: i32, d: i32) -> i32 {
    let shift = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4][(m as usize + 11) % 12];
    let y0 = if m < 3 { y - 1 } else { y };
    let week = (y0 + y0 / 4 - y0 / 100 + y0 / 400 + shift + d).rem_euclid(7);
    let before: i32 = (1..m).map(|k| length(y, k)).sum();
    let all = (y - 1) * 365 + (y - 1) / 4 - (y - 1) / 100 + (y - 1) / 400 + before + d;
    // The first day of the year 1 was a Monday.
    debug_assert_eq!(all.rem_euclid(7), week);
    all
}

/// Reads a day such as 2026-12-25.
pub fn parse(date: &str) -> Option<(i32, i32, i32)> {
    let n: Vec<i32> = date.split('-').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let &[y, m, d] = n.as_slice() else { return None };
    ((1..=9999).contains(&y) && (1..=12).contains(&m) && d >= 1 && d <= length(y, m)).then_some((y, m, d))
}

/// Days until a date, below 0 once it is over. The night belongs to the date here, not to the day before.
pub fn until(date: &str) -> Option<i32> {
    let ((y, m, d), t) = (parse(date)?, local());
    Some(count(y, m, d) - count(t.wYear as i32, t.wMonth as i32, t.wDay as i32))
}

/// The day a week begins with here. 0 is Sunday.
pub fn first_weekday() -> i32 {
    let mut text = [0u16; 4];
    unsafe { windows::Win32::Globalization::GetLocaleInfoEx(windows::core::PCWSTR::null(), windows::Win32::Globalization::LOCALE_IFIRSTDAYOFWEEK, Some(&mut text)) };
    // Windows counts from Monday.
    ((text[0] as i32 - '0' as i32).clamp(0, 6) + 1) % 7
}

/// The name of a day such as 2026-12-25, in three letters.
pub fn weekday(date: &str) -> &'static str {
    let mut parts = date.split('-').map(|p| p.parse::<i32>().unwrap_or(1));
    let (y, m, d) = (parts.next().unwrap_or(1), parts.next().unwrap_or(1), parts.next().unwrap_or(1));
    let shift = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4][(m as usize + 11) % 12];
    let y = if m < 3 { y - 1 } else { y };
    &DAYS[(y + y / 4 - y / 100 + y / 400 + shift + d).rem_euclid(7) as usize][..3]
}

/// Time left as minutes and seconds.
pub fn left(ms: i64) -> String {
    let s = (ms.max(0) + 999) / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// A length of time in words.
pub fn span(minutes: u16) -> String {
    match (minutes / 60, minutes % 60) { (0, m) => format!("{m} min"), (h, 0) => format!("{h} h"), (h, m) => format!("{h} h {m} min") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_days() {
        assert_eq!((weekday_of(2026, 12, 25), weekday_of(2024, 2, 29), weekday_of(2000, 1, 1)), (5, 4, 6));
        assert_eq!(count(2027, 1, 1) - count(2026, 12, 25), 7);
        assert_eq!((month(2026, 12, 1), month(2026, 1, -1), month(2026, 5, 0)), ((2027, 1), (2025, 12), (2026, 5)));
        assert_eq!((parse("2026-02-29"), parse("2024-02-29"), parse("x")), (None, Some((2024, 2, 29)), None));
    }

    #[test]
    fn names_days() {
        assert_eq!(weekday("2026-12-25"), "Fri");
        assert_eq!(weekday("2024-02-29"), "Thu");
    }

    #[test]
    fn shows_hours() {
        assert_eq!((hour(0, false), hour(12, false), hour(13, false), hour(9, true)), ("12".into(), "12".into(), "1".into(), "09".into()));
    }

    #[test]
    fn counts_down() { assert_eq!((left(61_000), left(1), left(3_600_000)), ("1:01".into(), "0:01".into(), "1:00:00".into())) }
}
