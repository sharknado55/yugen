//! What every window shares: places that can be clicked, and the small controls of the kit.

use crate::geo::{rect, Rect};
use crate::gpu::*;
use crate::motion::{thin, Flow};
use crate::say::{Kind, What};
use crate::App;
use std::rc::Rc;

pub type Act = Rc<dyn Fn(&mut App)>;

pub fn act(f: impl Fn(&mut App) + 'static) -> Act { Rc::new(f) }

/// Somewhere that can be clicked.
#[derive(Clone)]
pub struct Zone {
    pub area: Rect,
    pub act: Act,
}

/// A window or widget while it is drawn. It collects its zones on the way.
pub struct Ui<'a, 'b> {
    pub p: &'a mut Painter<'b>,
    pub zones: Vec<Zone>,
    pub hover: Option<usize>,
    /// What is held down, and how large it is drawn meanwhile.
    pub press: Option<(usize, f32)>,
    /// What the keyboard is on.
    pub focus: Option<usize>,
    pub accent: Color,
}

impl Ui<'_, '_> {
    /// Something to click. It shrinks while it is held and gets a little lighter under the pointer.
    pub fn button(&mut self, area: Rect, radius: f32, act: Act, draw: impl FnOnce(&mut Painter)) {
        let mine = self.zones.len();
        self.zones.push(Zone { area, act });
        let by = self.press.filter(|p| p.0 == mine).map_or(1.0, |p| p.1);
        let (hover, focus, accent) = (self.hover == Some(mine), self.focus == Some(mine), bright(self.accent));
        self.p.zoomed(area, by, |p| {
            draw(p);
            if hover { p.fill(area, radius, white(0.09)) }
            if focus { p.frame(area.inset(-3.0), radius + 3.0, accent, 2.0) }
        });
    }

    /// A button in the shape of a pill. A strong one has the accent.
    pub fn pill(&mut self, area: Rect, text: &str, strong: bool, act: Act) {
        let accent = self.accent;
        self.button(area, area.h / 2.0, act, |p| {
            p.glass(area, area.h / 2.0, Behind::Frost, if strong { alpha(accent, STAIN) } else { NONE });
            p.text(text, area.x, area.y + (area.h - BODY.high()) / 2.0, area.w, BODY, if strong { on(accent) } else { white(1.0) }, Side::Middle, 1);
        });
    }

    /// A round button with an icon.
    pub fn round(&mut self, area: Rect, sign: &'static str, act: Act) {
        self.button(area, area.h / 2.0, act, |p| {
            p.glass(area, area.h / 2.0, Behind::Frost, NONE);
            let size = area.h * 0.52;
            p.icon(sign, area.x + (area.w - size) / 2.0, area.y + (area.h - size) / 2.0, size, white(1.0));
        });
    }

    /// An icon without a button around it.
    pub fn bare(&mut self, area: Rect, sign: &'static str, act: Act) {
        self.button(area, area.h / 2.0, act, |p| {
            let size = area.h * 0.55;
            p.icon(sign, area.x + (area.w - size) / 2.0, area.y + (area.h - size) / 2.0, size, SOFT);
        });
    }

    /// The circle of a task. [done] goes from 0 to 1.
    pub fn tick(&mut self, area: Rect, size: f32, done: f32, act: Act) {
        let accent = self.accent;
        let (x, y) = area.middle();
        self.button(area, area.h / 2.0, act, |p| {
            p.says(rect(x - 1.0, y - 1.0, 2.0, 2.0), || What::Is { kind: Kind::Switch, name: None, value: None, on: Some(done > 0.5), level: None });
            p.ring(x, y, size / 2.0, SOFT, (size / 12.0).max(2.0));
            if done > 0.01 {
                p.disc(x, y, size / 2.0 * done, accent);
                if done > 0.5 { p.icon(crate::signs::CHECK, x - size * 0.38, y - size * 0.38, size * 0.76, on(accent)) }
            }
        });
    }

    /// The icon and name on top of a widget.
    pub fn head(&mut self, sign: &'static str, name: &str, x: f32, y: f32, w: f32) {
        self.p.icon(sign, x, y, 20.0, bright(self.accent));
        self.p.text(name, x + 30.0, y + 10.0 - LABEL.high() / 2.0, w - 30.0, LABEL, white(1.0), Side::Left, 1);
    }

    /// Several names in a well, with a drop of glass on the chosen one. [there] is how much of the drop there is, from 0 to 1.
    pub fn choice(&mut self, area: Rect, names: &[&str], flow: &Flow, there: f32, chosen: usize, acts: Vec<Act>) {
        let r = area.h / 2.0;
        self.p.fill(area, r, WELL);
        let inner = area.inset(4.0);
        let slot = inner.w / names.len() as f32;
        let (from, to) = (flow.from() * slot, (flow.to() + 1.0) * slot);
        let tall = thin(inner.h, to - from, slot);
        let drop = rect(inner.x + from, inner.y + (inner.h - tall) / 2.0, to - from, tall);
        let there = there.clamp(0.0, 1.0);
        let drop = rect(drop.middle().0 - drop.w * there / 2.0, drop.middle().1 - tall * there / 2.0, drop.w * there, tall * there);
        if there > 0.04 { self.p.glass(drop, drop.h / 2.0, Behind::Frost, white(0.26 * there)) }
        for (i, (name, act)) in names.iter().zip(acts).enumerate() {
            let place = rect(inner.x + slot * i as f32, inner.y, slot, inner.h);
            let style = if self.p.gpu.measure(name, LABEL, 999.0, 1).0 > slot - 12.0 { LABEL.size(13.0) } else { LABEL };
            self.button(place, inner.h / 2.0, act, |p| {
                p.picks(place, i == chosen);
                p.text(name, place.x, place.y + (place.h - style.high()) / 2.0, place.w, style, if i == chosen { white(1.0) } else { SOFT }, Side::Middle, 1);
            });
        }
    }

    /// The knob of a switch flows from one end to the other, and the colour runs in behind it.
    pub fn switch(&mut self, x: f32, y: f32, flow: &Flow) {
        let area = rect(x, y, 48.0, 28.0);
        self.p.says(area, || What::Is { kind: Kind::Switch, name: None, value: None, on: Some(flow.goal() > 0.5), level: None });
        let r = 14.0;
        let way = area.w - 2.0 * r;
        self.p.fill(area, r, white(0.2));
        let (from, to) = (flow.from().clamp(-0.05, 1.05), flow.to().clamp(-0.05, 1.05));
        if to > 0.01 { self.p.fill(rect(x, y, 2.0 * r + way * to.min(1.0), area.h), r, alpha(self.accent, (to * 2.5).clamp(0.0, 1.0))) }
        let knob = r - 4.0;
        let (a, b) = (x + r + way * from - knob, x + r + way * to + knob);
        let tall = thin(2.0 * knob, b - a, 2.0 * knob);
        self.p.fill(rect(a, y + r - tall / 2.0, b - a, tall), tall / 2.0, white(1.0));
    }
}

pub fn hit(zones: &[Zone], x: f32, y: f32) -> Option<usize> { zones.iter().rposition(|z| z.area.has(x, y)) }
