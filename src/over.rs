//! The overview: every window flies out of its place onto the blurred wallpaper, as a live picture on glass. Typing finds one.
//! The windows themselves don't move. Theirs are pictures that Windows draws, which begin and end exactly where each one lies.

use crate::field::Field;
use crate::geo::{rect, Rect};
use crate::gpu::*;
use crate::motion::*;
use crate::say::Kind as Says;
use crate::tile::{beside, seen_of, Way};
use crate::{signs, tasks, App, Mouse, Who};
use std::time::{Duration, Instant};
use windows::core::Result;
use windows::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::DirectComposition::{IDCompositionTarget, IDCompositionVisual2};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, RGN_OR};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The line with the name above each picture.
const HEAD: f32 = 34.0;
const BAR: Rect = rect(0.0, 34.0, 460.0, 54.0);
const ROUND: f32 = 14.0;
const FLIES: Kind = (0.86, 190.0);
const LARGE_FIELD: Style = Style(20.0, 500.0, -0.01, 1.3);

struct Card {
    window: isize,
    name: String,
    app: String,
    thumb: isize,
    size: SIZE,
    /// The part of the picture that can be seen, and where the window lies, in pixels of the screen. Nothing while it is minimized.
    part: RECT,
    home: Option<Rect>,
    at: [Spring; 4],
    show: Spring,
    label: Layer,
    /// What the label looked like when it was drawn.
    drawn: Option<(u32, bool)>,
    /// What typing has left.
    fits: bool,
}

pub struct Over {
    window: HWND,
    shots: HWND,
    target: Option<IDCompositionTarget>,
    top: Option<IDCompositionVisual2>,
    back: Option<Layer>,
    front: Option<Layer>,
    pub open: bool,
    up: Spring,
    cards: Vec<Card>,
    chosen: isize,
    lit: [Spring; 4],
    glow: Spring,
    pub field: Field,
    pub blink: (bool, Instant),
    pub stale: bool,
    fresh: bool,
    area: Rect,
    scale: f32,
    mouse: (f32, f32),
}

impl Over {
    pub fn new(gpu: &Gpu, window: HWND, shots: HWND) -> Result<Over> {
        let mut o = Over {
            window, shots, target: None, top: None, back: None, front: None, open: false, up: Spring::new(0.0, (1.0, 190.0)), cards: Vec::new(), chosen: 0, lit: [Spring::far(0.0, FLIES); 4], glow: Spring::new(0.0, CALM),
            field: Field::default(), blink: (true, Instant::now()), stale: false, fresh: false, area: Rect::default(), scale: 1.0, mouse: (-1.0, -1.0),
        };
        // What is owned always lies above its owner. Without this the glass would cover the pictures as soon as it has the keyboard.
        unsafe { SetWindowLongPtrW(shots, GWLP_HWNDPARENT, window.0 as isize); }
        o.attach(gpu)?;
        Ok(o)
    }

    pub fn attach(&mut self, gpu: &Gpu) -> Result<()> {
        let (target, top) = root(gpu, self.window)?;
        (self.back, self.front) = (Some(Layer::new(gpu, &top)?), Some(Layer::new(gpu, &top)?));
        (self.target, self.top) = (Some(target), Some(top));
        Ok(())
    }

    pub fn drop_layers(&mut self) {
        self.vanish();
        (self.back, self.front, self.top, self.target) = (None, None, None, None);
    }

    /// Nothing of it stays in memory while it is closed.
    fn vanish(&mut self) {
        self.open = false;
        self.up.jump(0.0);
        for c in self.cards.drain(..) { if c.thumb != 0 { unsafe { let _ = DwmUnregisterThumbnail(c.thumb); } } if let Some(t) = &self.top { c.label.remove(t) } }
        for l in [&mut self.back, &mut self.front].into_iter().flatten() { l.clear() }
        unsafe { let _ = ShowWindow(self.shots, SW_HIDE); let _ = ShowWindow(self.window, SW_HIDE); }
    }

    fn awake(&mut self) { (self.blink, self.stale) = ((true, Instant::now() + Duration::from_millis(530)), true) }

    fn bar(&self) -> Rect { rect((self.area.w / self.scale - BAR.w) / 2.0, BAR.y, BAR.w, BAR.h) }

