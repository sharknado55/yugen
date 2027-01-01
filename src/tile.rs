//! Windows that share the screen among themselves, in the manner of Hyprland: a new one takes half of the one in use, and the
//! others make room. Every window stays a normal one of Windows, it is only told where to lie. A rim of light lies around the one in use.

use crate::geo::{rect, Rect, Step};
use crate::gpu::*;
use crate::motion::*;
use crate::store::{Lay, Layout};
use crate::{tasks, App};
use std::collections::HashMap;
use windows::core::Result;
use windows::Win32::Foundation::{E_ACCESSDENIED, HWND, POINT, RECT};
use windows::Win32::Graphics::DirectComposition::IDCompositionTarget;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::*;

/// A window, or a place that is cut in two.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Win(isize),
    Cut {
        /// Whether the second one lies below the first. Without a choice the longer side is cut.
        down: Option<bool>,
        /// How much of the place the first one has. With nothing here all windows along the cuts get the same.
        part: f32,
        one: Box<Node>,
        two: Box<Node>,
    },
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way { Left, Right, Up, Down }

/// What the keys ask for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Turn {
    /// Closes the window in use.
    Close,
    OnOff,
    /// The next layout.
    Next,
    /// To the window on that side.
    Go(Way),
    /// Changes places with it.
    Move(Way),
    /// Pushes the line between two windows.
    Push(Way),
    /// Out of the others, or back between them.
    Loose,
    /// Side by side becomes one below the other. In the master layout the window becomes the main one.
    Cut,
}

/// What a place needs to know about the windows in it: whether each can be seen, and how small it can be.
pub struct About<'a> { pub alive: &'a dyn Fn(isize) -> bool, pub least: &'a dyn Fn(isize) -> (f32, f32), pub gap: f32 }

impl Node {
    pub fn wins(&self, out: &mut Vec<isize>) {
        match self { Node::Win(w) => out.push(*w), Node::Cut { one, two, .. } => { one.wins(out); two.wins(out) } }
    }

    pub fn has(&self, w: isize) -> bool { match self { Node::Win(a) => *a == w, Node::Cut { one, two, .. } => one.has(w) || two.has(w) } }

    fn awake(&self, a: &About) -> bool { match self { Node::Win(w) => (a.alive)(*w), Node::Cut { one, two, .. } => one.awake(a) || two.awake(a) } }

    /// How small all of it can be in a place like this.
    fn least(&self, r: Rect, a: &About) -> (f32, f32) {
        match self {
            Node::Win(w) => if (a.alive)(*w) { (a.least)(*w) } else { (0.0, 0.0) },
            Node::Cut { one, two, .. } => {
                if !one.awake(a) { return two.least(r, a) }
                if !two.awake(a) { return one.least(r, a) }
                let (x, y, down) = self.halves(r, a, false);
                let (p, q) = (one.least(x, a), two.least(y, a));
                if down { (p.0.max(q.0), p.1 + q.1 + a.gap) } else { (p.0 + q.0 + a.gap, p.1.max(q.1)) }
            }
        }
    }

    /// Among how many of the same size a place along these cuts is shared.
    fn units(&self, along: bool, a: &About) -> f32 {
        match self { Node::Cut { down: Some(d), part, one, two } if *d == along && *part <= 0.0 => one.units(along, a) + two.units(along, a), n => n.awake(a) as i32 as f32 }
    }

    /// Where the two halves lie. [minds] is whether nobody should get less than it needs.
    fn halves(&self, r: Rect, a: &About, minds: bool) -> (Rect, Rect, bool) {
        let Node::Cut { down, part, one, two } = self else { return (r, r, false) };
        let down = down.unwrap_or_else(|| {
            // Where both don't fit beside each other, they may still fit one below the other.
            let (p, q) = (one.least(r, a), two.least(r, a));
            let (beside, below) = (p.0 + q.0 + a.gap <= r.w, p.1 + q.1 + a.gap <= r.h);
            if beside != below { below } else { r.h > r.w }
        });
        let whole = (if down { r.h } else { r.w } - a.gap).max(2.0);
        let cut = |at: f32| if down { (rect(r.x, r.y, r.w, at), rect(r.x, r.y + at + a.gap, r.w, whole - at)) } else { (rect(r.x, r.y, at, r.h), rect(r.x + at + a.gap, r.y, whole - at, r.h)) };
        let mut at = if *part > 0.0 { whole * part } else {
            let (m, n) = (one.units(down, a).max(1.0), two.units(down, a).max(1.0));
            (whole + a.gap - a.gap * (m + n - 1.0)) / (m + n) * m + a.gap * (m - 1.0)
        }.round();
        if minds {
            let (x, y) = cut(at);
            let side = |l: (f32, f32)| if down { l.1 } else { l.0 };
            let (p, q) = (side(one.least(x, a)), side(two.least(y, a)));
            // With too little room for both each one gives the same.
            at = if p + q > whole { whole * p / (p + q).max(1.0) } else { at.clamp(p, whole - q) }.round();
        }
        let (x, y) = cut(at);
        (x, y, down)
    }

    /// Where everything lies that can be seen. What can't leaves its place to the others, but keeps it for later.
    pub fn lay(&self, r: Rect, a: &About, out: &mut Vec<(isize, Rect)>) {
        match self {
            Node::Win(w) => if (a.alive)(*w) { out.push((*w, r)) },
            Node::Cut { one, two, .. } => match (one.awake(a), two.awake(a)) {
                (true, true) => { let (x, y, _) = self.halves(r, a, true); one.lay(x, a, out); two.lay(y, a, out) }
                (true, false) => one.lay(r, a, out),
                (false, true) => two.lay(r, a, out),
                _ => {}
            },
        }
    }

    /// Cuts the place of [beside] in two. Gives back whether that is in here.
    pub fn put(&mut self, beside: isize, new: isize, down: Option<bool>, first: bool) -> bool {
        match self {
            Node::Win(w) if *w == beside => {
                let (old, new) = (Box::new(Node::Win(*w)), Box::new(Node::Win(new)));
                *self = if first { Node::Cut { down, part: 0.5, one: new, two: old } } else { Node::Cut { down, part: 0.5, one: old, two: new } };
                true
            }
            Node::Win(_) => false,
            Node::Cut { one, two, .. } => one.put(beside, new, down, first) || two.put(beside, new, down, first),
        }
    }

    /// Without this window. Its neighbour gets the place.
    pub fn without(self, w: isize) -> Option<Node> {
        match self {
            Node::Win(a) => (a != w).then_some(Node::Win(a)),
            Node::Cut { down, part, one, two } => match (one.without(w), two.without(w)) {
                (Some(one), Some(two)) => Some(Node::Cut { down, part, one: Box::new(one), two: Box::new(two) }),
                (one, two) => one.or(two),
            },
        }
    }

    pub fn swap(&mut self, a: isize, b: isize) {
        match self { Node::Win(w) => *w = if *w == a { b } else if *w == b { a } else { *w }, Node::Cut { one, two, .. } => { one.swap(a, b); two.swap(a, b) } }
    }

    /// Asks each place around [w], the smallest first, until one of them did what was wanted. The question gets the choice and
    /// the part of that place, whether it is cut into an upper and a lower one, where it lies, and whether [w] is in the first.
    fn around(&mut self, r: Rect, a: &About, w: isize, ask: &mut dyn FnMut(&mut Option<bool>, &mut f32, bool, Rect, bool) -> bool) -> bool {
        if !self.has(w) { return false }
        let (x, y, cut) = self.halves(r, a, true);
        let Node::Cut { down, part, one, two } = self else { return false };
        let (i, j) = (one.awake(a), two.awake(a));
        let first = one.has(w);
        let (x, y) = if i && j { (x, y) } else { (r, r) };
        if if first { one.around(x, a, w, ask) } else { two.around(y, a, w, ask) } { return true }
        i && j && ask(down, part, cut, r, first)
    }

    /// Every cut stays the way it is now, however the places change.
    fn settle(&mut self, r: Rect, a: &About) {
        let (x, y, cut) = self.halves(r, a, true);
        let Node::Cut { down, one, two, .. } = self else { return };
        let (i, j) = (one.awake(a), two.awake(a));
        if i && j { *down = Some(cut) }
        let (x, y) = if i && j { (x, y) } else { (r, r) };
        one.settle(x, a);
        two.settle(y, a);
    }

    /// Moves one side of a window to [to], by moving the line there. False when the screen ends there.
    pub fn pull(&mut self, r: Rect, a: &About, w: isize, side: Way, to: f32) -> bool {
        self.settle(r, a);
        let gap = a.gap;
        self.around(r, a, w, &mut |_, part, down, r, first| {
            if down != matches!(side, Way::Up | Way::Down) || first != matches!(side, Way::Right | Way::Down) { return false }
            let (from, whole) = if down { (r.y, r.h - gap) } else { (r.x, r.w - gap) };
            *part = ((to - from - if first { 0.0 } else { gap }) / whole.max(1.0)).clamp(0.08, 0.92);
            true
        })
    }

    pub fn turn(&mut self, r: Rect, a: &About, w: isize) -> bool { self.around(r, a, w, &mut |down, _, now, _, _| { *down = Some(!now); true }) }

    /// Windows that lie beside each other already stay like that. Nothing when they lie on each other.
    pub fn found(all: &[(isize, Rect)]) -> Option<Node> {
        if let [(w, _)] = all { return Some(Node::Win(*w)) }
        for down in [false, true] {
            let side = |r: &Rect| if down { (r.y, r.bottom()) } else { (r.x, r.right()) };
            let mut ends: Vec<f32> = all.iter().map(|a| side(&a.1).1).collect();
            ends.sort_by(f32::total_cmp);
            for end in ends {
                let (one, two): (Vec<(isize, Rect)>, Vec<(isize, Rect)>) = all.iter().copied().partition(|a| side(&a.1).1 <= end + 2.0);
                // A few pixels may lie on each other, as the edges of windows do.
                if two.is_empty() || two.iter().any(|a| side(&a.1).0 < end - 12.0) { continue }
                let (from, to) = all.iter().fold((f32::MAX, f32::MIN), |m, a| (m.0.min(side(&a.1).0), m.1.max(side(&a.1).1)));
                let next = two.iter().map(|a| side(&a.1).0).fold(f32::MAX, f32::min);
                let part = (((end + next) / 2.0 - from) / (to - from).max(1.0)).clamp(0.08, 0.92);
                return Some(Node::Cut { down: Some(down), part, one: Box::new(Node::found(&one)?), two: Box::new(Node::found(&two)?) });
            }
        }
        None
    }
}

/// Windows beside each other or below each other, all of the same size.
fn chain(mut all: Vec<Node>, down: bool) -> Option<Node> {
    let mut whole = all.pop()?;
    while let Some(one) = all.pop() { whole = Node::Cut { down: Some(down), part: 0.0, one: Box::new(one), two: Box::new(whole) } }
    Some(whole)
}

/// How a layout shares a place among these windows. [tall] is a place that stands upright.
fn shape(layout: Layout, wins: &[isize], share: f32, tall: bool) -> Option<Node> {
    let each = |w: &[isize]| w.iter().map(|w| Node::Win(*w)).collect::<Vec<_>>();
    match layout {
        Layout::Master => {
            let (first, rest) = wins.split_first()?;
            Some(match chain(each(rest), !tall) { None => Node::Win(*first), Some(stack) => Node::Cut { down: Some(tall), part: share, one: Box::new(Node::Win(*first)), two: Box::new(stack) } })
        }
        Layout::Columns => chain(each(wins), tall),
        Layout::Grid => {
            let n = wins.len();
            let rows = (n as f32).sqrt().ceil().max(1.0) as usize;
            // The first columns have one less when it doesn't come out even.
            let less = rows * rows - n;
            let (mut all, mut from) = (Vec::new(), 0);
            for i in 0..rows {
                let much = (rows - less / rows - (i < less % rows) as usize).min(n - from);
                if let Some(c) = chain(each(&wins[from..from + much]), !tall) { all.push(c) }
                from += much;
            }
            chain(all, tall)
        }
        _ => {
            let mut all = wins.iter();
            let mut last = *all.next()?;
            let mut tree = Node::Win(last);
            for w in all { tree.put(last, *w, None, false); last = *w }
            Some(tree)
        }
    }
}

/// Where so many windows lie in a layout, for the small pictures of it.
pub fn sample(layout: Layout, n: usize, room: Rect, gap: f32) -> Vec<Rect> {
    if layout == Layout::Drift {
        return [(0.04, 0.08, 0.5, 0.56), (0.4, 0.3, 0.54, 0.6), (0.18, 0.42, 0.42, 0.5), (0.52, 0.06, 0.4, 0.44)][..n.min(4)].iter().map(|r| rect(room.x + r.0 * room.w, room.y + r.1 * room.h, r.2 * room.w, r.3 * room.h)).collect();
    }
    let wins: Vec<isize> = (0..n as isize).collect();
    let mut out = Vec::new();
    if let Some(t) = shape(layout, &wins, 0.58, false) { t.lay(room, &About { alive: &|_| true, least: &|_| (0.0, 0.0), gap }, &mut out) }
    out.sort_by_key(|o| o.0);
    out.into_iter().map(|o| o.1).collect()
}

