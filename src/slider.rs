//! A slider with a drop of glass for a knob, as in serenity-kit. It rests as a small white pill. While it is held it swells
//! into clear glass that magnifies the track behind it, stretches as it is pulled along and gives a little past the ends.

use crate::geo::{rect, Rect, Step};
use crate::gpu::*;
use crate::motion::*;

/// From the end of the track to the middle of the knob at its lowest and highest.
pub const INSET: f32 = 15.0;
/// How high the place of a slider is.
pub const TALL: f32 = 42.0;

pub struct Glider {
    /// Where the knob is, from 0 to 1 and a little beyond while it is pulled past an end.
    knob: Spring,
    /// Runs after the knob. The distance between the two is how far the glass is stretched.
    tail: Spring,
    /// 0 is the white pill, 1 the glass.
    lift: Spring,
    grip: f32,
}

impl Glider {
    pub fn new(at: f32) -> Glider { Glider { knob: Spring::new(at, FOLLOW), tail: Spring::new(at, POP), lift: Spring::new(0.0, POP), grip: 0.0 } }

    pub fn held(&self) -> bool { self.lift.goal > 0.5 }

    /// Goes to what is chosen, unless a hand is on it.
    pub fn follow(&mut self, value: f32) {
        if self.held() { return }
        let to = value.clamp(0.0, 1.0);
        // A song creeps on in steps too small to see. They need no movement of their own.
        if (to - self.knob.at).abs() < 0.008 && !self.knob.moving() && !self.tail.moving() { self.knob.jump(to); self.tail.jump(to) } else { self.knob.goal = to }
    }

    /// Taken at [x] of its place. True on the knob itself, which must not jump then.
    pub fn take(&mut self, area: Rect, x: f32) -> bool {
        let knob = area.x + INSET + (area.w - 2.0 * INSET) * self.knob.at;
        let near = (x - knob).abs() < 24.0;
        self.grip = if near { knob - x } else { 0.0 };
        self.lift.goal = 1.0;
        near
    }

    /// Pulled to [x]. Gives back what that chooses.
    pub fn pull(&mut self, area: Rect, x: f32) -> f32 {
        let free = (x + self.grip - area.x - INSET) / (area.w - 2.0 * INSET).max(1.0);
        let kept = free.clamp(0.0, 1.0);
        // Past an end it follows less and less.
        let over = free - kept;
        let to = kept + over / (1.0 + over.abs() * 12.0) * 0.25;
        if (to - self.knob.at).abs() > 0.12 { self.knob.goal = to } else { self.knob.jump(to) }
        kept
    }

    pub fn drop(&mut self) { self.lift.goal = 0.0 }

    pub fn step(&mut self, seconds: f32) -> bool {
        let moving = self.knob.step(seconds);
        self.tail.goal = self.knob.at;
        moving | self.tail.step(seconds) | self.lift.step(seconds)
    }
}

/// What runs along the track.
#[derive(Clone, Copy)]
pub enum Track {
    /// It fills up with a colour.
    Fill(Color),
    /// All colours, and the one that is chosen. Without one there is no knob.
    Wheel(fn(f32) -> u32, bool),
}

fn blend(a: Color, b: Color, t: f32) -> Color { let m = |a: f32, b: f32| a + (b - a) * t; Color { r: m(a.r, b.r), g: m(a.g, b.g), b: m(a.b, b.b), a: m(a.a, b.a) } }

