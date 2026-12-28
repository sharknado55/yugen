//! Where the widgets lie: the cells of a screen, and how widgets from one screen find room on another one.

use crate::geo::{rect, Rect};
use crate::store::{Kind, Widget};
use crate::Screen;

/// A cell of the grid and the space between two, in dp.
const CELL: f32 = 72.0;
pub const GAP: f32 = 24.0;
pub const PITCH: f32 = CELL + GAP;
/// Smaller than this nothing is drawn, whatever happens.
const LEAST: f32 = 0.3;

pub fn span(cells: i32) -> f32 { cells as f32 * PITCH - GAP }

/// The free area of a screen in dp.
pub fn room(s: &Screen) -> (f32, f32) { ((s.work.right - s.work.left) as f32 / s.scale, (s.work.bottom - s.work.top) as f32 / s.scale) }

/// Where the cells of a screen lie, in dp from the top left of its free area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid { pub cols: i32, pub rows: i32, pub left: f32, pub top: f32 }

impl Grid {
    /// For an area of this size. One where everything is drawn smaller counts as larger.
    pub fn of((w, h): (f32, f32)) -> Grid {
        let (cols, rows) = ((((w - GAP) / PITCH) as i32).max(1), (((h - GAP) / PITCH) as i32).max(1));
        Grid { cols, rows, left: (w - span(cols)) / 2.0, top: (h - span(rows)) / 2.0 }
    }

    pub fn cell(&self, col: i32, row: i32, w: i32, h: i32) -> Rect { rect(self.left + col as f32 * PITCH, self.top + row as f32 * PITCH, span(w), span(h)) }

    /// Columns and rows that come nearest to a size.
    fn size(&self, w: f32, h: f32) -> (i32, i32) { ((((w + GAP) / PITCH).round() as i32).clamp(1, self.cols), (((h + GAP) / PITCH).round() as i32).clamp(1, self.rows)) }

    /// The free place nearest to [near], if there is one. A widget can always lie in the exact middle, also where that is
    /// between two cells, and is drawn to it a little.
    pub fn open(&self, near: Rect, taken: &[Rect]) -> Option<Rect> { let (w, h) = self.size(near.w, near.h); self.nearest(near, w, h, taken) }

