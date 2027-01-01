//! The search: one field over a frosted wallpaper that finds apps, files and the web.

use crate::drop::{union, Drop, Stage};
use crate::field::Field;
use crate::geo::{rect, Rect};
use crate::gpu::*;
use crate::index::{self, File, Picture};
use crate::motion::*;
use crate::panel::{place_in, words_in, Page};
use crate::signs;
use crate::store::{State, ENGINES};
use crate::start::START;
use crate::ui::act;
use crate::{weather, App, Mouse, Who};
use std::{collections::HashMap, time::{Duration, Instant}};
use windows::core::Result;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::DirectComposition::{IDCompositionTarget, IDCompositionVisual2};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::*;

const WIDE: f32 = 800.0;
const BAR: f32 = 68.0;
const ROW: f32 = 58.0;
const GAP: f32 = 16.0;
/// The bar and results have some room around them for what grows past its edge.
const EDGE: f32 = 12.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    App(index::App),
    File(File),
    Address(String),
    Web(String),
    Settings,
    /// Some apps, each in its place.
    Scene(String),
}

/// A row that comes, moves to another place or goes.
struct Line { hit: Hit, y: Spring, show: Spring }

const POPS: Kind = (0.68, 340.0);
const MOVES_UP: Kind = (0.8, 320.0);

/// Whether both are the same row. What the web is asked for changes with each letter, but its row stays.
fn same(a: &Hit, b: &Hit) -> bool { a == b || matches!((a, b), (Hit::Web(_), Hit::Web(_)) | (Hit::Address(_), Hit::Address(_))) }

pub struct Find {
    pub window: HWND,
    target: Option<IDCompositionTarget>,
    top: Option<IDCompositionVisual2>,
    back: Option<Layer>,
    /// The glass of the field flows out of the bar, or out of itself.
    glass: Option<Layer>,
    drop: Drop,
    home: Rect,
    pub source: Option<Rect>,
    stage: Stage,
    front: Option<Layer>,
    pub open: bool,
    up: Spring,
    /// The screen it is on, in pixels, and where the bar starts, in dp.
    area: Rect,
    scale: f32,
    from: (f32, f32),
    pub field: Field,
    pub apps: Vec<index::App>,
    files: Vec<File>,
    hits: Vec<Hit>,
    chosen: usize,
    lines: Vec<Line>,
    /// The glass on the chosen row. It drips out of the field and runs back into it.
    pill: Drop,
    /// The field gives a little with each letter.
    beat: Spring,
    /// A bead that jumps out of the field above the letter that was typed.
    bead: Spring,
    bead_x: f32,
    landed: bool,
    icons: HashMap<String, Option<ID2D1Bitmap1>>,
    turn: u32,
    mouse: (f32, f32),
    pub blink: (bool, Instant),
    /// What was clicked with the right button.
    pub asked: Option<Hit>,
    pub stale: bool,
    fresh: bool,
}

impl Find {
    pub fn forget_icons(&mut self) { self.icons.clear() }

    pub fn new(gpu: &Gpu, window: HWND) -> Result<Find> {
        let mut find = Find {
            window, target: None, top: None, back: None, glass: None, drop: Drop::new(), home: Rect::default(), source: None, stage: Stage::default(), front: None, open: false, up: Spring::new(0.0, SWIFT), area: Rect::default(), scale: 1.0, from: (0.0, 0.0), field: Field::default(),
            apps: Vec::new(), files: Vec::new(), hits: Vec::new(), chosen: 0, lines: Vec::new(), pill: Drop::new(), beat: Spring::new(0.0, (0.36, 420.0)), bead: Spring::new(0.0, (0.5, 210.0)), bead_x: 0.0, landed: true, icons: HashMap::new(), turn: 0, mouse: (-1.0, -1.0), asked: None, blink: (true, Instant::now()), stale: false, fresh: false,
        };
        find.attach(gpu)?;
        Ok(find)
    }

    pub fn attach(&mut self, gpu: &Gpu) -> Result<()> {
        let (target, top) = root(gpu, self.window)?;
        (self.back, self.glass, self.front) = (Some(Layer::new(gpu, &top)?), Some(Layer::new(gpu, &top)?), Some(Layer::new(gpu, &top)?));
        (self.target, self.top) = (Some(target), Some(top));
        (self.stale, self.fresh) = (true, true);
        Ok(())
    }

