//! What is playing, large: the cover, how far the song is, and its buttons. Behind it the colours of the cover flow into each other.

use crate::geo::{rect, Rect};
use crate::gpu::*;
use crate::media::{self, Ask, Song};
use crate::motion::*;
use crate::signs;
use crate::slider::{self, Glider, Track};
use crate::store::Glass;
use crate::ui::{act, Act, Ui};
use crate::{day, App};
use windows::Win32::Graphics::{Direct2D::ID2D1Bitmap1, Direct3D11::ID3D11ShaderResourceView};

/// The colours of the cover, and those from before while they go.
pub struct Tune {
    pub mix: Option<ID3D11ShaderResourceView>,
    old: Option<ID3D11ShaderResourceView>,
    fresh: Spring,
    pub tone: Color,
    /// Where the song is sent once the knob is let go, in milliseconds.
    pub to: Option<i64>,
    /// When it was last drawn how far the song is.
    pub told: std::time::Instant,
}

impl Tune {
    pub fn new() -> Tune { Tune { mix: None, old: None, fresh: Spring::new(1.0, CALM), tone: white(1.0), to: None, told: std::time::Instant::now() } }

    pub fn dress(&mut self, mix: Option<ID3D11ShaderResourceView>, tone: Color) {
        self.old = self.mix.take();
        (self.mix, self.tone) = (mix, tone);
        self.fresh.jump(0.0);
        self.fresh.goal = 1.0;
    }

    pub fn step(&mut self, seconds: f32) -> bool {
        let moving = self.fresh.step(seconds);
        if !moving { self.old = None }
        moving
    }

    /// The colours for glass that has [how] much of them.
    pub fn over(&self, how: f32) -> Option<Wash> {
        let now = self.fresh.at.clamp(0.0, 1.0);
        (how > 0.004).then(|| Wash { now: self.mix.clone(), old: self.old.clone(), how: [how * now, how * (1.0 - now * now)] })
    }
}

/// How much of the colours is laid over the glass. Clear glass only gets a breath of them, or it would look like frost.
pub fn strength(glass: Glass) -> f32 { match glass { Glass::Liquid => 0.3, Glass::Material => 0.0, _ => 0.82 } }

/// How high it is. Without a known length there is nothing to pull.
pub fn tall(song: &Song) -> f32 { if song.time.long > 0 { 236.0 } else { 180.0 } }

/// Draws it, and gives back where the slider lies.
pub fn draw(ui: &mut Ui, area: Rect, song: &Song, cover: Option<&ID2D1Bitmap1>, seek: &Glider, to: Option<i64>) -> Option<Rect> {
    let pad = 20.0;
    let (x, w) = (area.x + pad, area.w - 2.0 * pad);
    let side = 84.0;
    let place = rect(x, area.y + pad, side, side);
    match cover {
        Some(c) => { ui.p.photo(c, place, 16.0); ui.p.frame(place, 16.0, white(0.12), 1.0) }
        None => { ui.p.fill(place, 16.0, white(0.12)); ui.p.icon(signs::MUSIC, place.x + 24.0, place.y + 24.0, 36.0, SOFT) }
    }
    let left = place.right() + 16.0;
    let title = Style(21.0, 700.0, -0.01, 1.2);
    let (_, high) = ui.p.gpu.measure(&song.title, title, area.right() - pad - left, 2);
    let top = place.middle().1 - (high + BODY.high()) / 2.0;
    ui.p.text(&song.title, left, top, area.right() - pad - left, title, white(1.0), Side::Left, 2);
    ui.p.text(&song.artist, left, top + high + 2.0, area.right() - pad - left, BODY.size(16.0), white(0.8), Side::Left, 1);

    let mut y = place.bottom() + 10.0;
    let mut slot = None;
    if song.time.long > 0 {
        let line = rect(x - 4.0, y, w + 8.0, slider::TALL);
        slider::draw(ui.p, line, seek, Track::Fill(white(0.92)));
        let at = to.unwrap_or(song.at());
        let small = Style(13.0, 500.0, 0.0, 1.3);
        ui.p.text(&day::left(at - 999), x, y + 36.0, 80.0, small, white(0.75), Side::Left, 1);
        ui.p.text(&day::left(song.time.long - 999), x + w - 80.0, y + 36.0, 80.0, small, white(0.75), Side::Right, 1);
        if song.time.seeks { slot = Some(line) }
        y += 56.0;
    }
    let middle = area.middle().0;
    let ask = |what: fn() -> Ask| -> Act { act(move |_| media::ask(what())) };
    ui.bare(rect(middle - 88.0, y + 5.0, 46.0, 46.0), signs::LAST, ask(|| Ask::Last));
    // Of the same colours as the ground, not of the wallpaper.
    let main = rect(middle - 28.0, y, 56.0, 56.0);
    ui.button(main, 28.0, ask(|| Ask::Toggle), |p| {
        p.fill(main, 28.0, white(0.18));
        p.rim(main, 28.0, &[(0.0, white(0.55)), (0.4, white(0.12)), (1.0, white(0.35))], 1.2);
        p.icon(if song.playing { signs::PAUSE } else { signs::PLAY }, main.x + 13.0, main.y + 13.0, 30.0, white(1.0));
    });
    ui.bare(rect(middle + 42.0, y + 5.0, 46.0, 46.0), signs::NEXT, ask(|| Ask::Next));
    slot
}

impl App {
    /// While the knob is pulled only the picture follows. The song jumps when it is let go.
    pub fn song_to(&mut self, to: f32) {
        let Some(song) = &self.song else { return };
        self.tune.to = Some((song.time.long as f32 * to) as i64);
    }

    pub fn song_set(&mut self) {
        let Some(to) = self.tune.to.take() else { return };
        if let Some(song) = &mut self.song { (song.time.at, song.time.seen) = (to, day::now()) }
        media::ask(Ask::Seek(to));
    }

    /// How far the song is, from 0 to 1.
    pub fn heard(&self) -> f32 { self.song.as_ref().map_or(0.0, |s| self.tune.to.unwrap_or(s.at()) as f32 / s.time.long.max(1) as f32) }
}