/// When another layout was chosen, for the small pictures of them: the one before and the one Win + T went to then, when that
/// was, and when the change before was.
#[derive(Clone, Copy)]
struct Turned { before: Layout, last: Layout, at: f32, old: f32 }
thread_local!(static TURNED: std::cell::Cell<Turned> = const { std::cell::Cell::new(Turned { before: Layout::Drift, last: Layout::Dwindle, at: -60.0, old: -60.0 }) });

/// How long a picture of a layout stays the same before a window comes or goes, and how long that takes.
const BEAT: f32 = 1.3;
const SETTLES: f32 = 0.95;

fn clock() -> f32 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    (START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64() % 7800.0) as f32
}

/// How long until the small pictures move again. Nothing while they do.
pub fn show_rests() -> Option<u64> {
    if !MOVES.get() { return Some(60_000) }
    let into = (clock() - TURNED.get().at).rem_euclid(BEAT);
    (into > SETTLES).then(|| ((BEAT - into) * 1000.0) as u64 + 4)
}

/// How far a spring is after some time.
fn swing((damping, stiffness): Kind, t: f32) -> f32 {
    let w = stiffness.sqrt();
    let d = damping.min(0.999);
    let fast = w * (1.0 - d * d).sqrt();
    1.0 - (-d * w * t).exp() * ((fast * t).cos() + d * w / fast * (fast * t).sin())
}

fn mix(a: Rect, b: Rect, t: f32) -> Rect { rect(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t, a.w + (b.w - a.w) * t, a.h + (b.h - a.h) * t) }

/// Four windows of a small desktop, and how much of each can be seen. On the chosen one they come and go since [t] seconds ago.
/// The last number is which of them is in use.
fn scene(layout: Layout, lives: bool, t: f32, room: Rect, gap: f32, kind: Kind) -> ([(Rect, f32); 4], usize) {
    let many = [4, 3, 2, 1, 2, 3];
    let k = (t.max(0.0) / BEAT) as usize;
    let (was, is) = if lives && k > 0 { (many[(k + 5) % 6], many[k % 6]) } else { (4, 4) };
    let far = swing(kind, t.max(0.0) % BEAT);
    let (a, b) = (sample(layout, was, room, gap), sample(layout, is, room, gap));
    let less = |r: Rect, by: f32| rect(r.x + r.w * by / 2.0, r.y + r.h * by / 2.0, r.w * (1.0 - by), r.h * (1.0 - by));
    let fourth = sample(layout, 4, room, gap);
    let all = std::array::from_fn(|i| match (a.get(i), b.get(i)) {
        (Some(a), Some(b)) => (mix(*a, *b, far), 1.0),
        (None, Some(b)) => (less(*b, (1.0 - far) * 0.3), far.clamp(0.0, 1.0)),
        (Some(a), None) => (less(*a, far.min(1.0) * 0.2), (1.0 - far * 1.6).clamp(0.0, 1.0)),
        _ => (fourth[i], 0.0),
    });
    (all, is - 1)
}

/// A small desktop with windows, as they lie in this layout. [wide] is the one that stands for all layouts.
pub fn show(p: &mut Painter, pic: Rect, layout: Layout, wide: bool, order: &crate::store::Order, accent: Color) {
    let t = TURNED.get();
    let now = clock();
    let small = (pic.w / 190.0).min(1.3);
    // The wallpaper, and the bar.
    let (a, c) = (bright(accent), next_hue(accent));
    let deep = |c: Color, by: f32| Color { r: c.r * by, g: c.g * by, b: c.b * by, a: 1.0 };
    p.wash(pic, 0.0, (pic.x, pic.y), (pic.right(), pic.bottom()), &[(0.0, deep(a, 0.62)), (1.0, deep(c, 0.3))]);
    p.disc(pic.x + pic.w * 0.95, pic.y + pic.h * 0.1, pic.w * 0.42, alpha(c, 0.3));
    p.disc(pic.x + pic.w * 0.16, pic.bottom() + pic.h * 0.12, pic.w * 0.4, alpha(a, 0.28));
    let pill = rect(pic.x + pic.w * 0.34, pic.bottom() - 9.0 * small, pic.w * 0.32, 4.5 * small);
    p.fill(pill, pill.h / 2.0, white(0.5));
    let side = 6.0 * small;
    let room = rect(pic.x + side, pic.y + side, pic.w - 2.0 * side, pill.y - pic.y - side - 5.0 * small);
    let (gap, round) = (4.0 * small, (5.0 * small).max(2.5));
    let kind = order.glide();
    let on = |chosen: Layout| if wide { chosen != Layout::Drift } else { chosen == layout };
    let (mut all, front) = scene(layout, on(order.layout) && MOVES.get(), now - t.at, room, gap, kind);
    // What was chosen before comes to rest, and another layout flows into this one.
    if MOVES.get() && (0.0..SETTLES).contains(&(now - t.at)) {
        let old = scene(if wide { t.last } else { layout }, on(t.before), now - t.old, room, gap, kind).0;
        let far = swing(kind, now - t.at);
        for (n, o) in all.iter_mut().zip(old) { *n = (mix(o.0, n.0, far), (o.1 + (n.1 - o.1) * far).clamp(0.0, 1.0)) }
    }
    for (i, (r, much)) in all.into_iter().enumerate() {
        if much < 0.01 || r.w < 2.0 || r.h < 2.0 { continue }
        let front = i == front;
        p.fill(rect(r.x - 1.0, r.y + 1.0, r.w + 2.0, r.h + 2.5), round + 1.0, rgb(0x080A12, 0.2 * much));
        p.fill(r, round, alpha(deep(a, 0.34), 0.86 * much));
        let (top, low) = if front { (alpha(a, 0.95 * much), alpha(c, 0.6 * much)) } else { (white(0.34 * much), white(0.12 * much)) };
        p.wash(r, round, (r.x, r.y), (r.right(), r.bottom()), &[(0.0, top), (1.0, low)]);
        p.frame(r, round, white(if front { 0.75 } else { 0.3 } * much), if front { 1.2 } else { 0.8 });
        if small > 0.7 && r.w > 30.0 && r.h > 18.0 { for d in 0..3 { p.disc(r.x + 7.0 * small + d as f32 * 5.5 * small, r.y + 7.0 * small, 1.6 * small, white(0.7 * much)) } }
    }
}

/// The nearest place on that side.
pub fn beside(all: &[(isize, Rect)], from: Rect, way: Way) -> Option<isize> {
    let (x, y) = from.middle();
    let far = |r: &Rect| {
        let (a, b) = r.middle();
        let (ahead, aside) = match way { Way::Left => (from.x - r.right(), b - y), Way::Right => (r.x - from.right(), b - y), Way::Up => (from.y - r.bottom(), a - x), Way::Down => (r.y - from.bottom(), a - x) };
        // What lies next to it counts before what is only on the same side of the screen.
        let level = if matches!(way, Way::Left | Way::Right) { r.y < from.bottom() && from.y < r.bottom() } else { r.x < from.right() && from.x < r.right() };
        (ahead > -12.0).then_some(ahead + aside.abs() * 0.5 + if level { 0.0 } else { 1e5 })
    };
    all.iter().filter_map(|(w, r)| far(r).map(|f| (*w, f))).min_by(|a, b| a.1.total_cmp(&b.1)).map(|a| a.0)
}

/// What becomes of a window that is let go above another one: both change places, or that one is cut on this side.
fn landing(cell: Rect, x: f32, y: f32) -> Option<Way> {
    let (a, b) = ((x - cell.x) / cell.w.max(1.0), (y - cell.y) / cell.h.max(1.0));
    let sides = [(a, Way::Left), (1.0 - a, Way::Right), (b, Way::Up), (1.0 - b, Way::Down)];
    sides.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).filter(|s| s.0 < 0.27).map(|s| s.1)
}

/// Where the pointer is. While trying things out only the one that was asked for counts.
fn pointer() -> Option<(i32, i32)> {
    if !crate::pretended().is_empty() { return POINTER.with(|p| p.get()) }
    let mut at = POINT::default();
    unsafe { let _ = GetCursorPos(&mut at); }
    Some((at.x, at.y))
}
thread_local! { pub static POINTER: std::cell::Cell<Option<(i32, i32)>> = const { std::cell::Cell::new(None) }; }

/// How far a place on the screen is from [r], 0 inside of it.
fn away(r: Rect, x: f32, y: f32) -> f32 { (r.x - x).max(x - r.right()).max(0.0).hypot((r.y - y).max(y - r.bottom()).max(0.0)) }

fn half(cell: Rect, side: Option<Way>) -> Rect {
    match side {
        None => cell,
        Some(Way::Left) => rect(cell.x, cell.y, cell.w / 2.0, cell.h),
        Some(Way::Right) => rect(cell.x + cell.w / 2.0, cell.y, cell.w / 2.0, cell.h),
        Some(Way::Up) => rect(cell.x, cell.y, cell.w, cell.h / 2.0),
        Some(Way::Down) => rect(cell.x, cell.y + cell.h / 2.0, cell.w, cell.h / 2.0),
    }
}

// What Windows says about a window.

fn handle(w: isize) -> HWND { HWND(w as *mut _) }
fn sides(r: RECT) -> [i32; 4] { [r.left, r.top, r.right, r.bottom] }
fn place_of(w: isize) -> Option<[i32; 4]> { let mut r = RECT::default(); unsafe { GetWindowRect(handle(w), &mut r).is_ok().then_some(sides(r)) } }

/// What decides how many clear pixels a window has, as far as Windows can say at once: its style, whether it is maximized, and its scale.
type Frame = (isize, isize, bool, u32);

/// The clear pixels of each window, as they were when it lay in its place. None while Windows is asked.
static RIMS: std::sync::Mutex<Option<HashMap<(isize, Frame), Option<[i32; 4]>>>> = std::sync::Mutex::new(None);

fn frame_of(w: isize) -> Frame { let h = handle(w); unsafe { (GetWindowLongPtrW(h, GWL_STYLE), GetWindowLongPtrW(h, GWL_EXSTYLE) & !(WS_EX_TOPMOST.0 as isize), IsZoomed(h).as_bool(), windows::Win32::UI::HiDpi::GetDpiForWindow(h)) } }

/// Windows answers this only when it has time, which can take longer than six pictures while something opens or closes.
fn asked_of(w: isize) -> Option<[i32; 4]> {
    let mut r = RECT::default();
    unsafe { DwmGetWindowAttribute(handle(w), DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, size_of::<RECT>() as u32).ok()?; }
    (r.right > r.left).then_some(sides(r)).or_else(|| place_of(w))
}

/// What can be seen of it. Windows 10 and 11 add a few clear pixels to most windows, where the pointer can take their edge.
pub fn seen_of(w: isize) -> Option<[i32; 4]> {
    if unsafe { IsIconic(handle(w)) }.as_bool() { return asked_of(w) }
    let (p, r) = (place_of(w)?, rims(w));
    Some([p[0] + r[0], p[1] + r[1], p[2] - r[2], p[3] - r[3]])
}

/// The clear pixels on each side. They stay the same, so Windows is asked only once, when the window lies in its place. Until then it is
/// taken to have as many as others of its kind, or as Windows gives to every window.
fn rims(w: isize) -> [i32; 4] {
    let frame = frame_of(w);
    if let Some(r) = RIMS.lock().unwrap().as_ref().and_then(|all| all.get(&(w, frame)).copied().flatten().or_else(|| all.iter().find_map(|(k, r)| r.filter(|_| k.1 == frame)))) { return r }
    // Only windows whose size can be changed have any, and a maximized one has its own.
    if frame.2 { let r = between(w); RIMS.lock().unwrap().get_or_insert_with(HashMap::new).insert((w, frame), Some(r)); return r }
    if frame.0 as u32 & WS_THICKFRAME.0 == 0 { return [0; 4] }
    let n = (7.0 * frame.3 as f32 / 96.0).round() as i32;
    [n, 0, n, n]
}

/// What lies between the edges that Windows knows and those that can be seen.
fn between(w: isize) -> [i32; 4] {
    let (Some(a), Some(b)) = (place_of(w), asked_of(w)) else { return [0; 4] };
    let r = [b[0] - a[0], b[1] - a[1], a[2] - b[2], a[3] - b[3]];
    // While Windows opens it, these can be anything.
    if r.iter().all(|n| (0..40).contains(n)) { r } else { [0; 4] }
}

