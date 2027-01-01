//! Keeps glass in step with what lies behind it: a film as the wallpaper, and the programs under the panes.

use crate::eyes::{self, Spot, Watch};
use crate::geo::{rect, Rect};
use crate::live::{self, Film, News, Place, Shows};
use crate::store::Glass;
use crate::wall::{self, Raw, Scene, Soft};
use crate::{desk, pretended, tasks, App, Who, WALL};
use std::collections::HashMap;
use std::time::Instant;
use std::sync::atomic::Ordering::Relaxed;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct3D11::ID3D11ShaderResourceView;
use windows::Win32::UI::WindowsAndMessaging::*;

/// How far glass can reach for what lies beside it, in dp.
const AROUND: f32 = 40.0;

#[derive(Default)]
pub struct Moving {
    pub window: HWND,
    asked: Option<Film>,
    rests: bool,
    pictures: Option<[ID3D11ShaderResourceView; 2]>,
    /// Whether a picture of it was in the glass already.
    begun: bool,
    /// Glass still shows a film, and not the wallpaper.
    left: bool,
    /// What went wrong, for the settings.
    pub said: String,
    /// The screen is off.
    pub dark: bool,
    watched: Option<Watch>,
    /// Another program shows a wallpaper of its own that may move, and whether a picture of it is in the glass.
    pub guest: bool,
    followed: bool,
    coloured: Option<Instant>,
}

impl Moving {
    pub fn new(window: HWND) -> Moving { Moving { window, ..Default::default() } }
    /// The pictures of a film, or of the wallpaper of another program, are in the glass.
    pub fn film_plays(&self) -> bool { self.begun || self.followed }
    /// There is no film, and the wallpaper is in the glass.
    pub fn still(&self) -> bool { self.asked.is_none() }
    /// The glass shows a wallpaper again, so nothing of the film has to be replaced when it stops.
    pub fn forget(&mut self) { (self.begun, self.left, self.pictures) = (false, false, None) }
}

/// What a pane of glass shows: the programs behind it, or the wallpaper where there are none.
pub fn seen<'a>(behind: &'a HashMap<Who, Scene>, scene: &'a Scene, who: Who) -> &'a Scene { behind.get(&who).unwrap_or(scene) }

impl App {
    /// Whether anybody has to know which windows cover the screen.
    pub fn minds(&self) -> bool { self.st.bar.on || self.st.isle.on || !self.st.film.is_empty() }

    /// Starts, stops and holds the film, whatever the settings and the windows ask for.
    pub fn roll(&mut self) {
        // First the old one is laid over it.
        if self.ink.holds { return }
        let look = &self.st.look;
        let all = desk::whole(&self.screens);
        // Two of them at once would only cost twice, and this one would cover the other.
        let film = (!self.st.film.is_empty() && !self.moving.guest).then(|| Film {
            file: self.st.film.clone(),
            stirs: self.st.film_stirs,
            place: Place { window: self.moving.window.0 as isize, all, screens: self.screens.iter().map(|s| s.area).collect() },
            glass: if self.st.clear() { Shows::All } else if self.st.glassy() { Shows::Frost } else { Shows::Nothing },
            haze: if self.st.clear() { look.haze } else { 0.0 },
            blur: look.blur,
        });
        if film != self.moving.asked {
            let same = film.as_ref().zip(self.moving.asked.as_ref()).is_some_and(|(a, b)| a.file == b.file && a.place == b.place);
            // The same film goes on, only its glass is made differently.
            if !same { (self.moving.pictures, self.moving.begun) = (None, false) }
            self.moving.asked = film.clone();
            match film {
                Some(f) if same => live::order(live::Do::Show(f)),
                Some(f) => {
                    self.moving.said.clear();
                    self.look_around();
                    WALL.store(self.moving.window.0 as isize, Relaxed);
                    unsafe { let _ = SetWindowPos(self.moving.window, HWND_BOTTOM, all.left, all.top, all.right - all.left, all.bottom - all.top, SWP_NOACTIVATE | SWP_SHOWWINDOW); }
                    self.lower();
                    // While the desktop is shown it has to come up once more, with the widgets.
                    self.climb_soon();
                    live::order(live::Do::Show(f));
                }
                None => {
                    WALL.store(0, Relaxed);
                    unsafe { let _ = ShowWindow(self.moving.window, SW_HIDE); }
                    live::order(live::Do::Stop);
                    if std::mem::take(&mut self.moving.left) { self.read_wallpaper() }
                }
            }
        }
        // Nobody sees much of it behind a large window, and on the battery it would only cost time.
        let rests = self.moving.asked.is_some() && (self.filled() || self.games() || self.st.film_rests && self.taken() || self.moving.dark || self.st.film_saves && self.status.battery.is_some_and(|b| !b.1));
        if rests != self.moving.rests { self.moving.rests = rests; live::order(live::Do::Rest(rests)) }
    }

