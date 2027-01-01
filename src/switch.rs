//! Alt + Tab: every open window as a live picture on one pane of glass. A drop of glass flows to the one that is chosen.

use crate::behind::seen;
use crate::drop::{Drop, Stage};
use crate::geo::{rect, Rect};
use crate::gpu::*;
use crate::motion::*;
use crate::ui::{act, hit, Ui, Zone};
use crate::{hotkeys, signs, tasks, App, Mouse, Who};
use windows::core::Result;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::DirectComposition::IDCompositionTarget;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, RGN_OR};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MENU};
use windows::Win32::UI::WindowsAndMessaging::*;

/// The height of a picture at most, the line with its name above it, and the room around all of it.
const HIGH: f32 = 150.0;
const HEAD: f32 = 30.0;
const GAP: f32 = 22.0;
const PAD: f32 = 26.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Turn {
    Next,
    Last,
    /// To the row above or below.
    Row(i32),
    /// The keys were let go.
    Take,
    Leave,
}

pub struct Switch {
    window: HWND,
    shots: HWND,
    target: Option<IDCompositionTarget>,
    glass: Option<Layer>,
    layer: Option<Layer>,
    /// The windows that were used last, the newest first.
    recent: Vec<isize>,
    open: bool,
    wins: Vec<isize>,
    at: usize,
    /// Where each picture goes, in dp.
    spots: Vec<Rect>,
    thumbs: Vec<(isize, RECT)>,
    shown: bool,
    /// The drop on the chosen one.
    lit: [Spring; 4],
    drop: Drop,
    up: Spring,
    show: Spring,
    stage: Stage,
    area: Rect,
    scale: f32,
    zones: Vec<Zone>,
    hover: Option<usize>,
    turn: u32,
    pub stale: bool,
}

/// Lays pictures of these shapes in rows that are no wider than [wide], as high as [tall] allows and with all of them in [high]. Above each one [head] stays free. Gives back the size of it all.
pub fn lay(shapes: &[f32], wide: f32, high: f32, mut tall: f32, head: f32) -> (Vec<Rect>, f32, f32) {
    loop {
        let widths: Vec<f32> = shapes.iter().map(|s| (s * tall).clamp(tall * 0.62, tall * 2.0)).collect();
        let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
        let mut full = 0.0;
        for (i, w) in widths.iter().enumerate() {
            if full + w > wide - 2.0 * PAD && !rows.last().unwrap().is_empty() { rows.push(Vec::new()); full = 0.0 }
            rows.last_mut().unwrap().push(i);
            full += w + GAP;
        }
        let long = |row: &Vec<usize>| row.iter().map(|i| widths[*i] + GAP).sum::<f32>() - GAP;
        let whole = rows.iter().map(long).fold(0.0, f32::max);
        let step = head + tall + GAP;
        let deep = rows.len() as f32 * step - GAP + 2.0 * PAD;
        if deep > high && tall > 54.0 { tall *= 0.9; continue }
        let mut spots = vec![Rect::default(); shapes.len()];
        for (n, row) in rows.iter().enumerate() {
            let mut x = PAD + (whole - long(row)) / 2.0;
            for i in row { spots[*i] = rect(x, PAD + n as f32 * step + head, widths[*i], tall); x += widths[*i] + GAP }
        }
        return (spots, whole + 2.0 * PAD, deep);
    }
}

/// The picture above or below: the one whose middle is nearest.
fn beside(spots: &[Rect], at: usize, by: i32) -> usize {
    let Some(here) = spots.get(at) else { return 0 };
    let mut rows: Vec<f32> = spots.iter().map(|s| s.y).collect();
    rows.dedup();
    let row = rows.iter().position(|y| *y == here.y).unwrap_or(0) as i32;
    let to = rows[(row + by).rem_euclid(rows.len() as i32) as usize];
    let far = |r: &Rect| (r.middle().0 - here.middle().0).abs();
    (0..spots.len()).filter(|i| spots[*i].y == to).min_by(|a, b| far(&spots[*a]).total_cmp(&far(&spots[*b]))).unwrap_or(at)
}