pub fn draw(p: &mut Painter, area: Rect, g: &Glider, track: Track) {
    let middle = area.middle().1;
    let way = area.w - 2.0 * INSET;
    let x = area.x + INSET + way * g.knob.at;
    let drag = ((g.knob.at - g.tail.at) * way).clamp(-60.0, 60.0);
    let clear = g.lift.at.clamp(0.0, 1.0);

    // The knob gets longer and flatter the harder it is pulled, and the glass trails behind the hand.
    let pull = drag.abs() * (0.12 + 0.24 * clear);
    let w = 30.0 + 26.0 * g.lift.at + pull;
    let h = (20.0 + 18.0 * g.lift.at) * (1.0 - 0.22 * (pull / w).min(0.5));
    let body = rect(x - w / 2.0 - drag * 0.12, middle - h / 2.0, w, h);
    let round = h / 2.0;
    let thick = 11.0;
    let tube = rect(area.x, middle - thick / 2.0, area.w, thick);

    let (accent, shown) = match track { Track::Fill(c) => (c, true), Track::Wheel(hue, shown) => (rgb(hue(g.knob.at.clamp(0.0, 0.999)), 1.0), shown) };
    let light = blend(accent, white(1.0), 0.2);
    let line = |p: &mut Painter| {
        match track {
            Track::Fill(_) => {
                p.fill(tube, thick / 2.0, WELL);
                p.frame(tube, thick / 2.0, white(0.1), 1.0);
                let to = (x - area.x).clamp(thick, area.w);
                p.wash(rect(area.x, tube.y, to, thick), thick / 2.0, (area.x, 0.0), (area.x + to, 0.0), &[(0.0, accent), (1.0, light)]);
            }
            Track::Wheel(hue, _) => {
                let stops: Vec<_> = (0..=12).map(|k| (k as f32 / 12.0, rgb(hue((k as f32 / 12.0).min(0.999)), 1.0))).collect();
                p.wash(tube, thick / 2.0, (area.x + INSET, 0.0), (area.right() - INSET, 0.0), &stops);
            }
        }
        if !shown { return }
        // A soft shadow under the pill.
        for i in 1..=4 {
            let out = i as f32 * (1.0 + 1.1 * clear);
            p.fill(body.inset(-out).moved(0.0, 1.6), round + out, Color { r: 0.0, g: 0.0, b: 0.0, a: 0.07 });
        }
    };
    if clear < 0.004 {
        line(p);
        if shown {
            p.fill(body, round, white(1.0));
            if let Track::Wheel(..) = track { p.fill(body.inset(5.0), round, accent) }
        }
        return;
    }
    p.around(body, round, line);

    // The track as the glass bends it: true at the rim, much thicker in the middle.
    let bulge = (thick / 2.0 + (h * 0.62 - thick) / 2.0 * clear) * 1.25;
    let half = thick / 2.0;
    let bend = [
        Step::Move(body.x, middle - half),
        Step::Curve([body.x + w * 0.2, middle - bulge, body.right() - w * 0.2, middle - bulge, body.right(), middle - half]),
        Step::Line(body.right(), middle + half),
        Step::Curve([body.right() - w * 0.2, middle + bulge, body.x + w * 0.2, middle + bulge, body.x, middle + half]),
        Step::Close,
    ];
    p.shape(bend, Some((body, round)), Color { r: 0.0, g: 0.0, b: 0.0, a: 0.34 * clear });
    p.inside(body, round, |p| p.masked(bend, |p| {
        let far = match track {
            // The colour ends in a round front, like a drop that runs along the track. It leans the way it is pulled.
            Track::Fill(_) => x + bulge * (0.4 + 0.4 * (drag / 24.0).clamp(-1.0, 1.0)),
            Track::Wheel(..) => body.right() + h,
        };
        p.wash(rect(body.x - h, middle - bulge, (far - body.x + h).max(1.0), bulge * 2.0), bulge, (body.x, 0.0), (far.min(body.right()).max(body.x + 1.0), 0.0), &[(0.0, alpha(light, clear)), (1.0, alpha(blend(accent, white(1.0), 0.38), clear))]);
    }));
    // Light falls in from above and collects at the bottom.
    p.wash(body, round, (0.0, body.y), (0.0, body.bottom()), &[(0.0, white(0.34 * clear)), (0.42, white(0.05 * clear)), (0.7, white(0.0)), (1.0, white(0.22 * clear))]);
    // The white pill turns clear.
    if clear < 1.0 { p.fill(body, round, white(1.0 - clear)) }
    p.rim(body, round, &[(0.0, white(0.95 * clear)), (0.35, white(0.25 * clear)), (0.65, white(0.15 * clear)), (1.0, white(0.75 * clear))], 1.3);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_knob_does_not_jump_and_gives_past_the_ends() {
        let area = rect(10.0, 0.0, 230.0, TALL);
        let mut g = Glider::new(0.5);
        assert!(g.take(area, 135.0));
        // Held ten beside its middle, it stays where it is.
        assert!((g.pull(area, 135.0) - 0.5).abs() < 0.001);
        assert_eq!(g.pull(area, 900.0), 1.0);
        for _ in 0..200 { g.step(1.0 / 60.0); }
        assert!(g.knob.at > 1.0 && g.knob.at < 1.03);
        g.drop();
        g.follow(1.0);
        for _ in 0..200 { g.step(1.0 / 60.0); }
        assert_eq!((g.knob.at, g.lift.at), (1.0, 0.0));
        assert!(!g.take(area, 20.0));
    }
}
