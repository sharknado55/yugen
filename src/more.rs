//! More widgets: clocks, calendar, note, countdown, routine, photo, music, apps, search and the computer itself.

use crate::day;
use crate::faces::Fx;
use crate::geo::{rect, Rect, Step};
use crate::gpu::*;
use crate::media::{self, Ask};
use crate::panel::Page;
use crate::signs;
use crate::store::{whole_day, State, Widget};
use crate::ui::{act, Ui};
use std::f32::consts::TAU;

pub const CLOCKS: [&str; 8] = ["Classic", "Stacked", "Light", "Heavy", "Outline", "In words", "Hands", "Day left"];

/// The time in one line, as large as it fits. What the letters cover counts, because in some fonts they reach out of their room.
pub struct Digits { pub size: f32, at: (f32, f32), edge: f32, second: f32, pub tall: f32 }

impl Digits {
    /// [style] says how each part is written at a size.
    pub fn new(gpu: &Gpu, parts: [&str; 2], style: impl Fn(f32) -> [Style; 2], (wide, high): (f32, f32), most: f32) -> Digits {
        let at = style(100.0);
        let second = gpu.measure(parts[0], at[0], 9999.0, 1).0;
        let (a, b) = (gpu.cover(parts[0], at[0], 9999.0, 1), gpu.cover(parts[1], at[1], 9999.0, 1));
        let (left, right) = (a.x.min(second + b.x), a.right().max(second + b.right()));
        let (top, low) = (a.y.min(b.y), a.bottom().max(b.bottom()));
        let tall = (low - top).max(at[0].high());
        let size = (high / tall * 100.0).min(wide / (right - left) * 100.0).min(most);
        Digits { size, at: ((left + right) / 2.0, (top + low) / 2.0), edge: left, second, tall: tall * size / 100.0 }
    }

    /// Where the first part begins so that it is seen from a place on.
    pub fn left(&self, gpu: &Gpu, x: f32) -> f32 { x - self.size * if gpu.plain() { 0.03 } else { self.edge / 100.0 } }

    /// Where the first part begins, and the second, when the middle of what is seen has its place.
    pub fn from(&self, x: f32, y: f32) -> (f32, f32, f32) {
        let by = self.size / 100.0;
        (x - self.at.0 * by, y - self.at.1 * by, x - self.at.0 * by + self.second * by)
    }
}

/// The largest size at which a text fits.
fn fit(p: &Painter, text: &str, style: Style, w: f32, h: f32, lines: u32) -> Style {
    let mut s = style;
    while s.0 > 13.0 {
        let words = text.split(' ').map(|t| p.gpu.cover(t, s, 9999.0, 1).w).fold(0.0, f32::max);
        // Asked for one line more than allowed, it says whether it needs that.
        let (_, high) = p.gpu.measure(text, s, w, lines + 1);
        if words <= w && high <= (h + 1.0).min(s.high() * lines as f32 + 1.0) && (lines > 1 || p.gpu.cover(text, s, 9999.0, 1).w <= w) { break }
        s.0 *= 0.95;
    }
    s
}

