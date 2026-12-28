//! How each widget looks. They draw what fits and leave the rest out, whole parts at a time.

use crate::day;
use crate::media::Song;
use crate::more;
use crate::pulse::Shown;
use std::collections::HashMap;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use crate::geo::{rect, Rect, Step};
use crate::gpu::*;
use crate::panel::Page;
use crate::signs;
use crate::store::{whole_day, Glass, Kind, Look, State, Widget};
use crate::ui::{act, Ui, Zone};
use crate::weather::{says, sign, Forecast};

/// How round a widget is, in dp.
pub fn radius(w: &Widget, look: &Look) -> f32 { w.round.map_or(look.round * 64.0, |r| r as f32 * 0.64).min(w.w.min(w.h) / 2.0) }

/// What moves in a widget at the moment.
pub struct Fx<'a> {
    /// The water or the time left, from 0 to 1.
    pub level: f32,
    /// Seconds since a glass was poured in.
    pub poured: Option<f32>,
    /// A new task rises from 0 to 1.
    pub rise: f32,
    /// Tasks that were just ticked and are about to go.
    pub ticked: &'a [String],
    pub weather: Option<&'a Forecast>,
    /// The radius of its corners.
    pub round: f32,
    /// How many months a calendar was turned from this one.
    pub month: i32,
    pub photo: Option<&'a ID2D1Bitmap1>,
    pub song: Option<&'a Song>,
    pub cover: Option<&'a ID2D1Bitmap1>,
    /// The words of that song, where they stand, and whether they are wanted.
    pub words: Option<(&'a crate::lyrics::Lyrics, &'a crate::lyrics::Stand)>,
    pub pulse: Shown,
    pub battery: Option<(u8, bool)>,
    pub icons: &'a HashMap<String, Option<ID2D1Bitmap1>>,
    /// Its glass is drawn elsewhere.
    pub bare: bool,
}

/// Only the glass of a widget.
pub fn back(p: &mut Painter, w: &Widget, photo: bool) {
    let round = radius(w, &p.scene.look);
    p.kind = match w.glass { 1 => Some(Glass::Liquid), 2 => Some(Glass::Frosted), 4 => Some(Glass::Material), _ => None };
    // A photo covers its glass anyway.
    if w.glass != 3 && !photo { p.melted(Body { r: rect(0.0, 0.0, w.w, w.h), round, soft: 0.0, dark: w.dark as f32 / 100.0 }, None, w.tint.map_or(NONE, |c| rgb(c, w.strong as f32 / 100.0))) }
    p.kind = None;
}

/// A widget with its glass. Gives back what can be clicked.
pub fn whole(p: &mut Painter, w: &Widget, st: &State, mut fx: Fx, over: Option<usize>, held: Option<(usize, f32)>) -> Vec<Zone> {
    let scene = p.scene;
    let round = radius(w, &scene.look);
    // Everything on it grows together: it is laid out for a smaller widget and drawn larger.
    let by = if w.kind.grows() { w.words as f32 / 100.0 } else { 1.0 };
    let inner = Widget { w: w.w / by, h: w.h / by, ..w.clone() };
    fx.round = round / by;
    if !fx.bare { back(p, w, fx.photo.is_some()) }
    p.kind = match w.glass { 1 => Some(Glass::Liquid), 2 => Some(Glass::Frosted), 4 => Some(Glass::Material), _ => None };
    p.ink = match w.ink { 1 => Some(bright(scene.accent)), 2 => Some(rgb(NIGHT, 1.0)), _ => None };
    let mut zones = Vec::new();
    p.zoomed(Rect::default(), by, |p| {
        let mut ui = Ui { p, zones: Vec::new(), hover: over, press: held, focus: None, accent: scene.accent };
        draw(&mut ui, &inner, st, &fx);
        zones = ui.zones;
    });
    for z in &mut zones { z.area = z.area.times(by) }
    (p.kind, p.ink) = (None, None);
    zones
}