    /// Sees whether another program shows a wallpaper now.
    pub fn look_for_guest(&mut self) {
        let there = tasks::guest(&self.screens.iter().map(|s| s.area).collect::<Vec<_>>());
        if there == self.moving.guest { return }
        crate::trace(|| format!("another wallpaper: {there}"));
        (self.moving.guest, self.moving.coloured, self.panel.stale) = (there, None, true);
        if !there && std::mem::take(&mut self.moving.followed) { self.read_wallpaper() }
    }

    /// The glass shows what another program draws on the desktop.
    fn guest_moves(&mut self, raw: Raw) {
        if !self.moving.guest { return }
        let Ok(mut s) = Scene::new(&self.gpu, &raw, self.st.look.clone()) else { return };
        let first = !std::mem::replace(&mut self.moving.followed, true);
        if !first { s.dim = self.scene.dim + (raw.dim - self.scene.dim) * 0.2 }
        // Everything has to be drawn again for another accent, so that happens now and then, and only when it can be seen.
        let (a, b) = (raw.accent, self.scene.natural);
        let far = (a.r - b.r).abs() + (a.g - b.g).abs() + (a.b - b.b).abs() > 0.15;
        let turns = a.a > 0.0 && far && self.moving.coloured.is_none_or(|t| t.elapsed().as_secs() >= 5);
        if turns { self.moving.coloured = Some(Instant::now()) }
        s.natural = if turns { a } else { b };
        s.set(self.st.look.clone());
        self.scene = s;
        if first || turns { self.all_stale() }
        if self.st.glassy() { self.scene_moves() }
    }

    pub fn film_news(&mut self, news: News) {
        match news {
            News::Ready(handles) => {
                let [a, b] = handles.map(|h| self.gpu.shared(h).ok());
                self.moving.pictures = a.zip(b).map(|(a, b)| [a, b]);
            }
            News::Next(turn, soft) => {
                // One of a film that is gone already says nothing about this one.
                if self.moving.asked.is_some() && self.moving.pictures.is_some() { self.film_moves(turn, soft) }
                live::BUSY.store(false, Relaxed);
            }
            News::Failed(file, _) if file != self.st.film => {}
            News::Failed(_, why) => {
                crate::trace(|| format!("film failed: {why}"));
                self.moving.said = why;
                self.st.film.clear();
                self.panel.stale = true;
            }
        }
    }

    fn film_moves(&mut self, turn: usize, soft: Option<Soft>) {
        let clear = self.st.clear();
        self.moving.left = true;
        if let Some(s) = &soft { { let a = desk::whole(&self.screens); self.tiles.film(rect(a.left as f32, a.top as f32, (a.right - a.left) as f32, (a.bottom - a.top) as f32), s) } }
        let now = self.moving.pictures.as_ref().filter(|_| clear).map(|p| p[turn].clone());
        if self.ink.mixes() { self.moving.begun |= soft.is_some(); return self.ink_films(now, soft) }
        // It may be there before the wallpaper was read, which is not needed any more then. Until now nobody knew how large it is.
        let all = desk::whole(&self.screens);
        self.scene.area = rect(all.left as f32, all.top as f32, (all.right - all.left) as f32, (all.bottom - all.top) as f32);
        if let Some(p) = &self.moving.pictures { if clear { self.scene.clear = Some(p[turn].clone()) } }
        if let Some(s) = soft {
            if let Ok(frost) = self.gpu.moving_picture(self.scene.frost.clone(), s.w as u32, s.h as u32, &s.pixels) { self.scene.frost = Some(frost) }
            // From one scene to the next the glass does not jump from bright to dark.
            self.scene.dim = if self.moving.begun { self.scene.dim + (s.dim - self.scene.dim) * 0.2 } else { s.dim };
            if !self.moving.begun {
                self.moving.begun = true;
                self.scene.natural = s.accent;
                self.scene.set(self.st.look.clone());
                self.all_stale();
            }
        }
        // Without glass nobody sees the difference.
        if self.st.glassy() { self.scene_moves() }
    }

    /// The wallpaper in the glass is another one now.
    pub fn scene_moves(&mut self) {
        self.desk.lights();
        // Where programs lie behind the glass, the film is seen between them already.
        let App { bar, more, behind, .. } = self;
        for b in std::iter::once(bar).chain(more) { b.dull |= !behind.contains_key(&b.who) }
        self.isle.dull |= self.st.isle.skin == 0 && !self.behind.contains_key(&Who::Isle);
        for (who, stage) in [(Who::Panel, &mut self.panel.stage), (Who::Start, &mut self.start.stage), (Who::Peek, &mut self.bar.peek.stage)] { stage.stale |= !self.behind.contains_key(&who) }
    }

