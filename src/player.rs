//! What is playing, large: the cover, how far the song is, and its buttons. Behind it the colours of the cover flow into each other.

use crate::geo::{rect, Rect};
use crate::gpu::*;
use crate::lyrics::{self, Lyrics, Stand};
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

/// How large it is. Beside the words of the song it is wider and higher. Without a known length there is nothing to pull.
pub fn size(song: &Song, words: bool) -> (f32, f32) { (if words { 476.0 } else { 392.0 }, if words { 340.0 } else { 236.0 } - if song.time.long > 0 { 0.0 } else { 56.0 }) }

/// Everything it shows.
pub struct View<'a> {
    pub song: &'a Song,
    pub cover: Option<&'a ID2D1Bitmap1>,
    pub seek: &'a Glider,
    /// Where the knob is held, in milliseconds.
    pub to: Option<i64>,
    pub lyrics: &'a Lyrics,
    /// The words are wanted, and where they stand.
    pub wanted: bool,
    pub stand: &'a Stand,
}

/// The picture of the album, or a sign where there is none.
pub fn sleeve(p: &Painter, cover: Option<&ID2D1Bitmap1>, place: Rect, round: f32) {
    match cover {
        Some(c) => { p.photo(c, place, round); p.frame(place, round, white(0.12), 1.0) }
        None => { p.fill(place, round, white(0.12)); let s = place.w * 0.43; p.icon(signs::MUSIC, place.middle().0 - s / 2.0, place.middle().1 - s / 2.0, s, SOFT) }
    }
}

/// Draws it, and gives back where the slider lies. Without words the cover stands beside the name. With them the cover grows, the
/// name goes below it, and the words take the right side.
pub fn draw(ui: &mut Ui, area: Rect, v: &View) -> Option<Rect> {
    let (song, pad) = (v.song, 20.0);
    let (x, w) = (area.x + pad, area.w - 2.0 * pad);
    let how = v.stand.how.at.clamp(0.0, 1.0);
    let go = |a: f32, b: f32| a + (b - a) * how;
    let base = ui.p.fade;
    // Below the cover there is less room, so the name has another size there.
    const COLUMN: f32 = 150.0;
    const HIGH: f32 = 188.0;
    let below = Style(17.0, 700.0, -0.01, 1.2);
    let named = ui.p.gpu.measure(&song.title, below, COLUMN, 2).1;
    let large = (HIGH - 10.0 - named - SMALL.high()).min(124.0);
    let from = area.y + pad + (HIGH - large - 10.0 - named - SMALL.high()) / 2.0;
    let place = rect(go(x, x + (COLUMN - large) / 2.0), go(area.y + pad, from), go(84.0, large), go(84.0, large));
    sleeve(ui.p, v.cover, place, 16.0);
    if how < 0.55 {
        ui.p.fade = base * (1.0 - how * 1.9).clamp(0.0, 1.0);
        let left = x + 100.0;
        let title = Style(21.0, 700.0, -0.01, 1.2);
        let room = area.right() - pad - left;
        let (_, high) = ui.p.gpu.measure(&song.title, title, room, 2);
        let top = area.y + pad + 42.0 - (high + BODY.high()) / 2.0;
        ui.p.text(&song.title, left, top, room, title, white(1.0), Side::Left, 2);
        ui.p.text(&song.artist, left, top + high + 2.0, room, BODY.size(16.0), white(0.8), Side::Left, 1);
    }
    if how > 0.4 {
        ui.p.fade = base * ((how - 0.4) * 1.7).clamp(0.0, 1.0);
        let y = from + large + 10.0;
        ui.p.text(&song.title, x, y, COLUMN, below, white(1.0), Side::Middle, 2);
        ui.p.text(&song.artist, x, y + named + 1.0, COLUMN, SMALL, white(0.8), Side::Middle, 1);
        let left = x + COLUMN + 24.0;
        let sheet = rect(left + (1.0 - how) * 24.0, area.y + 12.0, area.right() - pad - left, HIGH + 14.0);
        ui.p.clipped(sheet, |p| {
            let mut inner = Ui { p, zones: std::mem::take(&mut ui.zones), hover: ui.hover, press: ui.press, focus: ui.focus, accent: ui.accent };
            lyrics::sheet(&mut inner, sheet, v.lyrics, v.stand.line.at, 20.0, Side::Left, song.time.seeks);
            ui.zones = inner.zones;
        });
    }
    ui.p.fade = base;

    let mut y = area.y + go(pad + 94.0, pad + HIGH + 10.0);
    let mut slot = None;
    if song.time.long > 0 {
        let line = rect(x - 4.0, y, w + 8.0, slider::TALL);
        slider::draw(ui.p, line, v.seek, Track::Fill(white(0.92)));
        let at = v.to.unwrap_or(song.at());
        ui.p.slides(line, "Place in the song", at as f32 / song.time.long as f32, "");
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
    // Bright when there are words, dimmer when there are none for this song, and faint while they are switched off.
    let words = rect(area.right() - pad - 38.0, y + 9.0, 38.0, 38.0);
    let lit = if !v.wanted { 0.4 } else if v.lyrics.lines.is_empty() { 0.65 } else { 1.0 };
    ui.button(words, 19.0, act(|a| a.lyrics_turn()), |p| {
        if v.wanted { p.fill(words, 19.0, white(0.14)) }
        p.icon(signs::LYRICS, words.x + 9.0, words.y + 9.0, 20.0, white(lit));
    });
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