fn draw(ui: &mut Ui, w: &Widget, st: &State, fx: &Fx) {
    match w.kind {
        Kind::Focus => focus(ui, w, st, fx),
        Kind::Todo => todo(ui, w, st, fx),
        Kind::Timer => timer(ui, w, st, fx),
        Kind::Water => water(ui, w, st, fx),
        Kind::Weather => weather(ui, w, fx),
        Kind::Clock => more::clock(ui, w),
        Kind::Calendar => more::calendar(ui, w, fx),
        Kind::Note => more::note(ui, w, fx.round),
        Kind::Countdown => more::countdown(ui, w, fx.round),
        Kind::Routine => more::routine(ui, w),
        Kind::Done => more::done(ui, w, st),
        Kind::Photo => more::photo(ui, w, fx, fx.round),
        Kind::Music => more::music(ui, w, fx, fx.round),
        Kind::System => more::system(ui, w, fx, fx.round),
        Kind::Apps => more::apps(ui, w, fx, fx.round),
        Kind::Search => more::search(ui, w, fx.round),
        // Drawn on a layer of its own, many times a second.
        Kind::Waves => {}
    }
}

fn pad(w: &Widget) -> f32 { if w.w < 200.0 || w.h < 200.0 { 20.0 } else { 26.0 } }