    fn nearest(&self, near: Rect, w: i32, h: i32, taken: &[Rect]) -> Option<Rect> {
        let middle = self.cell(0, 0, self.cols, self.rows).middle();
        let near_to = |to: f32, now: f32, mid: bool| (to - now).powi(2) * if mid { 0.45 } else { 1.0 };
        let far = |r: &Rect| { let (x, y) = r.middle(); near_to(r.x, near.x, (x - middle.0).abs() < 0.5) + near_to(r.y, near.y, (y - middle.1).abs() < 0.5) };
        let places = |many: i32, size: i32| { let last = many - size; (0..=last).map(|n| n as f32).chain((last % 2 == 1).then_some(last as f32 / 2.0)) };
        places(self.rows, h).flat_map(|row| places(self.cols, w).map(move |col| (col, row))).map(|(col, row)| self.cell(0, 0, w, h).moved(col * PITCH, row * PITCH))
            .filter(|r| !taken.iter().any(|t| t.meets(r))).min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// The same, but it always finds one: where there is no room it gets smaller, down to [least] columns and rows.
    pub fn free(&self, near: Rect, taken: &[Rect], least: (i32, i32)) -> Rect {
        let (mut w, mut h) = self.size(near.w, near.h);
        loop {
            if let Some(r) = self.nearest(near, w, h, taken) { return r }
            if h > least.1 && (h >= w || w <= least.0) { h -= 1 } else if w > least.0 { w -= 1 } else { break }
        }
        self.open(near, &[]).unwrap_or(near)
    }
}

/// Columns or rows from the start, from the end, or from the middle.
#[derive(Clone, Copy)]
pub enum Spot { Start(i32), End(i32), Mid(i32) }

pub type Plan = (Kind, Spot, Spot, i32, i32);

/// The places of a ready setup on a screen, and how much smaller everything is drawn there. Rather than lying on each other the
/// widgets get a little smaller, and where that is not enough the last ones are left out.
pub fn plan(places: &[Plan], room: (f32, f32), scale: f32) -> (f32, Vec<Rect>) {
    // Words have to stay large enough to read.
    let least = (0.7 / scale).clamp(0.55, 0.7);
    let exact = |many: usize, small: f32| {
        let g = Grid::of((room.0 / small, room.1 / small));
        let at = |s: Spot, all: i32, size: i32| Some(match s { Spot::Start(n) => n, Spot::End(n) => all - size - n, Spot::Mid(n) => (all - size) / 2 + n }).filter(|n| *n >= 0 && n + size <= all);
        let mut done: Vec<Rect> = Vec::new();
        for (_, col, row, w, h) in &places[..many] {
            let r = g.cell(at(*col, g.cols, *w)?, at(*row, g.rows, *h)?, *w, *h);
            if done.iter().any(|d| d.meets(&r)) { return None }
            done.push(r);
        }
        Some((small, done))
    };
    (1..=places.len()).rev().find_map(|many| (0..10).map(|n| 1.0 - 0.05 * n as f32).filter(|s| *s >= least - 0.001).find_map(|small| exact(many, small))).unwrap_or((1.0, Vec::new()))
}

/// A widget as it is kept: its place, the free area that was meant for and how much smaller everything was drawn there (nothing
/// when that is not known), and whether it belongs to another screen that is not there now.
#[derive(Clone, Copy, Debug)]
pub struct Kept { pub at: Rect, pub room: [f32; 3], pub guest: bool }

impl Kept { pub fn of(w: &Widget, guest: bool) -> Kept { Kept { at: rect(w.x, w.y, w.w, w.h), room: w.room, guest } } }

fn bounds(all: &[Rect]) -> Rect {
    let (l, t) = all.iter().fold((f32::MAX, f32::MAX), |a, r| (a.0.min(r.x), a.1.min(r.y)));
    let (r, b) = all.iter().fold((f32::MIN, f32::MIN), |a, r| (a.0.max(r.right()), a.1.max(r.bottom())));
    rect(l, t, r - l, b - t)
}

/// Which widgets stand together. No two of these groups have areas that touch.
fn groups(all: &[Rect]) -> Vec<(Rect, Vec<usize>)> {
    let mut found: Vec<(Rect, Vec<usize>)> = all.iter().enumerate().map(|(i, r)| (*r, vec![i])).collect();
    while let Some((a, b)) = (0..found.len()).flat_map(|a| (a + 1..found.len()).map(move |b| (a, b))).find(|(a, b)| found[*a].0.inset(-0.6 * GAP).meets(&found[*b].0.inset(-0.6 * GAP))) {
        let (r, more) = found.remove(b);
        found[a].0 = bounds(&[found[a].0, r]);
        found[a].1.extend(more);
    }
    found
}

/// Moves widgets from an area of one size into one of another size, without anything ever lying on something else afterwards.
/// With more room than before each group stays at its edge or in the middle, with less everything moves together.
fn carry(all: &[Rect], from: (f32, f32), to: (f32, f32)) -> Vec<Rect> {
    let mut new = all.to_vec();
    let whole = bounds(all);
    let more = (to.0 - from.0, to.1 - from.1);
    let edge = |start: f32, end: f32| { let part = start.max(0.0) / (start.max(0.0) + end.max(0.0)).max(1.0); if part < 0.36 { 0.0 } else if part > 0.64 { 1.0 } else { 0.5 } };
    let shift = |start: f32, size: f32, from: f32, to: f32| if from - size > 1.0 { start.max(0.0) * (to - size) / (from - size) - start } else { (to - size) / 2.0 - start };
    let less = (shift(whole.x, whole.w, from.0, to.0), shift(whole.y, whole.h, from.1, to.1));
    for (r, of) in groups(all) {
        let dx = if more.0 >= 0.0 { more.0 * edge(r.x, from.0 - r.right()) } else { less.0 };
        let dy = if more.1 >= 0.0 { more.1 * edge(r.y, from.1 - r.bottom()) } else { less.1 };
        for i in of { new[i] = all[i].moved(dx.round(), dy.round()) }
    }
    new
}

fn inside(all: &[Rect], (w, h): (f32, f32)) -> bool { all.iter().all(|r| r.x >= -0.5 && r.y >= -0.5 && r.right() <= w + 0.5 && r.bottom() <= h + 0.5) }

/// Lays the widgets of one screen into its free area. Gives back how much smaller than usual they are drawn, and their places
/// in dp of that size. On the screen they were laid out for everything stays where it is. [snap] is whether nothing should lie
/// on anything else, or else only the guests keep to that.
pub fn lay(all: &[Kept], room: (f32, f32), snap: bool) -> (f32, Vec<Rect>) {
    let mine: Vec<Rect> = all.iter().filter(|k| !k.guest).map(|k| k.at).collect();
    if all.is_empty() { return (1.0, Vec::new()) }
    // What they were laid out for.
    let known = all.iter().find(|k| !k.guest && k.room[2] > 0.0).map(|k| k.room);
    let whole = if mine.is_empty() { Rect::default() } else { bounds(&mine) };
    let was = known.map_or((1.0, room), |[w, h, small]| (small, (w / small, h / small)));
    // It counts as the same screen when only a taskbar moved or changed its size.
    let near = |a: f32, b: f32| (a - b).abs() < 0.1 * a.max(b);
    let same = near(was.1.0 * was.0, room.0) && near(was.1.1 * was.0, room.1) && inside(&mine, (room.0 / was.0, room.1 / was.0));
    let from = if known.is_some() { was.1 } else { (room.0.max(whole.right() + whole.x.max(0.0)), room.1.max(whole.bottom() + whole.y.max(0.0))) };
    let start = if same || mine.is_empty() { was.0 } else { (room.0 / (whole.w + 2.0 * GAP)).min(room.1 / (whole.h + 2.0 * GAP)).min(1.0) };
    let mut small = start;
    loop {
        let area = (room.0 / small, room.1 / small);
        let grid = Grid::of(area);
        let mut moved = if small == start && same { mine.clone() } else { carry(&mine, if same { (room.0 / start, room.1 / start) } else { from }, area) };
        // On another screen the cells lie a little differently.
        if snap && !(small == start && same) {
            let on: Vec<Rect> = moved.iter().map(|r| rect(grid.left + ((r.x - grid.left) / PITCH).round() * PITCH, grid.top + ((r.y - grid.top) / PITCH).round() * PITCH, r.w, r.h)).collect();
            if inside(&on, area) && !on.iter().enumerate().any(|(i, r)| on[..i].iter().any(|o| o.meets(r))) { moved = on }
        }
        let mut next = moved.into_iter();
        let near: Vec<Rect> = all.iter().map(|k| if k.guest {
            let (w, h) = if k.room[2] > 0.0 { (k.room[0] / k.room[2], k.room[1] / k.room[2]) } else { area };
            rect(k.at.x * area.0 / w, k.at.y * area.1 / h, k.at.w, k.at.h)
        } else { next.next().unwrap_or(k.at) }).collect();
        // First those that lie well, then the others where there is room.
        let mut done: Vec<Option<Rect>> = Vec::new();
        for (k, r) in all.iter().zip(&near) { let free = !k.guest && (!snap || !done.iter().flatten().any(|d: &Rect| d.meets(r))); done.push(free.then_some(*r)) }
        let mut fits = true;
        for i in 0..done.len() {
            if done[i].is_some() { continue }
            let taken: Vec<Rect> = done.iter().flatten().copied().collect();
            let r = grid.open(near[i], &taken).filter(|r| near[i].w - r.w < PITCH / 2.0 + 1.0 && near[i].h - r.h < PITCH / 2.0 + 1.0);
            fits &= r.is_some();
            done[i] = Some(r.unwrap_or_else(|| grid.free(near[i], &taken, (1, 1))));
        }
        if fits || small * 0.94 < LEAST { return (small, done.into_iter().flatten().collect()) }
        small *= 0.94;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::RECT;

    pub const SCREENS: [(i32, i32, f32); 12] = [(1280, 720, 1.0), (1366, 768, 1.0), (1600, 900, 1.0), (1920, 1080, 1.0), (2560, 1440, 1.0), (3440, 1440, 1.0), (1080, 1920, 1.0), (1366, 768, 1.25), (1920, 1080, 1.5), (1920, 1080, 1.25), (3840, 2160, 2.0), (1024, 768, 1.0)];

    fn screen(w: i32, h: i32, scale: f32) -> Screen { Screen { name: "a".into(), area: RECT { left: 0, top: 0, right: w, bottom: h }, work: RECT { left: 0, top: 0, right: w, bottom: h - (40.0 * scale) as i32 }, scale, main: true } }

    fn good(all: &[Rect], (w, h): (f32, f32), what: &str) {
        assert!(inside(all, (w, h)), "{what}: leaves {w} x {h}: {all:?}");
        for (i, a) in all.iter().enumerate() { for b in &all[..i] { assert!(!a.meets(b), "{what}: {a:?} lies on {b:?}") } }
    }

    #[test]
    fn the_grid_lies_in_the_middle() {
        let g = Grid::of(room(&screen(1920, 1080, 1.0)));
        assert_eq!((g.cols, g.rows, g.left, g.top), (19, 10, 60.0, 52.0));
        assert_eq!(Grid::of(room(&screen(3840, 2160, 2.0))), g);
    }

    #[test]
    fn nothing_lands_on_something_else() {
        let g = Grid::of(room(&screen(1920, 1080, 1.0)));
        let there = g.cell(3, 3, 4, 3);
        let r = g.free(there, &[there], (1, 1));
        assert!(!r.meets(&there));
        assert!((r.x - there.x).hypot(r.y - there.y) <= 3.0 * PITCH + 1.0);
        assert_eq!(g.free(there.moved(20.0, -30.0), &[], (1, 1)), there);
        // It gets smaller where only a little room is left.
        let full = g.cell(2, 0, 17, 10);
        assert_eq!(g.free(there, &[full], (1, 1)).w, span(2));
    }

    #[test]
    fn every_size_fits_the_middle() {
        for s in [screen(1920, 1080, 1.0), screen(1366, 768, 1.0), screen(2560, 1440, 1.25)] {
            let (w, h) = room(&s);
            let g = Grid::of((w, h));
            for cols in 1..=g.cols.min(6) { for rows in 1..=g.rows.min(4) {
                let there = rect((w - span(cols)) / 2.0 + 20.0, (h - span(rows)) / 2.0 - 20.0, span(cols), span(rows));
                let (x, y) = g.free(there, &[], (1, 1)).middle();
                assert!((x - w / 2.0).abs() < 0.1 && (y - h / 2.0).abs() < 0.1, "{cols} {rows} {x} {y}");
            } }
        }
    }

    /// Every ready setup on every screen, and each of those carried to every other screen.
    #[test]
    fn ready_setups_fit_every_screen() {
        let plans: Vec<(&str, &[Plan])> = crate::sets::PLANS.iter().map(|p| (p.0, p.1)).chain([("first", crate::desk::FIRST)]).collect();
        for (name, places) in plans {
            for (w, h, scale) in SCREENS {
                let r = room(&screen(w, h, scale));
                let (small, all) = plan(places, r, scale);
                let what = format!("{name} on {w}x{h} at {scale}: {} of {} at {small:.2}", all.len(), places.len());
                println!("{what}");
                good(&all, (r.0 / small, r.1 / small), &what);
                // Nothing is lost on a common screen, and nothing changes on a large one.
                assert!(all.len() + 2 >= places.len() && (r.1 < 650.0 || all.len() == places.len()), "{what}");
                if r.0 >= 1900.0 && r.1 >= 1000.0 { assert_eq!((small, all.len()), (1.0, places.len()), "{what}") }
                let kept: Vec<Kept> = all.iter().map(|a| Kept { at: *a, room: [r.0, r.1, small], guest: false }).collect();
                assert_eq!(lay(&kept, r, true), (small, all.clone()), "{what}");
                for (w, h, scale) in SCREENS {
                    let to = room(&screen(w, h, scale));
                    for snap in [true, false] {
                        let (small, there) = lay(&kept, to, snap);
                        let what = format!("{what}, to {w}x{h} at {scale}: {small:.2}");
                        good(&there, (to.0 / small, to.1 / small), &what);
                        // Once kept there, it stays like that.
                        let again: Vec<Kept> = there.iter().map(|a| Kept { at: *a, room: [to.0, to.1, small], guest: false }).collect();
                        assert_eq!(lay(&again, to, snap), (small, there), "{what}");
                    }
                }
            }
        }
    }

    /// As it was before the area was kept: only places, some of them outside, and guests from a screen that was unplugged.
    #[test]
    fn old_and_foreign_widgets_find_room() {
        let g = Grid::of((1920.0, 1040.0));
        let old: Vec<Kept> = [g.cell(0, 0, 6, 4), g.cell(15, 0, 4, 3), g.cell(15, 3, 4, 2), g.cell(15, 5, 2, 2), g.cell(17, 5, 2, 2), g.cell(5, 8, 5, 2)].map(|at| Kept { at, room: [0.0; 3], guest: false }).into();
        assert_eq!(lay(&old, (1920.0, 1040.0), true), (1.0, old.iter().map(|k| k.at).collect()));
        for (w, h, scale) in SCREENS {
            let to = room(&screen(w, h, scale));
            let (small, there) = lay(&old, to, true);
            good(&there, (to.0 / small, to.1 / small), &format!("old on {w}x{h}"));
            let mut both = old.clone();
            both.extend(old.iter().map(|k| Kept { guest: true, ..*k }));
            let (small, there) = lay(&both, to, true);
            good(&there, (to.0 / small, to.1 / small), &format!("two screens on {w}x{h} at {small}"));
        }
        // One on another, as older versions could leave them.
        let twice = [old[0], old[0]];
        let (small, there) = lay(&twice, (1366.0, 728.0), true);
        good(&there, (1366.0 / small, 728.0 / small), "twice");
        assert_eq!(small, 1.0);
        // A person who does without the grid may do that on purpose.
        assert_eq!(lay(&twice, (1366.0, 728.0), false).1, [old[0].at, old[0].at]);
    }

    #[test]
    fn groups_keep_to_their_edges() {
        let (from, to) = ((1920.0, 1040.0), (2560.0, 1400.0));
        let g = Grid::of(from);
        let all = [g.cell(0, 0, 4, 4), g.cell(0, 4, 4, 4), g.cell(15, 0, 4, 3), g.cell(7, 8, 5, 1)];
        let new = carry(&all, from, to);
        assert_eq!((new[0], new[1]), (all[0], all[1]));
        assert_eq!(to.0 - new[2].right(), from.0 - all[2].right());
        assert_eq!((new[3].middle().0, to.1 - new[3].bottom()), (1280.0, from.1 - all[3].bottom()));
    }
}
