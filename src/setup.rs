//! The window that installs Yugen or removes it: a card of glass over a wallpaper that moves. The card turns into a drop that
//! fills up while things are copied, and opens again when they are done. What really happens is in install.rs.

use crate::drop::Drop;
use crate::geo::{rect, Rect, Step};
use crate::glow::{self, Glow};
use crate::gpu::*;
use crate::install::{self, Now};
use crate::motion::*;
use crate::store::{Glass, Look};
use crate::wall::{self, Scene};
use crate::{pretended, screens, signs, ui};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::mpsc::{channel, Receiver};
use std::time::Instant;
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::DirectComposition::IDCompositionTarget;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The window, in dp.
const W: f32 = 880.0;
const H: f32 = 560.0;
const ROUND: f32 = 30.0;
/// How long each step is shown at least. Copying is over before anybody could read it.
const DWELL: f32 = 0.62;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Phase { Ask, Work, Done, Failed }

#[derive(Clone, Copy, PartialEq, Debug)]
enum Button { Main, Other, Switch, Close, Less }

enum Told { Step(Now), End(std::result::Result<(), String>) }

thread_local! { static NEWS: RefCell<VecDeque<(u32, usize, i32, i32)>> = const { RefCell::new(VecDeque::new()) }; }

struct Setup {
    window: HWND,
    gpu: Gpu,
    target: Option<IDCompositionTarget>,
    layer: Held,
    scene: Scene,
    glow: Glow,
    canvas: Canvas,
    icon: ID2D1Bitmap1,
    scale: f32,
    /// Its place on the screen, in pixels.
    at: (i32, i32),
    /// It takes Yugen away instead.
    removes: bool,
    /// The version that was there before.
    before: Option<String>,
    phase: Phase,
    was: Phase,
    since: f32,
    /// The shape of the whole window, and of the card in it.
    frame: Drop,
    card: Drop,
    round: Spring,
    /// The words below the drop while it works.
    pill: Drop,
    face: [Spring; 3],
    full: Spring,
    badge: Spring,
    chosen: bool,
    flow: Flow,
    hover: Option<Button>,
    glow_of: Vec<(Button, Spring)>,
    held: Option<Button>,
    press: Spring,
    keys: bool,
    focus: usize,
    /// Where it was taken with the pointer.
    grab: Option<(i32, i32)>,
    from: Option<Receiver<Told>>,
    steps: VecDeque<Now>,
    step: Now,
    shown: f32,
    end: Option<std::result::Result<(), String>>,
    why: String,
    leaves: bool,
    /// Pictures that took too long. Without a graphics chip the wallpaper stands still.
    slow: u32,
    time: f32,
}

unsafe extern "system" fn window(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = ((lp.0 & 0xFFFF) as i16 as i32, (lp.0 >> 16 & 0xFFFF) as i16 as i32);
    let note = || NEWS.with_borrow_mut(|n| n.push_back((msg, wp.0, x, y)));
    match msg {
        WM_MOUSEMOVE => {
            if pretended().is_empty() { let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 }); }
            note();
        }
        WM_LBUTTONDOWN => { SetCapture(hwnd); note() }
        // Letting go of the pointer is news of its own, which must come after this.
        WM_LBUTTONUP => { note(); let _ = ReleaseCapture(); }
        WM_MOUSELEAVE | WM_CAPTURECHANGED | WM_KEYDOWN | WM_DPICHANGED | WM_CLOSE => note(),
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

fn eased(t: f32) -> f32 { let t = t.clamp(0.0, 1.0); 1.0 - (1.0 - t).powi(3) }

/// How far the thing number [i] of a page has come in, so many seconds after the page.
fn came(since: f32, i: usize) -> f32 { if MOVES.get() { eased((since - 0.20 - 0.055 * i as f32) / 0.42) } else { 1.0 } }

/// Water that fills a pane up to [part] of it.
fn water(r: Rect, part: f32, time: f32) -> Vec<Step> {
    let top = r.bottom() - r.h * part;
    let deep = 7.0 * (part * 6.0).min(1.0) * ((1.0 - part) * 8.0).clamp(0.0, 1.0);
    let mut all = vec![Step::Move(r.x, r.bottom())];
    for i in 0..=32 { let k = i as f32 / 32.0; all.push(Step::Line(r.x + r.w * k, top + deep * ((k * 7.0 + time * 3.1).sin() + 0.5 * (k * 12.0 - time * 4.3).sin()))) }
    all.push(Step::Line(r.right(), r.bottom()));
    all.push(Step::Close);
    all
}