    pub fn drop_layers(&mut self) {
        self.icons.clear();
        (self.back, self.glass, self.front, self.top, self.target) = (None, None, None, None, None);
    }

    fn awake(&mut self) {
        self.blink = (true, Instant::now() + Duration::from_millis(530));
        self.stale = true;
    }

    fn row(&self, i: usize) -> Rect { rect(EDGE, EDGE + BAR + GAP + ROW * i as f32, WIDE, ROW) }

    fn choose(&mut self, to: usize) {
        if to == self.chosen { return }
        self.chosen = to;
        self.pour();
        self.stale = true;
    }

    /// From dp of the rows to pixels of the screen.
    fn on_screen(&self, r: Rect) -> Rect { let s = self.scale; rect(self.area.x + (self.from.0 + r.x) * s, self.area.y + (self.from.1 + r.y) * s, r.w * s, r.h * s) }

    /// Where the glass of the chosen row waits while there is none.
    fn inside(&self) -> Rect { self.on_screen(rect(EDGE + 30.0, EDGE + BAR - 38.0, 30.0, 30.0)) }

    /// Sends the glass to the chosen row.
    fn pour(&mut self) {
        let to = if self.hits.is_empty() { self.inside() } else { self.on_screen(self.row(self.chosen)) };
        self.pill.go(to);
    }

    /// The field answers to what was typed: it swells, and a bead jumps out of it. Less when something was taken away.
    fn splash(&mut self, more: bool) {
        self.beat.speed += if more { 26.0 } else { -20.0 };
        self.beat.speed = self.beat.speed.clamp(-34.0, 40.0);
        if more { self.bead.speed = (self.bead.speed + 22.0).min(26.0) }
    }
}

/// How well a name fits what was typed. Nothing means not at all.
pub fn fits(name: &str, typed: &str) -> Option<i32> {
    let name = name.to_lowercase();
    if name == typed { return Some(50) }
    if name.starts_with(typed) { return Some(40) }
    let words = || name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    let parts: Vec<&str> = typed.split_whitespace().collect();
    if parts.iter().all(|p| words().any(|w| w.starts_with(p))) { return Some(30) }
    // The first letters, such as vsc for Visual Studio Code.
    let firsts: String = words().filter_map(|w| w.chars().next()).collect();
    if typed.chars().count() > 1 && firsts.starts_with(typed) { return Some(20) }
    if typed.chars().count() > 1 && name.contains(typed) { return Some(10) }
    None
}

/// Whether what was typed is an address, such as example.com/page.
fn address(typed: &str) -> Option<String> {
    if typed.contains(char::is_whitespace) { return None }
    let low = typed.to_lowercase();
    if (low.starts_with("https://") || low.starts_with("http://")) && low.len() > 10 { return Some(typed.into()) }
    let host = low.split(['/', '?', '#']).next()?;
    let (name, port) = host.split_once(':').unwrap_or((host, ""));
    if !port.chars().all(|c| c.is_ascii_digit()) { return None }
    if name == "localhost" { return Some(format!("http://{typed}")) }
    let (rest, end) = name.rsplit_once('.')?;
    const ENDS: [&str; 34] = [
        "com", "org", "net", "io", "dev", "app", "co", "ai", "gg", "tv", "me", "info", "edu", "gov", "de", "uk", "fr", "es", "it", "nl", "pl", "pk", "in", "ca", "au", "us", "eu", "ch", "at", "se", "jp", "br", "xyz", "online",
    ];
    let good = ENDS.contains(&end) && rest.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '-'));
    good.then(|| format!("https://{typed}"))
}