impl Switch {
    pub fn new(gpu: &Gpu, window: HWND, shots: HWND) -> Result<Switch> {
        let mut s = Switch {
            window, shots, target: None, glass: None, layer: None, recent: Vec::new(), open: false, wins: Vec::new(), at: 0, spots: Vec::new(), thumbs: Vec::new(), shown: false,
            lit: [Spring::far(0.0, (0.78, 420.0)); 4], drop: Drop::new(), up: Spring::new(0.0, (0.84, 520.0)), show: Spring::new(0.0, CALM), stage: Stage::default(), area: Rect::default(), scale: 1.0, zones: Vec::new(), hover: None, turn: 0, stale: false,
        };
        s.attach(gpu)?;
        Ok(s)
    }

    pub fn attach(&mut self, gpu: &Gpu) -> Result<()> {
        let (target, top) = root(gpu, self.window)?;
        (self.glass, self.layer, self.target) = (Some(Layer::new(gpu, &top)?), Some(Layer::new(gpu, &top)?), Some(target));
        self.stale = true;
        Ok(())
    }

    pub fn drop_layers(&mut self) { (self.glass, self.layer, self.target) = (None, None, None) }

    pub fn place(&self) -> Option<Rect> { (self.up.at > 0.0 || self.up.goal > 0.0).then_some(self.area) }
    pub fn windows(&self) -> [HWND; 2] { [self.window, self.shots] }

    /// Another window is in use now.
    pub fn used(&mut self, window: isize) {
        self.recent.retain(|w| *w != window);
        self.recent.insert(0, window);
        self.recent.truncate(60);
    }

    fn drop_thumbs(&mut self) {
        self.shown = false;
        unsafe { let _ = ShowWindow(self.shots, SW_HIDE); }
        for t in self.thumbs.drain(..) { unsafe { let _ = DwmUnregisterThumbnail(t.0); } }
    }

    fn go(&mut self, to: usize) {
        self.at = to;
        let Some(s) = self.spots.get(to) else { return };
        let r = rect(s.x - 9.0, s.y - HEAD - 5.0, s.w + 18.0, s.h + HEAD + 14.0);
        // The side that leads hurries ahead, so the drop gets longer on its way.
        let (right, down) = (r.x > self.lit[0].at, r.y > self.lit[1].at);
        let (fast, slow) = ((0.8, 620.0), (0.86, 260.0));
        for (i, (to, ahead)) in [(r.x, !right), (r.y, !down), (r.right(), right), (r.bottom(), down)].into_iter().enumerate() { self.lit[i].kind = if ahead { fast } else { slow }; self.lit[i].goal = to }
        self.stale = true;
    }
}

impl App {
    pub fn switch(&mut self, what: Turn) {
        if !self.switch.open {
            if !matches!(what, Turn::Next | Turn::Last) { return }
            self.switch_open();
        }
        let s = &mut self.switch;
        let n = s.wins.len();
        if n == 0 { s.open = false; return hotkeys::switched() }
        match what {
            Turn::Next => s.go((s.at + 1) % n),
            Turn::Last => s.go((s.at + n - 1) % n),
            Turn::Row(by) => s.go(beside(&s.spots, s.at, by)),
            Turn::Take => self.switch_take(),
            Turn::Leave => self.switch_close(),
        }
    }

