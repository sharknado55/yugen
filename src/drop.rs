//! A drop of glass that flows from one place to another: what leads hurries ahead, what trails follows.

use crate::geo::{rect, Rect};
use crate::gpu::{Body, Gpu, Layer, Wash, NONE};
use crate::motion::*;
use crate::store::Edge;
use crate::wall::Scene;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{CreateRectRgn, SetWindowRgn};

/// How far glass reaches for other glass while it flows, in dp.
const REACH: f32 = 36.0;

#[derive(Clone, Copy)]
pub struct Drop {
    l: Spring,
    t: Spring,
    r: Spring,
    b: Spring,
    /// How strongly it melts into the glass beside it, in dp. None of it is left once it rests.
    pub melt: Spring,
    pub goal: Rect,
}

impl Drop {
    pub fn new() -> Drop {
        let s = Spring::far(0.0, FOLLOW);
        Drop { l: s, t: s, r: s, b: s, melt: Spring::far(0.0, SWIFT), goal: Rect::default() }
    }

    /// Lies here at once, still one with the glass around it.
    pub fn jump(&mut self, to: Rect) {
        self.goal = to;
        self.l.jump(to.x);
        self.t.jump(to.y);
        self.r.jump(to.right());
        self.b.jump(to.bottom());
        self.melt.jump(REACH);
    }

    pub fn go(&mut self, to: Rect) {
        if to == self.goal { return }
        let now = self.rect();
        let kinds = |from: (f32, f32), to: (f32, f32)| {
            if to.0 <= from.0 && to.1 >= from.1 && (from.0 - to.0).min(to.1 - from.1) > 0.25 * (from.0 - to.0).max(to.1 - from.1) { return ((0.76, 420.0), (0.76, 420.0)) }
            if to.0 + to.1 > from.0 + from.1 { ((0.86, 250.0), (0.74, 640.0)) } else { ((0.74, 640.0), (0.86, 250.0)) }
        };
        (self.l.kind, self.r.kind) = kinds((now.x, now.right()), (to.x, to.right()));
        (self.t.kind, self.b.kind) = kinds((now.y, now.bottom()), (to.y, to.bottom()));
        (self.l.goal, self.t.goal, self.r.goal, self.b.goal) = (to.x, to.y, to.right(), to.bottom());
        (self.melt.goal, self.goal) = (REACH, to);
    }

    pub fn rect(&self) -> Rect { rect(self.l.at, self.t.at, (self.r.at - self.l.at).max(6.0), (self.b.at - self.t.at).max(6.0)) }

    /// What is written on [area] rides along with the glass, and only shows where there is glass.
    pub fn carry(&self, layer: &Layer, area: Rect, screen: Rect, running: bool) {
        let (a, r) = (area.middle(), self.rect());
        let (x, y) = (area.x + (r.middle().0 - a.0) * 0.4, area.y + (r.middle().1 - a.1) * 0.4);
        layer.put(x - screen.x, y - screen.y);
        layer.clip(running.then(|| r.moved(-x, -y)));
    }

    /// How far any edge still has to go, in pixels.
    pub fn left(&self) -> f32 { [self.l, self.t, self.r, self.b].iter().map(|s| (s.at - s.goal).abs()).fold(0.0, f32::max) }

    pub fn step(&mut self, seconds: f32) -> bool {
        let moving = self.l.step(seconds) | self.t.step(seconds) | self.r.step(seconds) | self.b.step(seconds);
        // Close to its place the neck thins and breaks.
        if self.left() < 3.0 { self.melt.goal = 0.0 }
        moving | self.melt.step(seconds)
    }
}

/// A window as large as the screen, of which only a part is there: the glass and what lies on it.
#[derive(Clone, Copy, Default)]
pub struct Stage {
    pub screen: Rect,
    /// The part that has glass while it flows.
    pub span: Rect,
    /// What lies behind it changed.
    pub stale: bool,
    cut: Rect,
}