fn focus(ui: &mut Ui, w: &Widget, st: &State, fx: &Fx) {
    let pad = pad(w);
    let wide = w.w - 2.0 * pad;
    let by = w.words as f32 / 100.0;
    let side = if w.middle { Side::Middle } else { Side::Left };
    let time = day::local();
    let task = st.tasks.first();
    let ticked = task.is_some_and(|t| fx.ticked.contains(&t.name));

    // First the task, because it is the last thing to be left out.
    let words = task.map_or("Pick one thing", |t| t.now());
    let count = words.chars().count();
    let small = w.w < 340.0;
    let style = Style(if small { 26.0 } else if count > 44 { 30.0 } else if count > 24 { 36.0 } else { 44.0 } * by, 700.0, -0.03, 1.1);
    let tick = if task.is_some() { if small { 26.0 } else { 32.0 } } else { 0.0 };
    let gap = if tick > 0.0 { 14.0 } else { 0.0 };
    let room = wide - tick - gap;
    let lines = if w.h > 300.0 { 3 } else { 2 };
    let (tw, th) = ui.p.gpu.measure(words, style, room, lines);
    let label = match task {
        Some(t) if !t.steps.is_empty() => format!("{}, step {} of {}", t.name, t.done + 1, t.done + t.steps.len()),
        _ => "Now".into(),
    };
    let inner = w.h - 2.0 * pad;
    let named = w.task && th + SMALL.high() + 4.0 <= inner;
    let block = if !w.task { 0.0 } else { th + if named { SMALL.high() + 4.0 } else { 0.0 } };
    let dated = w.date && inner - block >= LARGE.high() + 16.0;
    let above = inner - block - if dated { LARGE.high() + 4.0 } else { 0.0 } - if w.task { 18.0 } else { 0.0 };

    // Then the clock takes what is left.
    let hours = day::hour(time.wHour, w.whole.unwrap_or_else(whole_day));
    let minutes = format!(":{:02}", time.wMinute);
    let weight = match w.face { 1 => (300.0, 300.0), 2 => (800.0, 800.0), _ => (700.0, 300.0) };
    let clock = |size: f32, weight: f32| Style(size, weight, -0.045, 0.86);
    let d = more::Digits::new(ui.p.gpu, [&hours, &minutes], |s| [clock(s, weight.0), clock(s, weight.1)], (wide, above), if w.task || w.date { 170.0 } else { 400.0 });
    let size = d.size;
    let clocked = w.clock && size >= 40.0;

    let mut also = Vec::new();
    let mut spare = above - if clocked { d.tall } else { 0.0 };
    if w.also && w.task {
        for t in st.tasks.iter().skip(1) {
            if spare < 38.0 { break }
            spare -= 36.0;
            also.push(t);
        }
    }
    let used = if clocked { d.tall + 4.0 } else { 0.0 } + if dated { LARGE.high() } else { 0.0 } + if w.task { block } else { 0.0 } + also.len() as f32 * 36.0;
    // In the middle, or without a task, everything stays together. Otherwise the task keeps to the lower edge.
    let together = w.middle || !w.task;
    let mut y = pad + if together { ((inner - used - if w.task { 18.0 } else { 0.0 }) / 2.0).max(0.0) } else { 0.0 };
    if clocked {
        let (mut x, top, mut second) = d.from(w.w / 2.0, y + d.tall / 2.0);
        if !w.middle { let to = d.left(ui.p.gpu, pad); (x, second) = (to, second - x + to) }
        ui.p.text(&hours, x, top, second - x + 40.0, clock(size, weight.0), white(1.0), Side::Left, 1);
        ui.p.text(&minutes, second, top, wide, clock(size, weight.1), white(1.0), Side::Left, 1);
        y += d.tall + 4.0;
    }
    if dated {
        ui.p.text(&day::date(&time), pad, y, wide, LARGE, SOFT, side, 1);
        y += LARGE.high();
    }
    if !w.task { return }
    y = if together { y + 18.0 } else { w.h - pad - block - also.len() as f32 * 36.0 };
    if named {
        ui.p.text(&label, pad, y, wide, SMALL, SOFT, side, 1);
        y += SMALL.high() + 4.0;
    }
    let left = if w.middle { pad + (wide - tw - tick - gap).max(0.0) / 2.0 } else { pad };
    if let Some(t) = task {
        let name = t.name.clone();
        ui.tick(rect(left - 6.0, y + (style.high() - tick) / 2.0 - 6.0, tick + 12.0, tick + 12.0), tick, if ticked { 1.0 } else { 0.0 }, act(move |a| a.tick(&name)));
    }
    let area = rect(left + tick + gap, y, tw.max(60.0), th);
    let edit = if task.is_some() { Some(0) } else { None };
    let (rise, fade) = (fx.rise, if ticked { 0.45 } else { 1.0 } * (0.3 + 0.7 * fx.rise).clamp(0.0, 1.0));
    ui.button(rect(area.x - 8.0, area.y, area.w + 16.0, area.h), 14.0, act(move |a| a.open(Page::Task(edit))), |p| {
        p.fade = fade;
        p.shifted(0.0, (1.0 - rise) * 40.0, |p| { p.words(words, area.x, area.y, room, style, if task.is_some() { white(1.0) } else { SOFT }, Side::Left, lines, ticked); });
        p.fade = 1.0;
    });
    y += th + 4.0;
    for t in also {
        let done = fx.ticked.contains(&t.name);
        let name = t.name.clone();
        ui.tick(rect(left + tick / 2.0 - 16.0, y + 2.0, 32.0, 32.0), 22.0, if done { 1.0 } else { 0.0 }, act(move |a| a.tick(&name)));
        let name = t.name.clone();
        let line = rect(area.x - 8.0, y + 2.0, room + 8.0, 32.0);
        ui.button(line, 12.0, act(move |a| a.st.promote(&name)), |p| { p.words(t.now(), area.x, y + 18.0 - BODY.high() / 2.0, room, BODY, white(1.0), Side::Left, 1, done); });
        y += 36.0;
    }
}