/// Everything that fits what was typed, at most [room] of it. The web comes last.
pub fn gather(st: &State, apps: &[index::App], files: &[File], raw: &str, room: usize) -> Vec<Hit> {
    let typed = raw.to_lowercase();
    let mut fitting: Vec<_> = apps.iter().filter_map(|a| fits(&a.name, &typed).map(|n| (n + (st.uses(&a.path) as i32).min(9), a))).collect();
    fitting.sort_by_key(|a| (std::cmp::Reverse(a.0), a.1.name.chars().count()));
    let mut hits: Vec<Hit> = address(raw).map(Hit::Address).into_iter().collect();
    hits.extend(fitting.into_iter().take(5).map(|a| Hit::App(a.1.clone())));
    hits.extend(st.scenes.iter().filter(|s| fits(&s.name, &typed).is_some() || fits("scene", &typed).is_some()).take(3).map(|s| Hit::Scene(s.name.clone())));
    if fits("Yugen settings", &typed).is_some() { hits.push(Hit::Settings) }
    // Files of the last letters stay until the answer to the new ones is there.
    let words: Vec<&str> = typed.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    hits.extend(files.iter().filter(|x| { let n = x.name.to_lowercase(); words.iter().all(|w| n.contains(w)) }).cloned().map(Hit::File));
    hits.truncate(room.max(2) - 1);
    hits.push(Hit::Web(raw.into()));
    hits
}

/// What a row needs to be drawn.
pub struct Seen<'a> {
    pub icons: &'a HashMap<String, Option<ID2D1Bitmap1>>,
    pub engine: usize,
    pub accent: Color,
}

impl Hit {
    /// Where its icon comes from.
    pub fn path(&self) -> Option<&str> { match self { Hit::App(a) => Some(&a.path), Hit::File(x) => Some(&x.path), _ => None } }

    /// One row, with an icon of [size].
    pub fn draw(&self, p: &Painter, row: Rect, size: f32, seen: &Seen) {
        let y = row.y + (row.h - BODY.high()) / 2.0;
        let icon = rect(row.x + 22.0, row.y + (row.h - size) / 2.0, size, size);
        let x = icon.right() + 18.0;
        let room = row.right() - x - 28.0;
        let c = bright(seen.accent);
        let sign = |s| p.icon(s, icon.x + size / 8.0, icon.y + size / 8.0, size * 0.75, c);
        if let Some(Some(b)) = self.path().and_then(|q| seen.icons.get(q)) { if self.path().is_some_and(index::is_app) { p.glyph(b, icon) } else { p.image(b, icon) } }
        let (name, more) = match self {
            Hit::App(a) => (a.name.clone(), String::new()),
            Hit::File(x) => {
                let folder = x.path.rsplit_once('\\').map_or("", |p| p.0).rsplit('\\').next().unwrap_or("");
                (x.name.clone(), folder.into())
            }
            Hit::Address(a) => { sign(signs::GLOBE); (a.split_once("://").map_or(a.as_str(), |p| p.1).into(), "Open website".into()) }
            Hit::Web(words) => { sign(signs::GLOBE); (words.clone(), ENGINES[seen.engine.min(ENGINES.len() - 1)].0.into()) }
            Hit::Scene(name) => { sign(signs::LAYOUT); (name.clone(), "Open scene".into()) }
            Hit::Settings => { sign(signs::SETTINGS); ("Yugen settings".into(), String::new()) }
        };
        let part = if more.is_empty() { room } else { room * 0.68 };
        let (nw, _) = p.text(&name, x, y, part, BODY, white(1.0), Side::Left, 1);
        if !more.is_empty() { p.text(&more, x + nw + 20.0, row.y + (row.h - LABEL.high()) / 2.0, room - nw - 20.0, LABEL, SOFT, Side::Right, 1); }
    }
}

impl App {
    pub fn toggle_find(&mut self) {
        if self.find.open { return self.close_find() }
        self.close_start();
        unsafe {
            // A game that has the whole screen to itself keeps it.
            if SHQueryUserNotificationState().is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN) { return }
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            let s = self.screen_at(at.x, at.y).clone();
            self.tries(0);
            let f = &mut self.find;
            f.area = rect(s.area.left as f32, s.area.top as f32, (s.area.right - s.area.left) as f32, (s.area.bottom - s.area.top) as f32);
            f.scale = s.scale;
            let (w, h) = (f.area.w / s.scale, f.area.h / s.scale);
            f.from = ((w - WIDE) / 2.0 - EDGE, (h * 0.16).max(20.0) - EDGE);
            (f.open, f.fresh, f.mouse) = (true, true, (-1.0, -1.0));
            f.field = Field::default();
            f.files.clear();
            f.hits.clear();
            f.lines.clear();
            f.chosen = 0;
            f.up.goal = 1.0;
            let to = rect(f.area.x + (f.from.0 + EDGE) * s.scale, f.area.y + (f.from.1 + EDGE) * s.scale, WIDE * s.scale, BAR * s.scale);
            let round = BAR * s.scale;
            f.home = f.source.take().unwrap_or(rect(to.middle().0 - round / 2.0, to.y, round, round));
            f.drop.jump(f.home);
            f.drop.go(to);
            f.stage.set(f.area);
            f.pill.jump(f.inside());
            (f.landed, f.bead) = (false, Spring::new(0.0, f.bead.kind));
            f.beat.jump(0.0);
            f.awake();
            let _ = SetWindowPos(f.window, HWND_TOPMOST, s.area.left, s.area.top, s.area.right - s.area.left, s.area.bottom - s.area.top, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            crate::come(f.window);
        }
        // Apps that were installed since the last time are found too.
        index::apps();
        self.seek();
    }