/// Asks for them beside everything else, now that the window lies in its place.
fn gauge(w: isize) {
    let key = (w, frame_of(w));
    let mut all = RIMS.lock().unwrap();
    let all = all.get_or_insert_with(HashMap::new);
    if all.contains_key(&key) { return }
    if all.len() > 300 { all.retain(|k, _| unsafe { IsWindow(handle(k.0)) }.as_bool()) }
    all.insert(key, None);
    crate::aside(move || {
        let r = between(w);
        if let Some(all) = RIMS.lock().unwrap().as_mut() { all.insert(key, Some(r)); }
        crate::send(crate::Mail::Rims(w));
    });
}

fn to_rect(s: [i32; 4]) -> Rect { rect(s[0] as f32, s[1] as f32, (s[2] - s[0]) as f32, (s[3] - s[1]) as f32) }

/// Whether it can lie between others. One that can't change its size, lies on top of all or has the whole screen can't.
fn fits(w: isize) -> bool {
    let h = handle(w);
    let (style, more) = unsafe { (GetWindowLongPtrW(h, GWL_STYLE) as u32, GetWindowLongPtrW(h, GWL_EXSTYLE) as u32) };
    tasks::belongs(h) && style & WS_THICKFRAME.0 != 0 && more & WS_EX_TOPMOST.0 == 0
}

/// It lies above all others, and so above the corners and the light too.
fn on_top(w: isize) -> bool { unsafe { GetWindowLongPtrW(handle(w), GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 } }

/// One of Yugen's own.
fn mine(w: isize) -> bool { let mut process = 0; unsafe { GetWindowThreadProcessId(handle(w), Some(&mut process)); } process == std::process::id() }

fn awake(w: isize) -> bool { let h = handle(w); tasks::shown(h) && !unsafe { IsIconic(h) }.as_bool() }

/// Puts it there without waiting for it. False when Windows doesn't allow that, as with programs that run as administrator.
fn place(w: isize, to: [i32; 4], same: bool) -> bool {
    unsafe {
        let how = SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS | SWP_NOOWNERZORDER | if same { SWP_NOSIZE } else { SET_WINDOW_POS_FLAGS(0) };
        !SetWindowPos(handle(w), None, to[0], to[1], to[2] - to[0], to[3] - to[1], how).is_err_and(|e| e.code() == E_ACCESSDENIED)
    }
}

/// How far what Windows remembers of a place lies from where that is on the screen. It counts from the corner that the taskbar leaves free.
fn shifted(w: isize) -> (i32, i32) { match (tasks::whole_screen(handle(w)), tasks::work_of(handle(w))) { (Some(a), Some(b)) => (b.left - a.left, b.top - a.top), _ => (0, 0) } }

/// Where a window lies before it is tiled.
fn lay_of(w: isize, place: [i32; 4], whole: bool) -> Lay {
    let mut full = place_of(w).unwrap_or(place);
    let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    if whole && unsafe { GetWindowPlacement(handle(w), &mut p) }.is_ok() {
        let (r, (x, y)) = (sides(p.rcNormalPosition), shifted(w));
        full = [r[0] + x, r[1] + y, r[2] + x, r[3] + y];
    }
    Lay { program: program(w), place, full, whole, tile: [0; 4] }
}

/// Whether a window that lies there opened in the tile it had the last time. Some only come in certain sizes.
fn in_tile(l: &Lay, s: [i32; 4]) -> bool { (0..4).all(|i| (l.tile[i] - s[i]).abs() <= if i < 2 { 3 } else { 40 }) }

/// Tells Windows where a minimized or maximized one lies when it is a window again. It stays minimized, or becomes maximized.
fn lay_back(w: isize, l: &Lay, small: bool) {
    let (x, y) = shifted(w);
    let p = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32, flags: if l.whole { WPF_ASYNCWINDOWPLACEMENT | WPF_RESTORETOMAXIMIZED } else { WPF_ASYNCWINDOWPLACEMENT },
        showCmd: if small { SW_SHOWMINNOACTIVE } else { SW_SHOWMAXIMIZED }.0 as u32,
        rcNormalPosition: RECT { left: l.full[0] - x, top: l.full[1] - y, right: l.full[2] - x, bottom: l.full[3] - y }, ..Default::default()
    };
    unsafe { let _ = SetWindowPlacement(handle(w), &p); }
}

/// A window on its way to its place.
struct Seat {
    at: [Spring; 4],
    rims: [i32; 4],
    /// They were looked at again in its place. A maximized window has others.
    gauged: bool,
    /// Where it was sent last, and where it was then. The next step waits for an answer, so that a slow program is not flooded.
    asked: Option<([i32; 4], [i32; 4])>,
    waits: u8,
    /// It lies there, as well as it can.
    still: bool,
    /// Smaller than this it does not get.
    least: (f32, f32),
    /// How often it went somewhere else by itself.
    fought: (u8, std::time::Instant),
    /// How much of a new one is there already.
    pop: Spring,
    /// It was there before and goes to its place from where it is. A new one comes up in its place.
    glides: bool,
    /// It opened just now. Most programs show an empty white window before they have drawn anything.
    fresh: bool,
    /// Since when it is kept out of sight for that reason.
    veil: Option<std::time::Instant>,
}

impl Seat {
    fn new(w: isize, kind: Kind, glides: bool) -> Option<Seat> {
        let s = seen_of(w)?;
        Some(Seat { at: s.map(|v| Spring { fine: 0.3, ..Spring::far(v as f32, kind) }), rims: rims(w), asked: None, waits: 0, still: true, least: (0.0, 0.0), fought: (0, std::time::Instant::now()), gauged: false, pop: Spring::new(1.0, kind), glides, fresh: !glides, veil: None })
    }
    /// It comes up in its place.
    fn come(&mut self, to: Rect) {
        for (s, t) in self.at.iter_mut().zip([to.x, to.y, to.right(), to.bottom()]) { s.jump(t.round()) }
        self.pop.jump(0.0);
        (self.pop.goal, self.still) = (1.0, false);
    }
    fn go(&mut self, to: Rect) {
        let to = [to.x.round(), to.y.round(), to.right().round(), to.bottom().round()];
        if self.at.iter().zip(to).all(|(s, t)| s.goal == t) { return }
        for (s, t) in self.at.iter_mut().zip(to) { s.goal = t }
        (self.still, self.gauged) = (false, false);
    }
    /// From where it really is.
    fn from(&mut self, w: isize) { if let Some(s) = seen_of(w) { for (a, s) in self.at.iter_mut().zip(s) { let goal = a.goal; a.jump(s as f32); a.goal = goal } self.rims = rims(w); self.asked = None; (self.still, self.gauged) = (false, false) } }
}

/// Whether nothing is drawn yet: as good as all of it has one colour. Right after a window got its size, parts of it are plain black
/// beside the white, so these two say nothing. Letters have shades. [pixels] have four bytes each.
fn blank(pixels: &[u8]) -> bool {
    let n = pixels.len() / 4;
    if n == 0 { return true }
    let one = |i: usize| [pixels[i * 4], pixels[i * 4 + 1], pixels[i * 4 + 2]];
    let most = one(n / 3);
    let (all, other) = (0..n).step_by(7).fold((0, 0), |(a, o), i| (a + 1, o + (!matches!(one(i), [0, 0, 0] | [255, 255, 255]) && one(i).iter().zip(most).any(|(a, b)| a.abs_diff(b) > 12)) as usize));
    other * 2000 <= all
}