fn todo(ui: &mut Ui, w: &Widget, st: &State, fx: &Fx) {
    let pad = pad(w);
    let by = w.words as f32 / 100.0;
    let wide = w.w - 2.0 * pad;
    ui.head(signs::LIST, "To-do", pad, pad - 2.0, wide - 60.0);
    ui.bare(rect(w.w - pad - 28.0, pad - 8.0, 34.0, 34.0), signs::PLUS, act(|a| a.open(Page::Task(None))));
    if w.count && st.tasks.len() > 1 && w.w > 240.0 {
        ui.p.text(&st.tasks.len().to_string(), w.w - pad - 80.0, pad - 2.0 + 10.0 - LABEL.high() / 2.0, 44.0, LABEL, SOFT, Side::Right, 1);
    }
    let style = BODY.times(by);
    let row = (style.high() + 12.0).max(34.0);
    let mut y = pad + 28.0;
    let skip = if w.one { 0 } else { 1 };
    if st.tasks.len() <= skip {
        ui.p.text(if skip == 0 || st.tasks.is_empty() { "Nothing to do" } else { "Nothing else to do" }, pad, y + 4.0, wide, BODY, SOFT, Side::Left, 2);
        return;
    }
    for (i, t) in st.tasks.iter().enumerate().skip(skip) {
        if y + row > w.h - pad + 12.0 { break }
        let done = fx.ticked.contains(&t.name);
        let name = t.name.clone();
        ui.tick(rect(pad - 5.0, y + (row - 32.0) / 2.0, 32.0, 32.0), 22.0, if done { 1.0 } else { 0.0 }, act(move |a| a.tick(&name)));
        let name = t.name.clone();
        let line = rect(pad + 28.0, y, wide - 24.0, row);
        // The first one opens. Any other becomes the first.
        let go = if i == 0 { act(|a| a.open(Page::Task(Some(0)))) } else { act(move |a| a.st.promote(&name)) };
        ui.button(line, 12.0, go, |p| { p.words(&t.name, line.x + 6.0, y + (row - style.high()) / 2.0, line.w - 10.0, style, white(if done { 0.5 } else { 1.0 }), Side::Left, 1, done); });
        y += row;
    }
}

fn timer(ui: &mut Ui, w: &Widget, st: &State, fx: &Fx) {
    let left = st.time_left();
    let accent = ui.accent;
    let long = w.w > w.h * 1.4;
    let pad = 20.0;
    let r = if long { (w.h / 2.0 - pad).min(w.w * 0.22) } else { ((w.h - 2.0 * pad - 34.0) / 2.0).min(w.w / 2.0 - pad) };
    let (cx, cy) = if long { (pad + r, w.h / 2.0) } else { (w.w / 2.0, pad + r) };
    let minutes = w.minutes;
    let main = act(move |a| {
        let left = a.st.time_left();
        if left < 0 { a.st.stop_timer() } else if left == 0 { a.st.start_timer(minutes) } else { a.st.pause_timer() }
    });
    ui.button(rect(cx - r, cy - r, 2.0 * r, 2.0 * r), r, main.clone(), |p| {
        p.ring(cx, cy, r, white(0.3), 3.0);
        p.disc(cx, cy, r - 8.0, white(0.08));
        p.slice(cx, cy, r - 8.0, fx.level, alpha(accent, if st.paused() { 0.5 } else { 1.0 }));
        let icon = if left == 0 { Some((signs::TIMER, white(1.0))) } else if left < 0 { Some((signs::CHECK, bright(accent))) } else { None };
        if let Some((sign, c)) = icon { p.icon(sign, cx - r * 0.3, cy - r * 0.3, r * 0.6, c) }
    });
    let says = if left > 0 { day::left(left) } else if left < 0 { "Time's up".into() } else { day::span(minutes) };
    // While it does not run, a click on the time sets it.
    let id = w.id;
    let sets = |ui: &mut Ui, area: Rect| if left == 0 { ui.button(area, 12.0, act(move |a| a.open(Page::Widget(id))), |_| {}) };
    if !long {
        sets(ui, rect(pad / 2.0, w.h - pad - LARGE.high(), w.w - pad, LARGE.high() + 8.0));
        ui.p.text(&says, pad / 2.0, w.h - pad - LARGE.high() + 4.0, w.w - pad, LARGE, white(1.0), Side::Middle, 1);
        return;
    }
    let x = cx + r + 24.0;
    let room = w.w - x - pad;
    let tall = SECTION.high().max(38.0);
    let buttons = 44.0;
    let y = (w.h - tall - 10.0 - buttons) / 2.0;
    let style = [34.0, 28.0, 23.0].map(|s| Style(s, 700.0, -0.03, 1.1)).into_iter().find(|s| ui.p.gpu.measure(&says, *s, 900.0, 1).0 <= room).unwrap_or(Style(20.0, 700.0, -0.02, 1.1));
    sets(ui, rect(x - 8.0, y - 4.0, ui.p.gpu.measure(&says, style, room, 1).0 + 16.0, tall + 6.0));
    ui.p.text(&says, x, y - 2.0 + (37.4 - style.high()) / 2.0, room, style, white(1.0), Side::Left, 1);
    let y = y + tall + 10.0;
    let name = if left > 0 { if st.paused() { "Go on" } else { "Pause" } } else if left < 0 { "Done" } else { "Start" };
    let stop = left > 0 && room > 160.0;
    ui.pill(rect(x, y, (room - if stop { 54.0 } else { 0.0 }).min(130.0), buttons), name, left <= 0 || st.paused(), main);
    if stop { ui.round(rect(x + (room - 54.0).min(130.0) + 10.0, y, buttons, buttons), signs::CLOSE, act(|a| a.st.stop_timer())) }
}

