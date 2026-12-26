//! Springs. They can be sent somewhere else at any time and never lose their speed.

use std::cell::Cell;

/// Damping and stiffness.
pub type Kind = (f32, f32);

pub const SWIFT: Kind = (1.0, 640.0);
pub const FOLLOW: Kind = (0.82, 380.0);
pub const POP: Kind = (0.62, 520.0);
pub const CALM: Kind = (0.9, 200.0);
pub const FRONT: Kind = (0.72, 900.0);
pub const BACK: Kind = (0.78, 260.0);

thread_local! {
    /// False when Windows is told to show no animations. Everything then jumps to its end.
    pub static MOVES: Cell<bool> = const { Cell::new(true) };
    /// How fast time passes for everything that moves.
    pub static PACE: Cell<f32> = const { Cell::new(1.0) };
}

/// The pace for a choice from 0 to 1. The middle is how things were made to move.
pub fn pace(chosen: f32) -> f32 { if chosen < 0.5 { 0.4 + 1.2 * chosen } else { 2.0 * chosen } }

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub at: f32,
    pub speed: f32,
    pub goal: f32,
    pub kind: Kind,
    /// How close to the goal counts as there.
    pub fine: f32,
}

impl Spring {
    pub fn new(at: f32, kind: Kind) -> Self { Spring { at, speed: 0.0, goal: at, kind, fine: 0.0004 } }

    /// For distances in pixels.
    pub fn far(at: f32, kind: Kind) -> Self { Spring { fine: 0.1, ..Spring::new(at, kind) } }

    /// Sends something that opens back to nothing. What was not drawn once since it opened looks closed already, and nobody would
    /// hide its window: it would lie there unseen and take every click. So a trace is left that still has to go.
    pub fn shut(&mut self) { if self.goal > 0.0 { self.at = self.at.max(0.01) } self.goal = 0.0 }

    pub fn jump(&mut self, to: f32) {
        self.at = to;
        self.goal = to;
        self.speed = 0.0;
    }

    pub fn moving(&self) -> bool { self.at != self.goal || self.speed != 0.0 }

    /// Goes on for [seconds]. True while it is not there yet.
    pub fn step(&mut self, seconds: f32) -> bool {
        if !self.moving() { return false }
        if !MOVES.get() {
            self.jump(self.goal);
            return false;
        }
        let (damping, stiffness) = self.kind;
        let drag = 2.0 * damping * stiffness.sqrt();
        let mut left = seconds.min(0.1);
        while left > 0.0 {
            let part = left.min(0.002);
            self.speed += (stiffness * (self.goal - self.at) - drag * self.speed) * part;
            self.at += self.speed * part;
            left -= part;
        }
        if (self.at - self.goal).abs() < self.fine && self.speed.abs() < self.fine * 20.0 { self.jump(self.goal) }
        self.moving()
    }
}

/// A wheel turns in steps, so each one glides. Fingers on a touchpad already move smoothly, so the page stays right below them.
const NOTCH: Kind = (1.0, 190.0);
const FINGER: Kind = (1.0, 2200.0);

/// Scrolls by so many steps of a wheel, each [far] long, between 0 and [most]. It gives a little at its ends and swings back.
pub fn roll(s: &mut Spring, by: f32, far: f32, most: f32) {
    let finger = (by * 120.0).round() as i32 % 120 != 0;
    let to = s.goal - by * far;
    s.goal = to.clamp(0.0, most.max(0.0));
    let over = to - s.goal;
    s.kind = if finger { FINGER } else { NOTCH };
    if over == 0.0 || most <= 0.0 || (s.at - s.goal).abs() > 24.0 { return }
    s.kind = (1.0, 260.0);
    s.speed = if finger { (s.speed + over * 14.0).clamp(-560.0, 560.0) } else { 480.0 * over.signum() };
}

/// A finger holds a page where it would be at [to]. Beyond its ends that gives less and less.
pub fn hold(s: &mut Spring, to: f32, most: f32) {
    let over = to - to.clamp(0.0, most.max(0.0));
    s.jump(to - over + 90.0 * over / (over.abs() + 160.0));
}

/// The finger let go: it glides on from this speed and slows down, but not beyond the ends.
pub fn fling(s: &mut Spring, speed: f32, most: f32) {
    const SLOWS: f32 = 2.6;
    let most = most.max(0.0);
    let to = (s.at + speed / SLOWS).clamp(0.0, most);
    s.goal = to;
    if s.at < 0.0 || s.at > most || speed.abs() < 30.0 { (s.kind, s.speed) = ((1.0, 260.0), 0.0); return }
    let far = (to - s.at).abs().max(1.0);
    // The way that is left decides how hard it slows down. Close to an end it swings.
    let w = (speed.abs() / far).clamp(SLOWS, 15.0);
    (s.kind, s.speed) = ((1.0, w * w), speed.clamp(-w * far * 1.0 - 1600.0, w * far * 1.0 + 1600.0));
}