/// Waits beside everything else until a new window has drawn something, and says so. Looking into a window takes as long as its
/// program takes to answer, and some never answer.
fn watch(w: isize) {
    crate::aside(move || {
        let t = std::time::Instant::now();
        let (mut said, mut before) = ("gone", false);
        // It lies in its place by then, so what is seen has the right size.
        std::thread::sleep(std::time::Duration::from_millis(50));
        while let Some(place) = place_of(w) {
            let (mut r, mut at) = (RECT::default(), POINT::default());
            unsafe { let _ = (GetClientRect(handle(w), &mut r), ClientToScreen(handle(w), &mut at)); }
            let inner = RECT { left: at.x, top: at.y, right: at.x + r.right, bottom: at.y + r.bottom };
            let some = r.right > 0 && r.bottom > 0 && crate::wall::photo(handle(w), inner).is_some_and(|p| !blank(&p));
            // Right after it got its size a part can be black for a moment, so it has to be there twice.
            if some && before { said = "drawn"; break }
            before = some;
            // One with a title of its own making has not even drawn that. One with a title from Windows may just be empty.
            if t.elapsed().as_millis() > if at.y - place[1] < 8 { LONGEST } else { 1200 } { said = "still empty"; break }
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
        crate::trace(|| format!("new window {said} after {} ms", t.elapsed().as_millis()));
        crate::send(crate::Mail::Drawn(w));
    });
}
/// For how many milliseconds a window that shows nothing is kept out of sight.
const LONGEST: u128 = 2500;

/// A window that the pointer holds.
struct Held { window: isize, from: [i32; 4], whole: bool, sized: bool, onto: Option<(String, isize, Option<Way>)> }

/// Where a picture was put last, which part of its window it shows and how much of it can be seen.
type Shown = std::cell::Cell<Option<([i32; 4], [i32; 4], u8)>>;

/// While windows are on their way, pictures of them fly and the windows themselves are put in their place at once, below that. So
/// it stays smooth, however long a program takes to draw itself in a new size.
struct Fly {
    window: HWND,
    /// Everything on the screen that doesn't lie on top of all, the lowest first.
    cards: Vec<(isize, isize, Shown)>,
    area: [i32; 4],
    on: bool,
    frames: u32,
    /// For how many frames everything lay still.
    rest: u32,
}

/// Four small pieces of the wallpaper that lie on the corners of a window, so they look round.
struct Mask { window: isize, parts: [Layer; 4], drawn: [Option<[u8; 3]>; 4], size: f32, hidden: [bool; 4] }

/// Dark glass in the place of a new window that has not drawn anything yet, so its place is taken at once.
struct Sheet { window: isize, part: Layer, size: (f32, f32), at: Rect, lit: Spring }

/// A light around a window. It is drawn once, in eight pieces, and Windows stretches them.
struct Glow {
    parts: Vec<Layer>,
    drawn: Option<(Color, f32, f32, f32, f32)>,
    now: [f32; 4],
    lit: Spring,
    /// The window, or the place where the one that is held would go.
    on: isize,
    onto: Option<Rect>,
    screen: [i32; 4],
}

/// The light around the window in use, and those that still fade around the ones before it. None of them travels.
struct Ring {
    window: HWND,
    target: Option<IDCompositionTarget>,
    /// What the corners hang on, below the light.
    below: Option<Layer>,
    masks: Vec<Mask>,
    sheets: Vec<Sheet>,
    glows: Vec<Glow>,
    /// What its window covers: all screens.
    area: [i32; 4],
    there: bool,
    stale: bool,
}
/// How many can be seen at once, when one window after the other is chosen quickly.
const GLOWS: usize = 4;
/// How they light up and fade.
const FADES: Kind = (1.0, 260.0);

/// How the dark glass comes and goes.
const LAID: Kind = (1.0, 1600.0);

/// How far the light reaches.
const REACH: f32 = 17.0;
const LONG: f32 = 240.0;

pub struct Tiles {
    /// How each screen is shared.
    trees: HashMap<String, Node>,
    seats: HashMap<isize, Seat>,
    /// Where they lay before, for the way back.
    before: HashMap<isize, Lay>,
    /// Those that were taken out by hand or don't let themselves be moved.
    loose: Vec<isize>,
    /// Where each one belongs now, and on which screen.
    cells: Vec<(String, isize, Rect)>,
    last: isize,
    held: Option<Held>,
    games: crate::games::Games,
    ring: Ring,
    fly: Fly,
    /// The windows of each screen in their order, as the layout has them.
    formed: HashMap<String, Vec<isize>>,
    /// All that could be used at the last look.
    seen: Option<Vec<isize>>,
    /// The wallpaper in small: where it lies, its size and its pixels.
    pub wall: (Rect, usize, usize, Vec<u8>),
    /// Another look is planned already.
    looks: bool,
}

/// A colour a third of the way around the wheel. Grey stays grey.
fn next_hue(c: Color) -> Color {
    let (a, b) = (0.26, 0.74);
    bright(Color { r: c.r * a + c.g * 0.1 + c.b * (1.0 - a - 0.1), g: c.g * a + c.r * (1.0 - a - 0.1) + c.b * 0.1, b: c.b * b + c.g * 0.16 + c.r * (1.0 - b - 0.16), a: 1.0 })
}
fn mid(a: Color, b: Color) -> Color { Color { r: (a.r + b.r) / 2.0, g: (a.g + b.g) / 2.0, b: (a.b + b.b) / 2.0, a: 1.0 } }

impl Tiles {
    pub fn new(gpu: &Gpu, ring: HWND, fly: HWND) -> Result<Tiles> {
        let mut t = Tiles {
            trees: HashMap::new(), seats: HashMap::new(), before: HashMap::new(), loose: Vec::new(), cells: Vec::new(), last: 0, held: None, games: Default::default(), looks: false,
            formed: HashMap::new(), seen: None, wall: Default::default(), fly: Fly { window: fly, cards: Vec::new(), area: [0; 4], on: false, frames: 0, rest: 0 },
            ring: Ring { window: ring, target: None, below: None, masks: Vec::new(), sheets: Vec::new(), glows: Vec::new(), area: [0; 4], there: false, stale: false },
        };
        t.attach(gpu)?;
        Ok(t)
    }

    pub fn attach(&mut self, gpu: &Gpu) -> Result<()> {
        let (target, top) = root(gpu, self.ring.window)?;
        self.ring.below = Some(Layer::new(gpu, &top)?);
        self.ring.glows = (0..GLOWS).map(|_| Ok(Glow { parts: (0..8).map(|_| Layer::new(gpu, &top)).collect::<Result<_>>()?, drawn: None, now: [0.0; 4], lit: Spring::new(0.0, FADES), on: 0, onto: None, screen: [0; 4] })).collect::<Result<_>>()?;
        self.ring.target = Some(target);
        Ok(())
    }

    pub fn drop_layers(&mut self) { self.ring.masks.clear(); self.ring.sheets.clear(); self.ring.glows.clear(); self.ring.below = None; self.ring.target = None }

    /// The film goes on, and so do the corners that look like it.
    pub fn film(&mut self, area: Rect, s: &crate::wall::Soft) { (self.wall, self.ring.stale) = ((area, s.w, s.h, s.plain.clone()), true) }

    /// The wallpaper is another one.
    pub fn repaint(&mut self) { self.ring.stale = true }

    fn holds(&self, w: isize) -> bool { self.trees.values().any(|t| t.has(w)) }

    /// Whether a window is kept out of the others.
    pub fn is_loose(&self, w: isize) -> bool { self.loose.contains(&w) }

    fn take_out(&mut self, w: isize) {
        for (name, tree) in std::mem::take(&mut self.trees) { if let Some(t) = tree.without(w) { self.trees.insert(name, t); } }
        self.cells.retain(|c| c.1 != w);
    }
}

/// The name of the program a window belongs to, without its folder.
pub fn program(w: isize) -> String { tasks::program(handle(w)).rsplit('\\').next().unwrap_or("").to_lowercase() }

impl App {
    /// Where the windows of a screen may lie, and the room between them, in pixels.
    fn tile_room(&self, name: &str) -> (Rect, f32) {
        let s = self.screen_named(name);
        (to_rect(sides(s.work)).inset((self.st.order.edge * s.scale).round()), (self.st.order.gap * s.scale).round())
    }

    /// Looks now, and once more when things are quiet. Some windows only become what they are a moment after they opened.
    pub fn tile_soon(&mut self) {
        if !self.st.order.tiled() || self.tiles.looks { return }
        self.tiles.looks = true;
        self.after(45, crate::ui::act(|a| { a.tiles.looks = false; a.tile_look() }));
    }

    /// A window came or went.
    pub fn tile_news(&mut self, came: bool) {
        if !self.st.order.tiled() { return }
        self.tile_look();
        self.tile_soon();
        // Many get their name a moment after they can be seen, and until then they don't count.
        for late in if came { &[90, 180, 350][..] } else { &[15, 350] } { self.after(*late, crate::ui::act(|a| a.tile_soon())) }
    }

    /// A window went down to the taskbar or came back. Windows only says it is so a moment later.
    pub fn tile_sunk(&mut self) {
        if !self.st.order.tiled() { return }
        self.tile_look();
        self.after(15, crate::ui::act(|a| a.tile_look()));
        self.tile_soon();
    }

    /// Looks when one of them is no longer there to be seen.
    fn tile_gone(&mut self) { if self.tiles.cells.iter().any(|c| !awake(c.1)) { self.tile_look() } }

    fn tile_turns(&self) { let o = &self.st.order; TURNED.set(Turned { before: o.layout, last: o.last, at: clock(), old: TURNED.get().at }) }

    /// Another layout. The first one leaves the windows alone.
    pub fn tile_layout(&mut self, to: Layout) {
        if to == self.st.order.layout { return }
        self.tile_turns();
        let was = self.st.order.tiled();
        if to == Layout::Drift { if was { self.tile_on(false) } return }
        (self.st.order.layout, self.st.order.last) = (to, to);
        if !was { return self.tile_on(true) }
        self.tiles.formed.clear();
        if to == Layout::Dwindle {
            for tree in self.tiles.trees.values_mut() { let mut wins = Vec::new(); tree.wins(&mut wins); if let Some(t) = shape(to, &wins, 0.5, false) { *tree = t } }
        }
        self.tile_lay();
        self.tile_ring();
    }

    /// Something about it was changed in the settings.
    pub fn tile_tuned(&mut self) {
        self.hear_keys();
        let (kind, share) = (self.st.order.glide(), self.st.order.share);
        for s in self.tiles.seats.values_mut() { for a in &mut s.at { a.kind = kind } s.pop.kind = kind }
        if share != self.saved.order.share { for t in self.tiles.trees.values_mut() { if let (Layout::Master, Node::Cut { part, .. }) = (self.st.order.layout, t) { *part = share } } }
        self.tile_look();
    }

    /// Gives the windows of each screen the shape of the layout.
    fn tile_form(&mut self) {
        let (layout, share) = (self.st.order.layout, self.st.order.share);
        if layout == Layout::Dwindle { return }
        for (name, tree) in &mut self.tiles.trees {
            let mut wins = Vec::new();
            tree.wins(&mut wins);
            if self.tiles.formed.get(name) == Some(&wins) { continue }
            // Where the line was pulled to stays.
            let share = match (layout, &*tree, self.tiles.formed.contains_key(name)) { (Layout::Master, Node::Cut { part, .. }, true) if *part > 0.0 => *part, _ => share };
            let tall = self.screens.iter().find(|s| s.name == *name).is_some_and(|s| s.area.bottom - s.area.top > s.area.right - s.area.left);
            if let Some(t) = shape(layout, &wins, share, tall) { *tree = t }
            self.tiles.formed.insert(name.clone(), wins);
        }
    }

    /// Switched on or off.
    fn tile_on(&mut self, on: bool) {
        self.st.order.layout = if on { self.st.order.last } else { Layout::Drift };
        self.hear_keys();
        self.tiles.seen = None;
        self.tiles.formed.clear();
        if on { self.tile_look(); self.after(400, crate::ui::act(|a| a.tile_look())); return }
        let t = &mut self.tiles;
        t.trees.clear();
        t.cells.clear();
        t.loose.clear();
        t.held = None;
        for g in &mut t.ring.glows { g.lit.goal = 0.0 }
        let kind = self.st.order.glide();
        let mut before = std::mem::take(&mut t.before);
        // The uppermost comes last, because one that becomes maximized comes to the front.
        for w in tasks::pile().into_iter().rev() {
            let Some(l) = before.remove(&w) else { continue };
            // What was maximized becomes that again, the others glide back, also those that floated.
            let small = unsafe { IsIconic(handle(w)) }.as_bool();
            if l.whole || small { t.seats.remove(&w); lay_back(w, &l, small); continue }
            if !t.seats.contains_key(&w) { if let Some(seat) = Seat::new(w, kind, true) { t.seats.insert(w, seat); } }
            if let Some(seat) = t.seats.get_mut(&w) { seat.go(to_rect(l.place)) }
        }
        self.tiles_fill();
    }

    /// Finds out which windows came and went.
    pub fn tile_look(&mut self) {
        if !self.st.order.tiled() { return }
        let all = tasks::pile();
        // One that has no name yet or was not shown counts as new when it can be used.
        let seen = self.tiles.seen.replace(all.iter().copied().filter(|w| fits(*w) && awake(*w)).collect());
        let kind = self.st.order.glide();
        let (known, free) = ({ let mut k = Vec::new(); for t in self.tiles.trees.values() { t.wins(&mut k) } k }, self.st.order.free.clone());
        for w in known.iter().filter(|w| !all.contains(w)) { self.tiles.take_out(*w); self.tiles.seats.remove(w); self.tiles.before.remove(w); }
        self.tiles.loose.retain(|w| all.contains(w));
        // A screen that is gone leaves its windows to the others.
        let names: Vec<String> = self.screens.iter().map(|s| s.name.clone()).collect();
        let lost: Vec<String> = self.tiles.trees.keys().filter(|k| !names.contains(k)).cloned().collect();
        let mut new = Vec::new();
        for name in lost { if let Some(t) = self.tiles.trees.remove(&name) { t.wins(&mut new) } }
        let me = std::process::id();
        for w in &all {
            if known.contains(w) || self.tiles.loose.contains(w) || !fits(*w) || !awake(*w) { continue }
            let mut process = 0;
            unsafe { GetWindowThreadProcessId(handle(*w), Some(&mut process)); }
            let Some(s) = seen_of(*w) else { continue };
            let (x, y) = ((s[0] + s[2]) / 2, (s[1] + s[3]) / 2);
            // While trying things out the windows of the real screens stay as they are.
            if process == me || !crate::pretended().is_empty() && !crate::pretended().iter().any(|p| x >= p.area.left && x < p.area.right && y >= p.area.top && y < p.area.bottom) { continue }
            new.push(*w);
        }
        let games: Vec<isize> = if new.is_empty() { Vec::new() } else { self.tiles.games.any(new.iter().chain(&known).map(|w| handle(*w))); new.iter().copied().filter(|w| self.tiles.games.is(handle(*w))).collect() };
        new.retain(|w| !games.contains(w) && !free.contains(&program(*w)));
        let (mut each, mut fresh) = (HashMap::<String, Vec<(isize, Rect)>>::new(), HashMap::new());
        for w in new {
            let Some(s) = seen_of(w) else { continue };
            let whole = unsafe { IsZoomed(handle(w)) }.as_bool();
            // One that fills the screen because of a film or F11 is left alone until it is a window again.
            let screen = self.screen_at((s[0] + s[2]) / 2, (s[1] + s[3]) / 2);
            if !whole && s == sides(screen.area) { continue }
            // In dwindle a new one opens where the pointer is, also on another screen.
            let at = pointer().filter(|_| self.st.order.layout == Layout::Dwindle && seen.as_ref().is_some_and(|s| !s.contains(&w)));
            let name = at.map_or(screen, |(x, y)| self.screen_at(x, y)).name.clone();
            if let Some((x, y)) = at { fresh.insert(w, (x as f32, y as f32)); }
            if whole { unsafe { let _ = ShowWindowAsync(handle(w), SW_SHOWNOACTIVATE); } }
            let Some(seat) = Seat::new(w, kind, seen.as_ref().is_none_or(|s| s.contains(&w))) else { continue };
            self.tiles.seats.insert(w, seat);
            if !self.tiles.before.contains_key(&w) {
                let mut l = lay_of(w, s, whole);
                // Its program remembered a tile. Where it lay before that is its real place.
                if let Some(old) = self.st.lay.iter().rev().find(|o| !whole && o.program == l.program && in_tile(o, s)) { l = old.clone() }
                self.tiles.before.insert(w, l);
            }
            each.entry(name).or_default().push((w, to_rect(s)));
        }
        for (name, wins) in each {
            // The first time they stay beside each other if they were.
            if self.st.order.layout == Layout::Dwindle && !self.tiles.trees.contains_key(&name) && wins.len() > 1 { if let Some(tree) = Node::found(&wins) { self.tiles.trees.insert(name, tree); continue } }
            for (w, _) in wins {
                let t = &mut self.tiles;
                // It takes the half of the window below the pointer that the pointer is in, or of the nearest one.
                let under = fresh.get(&w).copied().and_then(|(x, y)| t.cells.iter().filter(|c| c.0 == name && awake(c.1)).min_by(|a, b| away(a.2, x, y).total_cmp(&away(b.2, x, y))).map(|c| (c.1, if c.2.h > c.2.w { y < c.2.y + c.2.h / 2.0 } else { x < c.2.x + c.2.w / 2.0 })));
                if let (Some((to, first)), Some(tree)) = (under, t.trees.get_mut(&name)) { if tree.put(to, w, None, first) { t.last = w; self.tile_cells(); continue } }
                let near = [t.last, t.cells.iter().filter(|c| c.0 == name).max_by(|a, b| (a.2.w * a.2.h).total_cmp(&(b.2.w * b.2.h))).map_or(0, |c| c.1)];
                match t.trees.get_mut(&name) {
                    None => { t.trees.insert(name.clone(), Node::Win(w)); }
                    Some(tree) => {
                        let mut all = Vec::new();
                        tree.wins(&mut all);
                        let to = near.into_iter().find(|n| *n != w && all.contains(n) && awake(*n)).or_else(|| all.iter().rev().copied().find(|w| awake(*w))).or(all.last().copied()).unwrap_or(0);
                        tree.put(to, w, None, false);
                    }
                }
                t.last = w;
                // The next one goes by the places as they are now.
                self.tile_cells();
            }
        }
        self.tile_lay();
        // Somebody moved one of them, or it did that by itself.
        let t = &mut self.tiles;
        let mut stubborn = Vec::new();
        for (w, seat) in &mut t.seats {
            if !seat.still || t.held.as_ref().is_some_and(|h| h.window == *w) || !t.cells.iter().any(|c| c.1 == *w) || !rests(*w) { continue }
            let (Some(s), g) = (seen_of(*w), seat.at.map(|s| s.goal as i32)) else { continue };
            // Some only come in certain sizes. Only one that went away is brought back.
            if (s[0] - g[0]).abs() <= 2 && (s[1] - g[1]).abs() <= 2 && (s[2] - g[2]).abs() < 40 && (s[3] - g[3]).abs() < 40 { continue }
            if seat.fought.1.elapsed().as_secs() > 4 { seat.fought = (0, std::time::Instant::now()) }
            seat.fought.0 += 1;
            if seat.fought.0 > 5 { stubborn.push(*w) } else { seat.from(*w) }
        }
        for w in stubborn { self.tile_loosen(w) }
        self.tile_ring();
    }

    /// Finds the place of each window.
    fn tile_cells(&mut self) {
        self.tile_form();
        let rooms: Vec<(String, Rect, f32)> = self.screens.iter().map(|s| { let (r, gap) = self.tile_room(&s.name); (s.name.clone(), r, gap) }).collect();
        let t = &mut self.tiles;
        t.cells.clear();
        for (name, room, gap) in rooms {
            let Some(tree) = t.trees.get(&name) else { continue };
            let mut out = Vec::new();
            tree.lay(room, &About { alive: &awake, least: &|w| t.seats.get(&w).map_or((0.0, 0.0), |s| s.least), gap }, &mut out);
            t.cells.extend(out.into_iter().map(|(w, r)| (name.clone(), w, r)));
        }
    }

    /// Sends each window to its place.
    fn tile_lay(&mut self) {
        let old: Vec<isize> = self.tiles.cells.iter().map(|c| c.1).collect();
        self.tile_cells();
        let t = &mut self.tiles;
        let held = t.held.as_ref().map(|h| h.window);
        let moves = self.st.order.moves && MOVES.get();
        for (_, w, r) in &t.cells {
            if held == Some(*w) { continue }
            let Some(seat) = t.seats.get_mut(w) else { continue };
            // A new one, or one that comes back from the taskbar.
            if !std::mem::take(&mut seat.glides) && (seat.fresh || !old.contains(w)) && seat.pop.at == 1.0 {
                seat.come(*r);
                if std::mem::take(&mut seat.fresh) && moves { seat.veil = Some(std::time::Instant::now()); watch(*w) }
            } else { seat.go(*r) }
        }
        // Kept beyond the window, and beyond a Yugen that quits while they are tiled.
        let lay = &mut self.st.lay;
        for (_, w, r) in &t.cells {
            let Some(l) = t.before.get_mut(w).filter(|l| !l.program.is_empty()) else { continue };
            l.tile = [r.x.round() as i32, r.y.round() as i32, r.right().round() as i32, r.bottom().round() as i32];
            if lay.last() == Some(l) { continue }
            lay.retain(|o| o != l);
            lay.push(l.clone());
        }
        if lay.len() > 120 { lay.drain(..lay.len() - 120); }
        self.tiles_fill();
    }

    /// It may have other clear pixels than it was taken to have.
    pub fn tile_rims(&mut self, w: isize) {
        let Some(s) = self.tiles.seats.get_mut(&w) else { return };
        let r = rims(w);
        if r != s.rims { (s.rims, s.still, s.asked, s.waits) = (r, false, None, 0) }
    }

    /// A new window has something to show.
    pub fn tile_drawn(&mut self, w: isize) { if let Some(s) = self.tiles.seats.get_mut(&w) { s.veil = None } }

    /// Changes how the screen with [w] is shared.
    fn tile_change(&mut self, w: isize, change: impl FnOnce(&mut Node, Rect, &About) -> bool) -> bool {
        let Some(name) = self.tiles.trees.iter().find(|t| t.1.has(w)).map(|t| t.0.clone()) else { return false };
        let (room, gap) = self.tile_room(&name);
        let Tiles { trees, seats, .. } = &mut self.tiles;
        trees.get_mut(&name).is_some_and(|tree| change(tree, room, &About { alive: &awake, least: &|w| seats.get(&w).map_or((0.0, 0.0), |s| s.least), gap }))
    }

    fn tile_loosen(&mut self, w: isize) {
        self.tiles.take_out(w);
        self.tiles.seats.remove(&w);
        if let Some(i) = self.tiles.fly.cards.iter().position(|c| c.0 == w) { unsafe { let _ = DwmUnregisterThumbnail(self.tiles.fly.cards.remove(i).1); } }
        if !self.tiles.loose.contains(&w) { self.tiles.loose.push(w) }
        self.tile_lay();
    }

    /// Carries a window somewhere, without a layout.
    pub fn tile_glide(&mut self, w: isize, to: Rect) {
        let kind = self.st.order.glide();
        if let Some(mut seat) = Seat::new(w, kind, true) { seat.go(to); self.tiles.seats.insert(w, seat); }
    }

    /// Shares the screens among these windows the way they lay. What else is open comes after them.
    pub fn tile_arrange(&mut self, all: &[(isize, Rect, String)]) {
        self.tile_look();
        let (layout, share) = (self.st.order.layout, self.st.order.share);
        let all: Vec<_> = all.iter().filter(|a| self.tiles.seats.contains_key(&a.0)).cloned().collect();
        let mut each: HashMap<String, Vec<(isize, Rect)>> = HashMap::new();
        for (w, r, screen) in all { each.entry(self.screen_named(&screen).name.clone()).or_default().push((w, r)) }
        for w in each.values().flatten() { self.tiles.take_out(w.0) }
        for (name, mut wins) in each {
            wins.sort_by(|a, b| a.1.x.total_cmp(&b.1.x).then(a.1.y.total_cmp(&b.1.y)));
            let order: Vec<isize> = wins.iter().map(|w| w.0).collect();
            let tree = if layout == Layout::Dwindle { Node::found(&wins) } else { None }.or_else(|| shape(layout, &order, share, false));
            let Some(mut tree) = tree else { continue };
            let mut rest = Vec::new();
            if let Some(t) = self.tiles.trees.remove(&name) { t.wins(&mut rest) }
            for w in rest { let last = order.last().copied().unwrap_or(0); tree.put(last, w, None, false); }
            self.tiles.trees.insert(name, tree);
        }
        self.tiles.formed.clear();
        self.tile_lay();
        self.tile_ring();
    }

    /// Takes a window out of the others, or puts it back.
    pub fn tile_float(&mut self, w: isize) {
        if self.tiles.holds(w) {
            let (area, before) = (self.tiles.cells.iter().find(|c| c.1 == w).map(|c| self.screen_named(&c.0).work), self.tiles.before.get(&w).cloned());
            self.tiles.take_out(w);
            self.tiles.loose.push(w);
            if let (Some(seat), Some(a)) = (self.tiles.seats.get_mut(&w), area) {
                // To where it lay before, or into the middle.
                let (wide, high) = ((a.right - a.left) as f32, (a.bottom - a.top) as f32);
                let old = before.filter(|b| !b.whole).map(|b| to_rect(b.place)).filter(|r| r.w < wide * 0.8 && r.h < high * 0.85);
                let (w, h) = old.map_or((wide * 0.56, high * 0.64), |r| (r.w, r.h));
                seat.go(rect(a.left as f32 + (wide - w) / 2.0, a.top as f32 + (high - h) / 2.0, w, h));
            }
            self.tile_lay();
        } else if self.tiles.loose.contains(&w) {
            self.tiles.loose.retain(|l| *l != w);
            self.tiles.seats.remove(&w);
            self.tile_look();
        }
    }

    /// An app always lies free, or no longer.
    pub fn tile_free(&mut self, windows: &[isize], on: bool) {
        let Some(name) = windows.first().map(|w| program(*w)).filter(|n| !n.is_empty()) else { return };
        self.st.order.free.retain(|f| *f != name);
        if on {
            self.st.order.free.push(name);
            for w in windows { if self.tiles.holds(*w) { self.tile_float(*w) } self.tiles.loose.retain(|l| l != w) }
        } else {
            for w in windows { self.tiles.seats.remove(w); self.tiles.loose.retain(|l| l != w) }
            self.tile_look();
        }
    }

    pub fn tile_key(&mut self, turn: Turn) {
        if turn == Turn::OnOff { return self.tile_layout(if self.st.order.tiled() { Layout::Drift } else { self.st.order.last }) }
        if !self.st.order.tiled() { return }
        if turn == Turn::Next { let now = Layout::ALL.iter().position(|l| *l == self.st.order.layout).unwrap_or(0); return self.tile_layout(Layout::ALL[now % 4 + 1]) }
        let front = tasks::in_front(self.tiles.last);
        if turn == Turn::Close {
            if !tasks::belongs(handle(front)) { return }
            crate::trace(|| format!("closes {front}"));
            // A question of the program is closed first, not the window that waits behind it.
            let top = if crate::pretended().is_empty() { unsafe { GetForegroundWindow() }.0 as isize } else { front };
            return tasks::close(top);
        }
        if turn == Turn::Loose { self.tile_float(front); return self.tile_ring() }
        let here = self.tiles.cells.iter().find(|c| c.1 == front).cloned();
        let all: Vec<(isize, Rect)> = self.tiles.cells.iter().filter(|c| c.1 != front).map(|c| (c.1, c.2)).collect();
        // From a window that lies free the way starts there too.
        let Some(from) = here.as_ref().map(|c| c.2).or_else(|| seen_of(front).map(to_rect)) else { return };
        match turn {
            Turn::Go(way) => if let Some(to) = beside(&all, from, way) { self.tiles.last = to; tasks::bring(to); self.tile_ring() },
            Turn::Move(way) => {
                let (Some(here), Some(to)) = (here, beside(&all, from, way)) else { return };
                let there = self.tiles.cells.iter().find(|c| c.1 == to).map(|c| c.0.clone()).unwrap_or_default();
                if there == here.0 { if let Some(t) = self.tiles.trees.get_mut(&there) { t.swap(front, to) } } else {
                    self.tiles.take_out(front);
                    if let Some(t) = self.tiles.trees.get_mut(&there) { t.put(to, front, None, matches!(way, Way::Right | Way::Down)); }
                }
                self.tile_lay();
            }
            Turn::Push(way) => {
                let by = 48.0 * self.screen_named(&here.map(|h| h.0).unwrap_or_default()).scale;
                let to = |side: Way| match side { Way::Left => from.x, Way::Right => from.right(), Way::Up => from.y, Way::Down => from.bottom() } + if matches!(way, Way::Right | Way::Down) { by } else { -by };
                let sides = if matches!(way, Way::Left | Way::Right) { [Way::Right, Way::Left] } else { [Way::Down, Way::Up] };
                if self.tile_change(front, |t, r, a| sides.into_iter().any(|s| t.pull(r, a, front, s, to(s)))) { self.tile_lay() }
            }
            Turn::Cut if self.st.order.layout != Layout::Dwindle => {
                let Some(here) = here else { return };
                let first = self.tiles.cells.iter().find(|c| c.0 == here.0).map_or(0, |c| c.1);
                if self.st.order.layout == Layout::Master && first != front { if let Some(t) = self.tiles.trees.get_mut(&here.0) { t.swap(front, first) } self.tile_lay() }
            }
            Turn::Cut => if self.tile_change(front, |t, r, a| t.turn(r, a, front)) { self.tile_lay() },
            _ => {}
        }
    }

    /// The pointer took a window by its title or its edge, or let it go.
    pub fn tile_hold(&mut self, w: isize, on: bool) {
        if !self.st.order.tiled() { return }
        if on {
            if let (true, Some(from)) = (self.tiles.holds(w), seen_of(w)) { self.tiles.held = Some(Held { window: w, from, whole: unsafe { IsZoomed(handle(w)) }.as_bool(), sized: false, onto: None }) }
            return;
        }
        let Some(held) = self.tiles.held.take() else { return };
        if let (false, Some((name, to, side))) = (held.sized, held.onto) {
            if to == 0 { self.tiles.take_out(held.window); self.tiles.trees.insert(name, Node::Win(held.window)); }
            else if let (None, true) = (side, self.tiles.trees.get(&name).is_some_and(|t| t.has(held.window))) { if let Some(t) = self.tiles.trees.get_mut(&name) { t.swap(held.window, to) } }
            else {
                self.tiles.take_out(held.window);
                if let Some(t) = self.tiles.trees.get_mut(&name) { t.put(to, held.window, side.map(|s| matches!(s, Way::Up | Way::Down)), matches!(side, Some(Way::Left | Way::Up))); }
            }
        }
        if rests(held.window) { if let Some(s) = self.tiles.seats.get_mut(&held.window) { s.from(held.window) } }
        self.tile_lay();
        self.tile_ring();
        self.tile_soon();
    }

    /// Some window moved. While one is held the others follow, or the light shows where it would go.
    pub fn tile_moved(&mut self) {
        if !self.st.order.tiled() { return }
        let Some((w, from, whole)) = self.tiles.held.as_ref().map(|h| (h.window, h.from, h.whole)) else {
            // One that lies free may be on its way over a corner.
            if !self.tiles.fly.on && !self.tiles.ring.masks.is_empty() { self.tile_covers(true) }
            return self.tile_soon();
        };
        let Some(now) = seen_of(w) else { return };
        let size = |s: [i32; 4]| (s[2] - s[0], s[3] - s[1]);
        let sized = !whole && { let (a, b) = (size(from), size(now)); (a.0 - b.0).abs() > 2 || (a.1 - b.1).abs() > 2 };
        if sized {
            let ways = [Way::Left, Way::Up, Way::Right, Way::Down];
            let changed: Vec<(Way, f32)> = (0..4).filter(|i| (now[*i] - from[*i]).abs() > 1).map(|i| (ways[i], now[i] as f32)).collect();
            self.tile_change(w, |t, r, a| { for (side, to) in changed { t.pull(r, a, w, side, to); } true });
            if let Some(h) = &mut self.tiles.held { (h.sized, h.onto) = (true, None) }
            self.tile_lay();
        } else {
            let mut at = POINT::default();
            unsafe { let _ = GetCursorPos(&mut at); }
            if !crate::pretended().is_empty() { at = POINT { x: (now[0] + now[2]) / 2, y: now[1] + 12 } }
            let name = self.screen_at(at.x, at.y).name.clone();
            let (x, y) = (at.x as f32, at.y as f32);
            let cells = &self.tiles.cells;
            let over = cells.iter().find(|c| c.0 == name && c.2.has(x, y));
            let onto = match over { Some(c) if c.1 == w => None, Some(c) => Some((name, c.1, landing(c.2, x, y))), None if cells.iter().any(|c| c.0 == name) => None, None => Some((name, 0, None)) };
            if let Some(h) = &mut self.tiles.held { (h.sized, h.onto) = (false, onto) }
        }
        self.tile_ring();
    }

    /// Another window is in use.
    pub fn tile_front(&mut self, w: isize) {
        if !self.st.order.tiled() { return }
        if self.tiles.holds(w) { self.tiles.last = w }
        self.tile_soon();
        self.tile_ring();
    }

    /// A window in use comes up when it is clicked, and then lies above the light and its round corners. Only then they have to go up again.
    pub fn tile_risen(&mut self) {
        // A window that goes down to the taskbar is told of here at once, and by its own message only after a tenth of a second.
        if self.st.order.tiled() { self.tile_gone(); self.after(8, crate::ui::act(|a| a.tile_gone())) }
        if !self.tiles.ring.there || self.tiles.fly.on { return }
        if !sinks(self.tiles.ring.window) { return }
        self.tile_ring();
        crate::trace(|| format!("the light goes up again, still low: {}", sinks(self.tiles.ring.window)));
    }

    /// Whether windows share this screen.
    pub fn tiled_on(&self, area: RECT) -> bool {
        self.st.order.tiled() && self.screens.iter().find(|s| s.area == area).is_some_and(|s| self.tiles.cells.iter().any(|c| c.0 == s.name))
    }

    /// Sends the light to where it belongs, and finds out which corners can be seen.
    fn tile_ring(&mut self) {
        let front = if crate::pretended().is_empty() { tasks::in_front(0) } else { self.tiles.last };
        let (tiled, round, full) = (self.st.order.tiled(), self.st.order.round, self.ground().fullscreen);
        let held = self.tiles.held.as_ref().is_some_and(|h| h.onto.is_some());
        let good = tiled && self.st.order.rim && !full && (held || (self.tiles.holds(front) || self.tiles.loose.contains(&front) || fits(front)) && rests(front));
        let on = if held { self.tiles.held.as_ref().map_or(0, |h| h.window) } else { front };
        let screen = if good { seen_of(on).map(|s| self.screen_at((s[0] + s[2]) / 2, (s[1] + s[3]) / 2).area) } else { None }.map(sides);
        let area = sides(crate::desk::whole(&self.screens));
        self.tile_covers(tiled && round >= 1.0 && !full);
        // Around the window, or around the place where it would go.
        let onto = self.tiles.held.as_ref().and_then(|h| h.onto.as_ref()).and_then(|(name, to, side)| match self.tiles.cells.iter().find(|c| c.1 == *to) {
            Some(c) => Some(half(c.2, *side)),
            None => self.screens.iter().find(|s| s.name == *name).map(|s| to_rect(sides(s.work)).inset(self.st.order.edge * s.scale)),
        });
        let ring = &mut self.tiles.ring;
        for g in &mut ring.glows { g.lit.goal = 0.0 }
        if let Some(screen) = screen {
            // One that still fades around the same place lights up again. For another place the darkest one is taken.
            let same = ring.glows.iter().position(|g| g.lit.at > 0.0 && (g.on, g.onto, g.screen) == (on, onto, screen));
            let dark = || (0..ring.glows.len()).min_by(|a, b| ring.glows[*a].lit.at.total_cmp(&ring.glows[*b].lit.at));
            if let Some(i) = same.or_else(dark) {
                let g = &mut ring.glows[i];
                if same.is_none() { g.lit.jump(0.0); (g.on, g.onto, g.screen) = (on, onto, screen) }
                g.lit.goal = 1.0;
            }
        }
        if screen.is_none() && ring.masks.is_empty() { return }
        // Above the window in use, below everything that is on top of all. A window that covers a screen would count as a game.
        rise(ring.window, area);
        (ring.there, ring.area) = (true, area);
    }

    /// A corner that lies below another window is not made round.
    fn tile_covers(&mut self, on: bool) {
        let Tiles { ring, cells, held, .. } = &mut self.tiles;
        let Some(below) = &ring.below else { return };
        let keep: Vec<isize> = if on { cells.iter().map(|c| c.1).filter(|w| rests(*w)).collect() } else { Vec::new() };
        ring.masks.retain(|m| { let stays = keep.contains(&m.window); if !stays { for p in &m.parts { p.remove(&below.visual) } } stays });
        for w in &keep {
            if ring.masks.iter().any(|m| m.window == *w) { continue }
            let new = || Layer::new(&self.gpu, &below.visual).ok();
            let (Some(a), Some(b), Some(c), Some(d)) = (new(), new(), new(), new()) else { return };
            ring.masks.push(Mask { window: *w, parts: [a, b, c, d], drawn: [None; 4], size: 0.0, hidden: [false; 4] });
        }
        if keep.is_empty() { return }
        let pile = tasks::pile();
        // The light's own window lies above all of them and covers nothing.
        let free: Vec<(usize, Rect)> = pile.iter().enumerate().filter(|(_, w)| !mine(**w) && (!keep.contains(w) || held.as_ref().is_some_and(|h| h.window == **w)) && awake(**w) && !on_top(**w)).filter_map(|(i, w)| Some((i, to_rect(seen_of(*w)?)))).collect();
        for m in &mut ring.masks {
            let Some(r) = cells.iter().find(|c| c.1 == m.window).map(|c| c.2) else { continue };
            let at = pile.iter().position(|w| *w == m.window).unwrap_or(0);
            let holds = held.as_ref().is_some_and(|h| h.window == m.window);
            m.hidden = [(r.x + 1.0, r.y + 1.0), (r.right() - 2.0, r.y + 1.0), (r.right() - 2.0, r.bottom() - 2.0), (r.x + 1.0, r.bottom() - 2.0)].map(|(x, y)| holds || free.iter().any(|(i, f)| *i < at && f.has(x, y)));
        }
        ring.stale = true;
    }

    /// Takes pictures of everything on the screen and shows them in its place. They are the same until something moves.
    fn fly_start(&mut self) {
        let area = sides(crate::desk::whole(&self.screens));
        let Tiles { fly, seats, ring, .. } = &mut self.tiles;
        let mut below = Vec::new();
        unsafe {
            let first = fly.window;
            let mut w = GetWindow(first, GW_HWNDLAST).unwrap_or_default();
            while !w.is_invalid() {
                let style = GetWindowLongPtrW(w, GWL_EXSTYLE) as u32;
                let here = place_of(w.0 as isize).is_some_and(|p| p[2] - p[0] > 1 && p[3] - p[1] > 1 && p[0] < area[2] && p[2] > area[0] && p[1] < area[3] && p[3] > area[1]);
                if w != fly.window && w != ring.window && style & WS_EX_TOPMOST.0 == 0 && here && tasks::shown(w) && !IsIconic(w).as_bool() { below.push(w.0 as isize) }
                w = GetWindow(w, GW_HWNDPREV).unwrap_or_default();
            }
            let fresh = !fly.on;
            fly.cards.retain(|c| { let stays = below.contains(&c.0) || seats.contains_key(&c.0); if !stays { let _ = DwmUnregisterThumbnail(c.1); } stays });
            for w in below {
                if fly.cards.iter().any(|c| c.0 == w) { continue }
                if let Ok(thumb) = DwmRegisterThumbnail(fly.window, handle(w)) { fly.cards.push((w, thumb, Shown::default())) }
            }
            if fresh { (fly.on, fly.frames, fly.area) = (true, 0, area) }
            fly.rest = 0;
        }
        self.fly_show();
        if self.tiles.fly.frames == 0 {
            rise(self.tiles.fly.window, area);
            self.tile_ring();
        }
    }

    fn fly_stop(&mut self) {
        let fly = &mut self.tiles.fly;
        fly.on = false;
        unsafe {
            let _ = ShowWindow(fly.window, SW_HIDE);
            for c in fly.cards.drain(..) { let _ = DwmUnregisterThumbnail(c.1); }
        }
    }

    /// Where each picture is right now.
    fn fly_show(&self) {
        let Tiles { fly, seats, .. } = &self.tiles;
        let (x, y) = (fly.area[0], fly.area[1]);
        let high = self.screens.first().map_or(1080.0, |s| (s.area.bottom - s.area.top) as f32);
        for (w, thumb, shown) in &fly.cards {
            let Some(real) = place_of(*w) else { continue };
            let (mut to, mut part, mut much) = (to_rect(real), rect(0.0, 0.0, (real[2] - real[0]) as f32, (real[3] - real[1]) as f32), 1.0);
            if let Some(s) = seats.get(w) {
                let r = s.rims.map(|r| r as f32);
                let (wide, tall) = ((part.w - r[0] - r[2]).max(1.0), (part.h - r[1] - r[3]).max(1.0));
                let at = s.at.map(|a| a.at);
                to = rect(at[0], at[1], (at[2] - at[0]).max(1.0), (at[3] - at[1]).max(1.0));
                // As large as it really is, and cut off where its place ends. Only what is too small for its place is stretched.
                let by = (to.w / wide).max(to.h / tall).max(1.0);
                part = rect(r[0], r[1], to.w / by, to.h / by);
                let p = s.pop.at;
                if p != 1.0 || s.pop.goal != 1.0 {
                    much = (p * 1.6).clamp(0.0, 1.0);
                    match self.st.order.opens { 0 => { let less = (1.0 - p) * 0.09; to = rect(to.x + to.w * less, to.y + to.h * less, to.w * (1.0 - 2.0 * less), to.h * (1.0 - 2.0 * less)) } 1 => to.y += (1.0 - p) * high * 0.12, _ => {} }
                }
            }
            let px = |r: Rect, x: i32, y: i32| RECT { left: r.x.round() as i32 - x, top: r.y.round() as i32 - y, right: r.right().round() as i32 - x, bottom: r.bottom().round() as i32 - y };
            // Windows takes each news when it has time, so it is told only what is new.
            let new = (sides(px(to, x, y)), sides(px(part, 0, 0)), (much * 255.0) as u8);
            if shown.replace(Some(new)) == Some(new) { continue }
            let look = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_VISIBLE | DWM_TNP_OPACITY, rcDestination: px(to, x, y), rcSource: px(part, 0, 0), opacity: (much * 255.0) as u8, fVisible: (much > 0.0).into(), ..Default::default() };
            unsafe { let _ = DwmUpdateThumbnailProperties(*thumb, &look); }
        }
    }

    /// Where the windows are on their way. True while one of them still is.
    pub fn tile_frame(&mut self, seconds: f32) -> bool {
        if self.tiles.seats.is_empty() && !self.tiles.ring.there && !self.tiles.fly.on { return false }
        let held = self.tiles.held.as_ref().map(|h| h.window);
        // While one is pulled larger the others follow by themselves, because that one is not a picture either.
        let may = self.st.order.moves && MOVES.get() && held.is_none();
        let goes = self.tiles.seats.values().any(|s| !s.still);
        if goes && may && (!self.tiles.fly.on || self.tiles.seats.iter().any(|(w, s)| !s.still && !self.tiles.fly.cards.iter().any(|c| c.0 == *w) && rests(*w))) { self.fly_start() }
        if !may && self.tiles.fly.on { self.fly_stop() }
        let flies = self.tiles.fly.on;
        // The pictures set off at once. They have to be there before anything below them changes.
        if flies { self.tiles.fly.frames += 1 }
        let early = flies && self.tiles.fly.frames < 3;
        let (mut moving, mut stubborn, mut again, mut done) = (false, Vec::new(), false, Vec::new());
        let t = &mut self.tiles;
        for (w, seat) in &mut t.seats {
            let mut steps = false;
            if may { for s in &mut seat.at { steps |= s.step(seconds) } if seat.veil.is_some_and(|v| v.elapsed().as_millis() > LONGEST + 500) { seat.veil = None } if seat.veil.is_none() { steps |= seat.pop.step(seconds) } } else {
                // Beside a window that is pulled the others stay right at its edge.
                for s in &mut seat.at { s.jump(s.goal) }
                seat.pop.jump(1.0);
                seat.veil = None;
            }
            if seat.still && !steps || held == Some(*w) { continue }
            if early { moving = true; continue }
            if !rests(*w) {
                // Windows may still be bringing it back from the whole screen.
                if !steps { seat.waits += 1; if seat.waits > 40 || !awake(*w) { (seat.still, seat.waits) = (true, 0) } }
                moving = true;
                continue;
            }
            let Some(now) = place_of(*w) else { seat.still = true; continue };
            let size = |s: [i32; 4]| (s[2] - s[0], s[3] - s[1]);
            let (mut s, r) = (seat.at.map(|s| s.goal as i32), seat.rims);
            // One that gets smaller is only told so near the end. Until then the picture shows a part of it.
            for i in 0..2 {
                let (is, to) = (now[i + 2] - now[i] - r[i] - r[i + 2], s[i + 2] - s[i]);
                if flies && is > to && seat.at[i + 2].at - seat.at[i].at > to as f32 * 1.04 { s[i + 2] = s[i] + is }
            }
            let want = [s[0] - r[0], s[1] - r[1], s[2] + r[2], s[3] + r[3]];
            moving = true;
            if let Some((_, was)) = seat.asked { if now == was && now != want && seat.waits < 8 { seat.waits += 1; continue } }
            if !steps && (now == want || seat.asked.is_some_and(|a| a.0 == want)) {
                if seat.veil.is_some() { continue }
                if !std::mem::replace(&mut seat.gauged, true) { gauge(*w); let r = rims(*w); if r != seat.rims { (seat.rims, seat.asked, seat.waits) = (r, None, 0); continue } }
                // It is as far as it goes. What stayed larger than its place says how small it can be, and the others make room.
                let (a, b) = (size(now), size(want));
                let more = ((a.0 - b.0) as f32, (a.1 - b.1) as f32);
                if (more.0 > 6.0 || more.1 > 6.0) && seat.waits < 20 { seat.waits += 1; continue }
                if more.0 > 6.0 { seat.least.0 = (a.0 - r[0] - r[2]) as f32; again = true }
                if more.1 > 6.0 { seat.least.1 = (a.1 - r[1] - r[3]) as f32; again = true }
                (seat.still, seat.gauged, seat.asked, seat.waits) = (true, false, None, 0);
                if !t.trees.values().any(|t| t.has(*w)) { done.push(*w) }
                continue;
            }
            if now != want && !seat.asked.is_some_and(|a| a.0 == want) {
                if !place(*w, want, size(now) == size(want)) { stubborn.push(*w); continue }
                (seat.asked, seat.waits) = (Some((want, now)), 0);
            }
        }
        for w in stubborn { self.tile_loosen(w) }
        if again { self.tile_lay(); moving = true }
        if self.tiles.fly.on {
            self.fly_show();
            if moving { self.tiles.fly.rest = 0 } else { self.tiles.fly.rest += 1; moving = true }
            if self.tiles.fly.rest > 2 { self.fly_stop(); self.tile_ring() }
        }
        for w in done { self.tiles.seats.remove(&w); }
        self.ring_frame(seconds) | moving
    }

    fn ring_frame(&mut self, seconds: f32) -> bool {
        let App { tiles, gpu, scene, screens, st, .. } = self;
        let Tiles { ring, seats, held, cells, wall, .. } = tiles;
        if !ring.there { return false }
        let mut moving = false;
        for g in &mut ring.glows { moving |= g.lit.step(seconds) }
        for w in seats.iter().filter(|(_, s)| s.veil.is_some()).map(|(w, _)| w) {
            if ring.sheets.iter().any(|a| a.window == *w) { continue }
            let Some(part) = ring.below.as_ref().and_then(|b| Layer::new(gpu, &b.visual).ok()) else { continue };
            ring.sheets.push(Sheet { window: *w, part, size: (0.0, 0.0), at: Rect::default(), lit: Spring::new(0.0, LAID) });
        }
        if ring.masks.is_empty() && ring.sheets.is_empty() && ring.glows.iter().all(|g| g.lit.goal == 0.0 && g.lit.at < 0.02) {
            ring.there = false;
            for g in &mut ring.glows { g.lit.jump(0.0); for p in &mut g.parts { p.fade(gpu, 0.0) } }
            unsafe { let _ = ShowWindow(ring.window, SW_HIDE); }
            return false;
        }
        let empty = crate::wall::Scene::empty(scene.look.clone());
        // The corners, in the colour the wallpaper has there.
        let flies = seats.values().any(|s| !s.still);
        if flies || std::mem::take(&mut ring.stale) || held.is_some() {
            for m in &mut ring.masks {
                let Some(seat) = seats.get(&m.window) else { continue };
                let scale = cells.iter().find(|c| c.1 == m.window).and_then(|c| screens.iter().find(|s| s.name == c.0)).map_or(1.0, |s| s.scale);
                let size = (st.order.round * scale).round().max(1.0);
                if m.size != size { (m.size, m.drawn) = (size, [None; 4]) }
                let [l, t, r, b] = seat.at.map(|s| s.at.round());
                let there = seat.pop.at > 0.97;
                for i in 0..4 {
                    let (right, low) = (i == 1 || i == 2, i > 1);
                    let (x, y) = (if right { r - size } else { l }, if low { b - size } else { t });
                    if m.hidden[i] || !there { m.parts[i].fade(gpu, 0.0); continue }
                    let c = colour_of(wall, if right { r - size * 0.1 } else { l + size * 0.1 }, if low { b - size * 0.1 } else { t + size * 0.1 });
                    if m.drawn[i].is_none_or(|d| d.iter().zip(c).any(|(a, b)| a.abs_diff(b) > 2)) {
                        m.drawn[i] = Some(c);
                        let _ = gpu.paint(&mut m.parts[i], size as u32, size as u32, (0.0, 0.0), 1.0, &empty, |p| {
                            let (cx, cy, dx, dy) = (if right { size } else { 0.0 }, if low { size } else { 0.0 }, if right { -size } else { size }, if low { -size } else { size });
                            p.shape([Step::Move(cx, cy), Step::Line(cx + dx, cy), Step::Arc(size, false, right != low, cx, cy + dy), Step::Close], None, Color { r: c[0] as f32 / 255.0, g: c[1] as f32 / 255.0, b: c[2] as f32 / 255.0, a: 1.0 });
                        });
                    }
                    m.parts[i].put(x - ring.area[0] as f32, y - ring.area[1] as f32);
                    m.parts[i].fade(gpu, 1.0);
                }
            }
        }
        for s in &mut ring.sheets {
            let seat = seats.get(&s.window);
            s.lit.goal = seat.is_some_and(|s| s.veil.is_some()) as u8 as f32;
            moving |= s.lit.step(seconds);
            if let Some(seat) = seat { let [l, t, r, b] = seat.at.map(|s| s.at); s.at = rect(l, t, (r - l).max(1.0), (b - t).max(1.0)) }
            let scale = cells.iter().find(|c| c.1 == s.window).and_then(|c| screens.iter().find(|s| s.name == c.0)).map_or(1.0, |s| s.scale);
            let to = seat.map_or(s.size, |a| { let g = a.at.map(|s| s.goal); ((g[2] - g[0]).max(1.0).round(), (g[3] - g[1]).max(1.0).round()) });
            if s.size != to {
                s.size = to;
                let c = colour_of(wall, s.at.x + s.at.w / 2.0, s.at.y + s.at.h / 2.0).map(|v| v as f32 / 255.0 * 0.3 + 0.03);
                let round = if st.order.round >= 1.0 { st.order.round * scale } else if round_windows() { 8.0 } else { 0.0 };
                let _ = gpu.paint(&mut s.part, to.0 as u32, to.1 as u32, (0.0, 0.0), 1.0, &empty, |p| {
                    let all = rect(0.0, 0.0, to.0, to.1);
                    p.fill(all, round, Color { r: c[0], g: c[1], b: c[2], a: 0.8 });
                    p.frame(all.inset(0.5), (round - 0.5).max(0.0), white(0.14), 1.0);
                });
            }
            // It grows a little as it comes, like a window.
            let (lit, small) = (s.lit.at.clamp(0.0, 1.0), if s.lit.goal > 0.0 { 1.0 - 0.05 * (1.0 - s.lit.at) } else { 1.0 });
            let (w, h) = (s.at.w * small, s.at.h * small);
            s.part.put(s.at.x + (s.at.w - w) / 2.0 - ring.area[0] as f32, s.at.y + (s.at.h - h) / 2.0 - ring.area[1] as f32);
            s.part.scale(w / s.size.0.max(1.0), h / s.size.1.max(1.0), 0.0, 0.0);
            s.part.fade(gpu, lit);
        }
        if let Some(below) = &ring.below { ring.sheets.retain(|s| { let stays = s.lit.goal > 0.0 || s.lit.at > 0.0; if !stays { s.part.remove(&below.visual) } stays }) }
        for g in &mut ring.glows {
            let lit = g.lit.at.clamp(0.0, 1.0);
            if lit == 0.0 { for p in &mut g.parts { p.fade(gpu, 0.0) } continue }
            let scale = screens.iter().find(|s| sides(s.area) == g.screen).map_or(1.0, |s| s.scale);
            let seat = seats.get(&g.on);
            // Around a new window it comes together with that.
            let there = seat.map_or(1.0, |s| s.pop.at.clamp(0.0, 1.0)).max(ring.sheets.iter().find(|s| s.window == g.on).map_or(0.0, |s| s.lit.at.clamp(0.0, 1.0)));
            // One that fades around a window that is gone stays where it was.
            let at = g.onto.map(|r| [r.x, r.y, r.right(), r.bottom()]).or_else(|| seat.filter(|s| !s.still && held.is_none()).map(|s| s.at.map(|s| s.at.round()))).or_else(|| awake(g.on).then(|| seen_of(g.on)).flatten().map(|s| s.map(|v| v as f32)));
            if let Some(at) = at { g.now = at }
            let round = if st.order.round >= 1.0 && (g.onto.is_some() || cells.iter().any(|c| c.1 == g.on)) { st.order.round } else if round_windows() { 8.0 } else { 1.0 };
            let (line, glow) = (st.order.line, st.order.glow);
            let look = (scene.accent, scale, round, line, glow);
            let corner = round + REACH;
            // What fades keeps its shape.
            if g.drawn != Some(look) && (g.lit.goal > 0.0 || g.drawn.is_none()) {
                g.drawn = Some(look);
                let (a, c) = (bright(scene.accent), next_hue(scene.accent));
                let b = mid(a, c);
                // How bright it is this far from the edge.
                let light = |far: f32| if far <= line { 0.95 } else { 0.7 * glow * (1.0 - (far - line) / (REACH - line)).clamp(0.0, 1.0).powi(2) };
                for (i, part) in g.parts.iter_mut().enumerate() {
                    let colour = [a, b, c, b];
                    let (w, h) = if i < 4 { (corner, corner) } else if i % 2 == 0 { (LONG, REACH) } else { (REACH, LONG) };
                    let _ = gpu.paint(part, (w * scale).ceil() as u32, (h * scale).ceil() as u32, (0.0, 0.0), scale, &empty, |p| {
                        for n in 0..(REACH * 2.0) as i32 {
                            let far = n as f32 / 2.0;
                            let much = light(far + 0.25);
                            if much < 0.004 { continue }
                            if i < 4 {
                                // One corner of a large frame, seen through this small window.
                                let (x, y) = (if i == 0 || i == 3 { REACH } else { round - 400.0 }, if i < 2 { REACH } else { round - 400.0 });
                                p.frame(rect(x - far - 0.5, y - far - 0.5, 401.0 + 2.0 * far, 401.0 + 2.0 * far), round + far + 0.5, alpha(colour[i], much), 0.5);
                            } else {
                                let (from, to) = [(a, b), (b, c), (b, c), (a, b)][i - 4];
                                let stops = [(0.0, alpha(from, much)), (1.0, alpha(to, much))];
                                match i { 4 => p.wash(rect(0.0, REACH - far - 0.5, LONG, 0.5), 0.0, (0.0, 0.0), (LONG, 0.0), &stops), 5 => p.wash(rect(far, 0.0, 0.5, LONG), 0.0, (0.0, 0.0), (0.0, LONG), &stops), 6 => p.wash(rect(0.0, far, LONG, 0.5), 0.0, (0.0, 0.0), (LONG, 0.0), &stops), _ => p.wash(rect(REACH - far - 0.5, 0.0, 0.5, LONG), 0.0, (0.0, 0.0), (0.0, LONG), &stops) }
                            }
                        }
                    });
                }
            }
            let (far, r) = ((REACH * scale).ceil(), (round * scale).round());
            let [l, t, right, b] = { let n = g.now; [(n[0] - ring.area[0] as f32).round(), (n[1] - ring.area[1] as f32).round(), (n[2] - ring.area[0] as f32).round(), (n[3] - ring.area[1] as f32).round()] };
            let (wide, high) = ((right - l - 2.0 * r).max(1.0), (b - t - 2.0 * r).max(1.0));
            let long = (LONG * scale).ceil();
            for (i, part) in g.parts.iter_mut().enumerate() {
                let (x, y) = [(l - far, t - far), (right - r, t - far), (right - r, b - r), (l - far, b - r), (l + r, t - far), (right, t + r), (l + r, b), (l - far, t + r)][i];
                part.put(x, y);
                if i >= 4 { if i % 2 == 0 { part.scale(wide / long, 1.0, 0.0, 0.0) } else { part.scale(1.0, high / long, 0.0, 0.0) } }
                part.fade(gpu, lit * there);
            }
        }
        moving || flies
    }
}

