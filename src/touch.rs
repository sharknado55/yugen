//! Fingers on the screen: a tap is a click, a long press is the right button, and what scrolls follows the finger and glides on.
//! Everything else that a finger does is told to the windows as if it was the mouse.

use crate::motion::{self, Spring};
use crate::ui::act;
use crate::{App, Mouse, Who};
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Touch { Down, Move, Up, Gone }

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    /// It may still become anything.
    Waits,
    Scrolls,
    /// It holds something, as the mouse would.
    Holds,
    /// It did what it was for.
    Done,
}

pub struct Finger {
    who: Who,
    from: (f32, f32),
    at: (f32, f32),
    state: State,
    /// Where the page would be without its ends, and how fast it moves, in dp and seconds.
    reel: f32,
    speed: f32,
    last: Instant,
}

/// How far a finger may move until it is no tap anymore, in dp, and how long it is held for the right button.
const STILL: f32 = 9.0;
const LONG: u64 = 500;

/// What a finger that moved so far wants, on something that [scrolls].
fn wants((x, y): (f32, f32), scrolls: bool) -> State {
    if x.hypot(y) < STILL { State::Waits } else if scrolls && y.abs() > x.abs() { State::Scrolls } else { State::Holds }
}

impl App {
    /// What scrolls in this window, how far, and how many pixels a dp is there.
    fn reel(&mut self, who: Who) -> Option<(&mut Spring, f32, f32)> {
        match who {
            Who::Panel => self.panel.reel(),
            Who::Start => self.start.reel(),
            Who::Isle => self.isle_reel(),
            _ => None,
        }.filter(|r| r.1 > 0.5)
    }

    fn redraw(&mut self, who: Who) {
        match who { Who::Panel => self.panel.stale = true, Who::Start => self.start.stale = true, Who::Isle => self.isle.stale = true, _ => {} }
    }

    fn mouse(&mut self, who: Who, kind: Mouse, (x, y): (f32, f32)) { self.handle(crate::Event::Mouse(who, kind, x, y)) }

