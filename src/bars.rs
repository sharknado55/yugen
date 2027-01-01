//! A bar on every screen. The one that was touched last is [App::bar], and everything that opens belongs to it. The others wait
//! in [App::more] and are swapped in while they are drawn.

use crate::bar::Bar;
use crate::tasks::{self, Ground, See};
use crate::{pretended, App, Screen, Who};
use std::time::Instant;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::*;

/// The bars that are not on the main screen.
const REST: [Who; 3] = [Who::Bar2, Who::Bar3, Who::Bar4];

impl App {
    pub fn bars(&self) -> impl Iterator<Item = &Bar> { std::iter::once(&self.bar).chain(&self.more) }
    pub fn bars_mut(&mut self) -> impl Iterator<Item = &mut Bar> { std::iter::once(&mut self.bar).chain(&mut self.more) }
    pub fn bar_of(&self, who: Who) -> &Bar { self.bars().find(|b| b.who == who).unwrap_or(&self.bar) }

    /// Does something with each bar in its place. The previews stay with the one that is in use.
    pub fn each_bar(&mut self, mut what: impl FnMut(&mut App) -> bool) -> bool {
        let mut any = what(self);
        for i in 0..self.more.len() {
            std::mem::swap(&mut self.bar, &mut self.more[i]);
            any |= what(self);
            std::mem::swap(&mut self.bar, &mut self.more[i]);
        }
        any
    }

    /// The bar that is touched becomes the one in use.
    pub fn use_bar(&mut self, who: Who) {
        let Some(i) = self.more.iter().position(|b| b.who == who) else { return };
        self.close_peek();
        std::mem::swap(&mut self.bar, &mut self.more[i]);
        std::mem::swap(&mut self.bar.peek, &mut self.more[i].peek);
    }

    /// The pointer left a bar, perhaps after it came to another one.
    pub fn left_bar(&mut self, who: Who) -> bool {
        let Some(b) = self.more.iter_mut().find(|b| b.who == who) else { return false };
        (b.over, b.left, b.hover, b.stale) = (false, Some(Instant::now()), None, true);
        true
    }

    /// Keys mean the bar on the screen with the pointer.
    pub fn bar_here(&mut self) {
        if self.start.open || !pretended().is_empty() { return }
        let mut at = POINT::default();
        unsafe { let _ = GetCursorPos(&mut at); }
        let area = self.screen_at(at.x, at.y).area;
        let who = self.bars().find(|b| b.screen.area == area).map(|b| b.who);
        if let Some(who) = who { self.use_bar(who) }
    }

    /// As many bars as there are screens, each on its own.
    pub fn fit_bars(&mut self) {
        self.use_bar(Who::Bar);
        self.bar.screen = self.screen_named("").clone();
        let main = self.bar.screen.area;
        let rest: Vec<Screen> = if self.st.bar.on && self.st.bar.every { self.screens.iter().filter(|s| s.area != main).take(REST.len()).cloned().collect() } else { Vec::new() };
        for b in self.more.drain(rest.len().min(self.more.len())..) {
            tasks::release(b.window.0 as isize);
            unsafe { let _ = ShowWindow(b.window, SW_HIDE); }
        }
        for (i, screen) in rest.into_iter().enumerate() {
            if let Some(b) = self.more.iter_mut().find(|b| b.who == REST[i]) { b.screen = screen; continue }
            let Ok(mut b) = Bar::new(&self.gpu, REST[i], self.homes[i], [HWND::default(); 2], screen) else { break };
            (b.wins, b.told, b.front, b.second, b.ready) = (self.bar.wins.clone(), self.bar.told, self.bar.front, self.bar.second, self.bar.ready);
            self.more.push(b);
        }
        let covered = self.bars().map(|b| b.screen.area).collect();
        tasks::cover(covered);
        if self.st.bar.on && self.bar.ready { tasks::show_tray(false) }
        self.sort_windows();
    }

    /// Draws all of them. What changed for one changed for each.
    pub fn bars_frame(&mut self, seconds: f32) -> bool {
        let (stale, moved) = (self.bars().any(|b| b.stale), self.bars().any(|b| b.moved));
        for b in self.bars_mut() { b.stale |= stale; b.moved |= moved }
        self.each_bar(|a| { let who = a.bar.who; a.ink_tint(who); a.bar_frame(seconds) })
    }

    /// All windows that a bar can ever have, for the one who brings the taskbar back.
    pub fn bar_windows(&self) -> Vec<isize> { std::iter::once(self.bar_of(Who::Bar).window).chain(self.homes).map(|w| w.0 as isize).collect() }

    pub fn look_around(&mut self) {
        self.look_for_guest();
        if !self.minds() { return }
        tasks::see(See::Ground(self.bars().map(|b| (b.screen.area, b.pill(), b.edge)).collect()));
    }

    /// How the windows lie on the main screen, where the island is.
    pub fn ground(&self) -> &Ground { &self.bar_of(Who::Bar).ground }
    /// Something fills every screen, or at least leaves nothing of the desktop to see.
    pub fn filled(&self) -> bool { self.bars().all(|b| b.ground.fullscreen) }
    pub fn covered(&self) -> bool { self.bars().count() == self.screens.len() && self.bars().all(|b| b.ground.fullscreen || b.ground.maximized) }

    /// As covered, or shared by windows in a layout. The wallpaper then only shows in the gaps.
    pub fn taken(&self) -> bool { self.bars().count() == self.screens.len() && self.bars().all(|b| b.ground.fullscreen || b.ground.full()) }

    /// The layout got its first window on a screen, or lost its last one.
    pub fn tiles_fill(&mut self) {
        for (area, ground) in self.bars().map(|b| (b.screen.area, b.ground)).collect::<Vec<_>>() { if ground.tiled != self.tiled_on(area) { self.stand(area, ground) } }
    }

    pub fn stand(&mut self, area: RECT, mut ground: Ground) {
        ground.tiled = self.tiled_on(area);
        crate::trace(|| format!("{ground:?}"));
        let games = |a: &App| (a.bars().any(|b| b.ground.game), a.bars().any(|b| b.ground.plays));
        let game = games(self);
        let Some(b) = self.bars_mut().find(|b| b.screen.area == area) else { return };
        let (who, before) = (b.who, std::mem::replace(&mut b.ground, ground));
        // The keys belong to what fills the screen that is used, not to a film on another one.
        let mut r = RECT::default();
        let front = unsafe { GetWindowRect(GetForegroundWindow(), &mut r) }.is_ok().then(|| self.screen_at((r.left + r.right) / 2, (r.top + r.bottom) / 2).area);
        crate::hotkeys::allow(!self.bars().any(|b| b.ground.fullscreen && Some(b.screen.area) == front));
        // Nobody tells when what filled the screen is gone and a window of Yugen is the one in use then. The bar would stay away.
        if self.bars().any(|b| b.ground.fullscreen) && !std::mem::replace(&mut self.doubts, true) {
            self.after(1000, crate::ui::act(|a| { a.doubts = false; a.look_around() }));
        }
        if ground == before { return }
        self.isle.stale |= ground.fullscreen != before.fullscreen;
        let now = games(self);
        // Whoever switched it off for a game does not have to do that again after looking at something else.
        if game.0 != now.0 { self.game_not = false }
        if game != now { self.game_changed() }
        self.bar.stale = true;
        if ground.fullscreen {
            if self.bar.who == who { self.close_peek() }
            if self.start.of == who { self.close_start() }
        }
    }
}