    fn switch_open(&mut self) {
        self.close_peek();
        let mut at = POINT::default();
        unsafe { let _ = GetCursorPos(&mut at); }
        let (work, all, scale) = { let s = self.screen_at(at.x, at.y); (s.work, s.area, s.scale) };
        let mut wins: Vec<isize> = self.bar.all();
        let s = &mut self.switch;
        s.recent.retain(|w| wins.contains(w));
        // Those that were not used yet keep the order in which they lie on the screen.
        let order = tasks::pile();
        wins.sort_by_key(|w| (s.recent.iter().position(|r| r == w).unwrap_or(usize::MAX), order.iter().position(|o| o == w).unwrap_or(usize::MAX)));
        s.open = true;
        s.turn += 1;
        s.scale = scale;
        s.drop_thumbs();
        let mut shapes = Vec::new();
        for w in &wins {
            let mut shape = 1.6;
            if let Ok(thumb) = unsafe { DwmRegisterThumbnail(s.shots, HWND(*w as *mut _)) } {
                let size = unsafe { DwmQueryThumbnailSourceSize(thumb) }.unwrap_or_default();
                if size.cx > 8 && size.cy > 8 { shape = size.cx as f32 / size.cy as f32 }
                s.thumbs.push((thumb, RECT { left: size.cx, top: size.cy, ..Default::default() }));
            } else { s.thumbs.push((0, RECT::default())) }
            shapes.push(shape);
        }
        let (ww, wh) = ((work.right - work.left) as f32, (work.bottom - work.top) as f32);
        let (spots, w, h) = lay(&shapes, ww / scale * 0.88, wh / scale * 0.86, HIGH, HEAD);
        let (w, h) = ((w * scale).round(), (h * scale).round());
        s.area = rect((work.left as f32 + (ww - w) / 2.0).round(), (work.top as f32 + (wh - h) / 2.0).round(), w, h);
        // The one in front stands first, so the next one is where Alt + Tab leads. From the desktop it leads to the first.
        // A window that asks something belongs to the one it came from.
        let front = unsafe { GetAncestor(GetForegroundWindow(), GA_ROOTOWNER) }.0 as isize;
        s.at = if !crate::pretended().is_empty() || wins.first() == Some(&front) { 0 } else { wins.len().max(1) - 1 };
        for ((thumb, place), spot) in s.thumbs.iter_mut().zip(&spots) {
            if *thumb == 0 { continue }
            let by = (spot.w / place.left.max(1) as f32).min(spot.h / place.top.max(1) as f32);
            let (tw, th) = (place.left as f32 * by, place.top as f32 * by);
            let (x, y) = (spot.x + (spot.w - tw) / 2.0, spot.y + (spot.h - th) / 2.0);
            *place = RECT { left: (x * scale) as i32, top: (y * scale) as i32, right: ((x + tw) * scale) as i32, bottom: ((y + th) * scale) as i32 };
        }
        (s.wins, s.spots, s.hover) = (wins, spots, None);
        s.go(s.at);
        for l in &mut s.lit { let to = l.goal; l.jump(to) }
        s.stage.set(rect(all.left as f32, all.top as f32 + 1.0, (all.right - all.left) as f32, (all.bottom - all.top) as f32 - 1.0));
        // Whoever only taps the keys sees nothing of it.
        let turn = s.turn;
        self.after(90, act(move |a| if a.switch.open && a.switch.turn == turn { a.switch_show() }));
    }