    /// Everything on the graphics chip is gone.
    pub fn forget_behind(&mut self) {
        self.behind.clear();
        (self.moving.watched, self.moving.asked, self.moving.pictures, self.moving.begun, self.moving.followed) = (None, None, None, false, false);
    }

    /// Tells the eyes which panes there are. They only do something while one of them has a program behind it.
    pub fn watch(&mut self) {
        let look = &self.st.look;
        let mut spots = Vec::new();
        let sees = !self.games() && eyes::SEES.load(Relaxed) && !self.moving.dark;
        if self.moving.guest && sees && !self.filled() && !(self.st.film_rests && self.taken()) { spots.push(Spot { who: Who::Desk, area: desk::whole(&self.screens) }) }
        if look.through && !matches!(look.glass, Glass::Plain | Glass::Material) && !self.filled() && sees {
            let s = self.bar.screen.scale;
            let more = AROUND * s;
            let cut = |r: Rect, a: RECT| RECT { left: ((r.x - more) as i32).max(a.left), top: ((r.y - more) as i32).max(a.top), right: ((r.right() + more) as i32).min(a.right), bottom: ((r.bottom() + more) as i32).min(a.bottom) };
            for b in self.bars().filter(|b| !b.ground.fullscreen) {
                if let Some(area) = b.stands(self.st.bar.on, AROUND) { spots.push(Spot { who: b.who, area }) }
            }
            if let Some(r) = self.isle_place() { spots.push(Spot { who: Who::Isle, area: r }) }
            for (who, r) in [(Who::Panel, self.panel.place()), (Who::Start, self.start.place()), (Who::Peek, self.bar.peek.place()), (Who::Switch, self.switch.place())] {
                if let Some(r) = r { let (x, y) = r.middle(); spots.push(Spot { who, area: cut(r, self.screen_at(x as i32, y as i32).area) }) }
            }
        }
        if self.moving.watched.as_ref().is_some_and(|w| w.spots == spots && w.look == *look) || self.moving.watched.is_none() && spots.is_empty() { return }
        self.behind.retain(|who, _| spots.iter().any(|s| s.who == *who));
        let without = [self.panel.window, self.find.window, self.start.window, self.isle.window].into_iter().chain(self.bars().map(|b| b.window)).chain(self.bar.peek.windows()).chain(self.switch.windows()).chain(crate::hidden::lists()).map(|w| w.0 as isize).collect();
        // Without glass only the colour matters.
        let often = std::time::Duration::from_millis(if self.st.glassy() { 50 } else { 5000 });
        let w = Watch { spots, without, desk: self.desk.window.0 as isize, often, look: look.clone() };
        eyes::watch(w.clone());
        self.moving.watched = Some(w);
    }

    /// Something else lies behind a pane now, or nothing any more.
    pub fn saw(&mut self, who: Who, raw: Option<Raw>) {
        if who == Who::Desk {
            if let Some(raw) = raw { self.guest_moves(raw) }
            return eyes::BUSY.store(false, Relaxed);
        }
        let wanted = self.moving.watched.as_ref().is_some_and(|w| w.spots.iter().any(|s| s.who == who));
        let before = self.behind.remove(&who);
        if raw.is_none() { wall::no_spare() }
        if let Some(raw) = raw.filter(|_| wanted) {
            let dim = before.as_ref().map(|b| b.dim);
            if let Ok(mut s) = Scene::next(&self.gpu, &raw, self.st.look.clone(), before) {
                // The accent is that of the wallpaper everywhere.
                s.accent = self.scene.accent;
                if let Some(d) = dim { s.dim = d + (s.dim - d) * 0.35 }
                self.behind.insert(who, s);
            }
            wall::used(raw);
        }
        eyes::BUSY.store(false, Relaxed);
        match who {
            Who::Bar | Who::Bar2 | Who::Bar3 | Who::Bar4 => for b in self.bars_mut() { b.dull |= b.who == who },
            Who::Isle => self.isle.dull = true,
            Who::Panel => self.panel.stage.stale = true,
            Who::Start => self.start.stage.stale = true,
            Who::Peek => self.bar.peek.stage.stale = true,
            Who::Switch => self.switch.stale = true,
            _ => {}
        }
    }

    /// Another window moved, and may be behind the glass.
    pub fn poke_eyes(&self) { if pretended().is_empty() && self.moving.watched.as_ref().is_some_and(|w| !w.spots.is_empty()) { eyes::now() } }
}