    pub fn close_find(&mut self) {
        self.find.open = false;
        self.find.up.shut();
        let f = &mut self.find;
        f.drop.go(f.home);
        f.pill.go(f.home);
        for l in &mut f.lines { (l.show.goal, l.show.kind) = (0.0, SWIFT) }
        f.turn += 1;
    }

    pub fn apps(&mut self, apps: Vec<index::App>) {
        if apps == self.find.apps || apps.is_empty() { return }
        self.find.apps = apps;
        if matches!(self.panel.shown(), Some(crate::panel::Page::Apps(_))) { self.panel.stale = true }
        self.sort_windows();
        if self.find.open { self.seek() }
        self.start_icons();
    }

    pub fn files(&mut self, turn: u32, files: Vec<File>) {
        if turn == START | self.start.turn && self.start.open { return self.start_files(files) }
        if turn != self.find.turn || !self.find.open { return }
        self.find.files = files;
        self.seek();
    }

    pub fn icon(&mut self, path: String, icon: Option<Picture>) {
        if !self.find.open { return }
        let made = icon.and_then(|(w, h, pixels)| self.gpu.bitmap(w, h, &pixels).ok());
        self.find.icons.insert(path, made);
        self.find.stale = true;
    }

    /// Puts the list together from what is known already.
    fn seek(&mut self) {
        let typed = self.find.field.text.trim().to_lowercase();
        let raw = self.find.field.text.trim().to_string();
        let f = &mut self.find;
        // As many as the screen has room for.
        let room = (((f.area.h / f.scale - f.from.1 - EDGE - BAR - GAP) / ROW) as usize).clamp(3, 9);
        let hits = if typed.is_empty() {
            let mut used: Vec<_> = f.apps.iter().filter(|a| self.st.uses(&a.path) > 0).collect();
            used.sort_by_key(|a| std::cmp::Reverse(self.st.uses(&a.path)));
            used.into_iter().take(6.min(room)).cloned().map(Hit::App).collect()
        } else { gather(&self.st, &f.apps, &f.files, &raw, room) };
        // What was chosen with the arrows stays chosen when files come in.
        let kept = f.hits.get(f.chosen).filter(|_| f.chosen > 0).and_then(|h| hits.iter().position(|n| n == h)).unwrap_or(0);
        if hits != f.hits {
            let asks: Vec<String> = hits.iter().filter_map(Hit::path).filter(|p| !f.icons.contains_key(*p)).map(String::from).collect();
            for p in &asks { f.icons.insert(p.clone(), None); }
            if !asks.is_empty() { index::icons(asks, (32.0 * f.scale).round() as i32) }
        }
        // Rows that stay flow to their new place, new ones drip out of the field one after the other.
        for l in &mut f.lines {
            match hits.iter().position(|h| same(h, &l.hit)) {
                Some(i) => { l.hit = hits[i].clone(); (l.y.goal, l.show.goal, l.show.kind) = (ROW * i as f32, 1.0, POPS) }
                None => (l.show.goal, l.show.kind) = (0.0, (1.0, 900.0)),
            }
        }
        let wait = if f.up.at < 0.5 { 0.7 } else { 0.0 };
        let mut nth = 0.0;
        for (i, h) in hits.iter().enumerate() {
            if f.lines.iter().any(|l| same(h, &l.hit)) { continue }
            let mut l = Line { hit: h.clone(), y: Spring::far(ROW * i as f32 - 24.0, MOVES_UP), show: Spring::new(-wait - 0.22 * nth, POPS) };
            (l.y.goal, l.show.goal) = (ROW * i as f32, 1.0);
            f.lines.push(l);
            nth += 1.0;
        }
        f.hits = hits;
        f.chosen = kept;
        f.pour();
        f.stale = true;
    }