impl Setup {
    fn card_of(&self, phase: Phase) -> Rect {
        match phase {
            Phase::Ask => rect(220.0, 34.0, 440.0, 492.0),
            Phase::Work => rect(330.0, 126.0, 220.0, 220.0),
            _ => rect(190.0, 86.0, 500.0, 388.0),
        }
    }

    /// Where the icon is, and how large.
    fn face_of(&self, phase: Phase) -> [f32; 3] {
        match phase { Phase::Ask => [440.0, 128.0, 116.0], Phase::Work => [440.0, 236.0, 104.0], _ => [440.0, 164.0, 92.0] }
    }

    fn buttons(&self) -> Vec<(Rect, Button)> {
        let mut all = vec![(rect(W - 54.0, 16.0, 38.0, 38.0), Button::Close), (rect(W - 96.0, 16.0, 38.0, 38.0), Button::Less)];
        match (self.phase, self.removes) {
            (Phase::Ask, false) => {
                all.push((rect(275.0, 322.0, 330.0, 62.0), Button::Main));
                if self.before.is_none() { all.push((rect(275.0, 398.0, 330.0, 52.0), Button::Switch)) }
            }
            (Phase::Ask, true) => {
                all.push((rect(275.0, 322.0, 330.0, 52.0), Button::Switch));
                all.push((rect(275.0, 390.0, 157.0, 58.0), Button::Other));
                all.push((rect(448.0, 390.0, 157.0, 58.0), Button::Main));
            }
            (Phase::Work, _) => { all.remove(0); }
            _ => all.push((rect(300.0, 380.0, 280.0, 60.0), Button::Main)),
        }
        all
    }

    fn words(&self) -> (&'static str, String) {
        let now = env!("CARGO_PKG_VERSION");
        match (self.phase, self.removes) {
            (Phase::Ask, false) => match self.before.as_deref() {
                None => ("Yugen", "A calm desktop for Windows".into()),
                Some(v) if v == now => ("Yugen", format!("Version {now} is on this PC already")),
                Some(v) => ("A newer Yugen", format!("From version {v} to {now}")),
            },
            (Phase::Ask, true) => ("Remove Yugen?", "The taskbar of Windows comes back".into()),
            (Phase::Work, _) => ("", String::new()),
            (Phase::Done, false) if self.before.is_some() => ("Yugen is up to date", "Everything you set up is still there.".into()),
            (Phase::Done, false) => ("Yugen is installed", "Next comes a short tour: the look, your widgets, the bar and the island.".into()),
            (Phase::Done, true) => ("Yugen is gone", if self.chosen { "Your settings are deleted, too." } else { "Your settings are kept, in case you come back." }.into()),
            (Phase::Failed, _) => ("That did not work", self.why.clone()),
        }
    }

