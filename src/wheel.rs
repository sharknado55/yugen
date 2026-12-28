//! Wheels with numbers on them, like the ones of an alarm clock on a phone. They are turned with a finger, the wheel of the mouse or the keys.

use crate::geo::{rect, Rect};
use crate::gpu::*;
use crate::motion::{Kind, Spring};
use crate::App;
use std::{rc::Rc, time::Instant};

/// How far two lines of a wheel are apart, how many of them can be seen above and below the chosen one, and how high it all is.
pub const EACH: f32 = 36.0;
const SEEN: i32 = 3;
pub const TALL: f32 = 172.0;
/// How far the wheel turns from one line to the next, in radians.
const TURN: f32 = 0.42;
const TURNS: Kind = (0.92, 210.0);

/// What stands on one wheel.
#[derive(Clone)]
pub struct Reel {
    pub many: usize,
    pub at: usize,
    pub say: fn(usize) -> String,
    /// What the numbers mean. Nothing puts them into the middle.
    pub label: &'static str,
    /// After the last one comes the first.
    pub round: bool,
}

/// Gets which wheel was turned and to what.
pub type Set = Rc<dyn Fn(&mut App, usize, usize)>;

/// One of them on a page: its zone, its item and its place there, where it is, and what it does.
#[derive(Clone)]
pub struct Place { pub zone: usize, pub item: usize, pub nth: usize, pub area: Rect, pub many: usize, pub round: bool, pub set: Set }

struct Hand { from: (f32, f32), last: (f32, Instant), speed: f32, moved: bool }

pub struct Wheel {
    /// Counted on beyond the last one, so that it never turns back all the way.
    at: Spring,
    hand: Option<Hand>,
    /// Digits that were typed after each other.
    typed: (usize, Instant),
}

impl Wheel {
    pub fn new(at: usize) -> Wheel { Wheel { at: Spring { fine: 0.002, ..Spring::new(at as f32, TURNS) }, hand: None, typed: (0, Instant::now()) } }

    pub fn step(&mut self, seconds: f32) -> bool { self.hand.is_none() && self.at.step(seconds) }

    fn within(to: f32, many: usize, round: bool) -> f32 { if round { to } else { to.clamp(0.0, many as f32 - 1.0) } }

    /// Which one it goes to.
    pub fn chosen(&self, many: usize) -> usize { (self.at.goal.round() as i64).rem_euclid(many.max(1) as i64) as usize }

    /// Something else chose this one. It takes the shorter way there.
    pub fn follow(&mut self, to: usize, many: usize, round: bool) {
        if self.hand.is_some() || self.chosen(many) == to { return }
        let now = self.at.goal.round();
        let by = to as f32 - now.rem_euclid(many as f32);
        let half = many as f32 / 2.0;
        self.at.goal = if round { now + if by > half { by - many as f32 } else if by < -half { by + many as f32 } else { by } } else { to as f32 };
    }

    pub fn take(&mut self, y: f32) {
        self.at.jump(self.at.at);
        self.hand = Some(Hand { from: (y, self.at.at), last: (y, Instant::now()), speed: 0.0, moved: false });
    }

    pub fn pull(&mut self, y: f32, many: usize, round: bool) {
        let Some(h) = &mut self.hand else { return };
        h.moved |= (y - h.from.0).abs() > 4.0;
        if !h.moved { return }
        let passed = h.last.1.elapsed().as_secs_f32().max(0.004);
        h.speed += ((h.last.0 - y) / EACH / passed - h.speed) * 0.4;
        h.last = (y, Instant::now());
        let to = h.from.1 + (h.from.0 - y) / EACH;
        // Beyond its ends it gives less and less.
        let over = to - Wheel::within(to, many, round);
        self.at.jump(to - over + over / (1.0 + over.abs()));
    }

