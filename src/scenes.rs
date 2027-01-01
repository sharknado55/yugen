//! Scenes: some apps, each in its place, that come back with one click. What is open already is used again, the rest is started.

use crate::geo::{rect, Rect};
use crate::store::Layout;
use crate::tile::seen_of;
use crate::ui::act;
use crate::{index, tasks, App};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Scene {
    pub name: String,
    pub layout: Layout,
    /// The one in front comes first.
    pub seats: Vec<Seat>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Seat {
    pub app: index::App,
    pub screen: String,
    /// Left, top, width and height, as parts of the screen without the bar. So it fits another resolution too.
    pub at: [f32; 4],
    pub whole: bool,
}

impl Scene {
    /// A file can say anything.
    pub fn good(&self) -> bool { !self.name.trim().is_empty() && !self.seats.is_empty() && self.seats.iter().all(|s| !s.app.path.is_empty() && s.at.iter().all(|n| n.is_finite())) }
    pub fn says(&self) -> String { match self.seats.len() { 1 => "1 window".into(), n => format!("{n} windows") } }
}

/// A scene that is being put together.
pub struct Run {
    scene: Scene,
    /// The window of each seat, and whether it is in its place.
    found: Vec<(isize, bool)>,
    since: Instant,
    turn: u32,
}

/// Programs take a while to start. After this long the rest is left out.
const WAITS: Duration = Duration::from_secs(30);

fn handle(w: isize) -> HWND { HWND(w as *mut _) }

impl App {
    /// Every window a scene could hold, the uppermost first, with its app.
    fn scene_windows(&self) -> Vec<(isize, index::App)> {
        let here = |w: isize| crate::pretended().is_empty() || seen_of(w).is_some_and(|s| crate::pretended().iter().any(|p| s[0] >= p.area.left - 20 && s[2] <= p.area.right + 20));
        tasks::pile().into_iter().filter(|w| tasks::belongs(handle(*w)) && here(*w)).map(|w| (w, tasks::owner(&tasks::badge(handle(w)), &tasks::title(handle(w)), &self.find.apps))).filter(|w| !w.1.path.is_empty()).collect()
    }

    pub fn scene_keep(&mut self, name: &str) {
        let mut scene = Scene { name: name.into(), layout: self.st.order.layout, seats: Vec::new() };
        for (w, app) in self.scene_windows() {
            if unsafe { IsIconic(handle(w)) }.as_bool() || !tasks::shown(handle(w)) { continue }
            let Some(s) = seen_of(w) else { continue };
            let screen = self.screen_at((s[0] + s[2]) / 2, (s[1] + s[3]) / 2);
            let a = screen.work;
            let (x, y, wide, high) = (a.left as f32, a.top as f32, (a.right - a.left).max(1) as f32, (a.bottom - a.top).max(1) as f32);
            scene.seats.push(Seat { app, screen: screen.name.clone(), whole: unsafe { IsZoomed(handle(w)) }.as_bool(), at: [(s[0] as f32 - x) / wide, (s[1] as f32 - y) / high, (s[2] - s[0]) as f32 / wide, (s[3] - s[1]) as f32 / high] });
            if scene.seats.len() == 16 { break }
        }
        if scene.seats.is_empty() { return }
        match self.st.scenes.iter_mut().find(|s| s.name == name) { Some(s) => *s = scene, None => self.st.scenes.push(scene) }
    }

    pub fn scene_open(&mut self, name: &str) {
        let Some(scene) = self.st.scenes.iter().find(|s| s.name == name).cloned() else { return };
        self.scene_turn += 1;
        if scene.layout != self.st.order.layout { self.tile_layout(scene.layout) }
        let n = scene.seats.len();
        self.scene_run = Some(Run { scene, found: vec![(0, false); n], since: Instant::now(), turn: self.scene_turn });
        self.scene_match();
        let Some(run) = &self.scene_run else { return };
        // Everything else goes out of the way, and comes back from the bar.
        if self.st.order.clears {
            for (w, _) in self.scene_windows() { if !run.found.iter().any(|f| f.0 == w) { tasks::minimize(w) } }
        }
        for (seat, f) in run.scene.seats.iter().zip(&run.found) { if f.0 == 0 { index::open(&seat.app.path) } }
        self.scene_step(run.turn);
    }

    /// Finds windows for the seats that have none.
    fn scene_match(&mut self) {
        let all = self.scene_windows();
        let Some(run) = &mut self.scene_run else { return };
        for i in 0..run.found.len() {
            if run.found[i].0 != 0 { continue }
            let app = &run.scene.seats[i].app;
            let fits = |a: &index::App| a.path == app.path || !app.exe.is_empty() && a.exe.eq_ignore_ascii_case(&app.exe);
            if let Some((w, _)) = all.iter().find(|(w, a)| fits(a) && !run.found.iter().any(|f| f.0 == *w)) { run.found[i].0 = *w }
        }
    }

    fn scene_step(&mut self, turn: u32) {
        if self.scene_run.as_ref().is_none_or(|r| r.turn != turn) { return }
        self.scene_match();
        let Some(mut run) = self.scene_run.take() else { return };
        let mut seated = Vec::new();
        for (i, seat) in run.scene.seats.iter().enumerate() {
            let (w, placed) = run.found[i];
            if w == 0 || placed { continue }
            let h = handle(w);
            if !unsafe { IsWindow(h) }.as_bool() { run.found[i] = (0, false); continue }
            // First it has to be a window again that can lie somewhere.
            if unsafe { IsIconic(h).as_bool() || IsZoomed(h).as_bool() && !seat.whole } { unsafe { let _ = ShowWindowAsync(h, SW_SHOWNOACTIVATE); } continue }
            run.found[i].1 = true;
            if seat.whole && unsafe { IsZoomed(h) }.as_bool() { continue }
            let a = self.screen_named(&seat.screen).work;
            let (wide, high) = ((a.right - a.left) as f32, (a.bottom - a.top) as f32);
            let [x, y, sw, sh] = seat.at;
            seated.push((w, rect(a.left as f32 + x.clamp(-0.5, 0.95) * wide, a.top as f32 + y.clamp(0.0, 0.95) * high, sw.clamp(0.1, 1.0) * wide, sh.clamp(0.1, 1.0) * high), seat.screen.clone(), seat.whole));
        }
        let fresh = !seated.is_empty();
        if run.scene.layout == Layout::Drift {
            for (w, r, _, whole) in seated {
                if whole { unsafe { let _ = ShowWindowAsync(handle(w), SW_MAXIMIZE); } } else { self.tile_glide(w, r) }
            }
        } else if fresh {
            let all: Vec<(isize, Rect, String)> = run.scene.seats.iter().zip(&run.found).filter(|(_, f)| f.1).map(|(s, f)| (f.0, rect(s.at[0] * 1000.0, s.at[1] * 1000.0, s.at[2] * 1000.0, s.at[3] * 1000.0), s.screen.clone())).collect();
            self.tile_arrange(&all);
        }
        if run.found.iter().all(|f| f.1) || run.since.elapsed() > WAITS {
            // The one that was in front is so again.
            if let Some(f) = run.found.iter().find(|f| f.1) { tasks::bring(f.0) }
            return;
        }
        self.scene_run = Some(run);
        self.after(250, act(move |a| a.scene_step(turn)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scene_survives_the_file() {
        let s = Scene { name: "Work".into(), layout: Layout::Master, seats: vec![Seat { app: index::App { name: "Notepad".into(), path: "n".into(), exe: "n.exe".into() }, screen: "A".into(), at: [0.0, 0.0, 0.5, 1.0], whole: false }] };
        let again: Scene = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(s, again);
        assert!(s.good());
        assert!(!Scene { name: " ".into(), ..s.clone() }.good() && !Scene { seats: Vec::new(), ..s }.good());
    }
}