    pub fn finger(&mut self, who: Who, what: Touch, x: f32, y: f32) {
        let scale = self.scale_of(who);
        match what {
            Touch::Down => {
                self.panel.spins = who == Who::Panel && self.panel.wheel_below(x, y);
                self.touched += 1;
                self.by_finger = true;
                let turn = self.touched;
                // An island or previews that a finger opened go when another place is touched.
                if let Some(other) = self.rests.take().filter(|o| *o != who) { self.mouse(other, Mouse::Leave, (0.0, 0.0)) }
                let mut state = State::Waits;
                let mut reel = 0.0;
                if let Some((s, ..)) = self.reel(who) {
                    // A page that glides stops below the finger, and nothing is clicked.
                    if s.speed.abs() > 40.0 { state = State::Scrolls }
                    s.jump(s.at);
                    reel = s.at;
                }
                self.finger = Some(Finger { who, from: (x, y), at: (x, y), state, reel, speed: 0.0, last: Instant::now() });
                if self.desk.open && who == Who::Desk || self.arranging() && who.bar() { return }
                self.after(LONG, act(move |a| {
                    let Some(f) = a.finger.as_mut().filter(|f| a.touched == turn && f.state == State::Waits) else { return };
                    f.state = State::Done;
                    let (who, at) = (f.who, f.from);
                    a.mouse(who, Mouse::Move, at);
                    a.mouse(who, Mouse::Right, at);
                    a.mouse(who, Mouse::Leave, at);
                }));
            }
            Touch::Move => {
                let Some(mut f) = self.finger.take().filter(|f| f.who == who) else { return };
                let by = (y - f.at.1) / scale;
                if f.state == State::Waits {
                    f.state = wants(((x - f.from.0) / scale, (y - f.from.1) / scale), self.reel(who).is_some());
                    if f.state == State::Holds { self.mouse(who, Mouse::Move, f.from); self.mouse(who, Mouse::Down, f.from) }
                }
                match f.state {
                    State::Scrolls => {
                        let passed = f.last.elapsed().as_secs_f32().max(0.004);
                        f.speed += (-by / passed - f.speed) * 0.5;
                        f.reel -= by;
                        if let Some((s, most, _)) = self.reel(who) { motion::hold(s, f.reel, most) }
                        self.redraw(who);
                    }
                    State::Holds => self.mouse(who, Mouse::Move, (x, y)),
                    _ => {}
                }
                if f.state != State::Waits { f.at = (x, y); f.last = Instant::now() }
                self.finger = Some(f);
            }
            Touch::Up | Touch::Gone => {
                let Some(f) = self.finger.take() else { return };
                self.after(0, act(|a| a.by_finger = a.finger.is_some()));
                self.touched += 1;
                match f.state {
                    State::Waits if what == Touch::Up => {
                        for kind in [Mouse::Move, Mouse::Down, Mouse::Up] { self.mouse(f.who, kind, f.from) }
                        // What it opened stays for a while, as there is no pointer that could stay there.
                        if f.who == Who::Isle || self.bar.peek.place().is_some() && f.who == self.bar.who {
                            let turn = self.touched;
                            self.rests = Some(f.who);
                            return self.after(4000, act(move |a| if a.touched == turn { if let Some(who) = a.rests.take() { a.mouse(who, Mouse::Leave, (0.0, 0.0)) } }));
                        }
                        self.mouse(f.who, Mouse::Leave, f.from);
                    }
                    State::Holds => {
                        // Only a finger that was lifted lets something go. One that was taken away puts it back.
                        if what == Touch::Up { self.mouse(f.who, Mouse::Up, (x, y)) } else { self.handle(crate::Event::Lost(f.who)) }
                        self.mouse(f.who, Mouse::Leave, (x, y));
                    }
                    State::Scrolls => {
                        let speed = if f.last.elapsed().as_millis() > 90 { 0.0 } else { f.speed };
                        if let Some((s, most, _)) = self.reel(f.who) { motion::fling(s, speed, most) }
                        self.redraw(f.who);
                    }
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finger_scrolls_holds_or_waits() {
        assert_eq!(wants((3.0, 5.0), true), State::Waits);
        assert_eq!(wants((4.0, -30.0), true), State::Scrolls);
        assert_eq!(wants((30.0, 4.0), true), State::Holds);
        assert_eq!(wants((4.0, 30.0), false), State::Holds);
    }

    #[test]
    fn a_page_glides_on_and_stays_between_its_ends() {
        let run = |s: &mut Spring| { let mut far = s.at; let mut n = 0; while s.step(1.0 / 60.0) && n < 600 { far = far.max(s.at); n += 1 } (far, n) };
        let mut s = Spring::far(100.0, (1.0, 190.0));
        motion::fling(&mut s, 900.0, 5000.0);
        let first = s.at; s.step(1.0 / 60.0);
        // It goes on as fast as the finger was.
        assert!((s.at - first - 15.0).abs() < 2.0, "{}", s.at - first);
        let (far, n) = run(&mut s);
        assert!(s.at > 350.0 && far <= s.at + 0.5 && n > 40 && n < 300, "{} {far} {n}", s.at);
        // Against the end it swings a little and comes back.
        let mut s = Spring::far(950.0, (1.0, 190.0));
        motion::fling(&mut s, 3000.0, 1000.0);
        let (far, _) = run(&mut s);
        assert!(s.at == 1000.0 && far < 1120.0, "{far}");
        // Held beyond the end it gives less and less.
        motion::hold(&mut s, 1200.0, 1000.0);
        assert!(s.at > 1020.0 && s.at < 1100.0);
        motion::fling(&mut s, 0.0, 1000.0);
        assert_eq!(s.goal, 1000.0);
    }
}