fn water(ui: &mut Ui, w: &Widget, st: &State, fx: &Fx) {
    let glasses = st.glasses();
    let full = glasses >= w.goal;
    let (part, accent) = (fx.level.clamp(0.0, 1.0), ui.accent);
    let whole = rect(0.0, 0.0, w.w, w.h);
    ui.button(whole, fx.round, act(|a| a.st.drink(1)), |p| {
        if part <= 0.001 { return }
        // Two waves run against each other, and the whole surface tips from side to side.
        let swing = fx.poured.map_or(0.0, |s| (1.0 - s / 2.8).clamp(0.0, 1.0).powi(2));
        let time = (1.0 - swing) * 20.0;
        let wave = |at: f32| swing * (9.0 * (at * 7.0 - time * 1.3).sin() + 6.0 * (at * 4.0 + time).sin() + 14.0 * (at - 0.5) * (time * 0.8).sin());
        let high = if part >= 0.999 { 0.0 } else { 5.0 };
        let top = w.h * (1.0 - part) + if part >= 0.999 { swing * 12.0 } else { 0.0 };
        let mut steps = vec![Step::Move(0.0, w.h)];
        let mut x = 0.0;
        while x <= w.w + 6.0 {
            steps.push(Step::Line(x, top + high * (x / w.w * std::f32::consts::TAU + part * 12.0).sin() + wave(x / w.w)));
            x += 6.0;
        }
        steps.extend([Step::Line(w.w + 6.0, w.h), Step::Close]);
        p.shape(steps, Some((whole, fx.round)), alpha(accent, 0.6));
    });
    let pad = 20.0;
    ui.p.icon(if full { signs::CHECK } else { signs::DROP }, pad, pad, 24.0, white(1.0));
    let big = Style(if w.h > 200.0 { 64.0 } else { 46.0 }, 700.0, -0.04, 1.0);
    let y = w.h - pad - BODY.high() - big.high();
    ui.p.text(&glasses.to_string(), pad, y, w.w - 2.0 * pad, big, white(1.0), Side::Left, 1);
    ui.p.text(&if w.w > 200.0 { format!("of {} glasses", w.goal) } else { format!("of {}", w.goal) }, pad, y + big.high(), w.w - 2.0 * pad, BODY, white(0.9), Side::Left, 1);
    if glasses > 0 { ui.bare(rect(w.w - pad - 26.0, pad - 6.0, 36.0, 36.0), signs::MINUS, act(|a| a.st.drink(-1))) }
}