impl Stage {
    pub fn set(&mut self, screen: Rect) { let cut = if self.screen == screen { self.cut } else { Rect::default() }; *self = Stage { screen, cut, ..Default::default() } }

    /// Draws the drop on its way to [area], with the colours of [wash] over it. Out of a [bar] it leaves the pixels of the bar to that, which draws its own side of the neck.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, gpu: &Gpu, scene: &Scene, layer: &mut Layer, scale: f32, drop: &Drop, area: Rect, body: Body, bar: Option<(Body, Edge)>, wash: Option<Wash>) {
        let mut most = self.screen;
        if let Some((b, edge)) = bar { most = edge.beside(most, b.r) }
        self.grow(within(union(union(drop.rect(), drop.goal), area).inset(-44.0 * scale), most));
        let span = self.span;
        let here = |b: Body| self.here(b, scale);
        let melt = drop.melt.at;
        let _ = gpu.paint(layer, span.w as u32, span.h as u32, (span.x, span.y), scale, scene, |p| {
            let mine = here(body);
            p.wash = wash;
            p.melted(mine, bar.filter(|_| melt > 0.5).map(|b| (here(b.0), melt)), NONE);
        });
        layer.put(span.x - self.screen.x, span.y - self.screen.y);
    }

    /// A new size is a new surface, so it only ever grows.
    fn grow(&mut self, need: Rect) {
        self.stale = false;
        if self.span.w < 2.0 || union(self.span, need) != self.span { let n = if self.span.w < 2.0 { need } else { union(self.span, need) }; self.span = rect(n.x.floor(), n.y.floor(), n.w.ceil(), n.h.ceil()) }
    }

    /// From pixels of the screen to dp of what is drawn.
    fn here(&self, b: Body, scale: f32) -> Body { Body { r: rect((b.r.x - self.span.x) / scale, (b.r.y - self.span.y) / scale, b.r.w / scale, b.r.h / scale), round: b.round / scale, ..b } }

    /// Draws panes, each with another one that it melts into by so many dp.
    pub fn pour(&mut self, gpu: &Gpu, scene: &Scene, layer: &mut Layer, scale: f32, need: Rect, panes: &[(Body, Option<(Body, f32)>)]) {
        self.grow(within(need.inset(-44.0 * scale), self.screen));
        let span = self.span;
        let _ = gpu.paint(layer, span.w as u32, span.h as u32, (span.x, span.y), scale, scene, |p| {
            for (body, other) in panes { p.melted(self.here(*body, scale), other.filter(|o| o.1 > 0.5).map(|o| (self.here(o.0, scale), o.1)), NONE) }
        });
        layer.put(span.x - self.screen.x, span.y - self.screen.y);
    }

    /// Everything else of the window lets clicks through.
    pub fn cut(&mut self, window: HWND, to: Rect) {
        if to == self.cut { return }
        self.cut = to;
        let a = to.moved(-self.screen.x, -self.screen.y).inset(-3.0);
        unsafe { SetWindowRgn(window, CreateRectRgn(a.x as i32, a.y as i32, a.right() as i32, a.bottom() as i32), false); }
    }
}

pub fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    rect(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
}

pub fn within(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    rect(x, y, (a.right().min(b.right()) - x).max(1.0), (a.bottom().min(b.bottom()) - y).max(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drop_stretches_arrives_and_lets_go() {
        let mut d = Drop::new();
        d.jump(rect(100.0, 900.0, 40.0, 40.0));
        d.go(rect(0.0, 500.0, 300.0, 380.0));
        let mut longest = 0.0f32;
        let mut frames = 0;
        while d.step(1.0 / 60.0) { longest = longest.max(d.rect().h); frames += 1; assert!(frames < 150) }
        assert_eq!((d.rect(), d.melt.at), (rect(0.0, 500.0, 300.0, 380.0), 0.0));
        assert!(longest > 385.0);
    }
}