    fn sought(&mut self) {
        self.find.awake();
        self.find.turn += 1;
        self.find.chosen = 0;
        self.seek();
        let turn = self.find.turn;
        if self.find.field.text.trim().chars().count() < 2 { self.find.files.clear(); return }
        // The index is asked once the typing slows down.
        self.after(110, act(move |a| if a.find.turn == turn && a.find.open { index::files(turn, a.find.field.text.trim()) }));
    }

    fn run_hit(&mut self, i: usize) {
        let Some(hit) = self.find.hits.get(i).cloned() else { return };
        self.close_find();
        self.follow(hit);
    }

    /// What else can be done with a row, in a small menu at that place.
    fn ask_hit(&mut self, i: usize, x: f32, y: f32) {
        let Some(hit) = self.find.hits.get(i).filter(|h| h.path().is_some()).cloned() else { return };
        self.find.asked = Some(hit);
        self.open_at(Page::Hit, x as i32, y as i32);
    }

    /// Closes the search when another window came to the front. Its own menu does not count, see [App::start_gone].
    pub fn find_gone(&mut self) {
        if !self.find.open || !crate::pretended().is_empty() { return }
        self.after(60, act(|a| {
            let front = unsafe { GetForegroundWindow() };
            if a.find.open && front != a.find.window && a.panel.shown() != Some(Page::Hit) { a.close_find() }
        }));
    }

    /// Opens what was found.
    pub fn follow(&mut self, hit: Hit) {
        match hit {
            Hit::App(a) => { self.st.opened(&a.path); index::open(&a.path) }
            Hit::File(f) => index::open(&f.path),
            Hit::Address(a) => index::open(&a),
            Hit::Web(words) => index::open(&format!("{}{}", ENGINES[self.st.engine.min(ENGINES.len() - 1)].1, weather::encode(&words))),
            Hit::Scene(name) => self.scene_open(&name),
            Hit::Settings => self.open(Page::Settings),
        }
    }

    pub fn find_mouse(&mut self, kind: Mouse, x: f32, y: f32) {
        let f = &mut self.find;
        if !f.open { return }
        let moved = (x, y) != f.mouse;
        // The first place is only where the pointer happened to be.
        let first = f.mouse.0 < 0.0;
        f.mouse = (x, y);
        let (x, y) = (x / f.scale - f.from.0, y / f.scale - f.from.1);
        let over = (0..f.hits.len()).find(|i| f.row(*i).has(x, y));
        let bar = rect(EDGE, EDGE, WIDE, BAR);
        match kind {
            Mouse::Move => if let Some(i) = over { if moved && !first { f.choose(i) } },
            Mouse::Down => {
                if bar.has(x, y) {
                    let to = place_in(&self.gpu, &f.field, words_area(), x, SEEK);
                    f.field.go(to, false);
                    f.awake();
                } else if let Some(i) = over { f.choose(i) } else { self.close_find() }
            }
            Mouse::Up => if let Some(i) = over.filter(|i| *i == f.chosen) { self.run_hit(i) },
            Mouse::Right => if let Some(i) = over { f.choose(i); let (x, y) = (f.area.x + f.mouse.0, f.area.y + f.mouse.1); self.ask_hit(i, x, y) },
            _ => {}
        }
    }

    pub fn find_char(&mut self, c: char) {
        if !self.find.open || unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0 && unsafe { GetKeyState(VK_MENU.0 as i32) } >= 0 { return }
        self.find.field.put(&c.to_string());
        self.find.splash(!c.is_control());
        self.sought();
    }

    pub fn find_key(&mut self, key: VIRTUAL_KEY) {
        if !self.find.open { return }
        let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
        let (ctrl, shift) = (down(VK_CONTROL), down(VK_SHIFT));
        let n = self.find.hits.len();
        match key {
            VK_ESCAPE => self.close_find(),
            VK_RETURN => self.run_hit(self.find.chosen),
            VK_APPS => { let r = self.find.on_screen(self.find.row(self.find.chosen)); self.ask_hit(self.find.chosen, r.x + r.w * 0.3, r.bottom()) }
            VK_UP | VK_DOWN | VK_TAB if n > 0 => {
                let back = key == VK_UP || key == VK_TAB && shift;
                let now = self.find.chosen;
                self.find.choose(if back { (now + n - 1) % n } else { (now + 1) % n });
            }
            _ => {
                let window = self.find.window;
                let before = self.find.field.text.clone();
                if self.find.field.key(key, ctrl, shift, window) { if self.find.field.text != before { let more = self.find.field.text.len() > before.len(); self.find.splash(more); self.sought() } else { self.find.awake() } }
            }
        }
    }