/// Where a spring that was sent from 0 to 1 is after so many seconds.
pub fn after(seconds: f32, (damping, stiffness): Kind) -> f32 {
    if seconds <= 0.0 { return 0.0 }
    let w = stiffness.sqrt();
    if damping >= 1.0 { return 1.0 - (1.0 + w * seconds) * (-w * seconds).exp() }
    let d = w * (1.0 - damping * damping).sqrt();
    1.0 - (-damping * w * seconds).exp() * ((d * seconds).cos() + damping * w / d * (d * seconds).sin())
}

/// The two ends of a drop: a front that hurries ahead and a back that follows.
#[derive(Clone, Copy, Debug)]
pub struct Flow {
    front: Spring,
    back: Spring,
}

impl Flow {
    pub fn new(at: f32) -> Self { Flow::with(at, FRONT, BACK) }
    pub fn with(at: f32, front: Kind, back: Kind) -> Self { Flow { front: Spring::new(at, front), back: Spring::new(at, back) } }

    pub fn go(&mut self, to: f32) {
        self.front.goal = to;
        self.back.goal = to;
    }

    pub fn jump(&mut self, to: f32) {
        self.front.jump(to);
        self.back.jump(to);
    }

    pub fn step(&mut self, seconds: f32) -> bool { self.front.step(seconds) | self.back.step(seconds) }
    pub fn goal(&self) -> f32 { self.front.goal }
    pub fn from(&self) -> f32 { self.front.at.min(self.back.at) }
    pub fn to(&self) -> f32 { self.front.at.max(self.back.at) }
}

/// The height of a drop that is [wide]. The longer it gets than at [rest], the thinner.
pub fn thin(tall: f32, wide: f32, rest: f32) -> f32 { tall * (1.0 - 0.42 * ((wide - rest) / (wide + rest)).clamp(0.0, 1.0)) }


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_never_drawn_still_has_to_close() {
        let mut s = Spring::new(0.0, (0.84, 520.0));
        s.shut();
        assert_eq!((s.at, s.goal), (0.0, 0.0));
        s.goal = 1.0;
        s.shut();
        assert!(s.at > 0.0 && s.at < 0.02 && s.goal == 0.0);
    }

    #[test]
    fn springs_arrive_and_rest() {
        for kind in [SWIFT, FOLLOW, POP, CALM, FRONT, BACK] {
            let mut spring = Spring::new(0.0, kind);
            spring.goal = 1.0;
            let mut frames = 0;
            while spring.step(1.0 / 60.0) { frames += 1; assert!(frames < 240, "{kind:?} never rests") }
            assert_eq!(spring.at, 1.0);
        }
    }

    #[test]
    fn scrolling_glides_and_comes_back_from_the_ends() {
        let mut s = Spring::far(0.0, SWIFT);
        roll(&mut s, -1.0, 100.0, 1000.0);
        let mut last = 0.0;
        while s.step(1.0 / 60.0) { assert!(s.at >= last && s.at - last < 20.0, "{} {last}", s.at); last = s.at }
        assert_eq!(s.at, 100.0);
        // Many small steps of a touchpad end at the same place.
        for _ in 0..20 { roll(&mut s, -0.05, 100.0, 1000.0); s.step(1.0 / 60.0); }
        while s.step(1.0 / 60.0) {}
        assert!((s.at - 200.0).abs() < 0.2);
        s.jump(1000.0);
        roll(&mut s, -1.0, 100.0, 1000.0);
        let mut most = 0.0f32;
        while s.step(1.0 / 60.0) { most = most.max(s.at) }
        assert!(most > 1004.0 && most < 1020.0 && s.at == 1000.0, "{most}");
    }

    #[test]
    fn the_formula_is_the_spring() {
        for kind in [SWIFT, FOLLOW, POP] {
            let mut s = Spring::new(0.0, kind);
            s.goal = 1.0;
            for i in 1..30 { s.step(0.01); assert!((s.at - after(i as f32 * 0.01, kind)).abs() < 0.03, "{kind:?} {i}") }
        }
    }

    #[test]
    fn calm_springs_never_swing_past() {
        let mut spring = Spring::new(0.0, SWIFT);
        spring.goal = 1.0;
        while spring.step(1.0 / 60.0) { assert!(spring.at <= 1.0005) }
    }
}
