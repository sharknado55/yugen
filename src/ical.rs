//! Appointments from a calendar on the internet, in the format that Google, Outlook and all others can give out. It is read here,
//! without a library: only names, times, repetitions and the links to meetings matter.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::Time::*;

/// An appointment, with its times in milliseconds since 1970.
#[derive(Clone, Debug, PartialEq)]
pub struct Meet { pub start: i64, pub end: i64, pub whole: bool, pub name: String, pub link: Option<String> }

/// What of a calendar is kept.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dates {
    /// Days with something on them, counted from 1970.
    pub days: BTreeSet<i64>,
    /// The next ones in their order.
    pub next: Vec<Meet>,
}

// What the widgets show. Only the thread that draws has it.
thread_local! { static NOW: RefCell<Rc<Dates>> = RefCell::default(); }
pub fn all() -> Rc<Dates> { NOW.with_borrow(Rc::clone) }
pub fn keep(dates: Dates) { NOW.set(Rc::new(dates)) }

const DAY: i64 = 86_400;
/// How far the dots and the list reach.
const SEEN: i64 = 400 * DAY;
const LISTED: i64 = 40 * DAY;
/// Nothing repeats more often than that, except in a file that is broken.
const MOST: usize = 30_000;

/// Days since 1970 of a day, and the other way round.
pub fn days(y: i32, m: i32, d: i32) -> i64 {
    let y = y as i64 - (m <= 2) as i64;
    let era = y.div_euclid(400);
    let year = y - era * 400;
    let day = (153 * (m as i64 + if m > 2 { -3 } else { 9 }) + 2) / 5 + d as i64 - 1;
    era * 146_097 + year * 365 + year / 4 - year / 100 + day - 719_468
}

pub fn date(days: i64) -> (i32, i32, i32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day = z - era * 146_097;
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let rest = day - (365 * year + year / 4 - year / 100);
    let m = (5 * rest + 2) / 153;
    let month = if m < 10 { m + 3 } else { m - 9 };
    ((year + era * 400 + (month <= 2) as i64) as i32, month as i32, (rest - (153 * m + 2) / 5 + 1) as i32)
}

/// 0 is Sunday.
fn weekday(days: i64) -> i64 { (days + 4).rem_euclid(7) }

fn system(at: i64) -> SYSTEMTIME {
    let ((y, m, d), s) = (date(at.div_euclid(DAY)), at.rem_euclid(DAY));
    SYSTEMTIME { wYear: y.clamp(1601, 30_000) as u16, wMonth: m as u16, wDay: d as u16, wHour: (s / 3600) as u16, wMinute: (s / 60 % 60) as u16, wSecond: (s % 60) as u16, ..Default::default() }
}

fn seconds(t: &SYSTEMTIME) -> i64 { days(t.wYear as i32, t.wMonth as i32, t.wDay as i32) * DAY + t.wHour as i64 * 3600 + t.wMinute as i64 * 60 + t.wSecond as i64 }

/// What a clock here shows at a moment, as year, month, day, hour and minute.
pub fn local(at: i64) -> (i32, i32, i32, i32, i32) {
    let t = here(at.div_euclid(1000));
    let (y, m, d) = date(t.div_euclid(DAY));
    (y, m, d, (t.rem_euclid(DAY) / 3600) as i32, (t.rem_euclid(3600) / 60) as i32)
}

/// The same in seconds, as if the clock here showed the time of Greenwich.
fn here(at: i64) -> i64 {
    let mut found = SYSTEMTIME::default();
    if unsafe { SystemTimeToTzSpecificLocalTimeEx(None, &system(at), &mut found) }.is_ok() { seconds(&found) } else { at }
}