    fn card(&self, w: isize) -> Option<&Card> { self.cards.iter().find(|c| c.window == w) }

    /// Where each picture belongs, and the glass below the chosen one.
    fn lay(&mut self) {
        let (s, w, h) = (self.scale, self.area.w / self.scale, self.area.h / self.scale);
        let shapes: Vec<f32> = self.cards.iter().filter(|c| c.fits).map(Card::shape).collect();
        if !shapes.is_empty() {
            let top = BAR.bottom() + 20.0;
            let (spots, wide, high) = crate::switch::lay(&shapes, w * 0.94, h - top - 24.0, (h * 0.46).min(h - top - 24.0 - 90.0), HEAD);
            let (x, y) = (self.area.x / s + (w - wide) / 2.0, self.area.y / s + top + (h - top - 24.0 - high) / 2.0);
            for (c, spot) in self.cards.iter_mut().filter(|c| c.fits).zip(spots) {
                // As large as the picture is, in the middle of its spot.
                let by = (spot.w / c.shape()).min(spot.h);
                let (cw, ch) = (by * c.shape(), by);
                c.go(rect(x + spot.x + (spot.w - cw) / 2.0, y + spot.y + (spot.h - ch) / 2.0, cw, ch).times(s));
                c.show.goal = 1.0;
            }
        }
        for c in self.cards.iter_mut().filter(|c| !c.fits) { c.show.goal = 0.0 }
        if !self.card(self.chosen).is_some_and(|c| c.fits) { self.chosen = self.cards.iter().find(|c| c.fits).map_or(0, |c| c.window) }
        self.pour(false);
    }

    /// The glass flows to the chosen one. The side that leads hurries ahead.
    fn pour(&mut self, jump: bool) {
        self.stale = true;
        let s = self.scale;
        let Some(r) = self.card(self.chosen).map(|c| c.goal()) else { self.glow.goal = 0.0; return };
        let r = rect(r.x - 10.0 * s, r.y - (HEAD + 8.0) * s, r.w + 20.0 * s, r.h + (HEAD + 18.0) * s);
        let to = [r.x, r.y, r.right(), r.bottom()];
        let (right, down) = (to[0] > self.lit[0].at, to[1] > self.lit[1].at);
        for (i, ahead) in [!right, !down, right, down].into_iter().enumerate() {
            (self.lit[i].goal, self.lit[i].kind) = (to[i], if ahead { (0.8, 620.0) } else { (0.86, 260.0) });
            if jump || self.glow.at < 0.02 { self.lit[i].jump(to[i]) }
        }
        self.glow.goal = 1.0;
    }

    fn under(&self, x: f32, y: f32) -> Option<isize> {
        let s = self.scale;
        self.cards.iter().filter(|c| c.fits).find(|c| { let r = c.goal(); rect(r.x - 8.0 * s, r.y - HEAD * s, r.w + 16.0 * s, r.h + (HEAD + 8.0) * s).has(x, y) }).map(|c| c.window)
    }
}

impl Card {
    fn shape(&self) -> f32 { let (w, h) = ((self.part.right - self.part.left) as f32, (self.part.bottom - self.part.top) as f32); if w > 8.0 && h > 8.0 { (w / h).clamp(0.3, 4.0) } else { 1.6 } }
    fn goal(&self) -> Rect { let g = self.at.map(|s| s.goal); rect(g[0], g[1], g[2] - g[0], g[3] - g[1]) }
    fn now(&self) -> Rect { let g = self.at.map(|s| s.at); rect(g[0], g[1], g[2] - g[0], g[3] - g[1]) }
    fn go(&mut self, r: Rect) { for (s, to) in self.at.iter_mut().zip([r.x, r.y, r.right(), r.bottom()]) { s.goal = to } }
}

/// The windows it shows, the uppermost first.
fn windows() -> Vec<isize> {
    let here = |w: isize| crate::pretended().is_empty() || seen_of(w).is_some_and(|s| crate::pretended().iter().any(|p| s[0] >= p.area.left - 20 && s[2] <= p.area.right + 20));
    tasks::pile().into_iter().filter(|w| tasks::belongs(HWND(*w as *mut _)) && here(*w)).collect()
}