    /// Lets go of it [below] the middle of the wheel. A click goes to the line that was clicked, anything else rolls on.
    pub fn drop(&mut self, below: f32, many: usize, round: bool) -> usize {
        if let Some(h) = self.hand.take() {
            let speed = if h.last.1.elapsed().as_millis() > 90 { 0.0 } else { h.speed.clamp(-60.0, 60.0) };
            let to = if h.moved { self.at.at + speed * 0.22 } else { self.at.at + ((below / (EACH / TURN)).clamp(-0.99, 0.99).asin() / TURN).round() };
            self.at.goal = Wheel::within(to.round(), many, round);
            if h.moved { self.at.speed = speed }
        }
        self.chosen(many)
    }

    pub fn turn(&mut self, by: f32, many: usize, round: bool) -> usize {
        self.at.goal = Wheel::within((self.at.goal + by).round(), many, round);
        self.chosen(many)
    }

    /// A digit goes behind the one before it, if that was just now.
    pub fn digit(&mut self, d: usize, many: usize, round: bool) -> usize {
        let long = self.typed.0 * 10 + d;
        let to = if self.typed.1.elapsed().as_millis() < 1500 && long < many { long } else { d.min(many - 1) };
        self.typed = (to, Instant::now());
        self.follow(to, many, round);
        to
    }

    /// Draws the lines around the middle of [area]. They lie on a drum: farther away they are smaller, paler and closer together.
    pub fn draw(&self, p: &mut Painter, area: Rect, reel: &Reel) {
        let (cx, cy) = area.middle();
        let style = LARGE.size(24.0);
        let small = LABEL.size(17.0);
        // The number and what it means stand in the middle together.
        let long = p.gpu.measure("00", style, 90.0, 1).0;
        let what = if reel.label.is_empty() { 0.0 } else { p.gpu.measure(reel.label, small, 120.0, 1).0 + 8.0 };
        let left = cx - (long + what) / 2.0;
        p.clipped(area, |p| for k in -SEEN..=SEEN {
            let nth = self.at.at.round() as i64 + k as i64;
            if !reel.round && !(0..reel.many as i64).contains(&nth) { continue }
            let lean = (nth as f32 - self.at.at) * TURN;
            if lean.abs() > 1.4 { continue }
            let (y, by) = (cy + lean.sin() * EACH / TURN, lean.cos());
            let near = (1.0 - (nth as f32 - self.at.at).abs()).clamp(0.0, 1.0);
            let light = by.powi(2) * (0.42 + 0.58 * near) * (2.8 - (nth as f32 - self.at.at).abs()).clamp(0.0, 1.0);
            let words = (reel.say)(nth.rem_euclid(reel.many as i64) as usize);
            let around = rect(area.x, y - style.high() / 2.0, area.w, style.high());
            let stood = p.lean(around, 0.72 + 0.28 * by, (0.0, 0.0), 1.0);
            if reel.label.is_empty() { p.text(&words, area.x, around.y, area.w, style, white(light), Side::Middle, 1); } else { p.text(&words, left - 40.0, around.y, long + 40.0, style, white(light), Side::Right, 1); }
            p.back(stood);
        });
        if what > 0.0 { p.text(reel.label, left + long + 8.0, cy - small.high() / 2.0 + 1.5, 120.0, small, white(0.9), Side::Left, 1); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_takes_the_short_way() {
        let mut w = Wheel::new(58);
        w.follow(2, 60, true);
        assert_eq!((w.at.goal, w.chosen(60)), (62.0, 2));
        w.follow(59, 60, true);
        assert_eq!((w.at.goal, w.chosen(60)), (59.0, 59));
        let mut w = Wheel::new(3);
        assert_eq!((w.turn(9.0, 5, false), w.turn(-20.0, 5, false)), (4, 0));
    }

    #[test]
    fn a_click_and_digits_choose() {
        let mut w = Wheel::new(25);
        w.take(10.0);
        assert_eq!(w.drop(35.0, 60, true), 26);
        assert_eq!((w.digit(4, 60, true), w.digit(5, 60, true), w.digit(7, 60, true)), (4, 45, 7));
    }

    #[test]
    fn a_pull_turns_it() {
        let mut w = Wheel::new(0);
        w.take(100.0);
        w.pull(100.0 - EACH * 3.0, 24, true);
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(w.drop(0.0, 24, true), 3);
    }
}