/// The names that calendars use and those that Windows uses. A file that leaves out how its zone works is rare, so the large ones do.
const ZONES: [(&str, &str); 40] = [
    ("Europe/London", "GMT Standard Time"), ("Europe/Dublin", "GMT Standard Time"), ("Europe/Lisbon", "GMT Standard Time"), ("Europe/Berlin", "W. Europe Standard Time"), ("Europe/Amsterdam", "W. Europe Standard Time"),
    ("Europe/Rome", "W. Europe Standard Time"), ("Europe/Vienna", "W. Europe Standard Time"), ("Europe/Zurich", "W. Europe Standard Time"), ("Europe/Stockholm", "W. Europe Standard Time"), ("Europe/Paris", "Romance Standard Time"),
    ("Europe/Madrid", "Romance Standard Time"), ("Europe/Brussels", "Romance Standard Time"), ("Europe/Warsaw", "Central European Standard Time"), ("Europe/Prague", "Central Europe Standard Time"), ("Europe/Budapest", "Central Europe Standard Time"),
    ("Europe/Athens", "GTB Standard Time"), ("Europe/Bucharest", "GTB Standard Time"), ("Europe/Kiev", "FLE Standard Time"), ("Europe/Kyiv", "FLE Standard Time"), ("Europe/Helsinki", "FLE Standard Time"),
    ("Europe/Istanbul", "Turkey Standard Time"), ("Europe/Moscow", "Russian Standard Time"), ("America/New_York", "Eastern Standard Time"), ("America/Toronto", "Eastern Standard Time"), ("America/Chicago", "Central Standard Time"),
    ("America/Denver", "Mountain Standard Time"), ("America/Phoenix", "US Mountain Standard Time"), ("America/Los_Angeles", "Pacific Standard Time"), ("America/Sao_Paulo", "E. South America Standard Time"), ("Africa/Cairo", "Egypt Standard Time"),
    ("Africa/Johannesburg", "South Africa Standard Time"), ("Asia/Dubai", "Arabian Standard Time"), ("Asia/Riyadh", "Arab Standard Time"), ("Asia/Kolkata", "India Standard Time"), ("Asia/Singapore", "Singapore Standard Time"),
    ("Asia/Shanghai", "China Standard Time"), ("Asia/Tokyo", "Tokyo Standard Time"), ("Asia/Seoul", "Korea Standard Time"), ("Australia/Sydney", "AUS Eastern Standard Time"), ("Pacific/Auckland", "New Zealand Standard Time"),
];

/// Turns the time on a clock in a zone into the real one. A zone that Windows does not know counts as the one here.
fn windows_zones() -> impl Fn(&str, i64) -> i64 {
    let known: RefCell<HashMap<String, Option<DYNAMIC_TIME_ZONE_INFORMATION>>> = RefCell::default();
    move |name, at| {
        let mut all = known.borrow_mut();
        let zone = all.entry(name.into()).or_insert_with(|| {
            if name.is_empty() { return None }
            let name = ZONES.iter().find(|z| name.eq_ignore_ascii_case(z.0) || name.ends_with(&format!("/{}", z.0))).map_or(name, |z| z.1);
            let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
            (0..1000).take_while(|i| unsafe { EnumDynamicTimeZoneInformation(*i, &mut zone) } == 0).find_map(|i| {
                let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
                unsafe { EnumDynamicTimeZoneInformation(i, &mut zone) };
                let text = String::from_utf16_lossy(&zone.TimeZoneKeyName);
                text.trim_end_matches('\0').eq_ignore_ascii_case(name).then_some(zone)
            })
        });
        let mut found = SYSTEMTIME::default();
        if unsafe { TzSpecificLocalTimeToSystemTimeEx(zone.as_ref().map(|z| z as *const _), &system(at), &mut found) }.is_ok() { seconds(&found) } else { at }
    }
}

/// A time as it is written: what the clock shows, and where that clock is.
#[derive(Clone, Debug, Default, PartialEq)]
struct When { at: i64, zone: Zone, whole: bool }
#[derive(Clone, Debug, Default, PartialEq)]
enum Zone { #[default] Here, Greenwich, Named(String) }

/// One line: its name, what is said about it, and its value.
struct Line<'a> { name: String, about: Vec<(String, String)>, value: &'a str }

fn line(text: &str) -> Option<Line<'_>> {
    // A colon between quotation marks belongs to a name.
    let mut quoted = false;
    let end = text.char_indices().find(|(_, c)| { if *c == '"' { quoted = !quoted } *c == ':' && !quoted })?.0;
    let mut parts = Vec::new();
    let (mut from, mut quoted) = (0, false);
    for (i, c) in text[..end].char_indices() { if c == '"' { quoted = !quoted } if c == ';' && !quoted { parts.push(&text[from..i]); from = i + 1 } }
    parts.push(&text[from..end]);
    let about = parts[1..].iter().filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_ascii_uppercase(), v.trim_matches('"').to_string())).collect();
    Some(Line { name: parts[0].to_ascii_uppercase(), about, value: &text[end + 1..] })
}

fn digits(text: &str) -> Option<i64> { if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) { text.parse().ok() } else { None } }

/// Such as 20261224T183000Z, or only the day.
fn stamp(text: &str) -> Option<(i64, bool, bool)> {
    let text = text.trim();
    let n = |a: usize, b: usize| text.get(a..b).and_then(digits);
    let (y, m, d) = (n(0, 4)? as i32, n(4, 6)? as i32, n(6, 8)? as i32);
    if !(1..=12).contains(&m) || d < 1 || d > crate::day::length(y, m) { return None }
    let day = days(y, m, d) * DAY;
    if text.len() == 8 { return Some((day, true, false)) }
    let (h, min, s) = (n(9, 11)?, n(11, 13)?, n(13, 15).unwrap_or(0));
    if h > 23 || min > 59 { return None }
    Some((day + h * 3600 + min * 60 + s.min(59), false, text.ends_with(['Z', 'z'])))
}