/// Lets Windows draw a picture of a window, and says how large that is, which part of it can be seen, and where that lies.
fn picture(on: HWND, w: isize, screen: Rect) -> (isize, SIZE, RECT, Option<Rect>) {
    let h = HWND(w as *mut _);
    let Ok(thumb) = (unsafe { DwmRegisterThumbnail(on, h) }) else { return (0, SIZE::default(), RECT::default(), None) };
    let size = unsafe { DwmQueryThumbnailSourceSize(thumb) }.unwrap_or_default();
    let all = RECT { left: 0, top: 0, right: size.cx, bottom: size.cy };
    let mut r = RECT::default();
    let small = unsafe { IsIconic(h).as_bool() || GetWindowRect(h, &mut r).is_err() };
    let Some(mut s) = seen_of(w).filter(|_| !small) else { return (thumb, size, all, None) };
    // A maximized one reaches a little over the edges of its screen.
    if unsafe { IsZoomed(h) }.as_bool() { if let Some(m) = tasks::whole_screen(h) { s = [s[0].max(m.left), s[1].max(m.top), s[2].min(m.right), s[3].min(m.bottom)] } }
    let home = rect(s[0] as f32, s[1] as f32, (s[2] - s[0]) as f32, (s[3] - s[1]) as f32);
    let part = if (size.cx - (r.right - r.left)).abs() < 3 { RECT { left: s[0] - r.left, top: s[1] - r.top, right: s[2] - r.left, bottom: s[3] - r.top } } else { all };
    (thumb, size, part, home.meets(&screen).then_some(home))
}

impl App {
    /// Win + Tab, and the button in the bar.
    pub fn toggle_over(&mut self) { if self.over.open { self.over_close(None) } else { self.over_open() } }

    fn over_open(&mut self) {
        self.close_peek();
        self.close_start();
        self.close_find();
        self.panel_away();
        let mut at = POINT::default();
        unsafe { let _ = GetCursorPos(&mut at); }
        let screen = self.screen_at(at.x, at.y).clone();
        let o = &mut self.over;
        o.vanish();
        let Some(top) = o.top.clone() else { return };
        let a = screen.area;
        (o.area, o.scale) = (rect(a.left as f32, a.top as f32, (a.right - a.left) as f32, (a.bottom - a.top) as f32), screen.scale);
        let front = tasks::in_front(0);
        // What lies further down is asked for first, so its picture lies further down too.
        let mut cards = Vec::new();
        for w in windows().into_iter().take(40).collect::<Vec<_>>().into_iter().rev() {
            let (thumb, size, part, home) = picture(o.shots, w, o.area);
            let Ok(label) = Layer::new(&self.gpu, &top) else { continue };
            cards.push(Card {
                window: w, name: tasks::title(HWND(w as *mut _)), app: crate::tile::program(w).trim_end_matches(".exe").into(), thumb, size, part, home,
                at: [Spring::far(0.0, FLIES); 4], show: Spring::new(0.0, CALM), label, drawn: None, fits: true,
            });
        }
        cards.reverse();
        (o.cards, o.field, o.mouse) = (cards, Field::default(), (-1.0, -1.0));
        o.chosen = o.cards.iter().find(|c| c.window == front).or(o.cards.first()).map_or(0, |c| c.window);
        (o.open, o.fresh, o.up.goal) = (true, true, 1.0);
        o.glow.jump(0.0);
        o.lay();
        for c in &mut o.cards {
            let to = c.goal();
            // One that can't be seen anywhere grows where it will lie.
            let from = c.home.unwrap_or(rect(to.x + to.w * 0.2, to.y + to.h * 0.2, to.w * 0.6, to.h * 0.6));
            for (s, v) in c.at.iter_mut().zip([from.x, from.y, from.right(), from.bottom()]) { s.at = v }
            if c.home.is_some() { c.show.jump(1.0) }
        }
        o.awake();
        unsafe {
            SetWindowRgn(o.shots, CreateRectRgn(0, 0, 0, 0), false);
            for (w, more) in [(o.window, SWP_NOACTIVATE), (o.shots, SWP_NOACTIVATE)] { let _ = SetWindowPos(w, HWND_TOPMOST, a.left, a.top, a.right - a.left, a.bottom - a.top, more | SWP_SHOWWINDOW); }
        }
        crate::come(self.over.window);
    }