/// The colour of the wallpaper at a place on the screen.
fn colour_of((area, w, h, pixels): &(Rect, usize, usize, Vec<u8>), x: f32, y: f32) -> [u8; 3] {
    if *w == 0 || *h == 0 { return [0; 3] }
    let at = |v: f32, from: f32, long: f32, n: usize| (((v - from) / long.max(1.0) * n as f32) as isize).clamp(0, n as isize - 1) as usize;
    let i = (at(y, area.y, area.h, *h) * w + at(x, area.x, area.w, *w)) * 4;
    pixels.get(i..i + 3).map_or([0; 3], |p| [p[2], p[1], p[0]])
}

/// Whether a window of another program lies above this one of Yugen, apart from those that are always on top.
fn sinks(mut w: HWND) -> bool {
    loop {
        w = match unsafe { GetWindow(w, GW_HWNDPREV) } { Ok(w) if !w.is_invalid() => w, _ => return false };
        if !mine(w.0 as isize) && !on_top(w.0 as isize) && awake(w.0 as isize) { return true }
    }
}

/// Shows it above all windows that are not always on top. Whoever is not in use himself is put below the window that is, when he
/// asks for the top. From always on top back to normal Windows leaves him above the others.
fn rise(w: HWND, area: [i32; 4]) {
    unsafe {
        let _ = SetWindowPos(w, HWND_TOP, area[0], area[1], area[2] - area[0], area[3] - area[1] - 1, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        if !sinks(w) { return }
        for to in [HWND_TOPMOST, HWND_NOTOPMOST] { let _ = SetWindowPos(w, to, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
    }
}

/// Whether it lies there as a window, and not over the whole screen.
fn rests(w: isize) -> bool { awake(w) && !unsafe { IsZoomed(handle(w)) }.as_bool() && !full(w) }

/// A film or F11.
fn full(w: isize) -> bool {
    let style = unsafe { GetWindowLongPtrW(handle(w), GWL_STYLE) } as u32;
    style & WS_CAPTION.0 != WS_CAPTION.0 && place_of(w).is_some_and(|p| tasks::whole_screen(handle(w)).is_some_and(|s| sides(s) == p))
}

/// Windows 11 rounds the corners of its windows.
pub fn round_windows() -> bool {
    static K: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *K.get_or_init(|| crate::panel::build().trim().parse::<u32>().is_ok_and(|b| b >= 22000))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Rect = rect(0.0, 0.0, 1000.0, 600.0);
    fn about<'a>(alive: &'a dyn Fn(isize) -> bool, least: &'a dyn Fn(isize) -> (f32, f32)) -> About<'a> { About { alive, least, gap: 10.0 } }
    fn laid(n: &Node, alive: &dyn Fn(isize) -> bool) -> Vec<(isize, Rect)> { let mut o = Vec::new(); n.lay(ROOM, &about(alive, &|_| (0.0, 0.0)), &mut o); o }
    fn many(n: isize) -> Node { let mut t = Node::Win(1); for i in 2..=n { assert!(t.put(i - 1, i, None, false)) } t }

    #[test]
    fn windows_fill_the_screen_without_touching() {
        for n in 1..9 {
            let all = laid(&many(n), &|_| true);
            assert_eq!(all.len(), n as usize);
            for (i, a) in all.iter().enumerate() {
                assert!(a.1.x >= 0.0 && a.1.y >= 0.0 && a.1.right() <= 1000.5 && a.1.bottom() <= 600.5, "{a:?}");
                for b in &all[i + 1..] { assert!(!a.1.meets(&b.1), "{a:?} {b:?}") }
            }
        }
        // The second lies beside the first, the third below the second.
        let all = laid(&many(3), &|_| true);
        assert_eq!((all[0].1, all[1].1.x, all[2].1.y), (rect(0.0, 0.0, 495.0, 600.0), 505.0, 305.0));
    }

    #[test]
    fn layouts_share_the_screen() {
        for layout in Layout::ALL.into_iter().skip(1) { for n in 1..10 { for tall in [false, true] {
            let wins: Vec<isize> = (1..=n).collect();
            let t = shape(layout, &wins, 0.55, tall).unwrap();
            let all = laid(&t, &|_| true);
            assert_eq!(all.len(), n as usize, "{layout:?}");
            for (i, a) in all.iter().enumerate() {
                assert!(a.1.w > 20.0 && a.1.h > 20.0 && a.1.right() <= 1001.0 && a.1.bottom() <= 601.0, "{layout:?} {n} {a:?}");
                for b in &all[i + 1..] { assert!(!a.1.meets(&b.1), "{layout:?} {a:?} {b:?}") }
            }
        } } }
        let of = |l, n: isize| laid(&shape(l, &(1..=n).collect::<Vec<_>>(), 0.6, false).unwrap(), &|_| true);
        let c = of(Layout::Columns, 3);
        assert!(c.iter().all(|a| (a.1.w - 326.0).abs() < 2.0 && a.1.h == 600.0), "{c:?}");
        let m = of(Layout::Master, 3);
        assert_eq!((m[0].1, m[1].1.h, m[2].1.h), (rect(0.0, 0.0, 594.0, 600.0), 295.0, 295.0));
        let g = of(Layout::Grid, 4);
        assert!(g.iter().all(|a| a.1.w == 495.0 && a.1.h == 295.0), "{g:?}");
        // Who is minimized leaves the others the same size.
        let t = shape(Layout::Columns, &[1, 2, 3], 0.5, false).unwrap();
        assert!(laid(&t, &|w| w != 2).iter().all(|a| a.1.w == 495.0));
    }

    #[test]
    fn a_minimized_window_keeps_its_place() {
        let t = many(3);
        let whole = laid(&t, &|_| true);
        assert_eq!(laid(&t, &|w| w != 2), vec![(1, whole[0].1), (3, rect(505.0, 0.0, 495.0, 600.0))]);
        assert_eq!(laid(&t, &|w| w == 3), vec![(3, ROOM)]);
        assert_eq!(laid(&t, &|_| true), whole);
    }

    #[test]
    fn closing_gives_the_place_to_the_neighbour() {
        assert_eq!(laid(&many(3).without(2).unwrap(), &|_| true)[1], (3, rect(505.0, 0.0, 495.0, 600.0)));
        assert_eq!(Node::Win(1).without(1), None);
    }

    #[test]
    fn lines_can_be_pulled_until_a_window_is_too_small() {
        let (all, none) = (|_| true, |_| (0.0, 0.0));
        let mut t = many(3);
        assert!(t.pull(ROOM, &about(&all, &none), 3, Way::Left, 700.0));
        let l = laid(&t, &|_| true);
        assert_eq!((l[0].1.right(), l[1].1.x, l[2].1.x), (690.0, 700.0, 700.0));
        assert!(t.pull(ROOM, &about(&all, &none), 2, Way::Down, 400.0));
        assert_eq!(laid(&t, &|_| true)[1].1.bottom(), 400.0);
        // What lay below each other still does, though there is more room beside it now.
        assert!(t.pull(ROOM, &about(&all, &none), 2, Way::Left, 200.0));
        assert_eq!(laid(&t, &|_| true)[2].1.x, 200.0);
        assert!(t.pull(ROOM, &about(&all, &none), 2, Way::Left, 700.0));
        // The screen ends there.
        assert!(!t.pull(ROOM, &about(&all, &none), 1, Way::Left, 50.0));
        let mut out = Vec::new();
        t.lay(ROOM, &about(&all, &|w| if w == 3 { (500.0, 100.0) } else { (0.0, 0.0) }), &mut out);
        assert_eq!((out[2].1.w, out[0].1.w), (500.0, 490.0));
        out.clear();
        many(2).lay(ROOM, &about(&all, &|_| (600.0, 100.0)), &mut out);
        assert_eq!(out[1].1, rect(0.0, 305.0, 1000.0, 295.0));
    }

    #[test]
    fn a_cut_can_be_turned_and_windows_swapped() {
        let all = |_| true;
        let none = |_| (0.0, 0.0);
        let mut t = many(2);
        assert!(t.turn(ROOM, &about(&all, &none), 2));
        assert_eq!(laid(&t, &|_| true)[1].1.y, 305.0);
        t.swap(1, 2);
        assert_eq!(laid(&t, &|_| true)[0].0, 2);
    }

    #[test]
    fn what_lies_side_by_side_stays_so() {
        let t = many(5);
        let all = laid(&t, &|_| true);
        let again = laid(&Node::found(&all).unwrap(), &|_| true);
        for (w, r) in &all { let n = again.iter().find(|a| a.0 == *w).unwrap().1; assert!((n.x - r.x).abs() < 9.0 && (n.y - r.y).abs() < 9.0 && (n.w - r.w).abs() < 16.0, "{w}: {r:?} {n:?}") }
        assert_eq!(Node::found(&[(1, ROOM), (2, rect(100.0, 100.0, 300.0, 300.0))]), None);
    }

    #[test]
    fn the_way_leads_to_the_nearest() {
        let all = laid(&many(3), &|_| true);
        let of = |w: usize| all[w - 1].1;
        assert_eq!((beside(&all[1..], of(1), Way::Right).is_some(), beside(&all, of(3), Way::Left), beside(&all, of(3), Way::Up), beside(&all, of(1), Way::Left)), (true, Some(1), Some(2), None));
    }

    #[test]
    fn the_middle_swaps_and_the_edges_cut() {
        assert_eq!((landing(ROOM, 500.0, 300.0), landing(ROOM, 50.0, 300.0), landing(ROOM, 500.0, 580.0), landing(ROOM, 990.0, 300.0)), (None, Some(Way::Left), Some(Way::Down), Some(Way::Right)));
    }

    #[test]
    fn an_empty_window_is_told_from_a_drawn_one() {
        let mut p = vec![255u8; 400 * 300 * 4];
        assert!(blank(&p) && blank(&[]));
        // A little noise or a caret is nothing yet, a line of text is.
        for i in 0..20 { p[(i * 400 + 9) * 4] = 0 }
        assert!(blank(&p));
        // The lower half is not even white yet.
        for b in &mut p[400 * 150 * 4..] { *b = 0 }
        assert!(blank(&p));
        for y in 20..32 { for x in 10..200 { if (x + y) % 3 == 0 { p[(y * 400 + x) * 4 + 1] = 0 } } }
        assert!(!blank(&p));
    }

    #[test]
    fn grey_stays_grey_around_the_wheel() {
        let c = next_hue(Color { r: 0.6, g: 0.6, b: 0.6, a: 1.0 });
        assert!((c.r - c.g).abs() < 0.01 && (c.g - c.b).abs() < 0.01);
    }
}