/// The time as it would be said, to the nearest five minutes.
fn said(hour: u16, minute: u16) -> String {
    const HOURS: [&str; 12] = ["twelve", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven"];
    let part = (minute as usize + 2) / 5;
    let name = |h: usize| if h % 24 == 0 { "midnight" } else if h % 24 == 12 { "noon" } else { HOURS[h % 12] };
    let (now, next) = (name(hour as usize), name(hour as usize + 1));
    let text = match part {
        0 | 12 => { let n = if part == 0 { now } else { next }; if n == "noon" || n == "midnight" { n.to_string() } else { format!("{n} o'clock") } }
        1 => format!("five past {now}"), 2 => format!("ten past {now}"), 3 => format!("quarter past {now}"), 4 => format!("twenty past {now}"), 5 => format!("twenty-five past {now}"),
        6 => format!("half past {now}"),
        7 => format!("twenty-five to {next}"), 8 => format!("twenty to {next}"), 9 => format!("quarter to {next}"), 10 => format!("ten to {next}"), _ => format!("five to {next}"),
    };
    text[..1].to_uppercase() + &text[1..]
}

/// A line with round ends from one point to another.
fn stroke(p: &Painter, from: (f32, f32), to: (f32, f32), thick: f32, c: Color) {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let long = dx.hypot(dy).max(0.001);
    let (nx, ny) = (-dy / long * thick / 2.0, dx / long * thick / 2.0);
    p.shape([Step::Move(from.0 + nx, from.1 + ny), Step::Line(to.0 + nx, to.1 + ny), Step::Arc(thick / 2.0, false, false, to.0 - nx, to.1 - ny), Step::Line(from.0 - nx, from.1 - ny), Step::Arc(thick / 2.0, false, false, from.0 + nx, from.1 + ny), Step::Close], None, c);
}

/// A part of a ring that begins at the top.
pub fn arc(p: &Painter, x: f32, y: f32, r: f32, thick: f32, part: f32, c: Color) {
    p.ring(x, y, r, white(0.18), thick);
    if part <= 0.004 { return }
    if part >= 0.996 { return p.ring(x, y, r, c, thick) }
    let turn = part * TAU;
    let (o, i, half) = (r, r - thick, thick / 2.0);
    let at = |r: f32, a: f32| (x + r * a.sin(), y - r * a.cos());
    let (a, b, d) = (at(o, turn), at(i, turn), at(i, 0.0));
    let large = part > 0.5;
    p.shape([Step::Move(x, y - o), Step::Arc(o, large, true, a.0, a.1), Step::Arc(half, false, true, b.0, b.1), Step::Arc(i, large, false, d.0, d.1), Step::Arc(half, false, true, x, y - o), Step::Close], None, c);
}

pub fn clock(ui: &mut Ui, w: &Widget) {
    let time = day::local();
    let pad = (w.w.min(w.h) * 0.13).clamp(8.0, 24.0);
    let whole = w.whole.unwrap_or_else(whole_day);
    let side = if w.middle { Side::Middle } else { Side::Left };
    let (hours, minutes) = (day::hour(time.wHour, whole), format!("{:02}", time.wMinute));
    let date = w.date.then(|| day::date(&time));
    let (wide, high) = (w.w - 2.0 * pad, w.h - 2.0 * pad);
    let low = LARGE.size((w.h * 0.12).clamp(14.0, 26.0));
    // A narrow one has the short form.
    let date = date.map(|d| if ui.p.gpu.measure(&d, low, 999.0, 1).0 > wide { day::short(&time) } else { d });
    let dated = date.is_some() && high > low.high() * 2.6;
    let room = high - if dated { low.high() + 4.0 } else { 0.0 };
    let write = |p: &Painter, y: f32| if dated { p.text(date.as_ref().unwrap(), pad, y, wide, low, SOFT, side, 1); };

    match w.face {
        5 => {
            let text = said(time.wHour, time.wMinute);
            let style = fit(ui.p, &text, Style(120.0, 700.0, -0.035, 1.02), wide, room, 3);
            let tall = ui.p.gpu.measure(&text, style, wide, 3).1;
            let y = pad + (room - tall) / 2.0;
            ui.p.text(&text, pad, y, wide, style, white(1.0), side, 3);
            write(ui.p, y + tall + 4.0);
        }
        6 => {
            let long = w.w > w.h * 1.7 && dated;
            let r = (if long { high } else { room }.min(wide)) / 2.0;
            let (cx, cy) = if long { (pad + r, w.h / 2.0) } else { (w.w / 2.0, pad + r) };
            let light = bright(ui.accent);
            for i in 0..60 {
                let a = i as f32 / 60.0 * TAU;
                let five = i % 5 == 0;
                if !five && r < 70.0 { continue }
                let (from, to) = (r - if five { r * 0.11 } else { r * 0.05 }, r - 1.5);
                stroke(ui.p, (cx + a.sin() * from, cy - a.cos() * from), (cx + a.sin() * to, cy - a.cos() * to), if five { 3.0 } else { 1.4 }, white(if five { 0.9 } else { 0.4 }));
            }
            let minute = time.wMinute as f32 + if w.seconds { time.wSecond as f32 / 60.0 } else { 0.0 };
            let hand = |p: &Painter, turn: f32, long: f32, thick: f32, c: Color| stroke(p, (cx, cy), (cx + (turn * TAU).sin() * long, cy - (turn * TAU).cos() * long), thick, c);
            hand(ui.p, (time.wHour as f32 % 12.0 + minute / 60.0) / 12.0, r * 0.5, (r * 0.075).max(4.0), white(1.0));
            hand(ui.p, minute / 60.0, r * 0.76, (r * 0.05).max(3.0), white(1.0));
            if w.seconds { hand(ui.p, time.wSecond as f32 / 60.0, r * 0.82, 2.0, light) }
            ui.p.disc(cx, cy, (r * 0.06).max(4.0), light);
            if long {
                let x = cx + r + pad;
                let style = LARGE.size((w.h * 0.14).clamp(16.0, 30.0));
                let all = day::date(&time);
                let (name, rest) = all.split_once(' ').unwrap_or((&all, ""));
                ui.p.text(name, x, w.h / 2.0 - style.high(), w.w - x - pad, style, white(1.0), Side::Left, 1);
                ui.p.text(rest, x, w.h / 2.0, w.w - x - pad, style, SOFT, Side::Left, 1);
            } else { ui.p.text(date.as_deref().filter(|_| dated).unwrap_or(""), pad, w.h - pad - low.high() + 2.0, wide, low, SOFT, Side::Middle, 1); }
        }
        7 => {
            // What is left of the day, as dots that go out one after the other.
            let left = 1440 - (time.wHour as u32 * 60 + time.wMinute as u32);
            let text = if left >= 60 { format!("{} h {} min left", left / 60, left % 60) } else { format!("{left} min left") };
            let head = fit(ui.p, &text, Style((w.h * 0.2).clamp(18.0, 44.0), 700.0, -0.03, 1.15), wide, high, 1);
            let area = rect(pad, pad + head.high() + 8.0, wide, high - head.high() - 8.0);
            let cols = if area.w > area.h * 2.2 { 24 } else if area.w > area.h * 0.7 { 12 } else { 6 };
            let rows = 48usize.div_ceil(cols);
            let step = (area.w / cols as f32, area.h / rows as f32);
            let r = (step.0.min(step.1) * 0.34).min(9.0);
            ui.p.text(&text, pad, pad, wide, head, white(1.0), side, 1);
            let gone = 48.0 - left as f32 / 30.0;
            let light = bright(ui.accent);
            for i in 0..48usize {
                let (x, y) = (area.x + step.0 * (i % cols) as f32 + step.0 / 2.0, area.y + step.1 * (i / cols) as f32 + step.1 / 2.0);
                let part = (gone - i as f32).clamp(0.0, 1.0);
                ui.p.disc(x, y, r, if part >= 1.0 { white(0.2) } else { alpha(light, 1.0 - 0.6 * part) });
            }
        }
        1 => {
            let size = (room / 2.0 / 0.8).min(wide / ui.p.gpu.measure("00", Style(100.0, 800.0, -0.04, 0.8), 999.0, 1).0 * 100.0);
            let hours = if hours.len() == 1 { format!("0{hours}") } else { hours };
            let covers = [&hours, &minutes].map(|t| ui.p.gpu.cover(t, Style(100.0, 800.0, -0.04, 0.8), 999.0, 1));
            let line = if ui.p.gpu.plain() { 0.8 } else { covers[0].h.max(covers[1].h).max(74.0) / 100.0 + 0.06 };
            let size = if ui.p.gpu.plain() { size } else { (room / 2.0 / line).min(wide / covers[0].w.max(covers[1].w) * 100.0) };
            let style = Style(size, 800.0, -0.04, line);
            let tall = 2.0 * style.high();
            let y = pad + (room - tall) / 2.0;
            ui.p.text(&hours, pad, y, wide + 20.0, style, white(1.0), side, 1);
            ui.p.text(&minutes, pad, y + style.high(), wide + 20.0, style, bright(ui.accent), side, 1);
            write(ui.p, y + tall + 4.0);
        }
        face => {
            let minutes = format!(":{minutes}{}", if w.seconds { format!(":{:02}", time.wSecond) } else { String::new() });
            let (a, b) = match face { 2 => (300.0, 300.0), 3 => (900.0, 900.0), 4 => (800.0, 800.0), _ => (700.0, 300.0) };
            let style = |size: f32, weight: f32| Style(size, weight, -0.045, 0.86);
            let d = Digits::new(ui.p.gpu, [&hours, &minutes], |s| [style(s, a), style(s, b)], (wide, room), f32::MAX);
            let size = d.size;
            let (mut x, y, mut second) = d.from(w.w / 2.0, pad + room / 2.0);
            if !w.middle { let to = d.left(ui.p.gpu, pad); (x, second) = (to, second - x + to) }
            if face == 4 { ui.p.outline(&(hours + &minutes), x, y, style(size, a), white(1.0), (size / 42.0).clamp(1.2, 3.5)) } else {
                ui.p.text(&hours, x, y, wide + 60.0, style(size, a), white(1.0), Side::Left, 1);
                ui.p.text(&minutes, second, y, wide + 60.0, style(size, b), white(1.0), Side::Left, 1);
            }
            write(ui.p, pad + (room + d.tall) / 2.0 + 4.0);
        }
    }
}

pub fn calendar(ui: &mut Ui, w: &Widget, fx: &Fx) {
    let pad = 18.0;
    let time = day::local();
    let (year, month) = day::month(time.wYear as i32, time.wMonth as i32, fx.month);
    let id = w.id;
    let head = 34.0;
    let title = if year == time.wYear as i32 { day::MONTHS[month as usize - 1].to_string() } else { format!("{} {year}", day::MONTHS[month as usize - 1]) };
    ui.button(rect(pad - 8.0, pad - 6.0, w.w - 2.0 * pad - 66.0, head), 14.0, act(move |a| a.turn_month(id, 0)), |p| { p.text(&title, pad, pad + 11.0 - SECTION.size(20.0).high() / 2.0, w.w - 2.0 * pad - 70.0, SECTION.size(20.0), white(1.0), Side::Left, 1); });
    ui.bare(rect(w.w - pad - 64.0, pad - 6.0, head, head), signs::LEFT, act(move |a| a.turn_month(id, -1)));
    ui.bare(rect(w.w - pad - 28.0, pad - 6.0, head, head), signs::RIGHT, act(move |a| a.turn_month(id, 1)));
    let first = day::first_weekday();
    let (start, days) = ((day::weekday_of(year, month, 1) + 7 - first) % 7, day::length(year, month));
    let top = pad + head + 2.0;
    let rows = (start + days + 6) / 7;
    let (dates, now) = (crate::ical::all(), day::now());
    // The next appointment gets a line of its own where the days stay large enough.
    let next = dates.coming(now).filter(|_| w.w >= 220.0 && (w.h - top - pad - 26.0) / (rows as f32 + 1.0) >= 23.0);
    let (cw, ch) = ((w.w - 2.0 * pad) / 7.0, (w.h - top - pad + 6.0 - if next.is_some() { 32.0 } else { 0.0 }) / (rows as f32 + 1.0));
    let style = LABEL.size((ch * 0.52).clamp(11.0, 19.0));
    for i in 0..7 { ui.p.text(&day::DAYS[((i + first) % 7) as usize][..2], pad + cw * i as f32, top + (ch - style.high()) / 2.0, cw, style.size(style.0 * 0.88), SOFT, Side::Middle, 1); }
    let accent = ui.accent;
    for d in 1..=days {
        let at = start + d - 1;
        let (x, y) = (pad + cw * (at % 7) as f32, top + ch * (at / 7 + 1) as f32);
        let today = (year, month, d) == (time.wYear as i32, time.wMonth as i32, time.wDay as i32);
        if today { ui.p.disc(x + cw / 2.0, y + ch / 2.0, (cw.min(ch) / 2.0 + 1.0).min(style.0 * 1.05), accent) }
        let past = (year, month, d) < (time.wYear as i32, time.wMonth as i32, time.wDay as i32);
        ui.p.text(&d.to_string(), x, y + (ch - style.high()) / 2.0, cw, if today { Style(style.0, 700.0, style.2, style.3) } else { style }, if today { on(accent) } else { white(if past { 0.5 } else { 0.95 }) }, Side::Middle, 1);
        if dates.days.contains(&crate::ical::days(year, month, d)) { ui.p.disc(x + cw / 2.0, y + ch / 2.0 + style.0 * 0.78, (style.0 * 0.11).max(1.4), if today { on(accent) } else if past { white(0.45) } else { bright(accent) }) }
    }
    if let Some(m) = next {
        let (y, style) = (w.h - pad - 20.0, LABEL.size(14.0));
        let when = says_when(m, now, w.whole.unwrap_or_else(crate::store::whole_day));
        let link = m.link.clone();
        ui.button(rect(pad - 8.0, y - 5.0, w.w - 2.0 * pad + 16.0, 30.0), 12.0, act(move |_| if let Some(l) = &link { crate::index::open(l) }), |p| {
            p.disc(pad + 4.0, y + 10.0, 3.0, bright(accent));
            let x = pad + 14.0;
            let long = p.text(&when, x, y + 10.0 - style.high() / 2.0, w.w - 2.0 * pad, style, SOFT, Side::Left, 1).0 + 8.0;
            p.text(&m.name, x + long, y + 10.0 - style.high() / 2.0, w.w - pad - x - long, style, white(0.95), Side::Left, 1);
        });
    }
}

/// The day and the time of an appointment in a few words: the time today, and the name of the day before it otherwise.
pub fn says_when(m: &crate::ical::Meet, now: i64, whole: bool) -> String {
    let ((y, mo, d, ..), (ty, tm, td, ..)) = (crate::ical::local(m.start.max(now)), crate::ical::local(now));
    let (at, today) = (crate::ical::days(y, mo, d), crate::ical::days(ty, tm, td));
    let day = if at == today { String::new() } else if at - today < 7 { day::DAYS[day::weekday_of(y, mo, d) as usize][..3].into() } else { format!("{d} {}", &day::MONTHS[mo as usize - 1][..3]) };
    if m.whole { return if day.is_empty() { "Today".into() } else { day } }
    format!("{day} {}", crate::pills::clock(m.start, whole)).trim_start().into()
}

pub fn note(ui: &mut Ui, w: &Widget, round: f32) {
    let pad = if w.w.min(w.h) < 120.0 { 12.0 } else { 20.0 };
    let id = w.id;
    ui.button(rect(0.0, 0.0, w.w, w.h), round, act(move |a| a.open(Page::Note(id))), |p| {
        let empty = w.text.trim().is_empty();
        let text = if empty { "Write something" } else { w.text.trim_end() };
        let style = BODY.times(w.words as f32 / 100.0);
        let lines = ((w.h - 2.0 * pad) / style.high()).floor().max(1.0) as u32;
        let tall = p.gpu.measure(text, style, w.w - 2.0 * pad, lines).1;
        let y = if w.middle { (w.h - tall) / 2.0 } else { pad };
        p.text(text, pad, y, w.w - 2.0 * pad, style, if empty { SOFT } else { white(1.0) }, if w.middle { Side::Middle } else { Side::Left }, lines);
    });
}

pub fn countdown(ui: &mut Ui, w: &Widget, round: f32) {
    let pad = 20.0;
    let id = w.id;
    let left = day::until(&w.day);
    ui.button(rect(0.0, 0.0, w.w, w.h), round, act(move |a| a.open(Page::Widget(id))), |p| {
        let wide = w.w - 2.0 * pad;
        let name = if w.text.trim().is_empty() { "Choose a day" } else { w.text.trim() };
        let (big, after) = match left { None => ("?".into(), String::new()), Some(0) => ("Today".to_string(), String::new()), Some(n) => (n.abs().to_string(), format!("{}{}", if n.abs() == 1 { "day" } else { "days" }, if n < 0 { " ago" } else { "" })) };
        let date = day::parse(&w.day).map(|(y, m, d)| format!("{} {d} {} {y}", &day::DAYS[day::weekday_of(y, m, d) as usize][..3], &day::MONTHS[m as usize - 1][..3])).unwrap_or_default();
        let below = LARGE.high() + if w.h > 150.0 { SMALL.high() } else { 0.0 };
        let style = fit(p, &big, Style(((w.h - 2.0 * pad - below) / 0.92).min(150.0), 800.0, -0.045, 0.92), wide * if after.is_empty() { 1.0 } else { 0.66 }, 400.0, 1);
        let (bw, _) = p.text(&big, pad, pad, wide, style, white(1.0), Side::Left, 1);
        p.text(&after, pad + bw + 10.0, pad + style.high() - LARGE.high() - style.0 * 0.06, wide - bw - 10.0, LARGE, bright(p.scene.accent), Side::Left, 1);
        let y = w.h - pad - below;
        p.text(name, pad, y, wide, LARGE, white(1.0), Side::Left, 1);
        if w.h > 150.0 { p.text(&date, pad, y + LARGE.high(), wide, SMALL, SOFT, Side::Left, 1); }
    });
}

pub fn routine(ui: &mut Ui, w: &Widget) {
    let (pad, id) = (22.0, w.id);
    let ticked: &[String] = if w.day == day::today() { &w.ticked } else { &[] };
    let done = w.steps.iter().filter(|s| ticked.contains(s)).count();
    let name = if w.text.trim().is_empty() { "Routine" } else { w.text.trim() };
    ui.head(signs::ROUTINE, name, pad, pad - 2.0, w.w - 2.0 * pad - 40.0);
    let r = 13.0;
    let part = done as f32 / w.steps.len().max(1) as f32;
    ui.button(rect(w.w - pad - 32.0, pad - 8.0, 34.0, 34.0), 17.0, act(move |a| a.open(Page::Routine(id))), |p| {
        let (x, y) = (w.w - pad - 15.0, pad + 9.0);
        if w.steps.is_empty() { p.icon(signs::PLUS, x - 10.0, y - 10.0, 20.0, SOFT) } else { arc(p, x, y, r, 4.0, part, bright(p.scene.accent)); if part >= 1.0 { p.icon(signs::CHECK, x - 7.0, y - 7.0, 14.0, white(1.0)) } }
    });
    let mut y = pad + 30.0;
    if w.steps.is_empty() { ui.p.text("What do you do every day?", pad, y, w.w - 2.0 * pad, BODY, SOFT, Side::Left, 3); return }
    let row = 36.0;
    for step in &w.steps {
        if y + row > w.h - pad + 14.0 { break }
        let is = ticked.contains(step);
        let (one, two) = (step.clone(), step.clone());
        ui.tick(rect(pad - 5.0, y + 2.0, 32.0, 32.0), 22.0, if is { 1.0 } else { 0.0 }, act(move |a| a.st.step(id, &one)));
        let line = rect(pad + 28.0, y, w.w - 2.0 * pad - 24.0, row);
        ui.button(line, 12.0, act(move |a| a.st.step(id, &two)), |p| { p.words(step, line.x + 6.0, y + (row - BODY.high()) / 2.0, line.w - 10.0, BODY, white(if is { 0.5 } else { 1.0 }), Side::Left, 1, is); });
        y += row;
    }
}

pub fn done(ui: &mut Ui, w: &Widget, st: &State) {
    let pad = 22.0;
    let all = st.done_today();
    ui.head(signs::DONE, "Done today", pad, pad - 2.0, w.w - 2.0 * pad);
    let big = Style((w.h * 0.26).clamp(40.0, 84.0), 800.0, -0.045, 1.0);
    let mut y = pad + 26.0;
    ui.p.text(&all.len().to_string(), pad, y, w.w - 2.0 * pad, big, white(1.0), Side::Left, 1);
    y += big.high() + 4.0;
    if all.is_empty() { ui.p.text("Small steps count too", pad, y, w.w - 2.0 * pad, SMALL, SOFT, Side::Left, 2); return }
    for name in all.iter().rev() {
        if y + 28.0 > w.h - pad + 8.0 { break }
        ui.p.icon(signs::CHECK, pad, y + 5.0, 18.0, bright(ui.accent));
        ui.p.text(name, pad + 27.0, y + 14.0 - LABEL.high() / 2.0, w.w - 2.0 * pad - 27.0, LABEL, white(0.9), Side::Left, 1);
        y += 28.0;
    }
}

pub fn photo(ui: &mut Ui, w: &Widget, fx: &Fx, round: f32) {
    let id = w.id;
    let whole = rect(0.0, 0.0, w.w, w.h);
    if let Some(picture) = fx.photo { ui.p.photo(picture, whole, round) }
    let empty = w.picture.is_empty();
    ui.button(whole, round, act(move |a| if empty { a.pick_photo(id) } else { let file = a.st.widget(id).map(|w| w.picture.clone()).unwrap_or_default(); crate::index::open(&file) }), |p| {
        if fx.photo.is_some() { return }
        let (x, y) = whole.middle();
        p.icon(signs::PHOTO, x - 16.0, y - 28.0, 32.0, bright(p.scene.accent));
        if w.h > 90.0 { p.text(if empty { "Choose a picture" } else { "Picture not found" }, 8.0, y + 10.0, w.w - 16.0, LABEL, SOFT, Side::Middle, 2); }
    });
}

pub fn music(ui: &mut Ui, w: &Widget, fx: &Fx, round: f32) {
    let Some(song) = fx.song else {
        let pad = if w.h < 130.0 { 12.0 } else { 18.0 };
        ui.p.icon(signs::MUSIC, pad + 4.0, w.h / 2.0 - 14.0, 28.0, bright(ui.accent));
        ui.p.text("Nothing is playing", pad + 46.0, w.h / 2.0 - BODY.high() / 2.0, w.w - pad - 60.0, BODY, SOFT, Side::Left, 2);
        return;
    };
    let words = fx.words.filter(|_| crate::lyrics::fits(w));
    let how = words.map_or(0.0, |(_, s)| s.how.at.clamp(0.0, 1.0));
    let base = ui.p.fade;
    // One goes while the other comes. Only what is seen can be clicked.
    if how < 0.6 {
        ui.p.fade = base * (1.0 - how * 1.8).clamp(0.0, 1.0);
        player(ui, w, song, fx, round);
        if how > 0.5 { ui.zones.clear() }
    }
    if let Some((lyrics, stand)) = words.filter(|_| how > 0.4) {
        ui.p.fade = base * ((how - 0.4) * 1.7).clamp(0.0, 1.0);
        let before = ui.zones.len();
        singer(ui, w, song, fx, round, lyrics, stand);
        if how <= 0.5 { ui.zones.truncate(before) }
    }
    ui.p.fade = base;
}

/// The three buttons, side by side.
fn buttons(ui: &mut Ui, x: f32, y: f32, size: f32, playing: bool) {
    ui.bare(rect(x, y, size, size), signs::LAST, act(|_| media::ask(Ask::Last)));
    ui.round(rect(x + size + 4.0, y, size, size), if playing { signs::PAUSE } else { signs::PLAY }, act(|_| media::ask(Ask::Toggle)));
    ui.bare(rect(x + 2.0 * (size + 4.0), y, size, size), signs::NEXT, act(|_| media::ask(Ask::Next)));
}

/// The song with its words: the cover and the name on the left, the words on the right and the buttons below. A narrow one has the
/// name above the words.
fn singer(ui: &mut Ui, w: &Widget, song: &crate::media::Song, fx: &Fx, round: f32, lyrics: &crate::lyrics::Lyrics, stand: &crate::lyrics::Stand) {
    let pad = if w.w.min(w.h) < 200.0 { 13.0 } else { 18.0 };
    let (wide, bold) = (w.w - 2.0 * pad, |s: f32| Style(s, 700.0, -0.01, 1.25));
    let size = if w.h < 200.0 { 32.0 } else { 42.0 };
    let low = w.h - pad - size + 3.0;
    buttons(ui, (w.w - 3.0 * size - 8.0) / 2.0, low, size, song.playing);
    let room = low - 8.0 - pad;
    let sheet = if w.w < 270.0 {
        let side = 34.0;
        crate::player::sleeve(ui.p, fx.cover, rect(pad, pad, side, side), (round - pad).clamp(8.0, 12.0));
        ui.p.text(&song.title, pad + side + 10.0, pad - 1.0, wide - side - 10.0, bold(15.0), white(1.0), Side::Left, 1);
        ui.p.text(&song.artist, pad + side + 10.0, pad + 17.0, wide - side - 10.0, SMALL.size(13.0), SOFT, Side::Left, 1);
        rect(pad, pad + side + 5.0, wide, room - side - 3.0)
    } else {
        // As large as the names below leave it, and never more than its part of the width.
        let (title, artist) = (bold(if room > 170.0 { 17.0 } else { 15.0 }), SMALL.size(if room > 170.0 { 15.0 } else { 13.0 }));
        let named = title.high() + artist.high() + 6.0;
        let side = (room - named).min(wide * 0.42).max(40.0);
        let column = side.max((wide * 0.34).min(170.0));
        let y = pad + (room - side - named) / 2.0;
        crate::player::sleeve(ui.p, fx.cover, rect(pad + (column - side) / 2.0, y, side, side), (round - pad).clamp(8.0, side / 4.0));
        ui.p.text(&song.title, pad, y + side + 6.0, column, title, white(1.0), Side::Middle, 1);
        ui.p.text(&song.artist, pad, y + side + 6.0 + title.high(), column, artist, SOFT, Side::Middle, 1);
        let x = pad + column + 18.0;
        rect(x, pad - 4.0, w.w - pad - x, room + 6.0)
    };
    let letters = (sheet.w * 0.072).clamp(14.0, 26.0).min(sheet.h / 3.6).max(13.0);
    let (hover, press, focus, accent) = (ui.hover, ui.press, ui.focus, ui.accent);
    let zones = &mut ui.zones;
    ui.p.clipped(sheet, |p| {
        let mut inner = Ui { p, zones: std::mem::take(zones), hover, press, focus, accent };
        crate::lyrics::sheet(&mut inner, sheet, lyrics, stand.line.at, letters, Side::Left, song.time.seeks);
        *zones = inner.zones;
    });
}

fn player(ui: &mut Ui, w: &Widget, song: &crate::media::Song, fx: &Fx, round: f32) {
    let small = w.h < 130.0;
    let pad = if small { 12.0 } else { 18.0 };
    let tall = w.h > w.w * 0.85;
    let side = if tall { (w.w - 2.0 * pad).min(w.h - 2.0 * pad - 112.0).max(40.0) } else { w.h - 2.0 * pad };
    let cover = rect(if tall { (w.w - side) / 2.0 } else { pad }, pad, side, side);
    let r = (round - pad).clamp(8.0, side / 2.0);
    match fx.cover { Some(c) => ui.p.photo(c, cover, r), None => { ui.p.fill(cover, r, white(0.12)); ui.p.icon(signs::MUSIC, cover.x + side * 0.3, cover.y + side * 0.3, side * 0.4, SOFT) } }
    let x = if tall { pad } else { cover.right() + 14.0 };
    let room = w.w - x - pad;
    let from = if tall { Side::Middle } else { Side::Left };
    let size = if small { 36.0 } else { 44.0 };
    let words = BODY.high() + SMALL.high();
    let inline = small && room > 260.0;
    let y = if tall { cover.bottom() + 10.0 } else if inline { (w.h - words) / 2.0 } else { ((w.h - words - size - 10.0) / 2.0).max(6.0) };
    let wide = if inline { room - 3.0 * (size + 4.0) - 8.0 } else { room };
    ui.p.text(&song.title, x, y, wide, Style(BODY.0, 700.0, -0.01, BODY.3), white(1.0), from, 1);
    ui.p.text(&song.artist, x, y + BODY.high(), wide, SMALL, SOFT, from, 1);
    if !inline && w.h < words + size + 12.0 { return }
    let all = 3.0 * size + 8.0;
    let (bx, by) = if inline { (w.w - pad - all, (w.h - size) / 2.0) } else { (if tall { (w.w - all) / 2.0 } else { x - 8.0 }, y + words + 8.0) };
    buttons(ui, bx, by, size, song.playing);
}

/// The smallest ring that a number still fits into.
const SMALLEST: f32 = 19.0;

/// How [many] rings lie on a widget: in how many columns, how large, the room of each, and whether their names have room.
/// Large rings count, but so do full rows: four are two and two, not three and one.
fn rings(w: f32, h: f32, many: usize) -> (usize, f32, f32, f32, bool) {
    let size = |cols: usize| {
        let (cw, ch) = ((w - 24.0) / cols as f32, (h - 24.0) / many.div_ceil(cols) as f32);
        let named = ch > 100.0 && cw > 62.0;
        (cols, ((cw - 12.0).min(ch - if named { 30.0 } else { 8.0 }) / 2.0).min(58.0), cw, ch, named)
    };
    let worth = |s: &(usize, f32, f32, f32, bool)| {
        let gaps = (s.0 - many % s.0) % s.0;
        if s.1 < SMALLEST { s.1 - 100.0 } else { s.1 * (1.0 - 0.15 * gaps as f32 / s.0 as f32) }
    };
    (1..=many).map(size).max_by(|a, b| worth(a).total_cmp(&worth(b))).unwrap()
}

pub fn system(ui: &mut Ui, w: &Widget, fx: &Fx, round: f32) {
    let s = fx.pulse;
    let part = |name, sign, much: f32| (name, sign, much / 100.0, format!("{much:.0}%"), "");
    let flow = |name, sign, bytes: f32| { let (much, unit) = crate::pulse::speed(bytes); (name, sign, crate::pulse::full(bytes), much, unit) };
    let mut all = Vec::new();
    if w.cpu { all.push(part("Processor", signs::CHIP, s.cpu)) }
    if w.gpu { all.push(part("Graphics", signs::DESKTOP, s.gpu)) }
    if w.memory { all.push(part("Memory", signs::GAUGE, s.memory)) }
    if w.disk { all.push(part("Disk", signs::DISK, s.disk)) }
    if let Some((left, _)) = fx.battery.filter(|_| w.battery) { all.push(part("Battery", signs::BATTERY, left as f32)) }
    if w.down { all.push(flow("Download", signs::LOWER, s.down)) }
    if w.up { all.push(flow("Upload", signs::HIGHER, s.up)) }
    ui.button(rect(0.0, 0.0, w.w, w.h), round, act(|_| crate::index::open("taskmgr.exe")), |_| {});
    if all.is_empty() { ui.p.text("Nothing chosen", 12.0, w.h / 2.0 - LABEL.high() / 2.0, w.w - 24.0, LABEL, SOFT, Side::Middle, 1); return }
    // What has no room at all stays away.
    let shown = (1..=all.len()).rev().find(|n| rings(w.w, w.h, *n).1 >= SMALLEST).unwrap_or(1);
    let (cols, r, cw, ch, named) = rings(w.w, w.h, shown);
    let light = bright(ui.accent);
    for (i, (name, sign, part, says, unit)) in all.iter().take(shown).enumerate() {
        // A last row that is not full stands in the middle.
        let row = i / cols;
        let there = cols.min(shown - row * cols);
        let (cx, top) = (w.w / 2.0 + cw * ((i % cols) as f32 - (there as f32 - 1.0) / 2.0), 12.0 + ch * row as f32);
        let cy = top + (ch - if named { 26.0 } else { 0.0 }) / 2.0;
        arc(ui.p, cx, cy, r, (r * 0.17).clamp(4.0, 9.0), *part, light);
        if unit.is_empty() {
            // A full hundred is wider than the rest and has to stay off the ring.
            let style = Style(if says.len() > 3 && r < 32.0 { (r * 0.44).max(9.0) } else { (r * 0.5).clamp(13.0, 26.0) }, 700.0, -0.02, 1.1);
            let sized = r > 34.0 || !named && r > 23.0;
            if sized { ui.p.icon(sign, cx - r * 0.17, cy - r * 0.6, r * 0.34, SOFT) }
            ui.p.text(says, cx - r, cy - style.high() / 2.0 + if sized { r * 0.13 } else { 0.0 }, 2.0 * r, style, white(1.0), Side::Middle, 1);
        } else {
            // A speed says nothing without its unit, and which way it goes, however small the ring is.
            let (style, small, arrow) = (Style((r * 0.46).clamp(11.0, 24.0), 700.0, -0.02, 1.05), Style((r * 0.26).clamp(8.0, 13.0), 600.0, 0.0, 1.1), (r * 0.34).max(8.0));
            let top = cy - (arrow + style.high() + small.high()) / 2.0;
            ui.p.icon(sign, cx - arrow / 2.0, top, arrow, SOFT);
            ui.p.text(says, cx - r, top + arrow, 2.0 * r, style, white(1.0), Side::Middle, 1);
            ui.p.text(unit, cx - r, top + arrow + style.high() - 0.5, 2.0 * r, small, SOFT, Side::Middle, 1);
        }
        if named { ui.p.text(name, cx - cw / 2.0, cy + r + 6.0, cw, SMALL, SOFT, Side::Middle, 1); }
    }
}

pub fn apps(ui: &mut Ui, w: &Widget, fx: &Fx, round: f32) {
    let id = w.id;
    if w.apps.is_empty() {
        ui.button(rect(0.0, 0.0, w.w, w.h), round, act(move |a| a.open(Page::Apps(id))), |p| {
            p.icon(signs::PLUS, w.w / 2.0 - 14.0, w.h / 2.0 - 14.0, 28.0, SOFT);
            if w.h > 100.0 { p.text("Choose apps", 8.0, w.h / 2.0 + 16.0, w.w - 16.0, LABEL, SOFT, Side::Middle, 1); }
        });
        return;
    }
    let pad = 10.0;
    let (wide, high) = (w.w - 2.0 * pad, w.h - 2.0 * pad);
    // The number of columns with the largest cells.
    let n = w.apps.len();
    let cols = (1..=n).max_by(|a, b| { let cell = |c: usize| (wide / c as f32).min(high / n.div_ceil(c) as f32); cell(*a).total_cmp(&cell(*b)) }).unwrap_or(1);
    let (cw, ch) = (wide / cols as f32, high / n.div_ceil(cols) as f32);
    let named = w.names && ch > 66.0;
    let size = (cw.min(ch - if named { 22.0 } else { 0.0 }) * 0.6).clamp(18.0, 72.0);
    for (i, app) in w.apps.iter().enumerate() {
        let cell = rect(pad + cw * (i % cols) as f32, pad + ch * (i / cols) as f32, cw, ch);
        let path = app.path.clone();
        ui.button(cell.inset(2.0), 18.0, act(move |a| { a.st.opened(&path); crate::index::open(&path) }), |p| {
            let at = rect(cell.middle().0 - size / 2.0, cell.middle().1 - size / 2.0 - if named { 11.0 } else { 0.0 }, size, size);
            match fx.icons.get(&app.path) { Some(Some(icon)) => p.glyph(icon, at), _ => p.icon(signs::WIDGET, at.x, at.y, size, SOFT) }
            if named { p.text(&app.name, cell.x + 4.0, at.bottom() + 5.0, cw - 8.0, SMALL.size(13.0), white(1.0), Side::Middle, 1); }
        });
    }
}

pub fn search(ui: &mut Ui, w: &Widget, round: f32) {
    let size = (w.h * 0.34).clamp(20.0, 34.0);
    let whole: Rect = rect(0.0, 0.0, w.w, w.h);
    ui.button(whole, round, act(|a| a.toggle_find()), |p| {
        p.icon(signs::SEARCH, 24.0, (w.h - size) / 2.0, size, bright(p.scene.accent));
        p.text("Search", 24.0 + size + 14.0, (w.h - LARGE.high()) / 2.0, w.w - size - 60.0, LARGE, SOFT, Side::Left, 1);
    });
}

#[cfg(test)]
mod tests {
    use super::{rings, said, SMALLEST};

    #[test]
    fn says_the_time() {
        assert_eq!(said(10, 14), "Quarter past ten");
        assert_eq!(said(23, 58), "Midnight");
        assert_eq!(said(11, 58), "Noon");
        assert_eq!(said(21, 40), "Twenty to ten");
        assert_eq!(said(8, 1), "Eight o'clock");
    }

    #[test]
    fn rings_fill_their_rows() {
        let cols = |w, h, many| rings(w, h, many).0;
        // Four on a widget of three by three places, as somebody had it, then on square, wide, flat and tall ones.
        assert_eq!((cols(360.0, 264.0, 4), cols(264.0, 264.0, 4), cols(168.0, 168.0, 4)), (2, 2, 2));
        assert_eq!((cols(360.0, 168.0, 4), cols(360.0, 72.0, 4), cols(168.0, 360.0, 4)), (4, 4, 1));
        assert_eq!((cols(360.0, 264.0, 6), cols(360.0, 168.0, 7), cols(360.0, 264.0, 3)), (3, 4, 3));
        // Nothing is left out for the sake of a full row.
        assert!((1..=7).all(|n| rings(360.0, 168.0, n).1 >= SMALLEST));
    }
}