    /// Everything flies back to where it lies. The chosen one comes to the front.
    pub fn over_close(&mut self, take: Option<isize>) {
        let o = &mut self.over;
        if !o.open { return }
        o.open = false;
        o.up.shut();
        o.glow.goal = 0.0;
        if let Some(w) = take {
            tasks::bring(w);
            // Its picture lies above the others on the way.
            let (shots, area) = (o.shots, o.area);
            if let Some(c) = o.cards.iter_mut().find(|c| c.window == w) {
                unsafe { let _ = DwmUnregisterThumbnail(c.thumb); }
                let small = c.home.is_none();
                (c.thumb, c.size, c.part, c.home) = picture(shots, w, area);
                // While Windows brings it back, where it will lie is all that is known.
                if small || c.home.is_none() { c.home = back_to(w).filter(|r| r.meets(&area)) }
            }
        }
        for c in &mut o.cards {
            match c.home {
                Some(h) if c.fits => c.go(h),
                _ => { let r = c.goal(); c.go(rect(r.x + r.w * 0.2, r.y + r.h * 0.2, r.w * 0.6, r.h * 0.6)); c.show.goal = 0.0 }
            }
        }
        if take.is_none() { if let Some(w) = o.cards.iter().find(|c| c.home.is_some()).map(|c| c.window).filter(|_| unsafe { GetForegroundWindow() } == o.window) { tasks::bring(w) } }
    }

    /// Another window came to the front.
    pub fn over_gone(&mut self) { if crate::pretended().is_empty() { self.over_close(None) } }

    fn over_find(&mut self) {
        let typed = self.over.field.text.trim().to_lowercase();
        for c in &mut self.over.cards { c.fits = typed.is_empty() || crate::find::fits(&c.name, &typed).is_some() || crate::find::fits(&c.app, &typed).is_some() }
        self.over.lay();
        self.over.awake();
    }

    fn over_shut(&mut self, w: isize) {
        tasks::close(w);
        for ms in [150, 500, 1200] {
            self.after(ms, crate::ui::act(move |a| {
                let o = &mut a.over;
                if !o.open || unsafe { IsWindow(HWND(w as *mut _)) }.as_bool() { return }
                let Some(i) = o.cards.iter().position(|c| c.window == w) else { return };
                let c = o.cards.remove(i);
                unsafe { let _ = DwmUnregisterThumbnail(c.thumb); }
                if let Some(t) = &o.top { c.label.remove(t) }
                o.lay();
            }));
        }
    }

    pub fn over_mouse(&mut self, kind: Mouse, x: f32, y: f32) {
        let o = &mut self.over;
        if !o.open { return }
        let moved = o.mouse.0 >= 0.0 && (x, y) != o.mouse;
        o.mouse = (x, y);
        let (sx, sy) = (x + o.area.x, y + o.area.y);
        let over = o.under(sx, sy);
        match kind {
            Mouse::Move => if let Some(w) = over.filter(|w| moved && *w != o.chosen) { o.chosen = w; o.pour(false) },
            Mouse::Up => match over {
                Some(w) => {
                    let (r, s) = (o.card(w).map(Card::goal).unwrap_or_default(), o.scale);
                    if sx > r.right() - 34.0 * s && sy < r.y { self.over_shut(w) } else { self.over_close(Some(w)) }
                }
                None => if !o.bar().has(x / o.scale, y / o.scale) { self.over_close(None) },
            },
            Mouse::Middle => if let Some(w) = over { self.over_shut(w) },
            _ => {}
        }
    }

    pub fn over_char(&mut self, c: char) {
        if !self.over.open || unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0 && unsafe { GetKeyState(VK_MENU.0 as i32) } >= 0 { return }
        if c == ' ' && self.over.field.text.is_empty() { return }
        let before = self.over.field.text.clone();
        self.over.field.put(&c.to_string());
        if self.over.field.text != before { self.over_find() }
    }