fn weather(ui: &mut Ui, w: &Widget, fx: &Fx) {
    let pad = 20.0;
    let wide = w.w - 2.0 * pad;
    let id = w.id;
    let Some(place) = &w.place else {
        ui.button(rect(0.0, 0.0, w.w, w.h), fx.round, act(move |a| a.open(Page::City(id))), |_| {});
        ui.head(signs::WEATHER, "Weather", pad, pad, wide);
        ui.p.text("Choose a place", pad, pad + 34.0, wide, BODY, SOFT, Side::Left, 2);
        return;
    };
    let name = place.name.split(',').next().unwrap_or("");
    let Some(f) = fx.weather else {
        ui.head(signs::WEATHER, name, pad, pad, wide);
        ui.p.text("No forecast yet", pad, pad + 34.0, wide, BODY, SOFT, Side::Left, 2);
        return;
    };
    let now = day::now();
    let degrees = |c: f32| format!("{}°", (if w.fahrenheit { c * 1.8 + 32.0 } else { c }).round() as i32);
    let hours = f.next(now);
    let today = f.week(now).first();
    // An old answer still knows this hour.
    let old = now - f.asked > 3_600_000;
    let (temp, code, light) = match hours.first() { Some(h) if old => (h.temp, h.code, h.day), _ => (f.now.temp, f.now.code, f.now.day) };
    ui.head(sign(code, light), name, pad, pad, wide);
    let big = Style(46.0, 700.0, -0.03, 1.1);
    let mut y = pad + 30.0;
    let (tw, _) = ui.p.text(&degrees(temp), pad, y, wide, big, white(1.0), Side::Left, 1);
    let ends = today.map(|d| format!("{} to {}", degrees(d.low), degrees(d.high)));
    if w.w > 260.0 {
        let x = pad + tw + 18.0;
        ui.p.text(says(code, light), x, y + 4.0, w.w - pad - x, LABEL, white(1.0), Side::Left, 1);
        let rain = today.filter(|d| d.rain >= 20).map(|d| format!(", rain {}%", d.rain)).unwrap_or_default();
        if let Some(ends) = ends { ui.p.text(&(ends + &rain), x, y + 26.0, w.w - pad - x, SMALL, SOFT, Side::Left, 1); }
        y += big.high() + 12.0;
    } else {
        y += big.high() + 2.0;
        ui.p.text(says(code, light), pad, y, wide, LABEL, white(1.0), Side::Left, 1);
        y += LABEL.high();
        if let Some(ends) = ends { if y + SMALL.high() <= w.h - pad + 6.0 { ui.p.text(&ends, pad, y, wide, SMALL, SOFT, Side::Left, 1); } }
        y += SMALL.high() + 10.0;
    }
    if w.hours && y + 74.0 <= w.h - pad + 8.0 {
        let n = ((wide / 54.0) as usize).clamp(3, 10);
        let slot = wide / n as f32;
        for (i, h) in hours.iter().skip(1).take(n).enumerate() {
            let x = pad + slot * i as f32;
            let whole = w.whole.unwrap_or_else(whole_day);
            let at: u16 = h.time.get(11..13).and_then(|t| t.parse().ok()).unwrap_or(0);
            let name = if whole { format!("{at:02}") } else { format!("{} {}", day::hour(at, false), if at < 12 { "am" } else { "pm" }) };
            ui.p.text(&name, x, y, slot, SMALL.size(13.0), SOFT, Side::Middle, 1);
            ui.p.icon(sign(h.code, h.day), x + slot / 2.0 - 11.0, y + 21.0, 22.0, bright(ui.accent));
            ui.p.text(&degrees(h.temp), x, y + 48.0, slot, LABEL, white(1.0), Side::Middle, 1);
        }
        y += 84.0;
    }
    if w.days {
        for d in f.week(now).iter().skip(1) {
            if y + 30.0 > w.h - pad + 8.0 { break }
            ui.p.text(day::weekday(&d.date), pad, y + 15.0 - LABEL.high() / 2.0, 50.0, LABEL, white(1.0), Side::Left, 1);
            ui.p.icon(sign(d.code, true), pad + 56.0, y + 4.0, 22.0, bright(ui.accent));
            if w.w > 260.0 && d.rain >= 20 { ui.p.text(&format!("{}%", d.rain), pad + 88.0, y + 15.0 - SMALL.high() / 2.0, 50.0, SMALL, SOFT, Side::Left, 1); }
            ui.p.text(&format!("{} to {}", degrees(d.low), degrees(d.high)), pad, y + 15.0 - LABEL.high() / 2.0, wide, LABEL, white(1.0), Side::Right, 1);
            y += 32.0;
        }
    }
}

/// The places of the two buttons and the handle while widgets are edited.
pub fn grips(w: f32, h: f32) -> (Rect, Rect, Rect) { (rect(w - 92.0, 10.0, 38.0, 38.0), rect(w - 48.0, 10.0, 38.0, 38.0), rect(w - 40.0, h - 40.0, 40.0, 40.0)) }