    fn switch_show(&mut self) {
        // Let go in the meantime: nothing has to be shown any more.
        if crate::pretended().is_empty() && unsafe { GetAsyncKeyState(VK_MENU.0 as i32) } >= 0 { hotkeys::switched(); return self.switch_take() }
        let s = &mut self.switch;
        let (x, y) = s.area.middle();
        s.drop.jump(rect(x - 60.0 * s.scale, y - 22.0 * s.scale, 120.0 * s.scale, 44.0 * s.scale));
        s.drop.go(s.area);
        s.stage.cut(s.window, s.area);
        (s.up.goal, s.show.goal, s.stale) = (1.0, 1.0, true);
        s.show.jump(0.0);
        s.show.goal = 1.0;
        let whole = s.stage.screen;
        unsafe {
            let _ = SetWindowPos(s.window, HWND_TOPMOST, whole.x as i32, whole.y as i32, whole.w as i32, whole.h as i32, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            let all = CreateRectRgn(0, 0, 0, 0);
            let round = (20.0 * s.scale) as i32;
            for (_, r) in s.thumbs.iter().filter(|t| t.0 != 0) {
                let one = CreateRoundRectRgn(r.left, r.top, r.right + 1, r.bottom + 1, round, round);
                CombineRgn(all, all, one, RGN_OR);
                let _ = DeleteObject(one);
            }
            SetWindowRgn(s.shots, all, false);
        }
        let turn = self.switch.turn;
        self.switch_mind(turn);
    }

    /// The keys can be let go where nobody hears it, such as in a window that asks for a password.
    fn switch_mind(&mut self, turn: u32) {
        if !self.switch.open || self.switch.turn != turn || !crate::pretended().is_empty() { return }
        if unsafe { GetAsyncKeyState(VK_MENU.0 as i32) } >= 0 { hotkeys::switched(); return self.switch_take() }
        self.after(150, act(move |a| a.switch_mind(turn)));
    }

    fn switch_take(&mut self) {
        let to = self.switch.wins.get(self.switch.at).copied();
        self.switch_close();
        if let Some(w) = to { tasks::bring(w) }
    }

    /// Whoever calls this without a key having ended it tells the keys first, with [hotkeys::switched]. After a key it would
    /// end the next Alt + Tab, which may have begun already.
    fn switch_close(&mut self) {
        let s = &mut self.switch;
        s.open = false;
        s.turn += 1;
        s.drop_thumbs();
        if s.up.at == 0.0 && s.up.goal == 0.0 { return }
        // It runs into the one that was chosen.
        let k = s.scale;
        if let Some(r) = s.spots.get(s.at) { s.drop.go(rect(s.area.x + r.x * k, s.area.y + r.y * k, r.w * k, r.h * k)) }
        s.up.shut();
        s.show.goal = 0.0;
    }

    pub fn switch_mouse(&mut self, who: Who, kind: Mouse, x: f32, y: f32) {
        let s = &mut self.switch;
        if !s.open { return }
        let (x, y) = if who == Who::Switch { (x + s.stage.screen.x - s.area.x, y + s.stage.screen.y - s.area.y) } else { (x, y) };
        let over = if kind == Mouse::Leave { None } else { hit(&s.zones, x / s.scale, y / s.scale) };
        match kind {
            Mouse::Up => if let Some(z) = over { let go = s.zones[z].act.clone(); go(self) },
            _ => if s.hover != over { s.hover = over; s.stale = true },
        }
    }

    /// A window was closed from here.
    fn switch_shut(&mut self, window: isize) {
        tasks::close(window);
        self.after(250, act(|a| { hotkeys::switched(); a.switch_close(); }));
    }

    pub fn switch_frame(&mut self, seconds: f32) -> bool {
        let App { switch: s, bar, gpu, scene, behind, st, .. } = self;
        if s.up.at == 0.0 && s.up.goal == 0.0 { return false }
        let scene = seen(behind, scene, Who::Switch);
        let running = s.drop.step(seconds);
        let mut moving = s.up.step(seconds) | s.show.step(seconds) | running;
        let mut flows = false;
        for l in &mut s.lit { flows |= l.step(seconds) }
        moving |= flows;
        if s.up.goal == 0.0 && s.up.at < 0.05 {
            s.up.jump(0.0);
            s.zones.clear();
            s.stage.cut(s.window, Rect::default());
            unsafe { let _ = ShowWindow(s.window, SW_HIDE); }
            return false;
        }
        let k = s.scale;
        let (r, up) = (s.drop.rect(), s.up.at.clamp(0.0, 1.0));
        let body = Body { r, round: (st.look.round * 58.0 * k).min(r.w.min(r.h) / 2.0), soft: if st.clear() { 0.0 } else { up }, dark: 0.3 * up };
        if moving || s.stale || s.stage.stale { if let Some(l) = &mut s.glass { s.stage.draw(gpu, scene, l, k, &s.drop, s.area, body, None, None); l.fade(gpu, up) } }
        s.stage.cut(s.window, if running { s.stage.span } else { s.area });
        let Some(layer) = &mut s.layer else { return false };
        if s.stale || flows {
            s.stale = false;
            let (hover, accent) = (s.hover, scene.accent);
            let mut zones = Vec::new();
            let _ = gpu.paint(layer, s.area.w as u32, s.area.h as u32, (s.area.x, s.area.y), k, scene, |q| {
                let lit = rect(s.lit[0].at, s.lit[1].at, s.lit[2].at - s.lit[0].at, s.lit[3].at - s.lit[1].at);
                q.glass(lit, 20.0, Behind::Frost, white(0.24));
                let mut ui = Ui { p: q, zones: Vec::new(), hover, press: None, focus: None, accent };
                for (n, (w, spot)) in s.wins.iter().zip(&s.spots).enumerate() {
                    let w = *w;
                    let win = bar.window_of(w);
                    let icon = bar.icon_of(w);
                    let card = rect(spot.x - 9.0, spot.y - HEAD - 5.0, spot.w + 18.0, spot.h + HEAD + 14.0);
                    let head = rect(spot.x, spot.y - HEAD, spot.w, HEAD - 6.0);
                    let mine = n == s.at;
                    ui.button(card, 20.0, act(move |a| { a.switch.at = n; hotkeys::switched(); a.switch_take() }), |p| {
                        match icon { Some(i) => p.glyph(i, rect(head.x, head.y + 2.0, 20.0, 20.0)), None => p.icon(signs::WIDGET, head.x, head.y + 2.0, 20.0, SOFT) }
                        p.text(win.unwrap_or(""), head.x + 27.0, head.y + 12.0 - LABEL.high() / 2.0, head.w - 54.0, LABEL, if mine { white(1.0) } else { SOFT }, Side::Left, 1);
                        // Seen where a window has no picture to give.
                        p.fill(*spot, 10.0, white(0.07));
                        let big = spot.h * 0.36;
                        if let Some(i) = icon { p.glyph(i, rect(spot.middle().0 - big / 2.0, spot.middle().1 - big / 2.0, big, big)) }
                    });
                    ui.p.names(rect(head.right() - 24.0, head.y - 1.0, 26.0, 26.0), crate::say::Kind::Button, &format!("Close {}", win.unwrap_or("")), None);
                    ui.bare(rect(head.right() - 24.0, head.y - 1.0, 26.0, 26.0), signs::CLOSE, act(move |a| a.switch_shut(w)));
                }
                zones = ui.zones;
            });
            crate::say::tell(Who::Switch, 0, (s.area.x, s.area.y), k, || crate::say::Spot::of(&zones));
            s.zones = zones;
        }
        let room = (1.0 - s.drop.left() / (110.0 * k)).clamp(0.0, 1.0);
        let seen = (if s.up.goal > 0.0 { s.show.at * 1.6 - 0.3 } else { s.show.at * 1.4 - 0.5 }).clamp(0.0, 1.0) * room;
        layer.fade(gpu, seen);
        s.drop.carry(layer, s.area, s.stage.screen, running);
        if s.open && moving && s.drop.left() < 14.0 * k {
            for (thumb, place) in s.thumbs.iter().filter(|t| t.0 != 0) {
                let look = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY, rcDestination: *place, opacity: (seen * 255.0) as u8, fVisible: true.into(), ..Default::default() };
                unsafe { let _ = DwmUpdateThumbnailProperties(*thumb, &look); }
            }
            if !s.shown {
                s.shown = true;
                unsafe { let _ = SetWindowPos(s.shots, HWND_TOPMOST, s.area.x as i32, s.area.y as i32, s.area.w as i32, s.area.h as i32, SWP_NOACTIVATE | SWP_SHOWWINDOW); }
            }
        }
        moving
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_never_lie_on_each_other_or_outside() {
        for n in [1, 3, 9, 30] {
            let shapes: Vec<f32> = (0..n).map(|i| [1.78, 0.5, 1.3, 4.0][i % 4]).collect();
            let (spots, w, h) = lay(&shapes, 1600.0, 800.0, HIGH, HEAD);
            assert!(w <= 1601.0 && h <= 801.0, "{n}: {w} {h}");
            for (i, a) in spots.iter().enumerate() {
                assert!(a.x >= PAD - 0.1 && a.right() <= w - PAD + 0.1 && a.bottom() <= h - PAD + 0.1);
                for b in &spots[i + 1..] { assert!(a.right() + GAP <= b.x + 0.1 || b.right() + GAP <= a.x + 0.1 || a.bottom() + HEAD <= b.y + 0.1) }
            }
        }
    }

    #[test]
    fn up_and_down_lead_to_the_nearest() {
        let spots = [rect(0.0, 0.0, 10.0, 5.0), rect(20.0, 0.0, 10.0, 5.0), rect(12.0, 20.0, 10.0, 5.0)];
        assert_eq!((beside(&spots, 0, 1), beside(&spots, 2, 1), beside(&spots, 1, -1), beside(&spots, 9, 1)), (2, 1, 2, 0));
    }
}