    pub fn over_key(&mut self, key: VIRTUAL_KEY) {
        let o = &mut self.over;
        if !o.open { return }
        let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
        let (ctrl, shift) = (down(VK_CONTROL), down(VK_SHIFT));
        let typed = !o.field.text.is_empty();
        let way = match key { VK_LEFT => Some(Way::Left), VK_RIGHT => Some(Way::Right), VK_UP => Some(Way::Up), VK_DOWN => Some(Way::Down), _ => None };
        match key {
            VK_ESCAPE => if typed { o.field = Field::default(); self.over_find() } else { self.over_close(None) },
            VK_RETURN => if o.chosen != 0 { let w = o.chosen; self.over_close(Some(w)) },
            VK_TAB => {
                let all: Vec<isize> = o.cards.iter().filter(|c| c.fits).map(|c| c.window).collect();
                let Some(at) = all.iter().position(|w| *w == o.chosen) else { return };
                o.chosen = all[(at + if shift { all.len() - 1 } else { 1 }) % all.len()];
                o.pour(false);
            }
            _ if way.is_some() => {
                let all: Vec<(isize, Rect)> = o.cards.iter().filter(|c| c.fits && c.window != o.chosen).map(|c| (c.window, c.goal())).collect();
                let from = o.card(o.chosen).map(Card::goal).unwrap_or_default();
                if let Some(w) = way.and_then(|way| beside(&all, from, way)) { o.chosen = w; o.pour(false) }
            }
            _ => {
                let (window, before) = (o.window, o.field.text.clone());
                if o.field.key(key, ctrl, shift, window) { if o.field.text != before { self.over_find() } else { o.awake() } }
            }
        }
    }