fn when(text: &str, l: &Line) -> Option<When> {
    let (at, whole, greenwich) = stamp(text)?;
    let zone = l.about.iter().find(|a| a.0 == "TZID").map(|a| a.1.clone());
    Some(When { at, whole, zone: if greenwich { Zone::Greenwich } else if let Some(z) = zone.filter(|_| !whole) { Zone::Named(z) } else { Zone::Here } })
}

/// How long something takes, such as PT1H30M.
fn lasts(text: &str) -> Option<i64> {
    let (mut all, mut n) = (0, String::new());
    for c in text.trim().trim_start_matches(['+', '-']).strip_prefix('P')?.chars() {
        if c.is_ascii_digit() { n.push(c); continue }
        if c == 'T' { continue }
        all += digits(&n)?.min(100_000) * match c { 'W' => 7 * DAY, 'D' => DAY, 'H' => 3600, 'M' => 60, 'S' => 1, _ => return None };
        n.clear();
    }
    Some(all)
}

fn offset(text: &str) -> Option<i64> {
    let (sign, rest) = match text.trim().split_at_checked(1)? { ("-", r) => (-1, r), ("+", r) => (1, r), _ => return None };
    Some(sign * (digits(rest.get(..2)?)? * 3600 + digits(rest.get(2..4)?)? * 60))
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Often { Day, Week, Month, Year }

/// How something repeats.
#[derive(Clone, Debug)]
struct Rule { often: Often, every: i64, count: Option<usize>, until: Option<(i64, bool)>, days: Vec<(i64, i64)>, dates: Vec<i64>, months: Vec<i32>, places: Vec<i64>, begins: i64 }

const WEEK: [&str; 7] = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"];

fn rule(text: &str) -> Option<Rule> {
    let mut r = Rule { often: Often::Day, every: 1, count: None, until: None, days: Vec::new(), dates: Vec::new(), months: Vec::new(), places: Vec::new(), begins: 1 };
    let mut found = false;
    for (name, value) in text.split(';').filter_map(|p| p.split_once('=')) {
        let value = value.trim().to_ascii_uppercase();
        let numbers = || value.split(',').filter_map(|v| v.trim().parse::<i64>().ok()).collect::<Vec<_>>();
        match name.trim().to_ascii_uppercase().as_str() {
            "FREQ" => { found = true; r.often = match value.as_str() { "DAILY" => Often::Day, "WEEKLY" => Often::Week, "MONTHLY" => Often::Month, "YEARLY" => Often::Year, _ => return None } }
            "INTERVAL" => r.every = value.parse().unwrap_or(1).clamp(1, 1000),
            "COUNT" => r.count = value.parse().ok(),
            // The last day counts as a whole.
            "UNTIL" => r.until = stamp(&value).map(|(at, whole, greenwich)| (at + if whole { DAY - 1 } else { 0 }, greenwich)),
            "BYDAY" => r.days = value.split(',').filter_map(|v| { let (n, day) = v.trim().split_at_checked(v.trim().len().checked_sub(2)?)?; Some((if n.is_empty() { 0 } else { n.parse().ok()? }, WEEK.iter().position(|w| *w == day)? as i64)) }).collect(),
            "BYMONTHDAY" => r.dates = numbers(),
            "BYMONTH" => r.months = numbers().iter().map(|n| *n as i32).filter(|m| (1..=12).contains(m)).collect(),
            "BYSETPOS" => r.places = numbers(),
            "WKST" => r.begins = WEEK.iter().position(|w| *w == value).unwrap_or(1) as i64,
            _ => {}
        }
    }
    found.then_some(r)
}

impl Rule {
    /// The days between two days that the rule names, when a month or a year of it begins with the first one.
    fn within(&self, from: i64, to: i64, usual: i64) -> Vec<i64> {
        if self.days.is_empty() && self.dates.is_empty() { return (from..to).filter(|d| d - from + 1 == usual).collect() }
        (from..to).filter(|&d| {
            let by_date = self.dates.is_empty() || self.dates.iter().any(|&n| d == if n > 0 { from + n - 1 } else { to + n });
            let by_day = self.days.is_empty() || self.days.iter().any(|&(n, w)| weekday(d) == w && (n == 0 || n > 0 && (d - from) / 7 == n - 1 || n < 0 && (to - 1 - d) / 7 == -n - 1));
            by_date && by_day
        }).collect()
    }

    /// The days of the period number [n] after the one of the first day.
    fn period(&self, first: i64, n: i64) -> Vec<i64> {
        let (y, m, d) = date(first);
        let fits = |d: &i64| self.months.is_empty() || self.months.contains(&date(*d).1);
        let month = |y: i32, m: i32| { let from = days(y, m, 1); (from, from + crate::day::length(y, m) as i64) };
        let mut all: Vec<i64> = match self.often {
            Often::Day => vec![first + n * self.every].into_iter().filter(|&d| {
                let (y, m, day) = date(d);
                let long = crate::day::length(y, m) as i64;
                (self.days.is_empty() || self.days.iter().any(|w| w.1 == weekday(d))) && (self.dates.is_empty() || self.dates.iter().any(|&n| n == day as i64 || n < 0 && long + n + 1 == day as i64))
            }).collect(),
            Often::Week => {
                let from = first - (weekday(first) - self.begins).rem_euclid(7) + 7 * n * self.every;
                (from..from + 7).filter(|&d| if self.days.is_empty() { weekday(d) == weekday(first) } else { self.days.iter().any(|w| w.1 == weekday(d)) }).collect()
            }
            Often::Month => { let (y, m) = crate::day::month(y, m, (n * self.every) as i32); let (from, to) = month(y, m); self.within(from, to, d as i64) }
            Often::Year => {
                let y = y + (n * self.every) as i32;
                if self.months.is_empty() && !self.days.is_empty() && self.dates.is_empty() { self.within(days(y, 1, 1), days(y + 1, 1, 1), 0) } else {
                    let months = if self.months.is_empty() { vec![m] } else { self.months.clone() };
                    months.into_iter().flat_map(|m| { let (from, to) = month(y, m); self.within(from, to, d as i64) }).collect()
                }
            }
        };
        all.retain(fits);
        all.sort_unstable();
        if self.places.is_empty() { all } else { self.places.iter().filter_map(|&p| if p > 0 { all.get(p as usize - 1) } else { all.len().checked_sub(p.unsigned_abs() as usize).and_then(|i| all.get(i)) }).copied().collect() }
    }

    /// Every time it happens up to [to], beginning with the first one. [real] gives the real time of what the clock shows.
    fn times(&self, first: i64, from: i64, to: i64, real: impl Fn(i64) -> i64) -> Vec<i64> {
        let (day, clock) = (first.div_euclid(DAY), first.rem_euclid(DAY));
        let (mut found, mut many) = (vec![first], 1);
        // Without a count, what is long over does not have to be gone through.
        let long = match self.often { Often::Day => DAY, Often::Week => 7 * DAY, Often::Month => 31 * DAY, Often::Year => 366 * DAY } * self.every;
        let skips = if self.count.is_none() { ((from - first) / long - 2).max(0) } else { 0 };
        let least = match self.often { Often::Day => 1, Often::Week => 7, Often::Month => 28, Often::Year => 365 } * DAY * self.every;
        for n in skips..skips + MOST as i64 {
            if first + n * least - 60 * DAY > to && n > 2 || (many >= self.count.unwrap_or(usize::MAX)) { break }
            for at in self.period(day, n).into_iter().map(|d| d * DAY + clock).filter(|at| *at > first) {
                if at > to || many >= self.count.unwrap_or(usize::MAX) { return found }
                // Only close to the end it matters in which zone that is.
                if self.until.is_some_and(|(end, greenwich)| at > end + 2 * DAY || at > end - 2 * DAY && if greenwich { real(at) } else { at } > end) { return found }
                many += 1;
                found.push(at);
            }
        }
        found
    }
}

/// When the clocks of a zone are changed, as the file says it.
struct Change { first: i64, before: i64, after: i64, rule: Option<Rule>, more: Vec<i64> }

/// How far a zone is from Greenwich when its clocks show [at].
fn shift(zone: &[Change], at: i64) -> Option<i64> {
    let last = |c: &Change| {
        if c.first > at { return None }
        // Rules of zones go by years, and the last one before is this year or the one before.
        let by_rule = c.rule.as_ref().filter(|r| r.often == Often::Year).and_then(|r| {
            let first = c.first.div_euclid(DAY);
            let n = (date(at.div_euclid(DAY)).0 - date(first).0) as i64;
            [n, n - 1].into_iter().filter(|n| *n >= 0).flat_map(|n| r.period(first, n)).map(|d| d * DAY + c.first.rem_euclid(DAY)).filter(|t| *t >= c.first && *t <= at && r.until.is_none_or(|u| *t <= u.0 + DAY)).max()
        });
        by_rule.into_iter().chain(c.more.iter().copied().filter(|t| *t <= at)).chain([c.first]).max()
    };
    zone.iter().filter_map(|c| last(c).map(|t| (t, c.after))).max_by_key(|t| t.0).map(|t| t.1).or_else(|| zone.iter().min_by_key(|c| c.first).map(|c| c.before))
}

#[derive(Default)]
struct Event { id: String, start: When, end: Option<When>, lasts: Option<i64>, name: String, link: Option<String>, rule: Option<Rule>, not: Vec<When>, more: Vec<When>, instead: Option<When>, off: bool }

fn plain(text: &str) -> String {
    let (mut all, mut chars) = (String::new(), text.chars());
    while let Some(c) = chars.next() { all.push(if c != '\\' { c } else { match chars.next() { Some('n' | 'N') => '\n', Some(c) => c, None => break } }) }
    all
}

/// The link to a meeting in a text, if there is one. Only those of the known services, so that nothing else is ever opened from here.
pub fn meeting(text: &str) -> Option<String> {
    text.match_indices("https://").find_map(|(i, _)| {
        let link = text[i..].split(|c: char| c.is_whitespace() || c.is_control() || "\"'<>()[]{}\\^`|".contains(c)).next()?.trim_end_matches(['.', ',', ';']).replace("&amp;", "&");
        let (host, path) = link[8..].split_once('/')?;
        let host = host.to_ascii_lowercase();
        let good = match host.as_str() {
            "meet.google.com" => !path.is_empty(),
            "teams.microsoft.com" | "teams.live.com" | "teams.cloud.microsoft" => path.starts_with("l/meetup-join") || path.starts_with("meet/"),
            _ => (host == "zoom.us" || host.ends_with(".zoom.us")) && ["j/", "my/", "s/", "w/"].iter().any(|p| path.starts_with(p)),
        };
        (good && link.len() < 2000).then_some(link)
    })
}

/// Takes the address that somebody pasted apart. Only ones that nobody on the way can read are taken.
pub fn address(text: &str) -> Option<(String, String)> {
    let text = text.trim();
    let rest = ["https://", "webcal://", "webcals://"].iter().find_map(|p| text.get(..p.len()).filter(|s| s.eq_ignore_ascii_case(p)).map(|_| &text[p.len()..]))?;
    let (host, path) = rest.split_once('/')?;
    let good = host.contains('.') && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.') && !path.is_empty() && path.len() < 4000 && path.bytes().all(|b| b.is_ascii_graphic());
    good.then(|| (host.to_string(), format!("/{}", path.split('#').next().unwrap_or(""))))
}

/// Reads a calendar. Nothing when it is none.
pub fn read(text: &str, now: i64) -> Option<Dates> { parse(text, now.div_euclid(1000), &windows_zones(), &here) }

/// [real] turns the clock of a zone into the real time, and [here] the real time into the clock here. All in seconds.
fn parse(text: &str, now: i64, real: &dyn Fn(&str, i64) -> i64, here: &dyn Fn(i64) -> i64) -> Option<Dates> {
    if !text.trim_start_matches('\u{feff}').trim_start().get(..15)?.eq_ignore_ascii_case("BEGIN:VCALENDAR") { return None }
    // Long lines go on in the next one, which then begins with a space.
    let mut lines: Vec<String> = Vec::new();
    for l in text.split('\n') {
        let l = l.strip_suffix('\r').unwrap_or(l);
        match (l.strip_prefix([' ', '\t']), lines.last_mut()) { (Some(more), Some(last)) => last.push_str(more), _ => lines.push(l.into()) }
    }
    let (mut zones, mut events): (HashMap<String, Vec<Change>>, Vec<Event>) = Default::default();
    let (mut inside, mut zone, mut change, mut event): (Vec<String>, String, Option<Change>, Option<Event>) = Default::default();
    for l in lines.iter().filter_map(|l| line(l)) {
        if l.name == "BEGIN" {
            match l.value.trim().to_ascii_uppercase().as_str() {
                "VEVENT" => event = Some(Event::default()),
                "VTIMEZONE" => zone.clear(),
                "STANDARD" | "DAYLIGHT" => change = Some(Change { first: 0, before: 0, after: 0, rule: None, more: Vec::new() }),
                _ => {}
            }
            inside.push(l.value.trim().to_ascii_uppercase());
            continue;
        }
        if l.name == "END" {
            match l.value.trim().to_ascii_uppercase().as_str() {
                "VEVENT" => events.extend(event.take().filter(|e| e.start != When::default())),
                "STANDARD" | "DAYLIGHT" => if let Some(c) = change.take() { zones.entry(zone.clone()).or_default().push(c) },
                _ => {}
            }
            inside.pop();
            continue;
        }
        match (inside.last().map(String::as_str), &mut event, &mut change) {
            (Some("VTIMEZONE"), ..) => if l.name == "TZID" { zone = l.value.trim().into() },
            (Some("STANDARD" | "DAYLIGHT"), _, Some(c)) => match l.name.as_str() {
                "DTSTART" => c.first = stamp(l.value).map_or(0, |s| s.0),
                "TZOFFSETFROM" => c.before = offset(l.value).unwrap_or(0),
                "TZOFFSETTO" => c.after = offset(l.value).unwrap_or(0),
                "RRULE" => c.rule = rule(l.value),
                "RDATE" => c.more.extend(l.value.split(',').filter_map(|v| stamp(v)).map(|s| s.0)),
                _ => {}
            },
            (Some("VEVENT"), Some(e), _) => match l.name.as_str() {
                "UID" => e.id = l.value.trim().into(),
                "DTSTART" => e.start = when(l.value, &l).unwrap_or_default(),
                "DTEND" => e.end = when(l.value, &l),
                "DURATION" => e.lasts = lasts(l.value),
                "SUMMARY" => e.name = plain(l.value).split_whitespace().collect::<Vec<_>>().join(" "),
                "RRULE" => e.rule = rule(l.value),
                "EXDATE" => e.not.extend(l.value.split(',').filter_map(|v| when(v, &l))),
                // One that is given with its end begins before the line between them.
                "RDATE" => e.more.extend(l.value.split(',').filter_map(|v| when(v.split('/').next()?, &l))),
                "RECURRENCE-ID" => e.instead = when(l.value, &l),
                "STATUS" => e.off = l.value.trim().eq_ignore_ascii_case("CANCELLED"),
                "URL" | "LOCATION" | "DESCRIPTION" | "X-GOOGLE-CONFERENCE" | "X-MICROSOFT-SKYPETEAMSMEETINGURL" | "X-MICROSOFT-ONLINEMEETINGCONFLINK" | "X-ALT-DESC" => if e.link.is_none() { e.link = meeting(&plain(l.value)) },
                _ => {}
            },
            _ => {}
        }
    }
    let real = |w: &When, at: i64| match &w.zone {
        Zone::Greenwich => at,
        Zone::Named(z) => if let Some(by) = zones.get(z).and_then(|z| shift(z, at)) { at - by } else { real(z, at) },
        Zone::Here => real("", at),
    };
    // Single ones of a series that were moved or called off.
    let moved: HashSet<(String, i64)> = events.iter().filter_map(|e| e.instead.as_ref().map(|w| (e.id.clone(), if w.whole { w.at } else { real(w, w.at) }))).collect();
    let mut dates = Dates::default();
    for e in events.iter().filter(|e| !e.off) {
        let w = &e.start;
        let long = e.end.as_ref().map(|end| if w.whole { end.at - w.at } else { real(end, end.at) - real(w, w.at) }).or(e.lasts).unwrap_or(if w.whole { DAY } else { 0 }).max(0);
        let mut times = match &e.rule { Some(r) if e.instead.is_none() => r.times(w.at, now - SEEN - long, now + SEEN, |at| real(w, at)), _ => vec![w.at] };
        times.extend(e.more.iter().map(|m| if m.zone == w.zone { m.at } else { m.at + w.at - real(w, w.at) }));
        times.sort_unstable();
        times.dedup();
        for at in times {
            let start = real(w, at);
            let gone = e.not.iter().any(|n| if n.whole { n.at == at.div_euclid(DAY) * DAY } else { real(n, n.at) == start });
            if gone || e.instead.is_none() && moved.contains(&(e.id.clone(), if w.whole { at } else { start })) { continue }
            if (start - now).abs() > SEEN + long { continue }
            let (from, to) = if w.whole { (at, at + long.max(DAY)) } else { (here(start), here(start + long)) };
            // One that ends at midnight does not belong to the day that begins then.
            let (first, last) = (from.div_euclid(DAY), (to - 1).max(from).div_euclid(DAY));
            dates.days.extend(first..=last.min(first + 62));
            let end = if w.whole { real(w, at + long.max(DAY)) } else { start + long };
            if end.max(start + 600) > now && start < now + LISTED { dates.next.push(Meet { start: start * 1000, end: end * 1000, whole: w.whole, name: if e.name.is_empty() { "Busy".into() } else { e.name.chars().take(120).collect() }, link: e.link.clone() }) }
        }
    }
    dates.next.sort_by_key(|m| (m.start, !m.whole));
    dates.next.truncate(200);
    Some(dates)
}

impl Dates {
    /// The one that a pill is for: from so many minutes before until five minutes after its start.
    pub fn soon(&self, now: i64, before: i64) -> Option<&Meet> { self.next.iter().filter(|m| !m.whole && now >= m.start - before * 60_000 && now < m.start + 300_000).min_by_key(|m| (m.start - now).abs()) }

    /// The next one that is not over, for the calendar.
    pub fn coming(&self, now: i64) -> Option<&Meet> { self.next.iter().find(|m| if m.whole { m.end > now } else { m.end.max(m.start + 300_000) > now }) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> i64 { stamp(text).unwrap().0 }
    /// Berlin without the help of Windows is two hours ahead here, which is right from April to October.
    fn read(body: &str, now: &str) -> Dates { parse(&format!("BEGIN:VCALENDAR\r\n{}\r\nEND:VCALENDAR\r\n", body.trim().replace('\n', "\r\n")), at(now), &|_, t| t - 7200, &|t| t + 7200).unwrap() }
    fn starts(d: &Dates) -> Vec<i64> { d.next.iter().map(|m| m.start / 1000).collect() }
    fn event(more: &str) -> String { format!("BEGIN:VEVENT\nUID:a\nSUMMARY:Tea\n{more}\nEND:VEVENT") }

    #[test]
    fn days_are_counted() {
        assert_eq!((days(1970, 1, 1), days(2000, 3, 1), weekday(days(2027, 1, 1))), (0, 11_017, 5));
        for d in (-150_000..150_000).step_by(37) { let (y, m, day) = date(d); assert_eq!(days(y, m, day), d) }
    }

    #[test]
    fn one_appointment_is_read() {
        let d = read("BEGIN:VEVENT\nUID:1\nSUMMARY:Talk about the\n  plan\\, and more\nDTSTART:20260504T090000Z\nDTEND:20260504T100000Z\nDESCRIPTION:Join: <a href=\"https://meet.google.com/abc-defg-hij\">here</a>\nEND:VEVENT", "20260504T080000Z");
        assert_eq!(d.next, [Meet { start: at("20260504T090000") * 1000, end: at("20260504T100000") * 1000, whole: false, name: "Talk about the plan, and more".into(), link: Some("https://meet.google.com/abc-defg-hij".into()) }]);
        assert_eq!(d.days.into_iter().collect::<Vec<_>>(), [days(2026, 5, 4)]);
    }

    #[test]
    fn only_calendars_are_read() {
        assert!(super::read("<html>", 0).is_none() && super::read("", 0).is_none());
        assert_eq!(read(&event("DTSTART:nonsense"), "20260504T080000"), Dates::default());
        // Cut off in the middle, or with odd letters in it.
        for broken in ["BEGIN:VEVENT\nDTSTART:2026", "END:VEVENT\nEND:VEVENT", "RRULE:FREQ=\n;:;\n:", "BEGIN:VEVENT\nDTSTART;TZID=\"x:20260504T080000\nEND:VEVENT", "BEGIN:VEVENT\nDTSTART:20260ü04T08\nRRULE:FREQ=DAILY;BYDAY=ü,Ü\nEND:VEVENT"] { read(broken, "20260504T080000"); }
    }

    #[test]
    fn whole_days_and_late_evenings() {
        let d = read(&event("DTSTART;VALUE=DATE:20260504\nDTEND;VALUE=DATE:20260506"), "20260504T080000");
        assert_eq!((d.days.len(), d.next[0].whole), (2, true));
        // Until midnight here is still one day.
        assert_eq!(read(&event("DTSTART:20260504T200000Z\nDTEND:20260504T220000Z"), "20260504T080000").days.len(), 1);
        assert_eq!(read(&event("DTSTART:20260504T200000Z\nDURATION:PT3H"), "20260504T080000").days.len(), 2);
    }

    #[test]
    fn repetitions_follow_their_rule() {
        let on = |rule: &str, first: &str, now: &str| starts(&read(&event(&format!("DTSTART:{first}T090000Z\nRRULE:{rule}")), now)).iter().map(|t| { let (_, m, d) = date(t / DAY); m * 100 + d }).collect::<Vec<_>>();
        assert_eq!(on("FREQ=DAILY;INTERVAL=3;COUNT=4", "20260501", "20260501T000000"), [501, 504, 507, 510]);
        assert_eq!(on("FREQ=DAILY;UNTIL=20260503T090000Z", "20260501", "20260501T000000"), [501, 502, 503]);
        assert_eq!(on("FREQ=DAILY;UNTIL=20260503T085959Z", "20260501", "20260501T000000"), [501, 502]);
        assert_eq!(on("FREQ=WEEKLY;BYDAY=MO,WE;COUNT=5", "20260504", "20260504T000000"), [504, 506, 511, 513, 518]);
        assert_eq!(on("FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,FR;COUNT=4", "20260505", "20260504T000000"), [505, 508, 519, 522]);
        // One that began long ago goes on, and the one that is counted is over.
        assert_eq!(on("FREQ=WEEKLY", "20090505", "20260504T000000"), [505, 512, 519, 526, 602, 609]);
        assert!(on("FREQ=WEEKLY;COUNT=10", "20090505", "20260504T000000").is_empty());
        assert_eq!(on("FREQ=MONTHLY;BYDAY=-1FR", "20260130", "20260504T000000"), [529]);
        assert_eq!(on("FREQ=MONTHLY;BYDAY=2TU", "20260113", "20260504T000000"), [512, 609]);
        assert_eq!(on("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1", "20260130", "20260504T000000"), [529]);
        // A month without that day is left out.
        assert_eq!(on("FREQ=MONTHLY", "20260331", "20260504T000000"), [531]);
        assert_eq!(on("FREQ=YEARLY", "20100520", "20260504T000000"), [520]);
        assert_eq!(on("FREQ=YEARLY;BYMONTH=5;BYDAY=2SU", "20100509", "20260504T000000"), [510]);
        assert_eq!(on("FREQ=SECONDLY", "20260505", "20260504T000000"), [505]);
    }

    #[test]
    fn single_ones_of_a_series_change() {
        let all = "BEGIN:VEVENT\nUID:a\nSUMMARY:Tea\nDTSTART;TZID=X:20260504T110000\nRRULE:FREQ=DAILY;COUNT=5\nEXDATE;TZID=X:20260505T110000\nEND:VEVENT\n\
            BEGIN:VEVENT\nUID:a\nSUMMARY:Late tea\nRECURRENCE-ID:20260506T090000Z\nDTSTART:20260506T150000Z\nEND:VEVENT\nBEGIN:VEVENT\nUID:a\nSTATUS:CANCELLED\nRECURRENCE-ID:20260507T090000Z\nDTSTART:20260507T090000Z\nEND:VEVENT";
        let d = read(all, "20260504T000000");
        assert_eq!(starts(&d), [at("20260504T090000"), at("20260506T150000"), at("20260508T090000")]);
        assert_eq!(d.next[1].name, "Late tea");
        assert!(read(&event("STATUS:CANCELLED\nDTSTART:20260504T090000Z"), "20260504T000000").next.is_empty());
    }

    const NEW_YORK: &str = "BEGIN:VTIMEZONE\nTZID:NY\nBEGIN:DAYLIGHT\nTZOFFSETFROM:-0500\nTZOFFSETTO:-0400\nDTSTART:20070311T020000\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=2SU\nEND:DAYLIGHT\n\
        BEGIN:STANDARD\nTZOFFSETFROM:-0400\nTZOFFSETTO:-0500\nDTSTART:20071104T020000\nRRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=1SU\nEND:STANDARD\nEND:VTIMEZONE\n";

    #[test]
    fn the_file_says_how_its_zone_works() {
        let hour = |day: &str| starts(&read(&format!("{NEW_YORK}{}", event(&format!("DTSTART;TZID=NY:{day}T090000"))), &format!("{day}T000000")))[0] % DAY / 3600;
        assert_eq!((hour("20260115"), hour("20260307"), hour("20260309"), hour("20260701"), hour("20261031"), hour("20261102")), (14, 14, 13, 13, 13, 14));
        // A series keeps its time on the clock there when that is changed.
        let d = read(&format!("{NEW_YORK}{}", event("DTSTART;TZID=NY:20260306T090000\nRRULE:FREQ=DAILY;COUNT=4")), "20260306T000000");
        assert_eq!(starts(&d).iter().map(|t| t % DAY / 3600).collect::<Vec<_>>(), [14, 14, 13, 13]);
    }

    #[test]
    fn windows_knows_zones_by_both_names() {
        let real = windows_zones();
        let noon = at("20260715T120000");
        assert_eq!((noon - real("W. Europe Standard Time", noon), noon - real("Europe/Berlin", noon), noon - real("America/New_York", noon)), (7200, 7200, -14_400));
        assert_eq!(noon - real("Europe/Berlin", at("20260115T120000")) - (noon - at("20260115T120000")), 3600);
        // A moment here and back again.
        assert_eq!(real("", super::here(noon)), noon);
    }

    #[test]
    fn links_to_meetings_are_found_and_others_are_not() {
        assert_eq!(meeting("Join https://teams.microsoft.com/l/meetup-join/19%3a?x=1&amp;y=2> now").as_deref(), Some("https://teams.microsoft.com/l/meetup-join/19%3a?x=1&y=2"));
        assert_eq!(meeting("https://us02web.zoom.us/j/123?pwd=abc.").as_deref(), Some("https://us02web.zoom.us/j/123?pwd=abc"));
        for no in ["https://example.com/meet.google.com/x", "https://meet.google.com.evil.com/x", "https://evilzoom.us/j/1", "http://zoom.us/j/1", "https://teams.microsoft.com/meetingOptions/?x", "https://meet.google.com/"] { assert_eq!(meeting(no), None, "{no}") }
    }

    #[test]
    fn addresses_are_checked() {
        assert_eq!(address(" webcal://outlook.live.com/owa/x/calendar.ics "), Some(("outlook.live.com".into(), "/owa/x/calendar.ics".into())));
        assert_eq!(address("https://calendar.google.com/calendar/ical/a%40b/private-1/basic.ics").unwrap().1, "/calendar/ical/a%40b/private-1/basic.ics");
        for no in ["http://a.com/x", "https://a.com", "https://user@a.com/x", "https://a.com/x y", "file://c/x", "ü"] { assert_eq!(address(no), None, "{no}") }
    }

    #[test]
    fn the_one_that_is_next() {
        let m = |start: i64, whole| Meet { start: start * 60_000, end: (start + 60) * 60_000, whole, name: String::new(), link: None };
        let d = Dates { days: BTreeSet::new(), next: vec![m(0, true), m(20, false), m(24, false)] };
        let soon = |now: i64| d.soon(now * 60_000, 10).map(|m| m.start / 60_000);
        assert_eq!((soon(5), soon(10), soon(21), soon(23), soon(28), soon(29)), (None, Some(20), Some(20), Some(24), Some(24), None));
        assert_eq!(d.coming(61 * 60_000).unwrap().start, 20 * 60_000);
    }
}