    fn name_of(&self, b: Button) -> &'static str {
        match (b, self.phase, self.removes) {
            (Button::Other, ..) => "Keep it",
            (_, Phase::Ask, true) => "Remove",
            (_, Phase::Ask, false) => match self.before.as_deref() { None => "Install", Some(v) if v == env!("CARGO_PKG_VERSION") => "Install again", _ => "Update" },
            (_, Phase::Done, false) if self.before.is_none() => "Start the tour",
            (_, Phase::Done, false) => "Open Yugen",
            (_, Phase::Failed, _) => "Try again",
            _ => "Close",
        }
    }

    fn step_name(&self) -> &'static str {
        match (self.step, self.removes) {
            (Now::Quits, _) => "Making room",
            (Now::Copies, false) => "Copying Yugen",
            (Now::Adds, false) => "Adding it to Start",
            (Now::Copies, true) => "Taking it out of Start",
            (Now::Adds, true) => if self.chosen { "Deleting your settings" } else { "Keeping your settings" },
            (Now::Tidies, _) => "Tidying up",
            (Now::Done, _) => "Done",
        }
    }

    fn turn(&mut self, to: Phase) {
        (self.was, self.phase, self.since, self.hover, self.focus) = (self.phase, to, 0.0, None, 0);
        let card = self.card_of(to);
        self.card.go(card);
        self.round.goal = if to == Phase::Work { 110.0 } else { 44.0 };
        let face = self.face_of(to);
        for (s, g) in self.face.iter_mut().zip(face) { s.goal = g }
        if to == Phase::Work {
            // The words drip out of the drop.
            self.pill.jump(rect(400.0, 300.0, 80.0, 40.0));
            self.pill.go(rect(315.0, 378.0, 250.0, 50.0));
            self.full.jump(if self.removes { 1.0 } else { 0.0 });
        } else if self.was == Phase::Work { self.pill.go(rect(400.0, 300.0, 80.0, 40.0)) }
        self.badge.jump(0.0);
    }

    fn begin(&mut self) {
        let (say, from) = channel();
        let (removes, chosen) = (self.removes, self.chosen);
        self.from = Some(from);
        (self.end, self.step, self.shown) = (None, Now::Quits, 0.0);
        self.steps.clear();
        std::thread::spawn(move || {
            unsafe { let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE); }
            let now = |n| { let _ = say.send(Told::Step(n)); };
            let done = if removes { install::remove(chosen, now) } else { install::install(chosen, now) };
            let _ = say.send(Told::End(done));
        });
        self.turn(Phase::Work);
    }

    fn click(&mut self, b: Button) {
        match b {
            Button::Switch => { self.chosen = !self.chosen; self.flow.go(self.chosen as i32 as f32) }
            Button::Less => unsafe { let _ = ShowWindow(self.window, SW_MINIMIZE); },
            Button::Close | Button::Other => self.leave(),
            Button::Main => match self.phase {
                Phase::Ask | Phase::Failed => self.begin(),
                Phase::Done => { if !self.removes { install::start(self.before.is_none()) } self.leave() }
                Phase::Work => {}
            },
        }
    }

    /// Runs back into the drop it came out of.
    fn leave(&mut self) {
        if self.leaves { return }
        self.leaves = true;
        self.frame.go(rect(W / 2.0 - 30.0, H / 2.0 - 30.0, 60.0, 60.0));
        self.face[0].goal = W / 2.0;
        self.face[1].goal = H / 2.0;
        self.face[2].goal = 60.0;
        unsafe { let _ = windows::Win32::Graphics::Gdi::SetWindowRgn(self.window, None, false); }
    }

    fn event(&mut self, (msg, wp, x, y): (u32, usize, i32, i32)) {
        if self.leaves { return }
        let (dx, dy) = (x as f32 / self.scale, y as f32 / self.scale);
        let hit = |s: &Self| s.buttons().into_iter().find(|b| b.0.has(dx, dy)).map(|b| b.1);
        match msg {
            WM_MOUSEMOVE => {
                if let Some((gx, gy)) = self.grab {
                    self.at = (self.at.0 + x - gx, self.at.1 + y - gy);
                    unsafe { let _ = SetWindowPos(self.window, None, self.at.0, self.at.1, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE); }
                    return;
                }
                self.hover = hit(self);
                self.keys = false;
            }
            WM_LBUTTONDOWN => {
                self.held = hit(self);
                self.press.goal = 0.95;
                if self.held.is_none() { self.grab = Some((x, y)) }
            }
            WM_LBUTTONUP => {
                self.grab = None;
                self.press.goal = 1.0;
                if let Some(b) = self.held.take().filter(|b| hit(self) == Some(*b)) { self.click(b) }
            }
            WM_CAPTURECHANGED => (self.grab, self.held, self.press.goal) = (None, None, 1.0),
            WM_MOUSELEAVE => self.hover = None,
            WM_CLOSE => if self.phase != Phase::Work { self.leave() },
            WM_DPICHANGED => { let _ = self.fit((wp & 0xFFFF) as f32 / 96.0); }
            WM_KEYDOWN => {
                let all: Vec<Button> = self.buttons().into_iter().map(|b| b.1).filter(|b| !matches!(b, Button::Close | Button::Less)).collect();
                match VIRTUAL_KEY(wp as u16) {
                    VK_ESCAPE if self.phase != Phase::Work => self.leave(),
                    VK_TAB | VK_DOWN | VK_RIGHT if !all.is_empty() => { self.focus = if self.keys { (self.focus + 1) % all.len() } else { 0 }; self.keys = true }
                    VK_UP | VK_LEFT if !all.is_empty() => { self.focus = if self.keys { (self.focus + all.len() - 1) % all.len() } else { 0 }; self.keys = true }
                    // Without a choice, Enter is the button that stands out, but never one that removes something.
                    VK_RETURN | VK_SPACE => if self.keys { if let Some(b) = all.get(self.focus) { self.click(*b) } } else if !(self.removes && self.phase == Phase::Ask) && all.contains(&Button::Main) { self.click(Button::Main) },
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Another size, on a screen with another scale.
    fn fit(&mut self, scale: f32) -> Result<()> {
        self.scale = scale;
        let (w, h) = ((W * scale).round(), (H * scale).round());
        (self.canvas, self.glow) = stage(&self.gpu, w as u32, h as u32)?;
        self.scene.area = rect(0.0, 0.0, w, h);
        self.scene.clear = Some(self.canvas.view.clone());
        unsafe { SetWindowPos(self.window, None, self.at.0, self.at.1, w as i32, h as i32, SWP_NOZORDER | SWP_NOACTIVATE) }
    }

    /// Reads what the thread that works has said, but shows one thing after another.
    fn hear(&mut self, seconds: f32) {
        while let Some(told) = self.from.as_ref().and_then(|f| f.try_recv().ok()) { match told { Told::Step(n) => self.steps.push_back(n), Told::End(e) => self.end = Some(e) } }
        if self.phase != Phase::Work { return }
        self.shown += seconds;
        if self.shown < DWELL { return }
        if let Some(n) = self.steps.pop_front() {
            if n != self.step { (self.step, self.shown) = (n, 0.0) }
            let part = match n { Now::Quits => 0.12, Now::Copies => 0.52, Now::Adds => 0.8, Now::Tidies => 0.92, Now::Done => 1.0 };
            self.full.goal = if self.removes { 1.0 - part } else { part };
        } else if let Some(end) = self.end.take() {
            self.from = None;
            match end {
                Ok(()) => self.turn(Phase::Done),
                Err(why) => { self.why = why; self.turn(Phase::Failed) }
            }
        }
    }

    fn step(&mut self, seconds: f32) {
        self.time += seconds;
        self.since += seconds;
        self.hear(seconds);
        for s in self.face.iter_mut().chain([&mut self.round, &mut self.full, &mut self.press]) { s.step(seconds); }
        if self.phase == Phase::Done && self.since > 0.35 { self.badge.goal = 1.0 }
        self.badge.step(seconds);
        for d in [&mut self.frame, &mut self.card, &mut self.pill] { d.step(seconds); }
        self.flow.step(seconds);
        for (b, s) in &mut self.glow_of { s.goal = (self.hover == Some(*b)) as i32 as f32; s.step(seconds); }
    }

    fn draw(&mut self) -> Result<()> {
        let whole = rect(0.0, 0.0, W, H);
        let area = RECT { left: self.at.0, top: self.at.1, right: self.at.0 + (W * self.scale).round() as i32, bottom: self.at.1 + (H * self.scale).round() as i32 };
        if self.slow < 40 { self.gpu.flow(&mut self.glow, &self.canvas, area) }
        let (w, h) = (self.canvas.size.0, self.canvas.size.1);
        let mut layer = std::mem::replace(&mut self.layer.0, None).unwrap();
        let s = &*self;
        let done = s.gpu.paint(&mut layer, w, h, (0.0, 0.0), s.scale, &s.scene, |p| {
            let r = s.frame.rect();
            let round = (r.w.min(r.h) / 2.0).min(ROUND);
            p.inside(r, round, |p| {
                p.image(&s.canvas.bitmap, whole);
                p.fill(whole, 0.0, rgb(NIGHT, 0.16));
            });
            // How much of the window is there, for what lies on it.
            let open = ((r.w - 120.0) / (W - 240.0)).clamp(0.0, 1.0);
            p.rim(r, round, &[(0.0, white(0.55)), (0.35, white(0.12)), (0.7, white(0.10)), (1.0, white(0.38))], 1.4);
            p.fade = open * open;
            s.card(p);
            p.fade = open * open;
            s.corner(p);
            p.fade = 1.0;
            s.portrait(p);
        });
        self.layer.0 = Some(layer);
        done
    }

    fn card(&self, p: &mut Painter) {
        let accent = self.scene.accent;
        let r = self.card.rect();
        let body = Body { r, round: self.round.at.min(r.w.min(r.h) / 2.0), soft: 0.0, dark: 0.46 };
        let pill = self.pill.rect();
        let drips = self.phase == Phase::Work || self.was == Phase::Work && self.since < 0.22;
        if drips {
            let other = Body { r: pill, round: pill.h / 2.0, soft: 0.0, dark: 0.46 };
            let melt = self.pill.melt.at;
            p.melted(body, (melt > 0.5).then_some((other, melt)), NONE);
            p.melted(other, (melt > 0.5).then_some((body, melt)), NONE);
        } else { p.melted(body, None, NONE) }
        let whole = p.fade;
        if self.phase == Phase::Work || self.was == Phase::Work && self.since < 0.3 {
            let away = if self.phase == Phase::Work { eased(self.since / 0.3) } else { 1.0 - eased(self.since / 0.3) };
            let inner = r.inset(9.0);
            let round = (body.round - 9.0).max(0.0);
            p.fade = whole * away;
            p.fill(inner, round, white(0.05));
            p.shape(water(inner, (self.full.at * 1.04).clamp(0.0, 1.04), self.time + 1.7), Some((inner, round)), alpha(bright(accent), 0.35));
            p.shape(water(inner, self.full.at.clamp(0.0, 1.02), self.time), Some((inner, round)), alpha(accent, 0.72));
            if self.phase == Phase::Work {
                p.fade = whole * came(self.since, 3) * eased(self.shown / 0.22);
                p.text(self.step_name(), pill.x, pill.y + (pill.h - BODY.high()) / 2.0, pill.w, BODY, white(1.0), Side::Middle, 1);
            }
            p.fade = whole;
        }
        if self.phase == Phase::Work { return }
        let (title, say) = self.words();
        let ask = self.phase == Phase::Ask;
        let rises = |p: &mut Painter, i: usize, draw: &mut dyn FnMut(&mut Painter)| {
            let k = came(self.since, i);
            p.fade = whole * k;
            if k > 0.003 { p.shifted(0.0, 18.0 * (1.0 - k), |p| draw(p)) }
        };
        let (top, x, w) = if ask { (200.0, 240.0, 400.0) } else { (226.0, 225.0, 430.0) };
        rises(p, 0, &mut |p| { p.text(title, x, top, w, if ask && !self.removes && title == "Yugen" { Style(50.0, 800.0, -0.03, 1.1) } else { Style(36.0, 760.0, -0.025, 1.2) }, white(1.0), Side::Middle, 1); });
        rises(p, 1, &mut |p| { p.text(&say, x, top + if ask && title == "Yugen" { 62.0 } else { 54.0 }, w, BODY, white(0.86), Side::Middle, 3); });
        for (i, (area, b)) in self.buttons().into_iter().filter(|b| !matches!(b.1, Button::Close | Button::Less)).enumerate() {
            rises(p, 2 + i, &mut |p| self.button(p, area, b, i));
        }
        if ask && !self.removes {
            rises(p, 4, &mut |p| { p.text(if self.before.is_none() { "Only for you. No administrator is needed." } else { "Yugen quits for a moment and keeps your settings." }, x, if self.before.is_none() { 474.0 } else { 408.0 }, w, SMALL, white(0.7), Side::Middle, 1); });
        }
        p.fade = whole;
    }

    fn button(&self, p: &mut Painter, area: Rect, b: Button, i: usize) {
        let accent = self.scene.accent;
        let by = if self.held == Some(b) { self.press.at } else { 1.0 };
        let near = self.glow_of.iter().find(|g| g.0 == b).map_or(0.0, |g| g.1.at);
        let round = area.h / 2.0;
        p.zoomed(area, by, |p| {
            if b == Button::Switch {
                p.fill(area, round, WELL);
                let name = if self.removes { "Delete my settings, too" } else { "Shortcut on the desktop" };
                p.text(name, area.x + 22.0, area.y + (area.h - LABEL.high()) / 2.0, area.w - 90.0, LABEL, white(1.0), Side::Left, 1);
                let mut on = ui::Ui { p, zones: Vec::new(), hover: None, press: None, focus: None, accent };
                on.switch(area.right() - 62.0, area.y + 12.0, &self.flow);
            } else {
                let strong = b == Button::Main;
                p.glass(area, round, Behind::Frost, if strong { alpha(accent, STAIN) } else { NONE });
                let style = Style(19.0, 640.0, 0.0, 1.3);
                p.text(self.name_of(b), area.x, area.y + (area.h - style.high()) / 2.0, area.w, style, if strong { on(accent) } else { white(1.0) }, Side::Middle, 1);
            }
            if near > 0.01 { p.fill(area, round, white(0.10 * near)) }
            if self.keys && self.focus == i { p.frame(area.inset(-4.0), round + 4.0, white(0.9), 2.0) }
        });
    }

    fn corner(&self, p: &mut Painter) {
        for (area, b) in self.buttons().into_iter().filter(|b| matches!(b.1, Button::Close | Button::Less)) {
            let near = self.glow_of.iter().find(|g| g.0 == b).map_or(0.0, |g| g.1.at);
            let by = if self.held == Some(b) { self.press.at } else { 1.0 };
            p.zoomed(area, by, |p| {
                p.fill(area, 19.0, rgb(NIGHT, 0.34 + 0.22 * near));
                p.icon(if b == Button::Close { signs::CLOSE } else { signs::MINUS }, area.x + 9.0, area.y + 9.0, 20.0, white(0.9));
            });
        }
    }

    /// The icon goes along through every page.
    fn portrait(&self, p: &mut Painter) {
        let size = self.face[2].at.max(1.0);
        let (x, y) = (self.face[0].at, self.face[1].at + if MOVES.get() && !self.leaves { 2.6 * (self.time * 1.5).sin() } else { 0.0 });
        p.image(&self.icon, rect(x - size / 2.0, y - size / 2.0, size, size));
        let k = self.badge.at;
        if k > 0.01 && self.phase == Phase::Done && !self.leaves {
            let (bx, by) = (x + size * 0.40, y + size * 0.38);
            p.disc(bx, by, 19.0 * k, white(1.0));
            p.icon(signs::CHECK, bx - 13.0 * k, by - 13.0 * k, 26.0 * k, self.scene.accent);
        }
    }
}

fn stage(gpu: &Gpu, w: u32, h: u32) -> Result<(Canvas, Glow)> { Ok((gpu.canvas(w, h)?, gpu.glow(glow::of("afterglow:ribbon").unwrap_or(0), RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 })?)) }

/// Shows the window until it is closed. [removes] when Yugen should go.
pub fn run(removes: bool, trouble: Option<String>) -> Result<()> {
    unsafe {
        let _one = CreateMutexW(None, true, w!("Local\\YugenSetup"))?;
        if pretended().is_empty() && GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(there) = FindWindowW(w!("YugenSetup"), None) { let _ = (ShowWindow(there, SW_RESTORE), SetForegroundWindow(there)); }
            return Ok(());
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        crate::animations(true);
        let me = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(window), hInstance: me.into(), hCursor: LoadCursorW(None, IDC_ARROW)?, hIcon: LoadIconW(me, PCWSTR(1 as *const u16)).unwrap_or_default(), lpszClassName: w!("YugenSetup"), ..Default::default() });
        let all = screens();
        let screen = all.iter().find(|s| s.main).unwrap_or(&all[0]).clone();
        // A small screen gets a smaller window.
        let scale = screen.scale.min((screen.work.right - screen.work.left) as f32 / (W + 20.0)).min((screen.work.bottom - screen.work.top) as f32 / (H + 20.0));
        let (w, h) = ((W * scale).round() as i32, (H * scale).round() as i32);
        let at = ((screen.work.left + screen.work.right - w) / 2, (screen.work.top + screen.work.bottom - h) / 2);
        let window = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | if pretended().is_empty() { WS_EX_APPWINDOW } else { WS_EX_TOOLWINDOW }, w!("YugenSetup"), if removes { w!("Remove Yugen") } else { w!("Yugen Setup") }, WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX, at.0, at.1, w, h, None, None, me, None)?;

        let gpu = Gpu::new()?;
        let look = Look { glass: Glass::Liquid, haze: 0.0, ..Look::default() };
        // What frosted parts show stands still, which nobody can tell.
        let (pw, ph, pixels) = wall::load(wall::From::Bytes(crate::sets::WALLS[0].1), 640)?;
        let raw = wall::behind(RECT { left: 0, top: 0, right: pw as i32, bottom: ph as i32 }, &pixels, &look);
        let mut scene = Scene::new(&gpu, &raw, look)?;
        scene.accent = rgb(crate::store::PURPLE, 1.0);
        let (canvas, glow) = stage(&gpu, w as u32, h as u32)?;
        (scene.area, scene.clear) = (rect(0.0, 0.0, w as f32, h as f32), Some(canvas.view.clone()));
        let (iw, ih, icon) = wall::load(wall::From::Bytes(include_bytes!("../assets/yugen.png")), 512)?;
        let icon = gpu.bitmap(iw as u32, ih as u32, &icon)?;
        let (target, top) = root(&gpu, window)?;
        let layer = Layer::new(&gpu, &top)?;
        let mut s = Setup {
            window, target: Some(target), layer: Held(Some(layer)), scene, glow, canvas, icon, scale, at, removes, before: install::there(), phase: Phase::Ask, was: Phase::Ask, since: 0.0,
            frame: Drop::new(), card: Drop::new(), round: Spring::far(44.0, FOLLOW), pill: Drop::new(), face: [Spring::far(W / 2.0, FOLLOW), Spring::far(H / 2.0, FOLLOW), Spring::far(64.0, FOLLOW)],
            full: Spring::new(0.0, (1.0, 34.0)), badge: Spring::new(0.0, POP), chosen: false, flow: Flow::new(0.0), hover: None, glow_of: [Button::Main, Button::Other, Button::Switch, Button::Close, Button::Less].map(|b| (b, Spring::new(0.0, CALM))).into(),
            held: None, press: Spring::new(1.0, POP), keys: false, focus: 0, grab: None, from: None, steps: VecDeque::new(), step: Now::Quits, shown: 0.0, end: None, why: String::new(), leaves: false, slow: 0, time: 0.0, gpu,
        };
        s.frame.jump(rect(W / 2.0 - 32.0, H / 2.0 - 32.0, 64.0, 64.0));
        s.frame.go(rect(0.0, 0.0, W, H));
        s.card.jump(rect(W / 2.0 - 40.0, H / 2.0 - 40.0, 80.0, 80.0));
        match trouble { Some(why) => { s.why = why; s.turn(Phase::Failed) } None => s.turn(Phase::Ask) }
        s.draw()?;
        s.gpu.commit();
        let _ = ShowWindow(window, if pretended().is_empty() { SW_SHOW } else { SW_SHOWNOACTIVATE });
        crate::come(window);
        let mut last = Instant::now();
        loop {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() { let _ = TranslateMessage(&msg); DispatchMessageW(&msg); }
            while let Some(n) = NEWS.with_borrow_mut(|n| n.pop_front()) { s.event(n) }
            let passed = last.elapsed().as_secs_f32();
            last = Instant::now();
            s.step(passed.min(0.05));
            if s.leaves && s.frame.left() < 6.0 { break }
            if IsIconic(window).as_bool() { std::thread::sleep(std::time::Duration::from_millis(60)); continue }
            let began = Instant::now();
            s.draw()?;
            if s.slow < 40 { s.slow = if began.elapsed().as_millis() > 50 { s.slow + 1 } else { s.slow.saturating_sub(1) } }
            s.gpu.commit();
            s.gpu.wait();
        }
        let _ = ShowWindow(window, SW_HIDE);
        drop(s.target.take());
        if removes { install::forget_me() }
    }
    Ok(())
}

/// The layer, taken out while it is painted.
struct Held(Option<Layer>);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_stays_in_its_pane() {
        let r = rect(10.0, 10.0, 100.0, 100.0);
        for part in [0.0, 0.5, 1.0] { for s in water(r, part, 3.0) { if let Step::Line(x, y) = s { assert!((10.0..=110.0).contains(&x) && y <= 121.0, "{part} {x} {y}") } } }
    }
}