    pub fn over_frame(&mut self, seconds: f32) -> bool {
        let App { over: o, gpu, scene, bar, .. } = self;
        if !o.open && o.up.at == 0.0 && o.up.goal == 0.0 { return false }
        let mut moving = o.up.step(seconds) | o.glow.step(seconds);
        let (mut flies, mut flows) = (false, false);
        for c in &mut o.cards { for s in &mut c.at { flies |= s.step(seconds) } flies |= c.show.step(seconds) }
        for l in &mut o.lit { flows |= l.step(seconds) }
        moving |= flies | flows;
        let near = o.cards.iter().all(|c| c.at.iter().all(|s| (s.at - s.goal).abs() < 1.5));
        if !o.open && (o.up.at < 0.02 && near || o.cards.is_empty() && o.up.at < 0.05) {
            o.vanish();
            gpu.rest();
            return false;
        }
        let (s, w, h) = (o.scale, o.area.w / o.scale, o.area.h / o.scale);
        let up = o.up.at.clamp(0.0, 1.0);
        if std::mem::take(&mut o.fresh) {
            if let Some(back) = &mut o.back {
                // The edge of the glass lies outside the screen.
                let _ = gpu.paint(back, o.area.w as u32, o.area.h as u32, (o.area.x, o.area.y), s, scene, |p| {
                    p.glass(rect(-80.0, -80.0, w + 160.0, h + 160.0), 0.0, Behind::Frost, NONE);
                    p.fill(rect(0.0, 0.0, w, h), 0.0, rgb(SCRIM, 0.34));
                });
            }
        }
        let bar_at = o.bar();
        if o.stale || flows || o.glow.moving() {
            o.stale = false;
            let (lit, glow, area) = (o.lit.map(|l| l.at), o.glow.at.clamp(0.0, 1.0), o.area);
            let (empty, none) = (o.cards.is_empty(), !o.cards.iter().any(|c| c.fits));
            if let Some(front) = &mut o.front {
                let _ = gpu.paint(front, area.w as u32, area.h as u32, (area.x, area.y), s, scene, |p| {
                    if glow > 0.02 {
                        let r = rect((lit[0] - area.x) / s, (lit[1] - area.y) / s, (lit[2] - lit[0]) / s, (lit[3] - lit[1]) / s);
                        p.glass(r, 22.0, Behind::Frost, white(0.2 * glow));
                    }
                    p.glass(bar_at, bar_at.h / 2.0, Behind::Frost, white(0.06));
                    p.icon(signs::SEARCH, bar_at.x + 20.0, bar_at.y + 16.0, 22.0, white(0.9));
                    crate::panel::words_in(p, rect(bar_at.x + 36.0, bar_at.y, bar_at.w - 50.0, bar_at.h), &o.field, "Type to find a window", true, o.blink.0, scene.accent, LARGE_FIELD, 18.0);
                    if none { p.text(if empty { "No window is open" } else { "No window fits" }, 0.0, h / 2.0 - 12.0, w, BODY, SOFT, Side::Middle, 1); }
                });
            }
        }
        if let (Some(back), Some(front)) = (&o.back, &o.front) { back.fade(gpu, up); front.fade(gpu, (up * 1.5 - 0.5).clamp(0.0, 1.0)) }
        let chosen = o.chosen;
        let mut places = Vec::new();
        for c in &mut o.cards {
            let (now, goal) = (c.now(), c.goal());
            let wide = (goal.w / s).max(40.0);
            let mine = c.window == chosen;
            // Its name is drawn once for the place it flies to, and goes along.
            if o.open && c.drawn != Some((wide as u32, mine)) {
                c.drawn = Some((wide as u32, mine));
                let icon = bar.icon_of(c.window);
                let name = c.name.clone();
                let _ = gpu.paint(&mut c.label, (wide * s).ceil() as u32, (HEAD * s).ceil() as u32, (goal.x, goal.y - HEAD * s), s, scene, |p| {
                    match icon { Some(i) => p.glyph(i, rect(2.0, 2.0, 22.0, 22.0)), None => p.icon(signs::WIDGET, 2.0, 2.0, 22.0, SOFT) }
                    p.text(&name, 32.0, 13.0 - LABEL.high() / 2.0, wide - 64.0, LABEL, if mine { white(1.0) } else { SOFT }, Side::Left, 1);
                    p.icon(signs::CLOSE, wide - 23.0, 3.0, 20.0, white(if mine { 0.95 } else { 0.5 }));
                });
            }
            c.label.put((now.x - o.area.x).round(), (now.y - o.area.y - HEAD * s).round());
            c.label.fade(gpu, ((up * 1.6 - 0.6) * c.show.at).clamp(0.0, 1.0));
            places.push((c.thumb, rect(now.x - o.area.x, now.y - o.area.y, now.w, now.h), c.part, c.show.at.clamp(0.0, 1.0)));
        }
        if !moving && o.open && crate::say::on() {
            let mut all = vec![(Says::Edit, "Type to find a window".to_string(), rect(o.area.x + bar_at.x * s, o.area.y + bar_at.y * s, bar_at.w * s, bar_at.h * s))];
            for c in o.cards.iter().filter(|c| c.fits) {
                let r = c.goal();
                all.push((Says::Button, c.name.clone(), rect(r.x, r.y - HEAD * s, r.w, r.h + HEAD * s)));
                all.push((Says::Button, format!("Close {}", c.name), rect(r.right() - 26.0 * s, r.y - HEAD * s, 26.0 * s, 26.0 * s)));
            }
            crate::say::put(Who::Over, 0, all);
        }
        if moving {
            unsafe {
                let all = CreateRectRgn(0, 0, 0, 0);
                for (thumb, r, part, show) in &places {
                    if *thumb == 0 { continue }
                    let to = RECT { left: r.x.round() as i32, top: r.y.round() as i32, right: r.right().round() as i32, bottom: r.bottom().round() as i32 };
                    let look = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_VISIBLE | DWM_TNP_OPACITY, rcDestination: to, rcSource: *part, opacity: (show * 255.0) as u8, fVisible: (*show > 0.01).into(), ..Default::default() };
                    let _ = DwmUpdateThumbnailProperties(*thumb, &look);
                    if *show <= 0.5 { continue }
                    let round = (2.0 * ROUND * s * up) as i32;
                    let one = CreateRoundRectRgn(to.left, to.top, to.right + 1, to.bottom + 1, round, round);
                    CombineRgn(all, all, one, RGN_OR);
                    let _ = DeleteObject(one);
                }
                SetWindowRgn(o.shots, all, false);
            }
        }
        moving
    }
}

/// Where a minimized window comes back to.
fn back_to(w: isize) -> Option<Rect> {
    let h = HWND(w as *mut _);
    let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    unsafe { GetWindowPlacement(h, &mut p).ok()?; }
    let (r, whole) = (p.rcNormalPosition, p.flags.contains(WPF_RESTORETOMAXIMIZED) || p.showCmd == SW_SHOWMAXIMIZED.0 as u32);
    let m = if whole { tasks::work_of(h)? } else { r };
    Some(rect(m.left as f32, m.top as f32, (m.right - m.left) as f32, (m.bottom - m.top) as f32))
}