    pub fn find_frame(&mut self, seconds: f32) -> bool {
        let App { find: f, gpu, scene, st, .. } = self;
        if !f.open && f.up.at == 0.0 && f.up.goal == 0.0 { return false }
        let moved = f.up.step(seconds) | f.drop.step(seconds);
        // It lands with a little splash.
        if f.open && !f.landed && f.drop.left() < 26.0 * f.scale { f.landed = true; f.beat.speed = 22.0 }
        let pours = f.pill.step(seconds) | f.beat.step(seconds) | f.bead.step(seconds);
        let mut lines = false;
        for l in &mut f.lines { lines |= l.y.step(seconds) | l.show.step(seconds) }
        f.lines.retain(|l| l.show.goal > 0.0 || l.show.at > 0.01);
        if !f.open && f.up.at < 0.02 && f.drop.left() < 8.0 {
            f.up.jump(0.0);
            // Nothing of it stays in memory while it is closed.
            f.icons.clear();
            f.hits.clear();
            f.files.clear();
            f.lines.clear();
            f.chosen = 0;
            for l in [&mut f.back, &mut f.glass, &mut f.front].into_iter().flatten() { l.clear() }
            unsafe { let _ = ShowWindow(f.window, SW_HIDE); }
            gpu.rest();
            return false;
        }
        let (w, h) = (f.area.w / f.scale, f.area.h / f.scale);
        if moved || pours || f.fresh {
            let (s, frost) = (f.scale, |r: Rect| Body { r, round: r.w.min(r.h) / 2.0, soft: 1.0, dark: 0.0 });
            let beat = f.beat.at.clamp(-1.5, 1.5);
            let d = f.drop.rect();
            let field = frost(rect(d.x - 6.0 * beat * s, d.y - 2.5 * beat * s, d.w + 12.0 * beat * s, d.h + 5.0 * beat * s));
            // The further the glass on a row is stretched, the narrower it gets.
            let r = f.pill.rect();
            let slim = ((r.h / (ROW * s) - 1.0) * 14.0).clamp(0.0, 26.0) * s;
            let pill = frost(if r.w > 200.0 * s { rect(r.x + slim, r.y, r.w - 2.0 * slim, r.h) } else { r });
            let mut panes = vec![(field, Some((pill, f.pill.melt.at.max(1.0))))];
            // Words are drawn from the left, so the bead follows the caret.
            if f.open && f.landed {
                let words = words_area();
                let to = words.x + 20.0 + gpu.measure(&f.field.text[..f.field.at], SEEK, 1e5, 1).0.min(words.w - 40.0);
                f.bead_x = if f.bead.moving() && f.bead.at > 0.1 { f.bead_x + (to - f.bead_x) * (seconds * 26.0).min(1.0) } else { to };
                let up = f.bead.at.clamp(0.0, 1.3);
                if up > 0.02 {
                    let size = 9.0 + 3.0 * (1.0 - up).max(0.0);
                    let at = f.on_screen(rect(f.bead_x - size, EDGE + size + 2.0 - 30.0 * up - size, 2.0 * size, 2.0 * size));
                    panes.push((field, Some((frost(at), 26.0 * (up * 3.0).min(1.0)))));
                }
            }
            let need = union(union(union(d, f.drop.goal), f.pill.rect()), f.pill.goal);
            if let Some(glass) = &mut f.glass { f.stage.pour(gpu, scene, glass, s, need, &panes) }
        }
        if f.fresh {
            f.fresh = false;
            if let Some(back) = &mut f.back {
                // The edge of the glass lies outside the screen.
                let _ = gpu.paint(back, f.area.w as u32, f.area.h as u32, (f.area.x, f.area.y), f.scale, scene, |p| {
                    p.glass(rect(-80.0, -80.0, w + 160.0, h + 160.0), 0.0, Behind::Frost, NONE);
                    p.fill(rect(0.0, 0.0, w, h), 0.0, rgb(SCRIM, 0.38));
                });
            }
        }
        if f.stale || lines || pours {
            f.stale = false;
            let tall = EDGE * 2.0 + BAR + GAP + ROW * f.lines.iter().map(|l| (l.y.at.max(l.y.goal) / ROW).ceil() as usize + 1).max().unwrap_or(1).max(1) as f32;
            let at = (f.area.x + (f.from.0 * f.scale).round(), f.area.y + (f.from.1 * f.scale).round());
            if let Some(front) = &mut f.front {
                let _ = gpu.paint(front, ((WIDE + 2.0 * EDGE) * f.scale) as u32, (tall * f.scale) as u32, at, f.scale, scene, |p| {
                    let bar = rect(EDGE, EDGE, WIDE, BAR);
                    let glass = rect(bar.x + 24.0, bar.y + (BAR - 26.0) / 2.0, 26.0, 26.0);
                    p.zoomed(glass, 1.0 + 0.13 * f.beat.at.clamp(-1.2, 1.2), |p| p.icon(signs::SEARCH, glass.x, glass.y, glass.w, white(0.9)));
                    words_in(p, words_area(), &f.field, "Search apps, files and the web", true, f.blink.0, scene.accent, SEEK, 20.0);
                    if f.lines.is_empty() && f.hits.is_empty() {
                        p.text("The apps you open here will wait in this place.", EDGE, bar.bottom() + GAP + 14.0, WIDE, BODY, SOFT, Side::Middle, 1);
                        return;
                    }
                    let top = bar.bottom() + GAP;
                    for l in &f.lines {
                        let on = l.show.at.max(0.0);
                        if on <= 0.0 { continue }
                        let row = rect(EDGE, top + l.y.at, WIDE, ROW);
                        // Each one grows out of its left end, where its icon is.
                        let before = p.lean(rect(EDGE, row.y, 90.0, ROW), 0.86 + 0.14 * on, (0.0, 0.0), ((on - 0.1) * 1.3).clamp(0.0, 1.0));
                        l.hit.draw(p, row, 32.0, &Seen { icons: &f.icons, engine: st.engine, accent: scene.accent });
                        p.back(before);
                    }
                });
                crate::say::tell(Who::Find, 0, at, f.scale, || std::iter::once(rect(EDGE, EDGE, WIDE, BAR)).chain((0..f.hits.len()).map(|i| rect(EDGE, EDGE + BAR + GAP + ROW * i as f32, WIDE, ROW))).map(|area| crate::say::Spot { area, zone: None, is: None }).collect());
            }
        }
        if let (Some(back), Some(front)) = (&f.back, &f.front) {
            let up = f.up.at;
            back.fade(gpu, up);
            if let Some(glass) = &f.glass { glass.fade(gpu, up * 6.0) }
            // The words wait until the glass has room for them.
            let room = if f.open { (1.0 - f.drop.left() / (80.0 * f.scale)).clamp(0.0, 1.0) } else { 1.0 };
            front.fade(gpu, (up * 1.4 - 0.4) * room);
            front.put((f.from.0 * f.scale).round(), (f.from.1 * f.scale).round());
        }
        moved | pours | lines
    }
}

const SEEK: Style = Style(24.0, 500.0, -0.01, 1.3);
fn words_area() -> Rect { rect(EDGE + 46.0, EDGE, WIDE - 60.0, BAR) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_fit_by_their_beginnings() {
        assert!(fits("Visual Studio Code", "vsc").is_some());
        assert!(fits("Visual Studio Code", "code") > fits("Unicode Map", "code"));
        assert!(fits("Paint", "paint") > fits("Paint 3D", "paint"));
        assert_eq!(fits("Paint", "x"), None);
        assert!(fits("Visual Studio Code", "stu vis").is_some());
    }

    #[test]
    fn addresses_are_told_from_words() {
        assert_eq!(address("github.com/a"), Some("https://github.com/a".into()));
        assert_eq!(address("http://10.0.0.1"), Some("http://10.0.0.1".into()));
        assert_eq!(address("localhost:3000"), Some("http://localhost:3000".into()));
        for no in ["notes.txt", "hello", "a b.com", ".com", "main.rs"] { assert_eq!(address(no), None, "{no}") }
    }
}
