//! What is playing, drawn as a wave, as bars or as hills: in the music part of the bar and in a widget.
//! A thread listens to what the speakers play, only while somebody can see it, and nothing is kept.

use crate::geo::{rect, Rect, Step};
use crate::gpu::*;
use crate::store::Kind;
use crate::{send, App, Mail};
use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::Result;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};

/// From low to high tones, each from 0 to 1.
pub const BANDS: usize = 28;
pub type Bands = [f32; BANDS];
/// How many samples are looked at together. A power of two.
const SPAN: usize = 1024;
const RATE: f32 = 48_000.0;

pub const NAMES: [&str; 3] = ["Wave", "Bars", "Hills"];

static WANTED: AtomicBool = AtomicBool::new(false);
static RUNS: AtomicBool = AtomicBool::new(false);
static HEARD: Mutex<Bands> = Mutex::new([0.0; BANDS]);

fn listen(on: bool) {
    WANTED.store(on, Relaxed);
    if !on || RUNS.swap(true, Relaxed) { return }
    crate::aside(|| {
        while WANTED.load(Relaxed) {
            if crate::pretended().is_empty() { let _ = hear(); } else { made_up() }
            // Without speakers, or when they were just taken away.
            if WANTED.load(Relaxed) { std::thread::sleep(Duration::from_millis(400)) }
        }
        *HEARD.lock().unwrap() = [0.0; BANDS];
        RUNS.store(false, Relaxed);
    });
}

/// Something to look at while trying things out.
fn made_up() {
    let start = Instant::now();
    send(Mail::Heard);
    while WANTED.load(Relaxed) {
        let t = start.elapsed().as_secs_f32();
        *HEARD.lock().unwrap() = std::array::from_fn(|i| { let x = i as f32 / BANDS as f32; ((0.62 + 0.38 * (t * 5.2 + x * 9.0).sin()) * (0.7 + 0.3 * (t * 2.1 - x * 4.0).cos()) * (1.0 - 0.55 * x)).clamp(0.0, 1.0) });
        std::thread::sleep(Duration::from_millis(16));
    }
}

/// Listens until nobody wants it any more, or until something else plays the sound.
fn hear() -> Result<()> {
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let used = || -> Result<(IMMDevice, String)> {
            let d = all.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            let raw = d.GetId()?;
            let id = raw.to_string().unwrap_or_default();
            CoTaskMemFree(Some(raw.0 as *const _));
            Ok((d, id))
        };
        let (device, id) = used()?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        // 3 is for numbers with a point.
        let form = WAVEFORMATEX { wFormatTag: 3, nChannels: 2, nSamplesPerSec: RATE as u32, nAvgBytesPerSec: RATE as u32 * 8, nBlockAlign: 8, wBitsPerSample: 32, cbSize: 0 };
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, 2_000_000, 0, &form, None)?;
        let source: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        let (mut ring, mut at) = ([0f32; SPAN], 0);
        let mut ear = Ear::default();
        let (mut last, mut looked) = (Instant::now() - Duration::from_secs(9), Instant::now());
        let mut still = true;
        while WANTED.load(Relaxed) {
            while source.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                source.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if !data.is_null() {
                    let quiet = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                    for two in std::slice::from_raw_parts(data as *const f32, frames as usize * 2).chunks_exact(2) {
                        ring[at] = if quiet { 0.0 } else { (two[0] + two[1]) * 0.5 };
                        at = (at + 1) % SPAN;
                    }
                    if !quiet { last = Instant::now() }
                }
                source.ReleaseBuffer(frames)?;
            }
            // When nothing plays, Windows sends nothing at all.
            let now = if last.elapsed() > Duration::from_millis(120) { [0.0; BANDS] } else {
                let mut line = [0f32; SPAN];
                for (i, l) in line.iter_mut().enumerate() { *l = ring[(at + i) % SPAN] }
                ear.look(&line, 0.016)
            };
            let silent = now.iter().all(|b| *b < 0.01);
            *HEARD.lock().unwrap() = now;
            if still && !silent { send(Mail::Heard) }
            still = silent;
            std::thread::sleep(Duration::from_millis(if silent { 50 } else { 15 }));
            if looked.elapsed() > Duration::from_secs(2) {
                looked = Instant::now();
                if used()?.1 != id { break }
            }
        }
        client.Stop()
    }
}

/// Turns sound into bands. It gets used to how loud a song is, so a quiet one moves as much as a loud one.
struct Ear { peak: f32 }

impl Default for Ear { fn default() -> Ear { Ear { peak: -30.0 } } }

impl Ear {
    fn look(&mut self, line: &[f32; SPAN], seconds: f32) -> Bands {
        let mut re: Vec<f32> = line.iter().enumerate().map(|(i, s)| s * (0.5 - 0.5 * (2.0 * PI * i as f32 / SPAN as f32).cos())).collect();
        let mut im = vec![0.0; SPAN];
        fourier(&mut re, &mut im);
        let step = RATE / SPAN as f32;
        let edge = |i: usize| 45.0 * (13_000.0f32 / 45.0).powf(i as f32 / BANDS as f32);
        let loud: Bands = std::array::from_fn(|b| {
            let (from, to) = (edge(b), edge(b + 1));
            let (a, z) = (((from / step) as usize).max(1), ((to / step).ceil() as usize).clamp(2, SPAN / 2));
            let most = (a..z.max(a + 1)).map(|i| re[i] * re[i] + im[i] * im[i]).fold(0.0, f32::max).sqrt() * 4.0 / SPAN as f32;
            // High tones are weaker in every kind of music.
            20.0 * most.max(1e-7).log10() + 0.55 * b as f32
        });
        let top = loud.iter().copied().fold(-140.0, f32::max);
        self.peak = if top > self.peak { self.peak + (top - self.peak) * 0.4 } else { (self.peak - 4.0 * seconds).max(top) }.max(-55.0);
        if top < -72.0 { return [0.0; BANDS] }
        loud.map(|l| (1.0 + (l - self.peak) / 36.0).clamp(0.0, 1.0))
    }
}

fn fourier(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 { j ^= bit; bit >>= 1 }
        j |= bit;
        if i < j { re.swap(i, j); im.swap(i, j) }
    }
    let mut size = 2;
    while size <= n {
        let (wr, wi) = ((-2.0 * PI / size as f32).cos(), (-2.0 * PI / size as f32).sin());
        for start in (0..n).step_by(size) {
            let (mut r, mut i) = (1.0f32, 0.0f32);
            for a in start..start + size / 2 {
                let b = a + size / 2;
                let (x, y) = (re[b] * r - im[b] * i, re[b] * i + im[b] * r);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                (re[a], im[a]) = (re[a] + x, im[a] + y);
                (r, i) = (r * wr - i * wi, r * wi + i * wr);
            }
        }
        size *= 2;
    }
}

/// What is shown now. It rises fast and falls slowly.
pub struct Wave {
    bands: Bands,
    phase: f32,
    /// Nothing moves, and that was drawn already.
    still: bool,
    /// Drawn again even though nothing moves.
    pub stale: bool,
    /// In the bar, where it is small, and on the battery it is drawn half as often: when the next time is.
    pub due: Option<Instant>,
    last: Instant,
}

impl Default for Wave { fn default() -> Wave { Wave { bands: [0.0; BANDS], phase: 0.0, still: false, stale: false, due: None, last: Instant::now() } } }

fn part(bands: &Bands, from: f32, to: f32) -> f32 {
    let (a, b) = ((from * BANDS as f32) as usize, ((to * BANDS as f32) as usize).min(BANDS));
    bands[a..b].iter().sum::<f32>() / (b - a).max(1) as f32
}

/// The height at a place from 0 to 1, without corners between the bands.
fn soft(bands: &Bands, at: f32) -> f32 {
    let x = at.clamp(0.0, 1.0) * (BANDS - 1) as f32;
    let i = (x as usize).min(BANDS - 2);
    let t = x - i as f32;
    let t = t * t * (3.0 - 2.0 * t);
    bands[i] * (1.0 - t) + bands[i + 1] * t
}

fn draw(p: &mut Painter, area: Rect, kind: u8, bands: &Bands, phase: f32, tone: Color) {
    let line = area.middle().1;
    match kind {
        // A line for low, middle and high tones, each with its own way of swinging.
        1 => {
            let steps = (area.w / 2.5).clamp(18.0, 150.0) as usize;
            let long = (area.w / area.h).max(1.0).powf(0.55);
            let thick = (area.h / 16.0).clamp(1.7, 4.0);
            for (k, (from, to, turns, speed, light)) in [(0.55, 1.0, 1.9, 1.7, 0.3), (0.2, 0.6, 1.4, -1.25, 0.55), (0.0, 0.25, 1.0, 1.0, 1.0)].into_iter().enumerate() {
                let far = (area.h / 2.0 - thick) * (part(bands, from, to) * 1.35).min(1.0);
                let at = |i: usize| {
                    let t = i as f32 / steps as f32;
                    let env = (PI * t).sin().max(0.0).powf(1.3);
                    let a = 2.0 * PI * turns * long * t - phase * speed + k as f32 * 1.9;
                    (area.x + area.w * t, line + far * env * a.sin(), thick * (0.35 + 0.65 * env))
                };
                let dots: Vec<_> = (0..=steps).map(at).collect();
                let edge = |i: usize, side: f32| {
                    let (a, b) = (dots[i.saturating_sub(1)], dots[(i + 1).min(steps)]);
                    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                    let by = side * dots[i].2 / 2.0 / dx.hypot(dy).max(1e-3);
                    (dots[i].0 - dy * by, dots[i].1 + dx * by)
                };
                let round = (0..=steps).map(|i| edge(i, -1.0)).chain((0..=steps).rev().map(|i| edge(i, 1.0)));
                p.shape(round.enumerate().map(|(i, (x, y))| if i == 0 { Step::Move(x, y) } else { Step::Line(x, y) }).chain([Step::Close]), None, alpha(tone, light));
            }
        }
        2 => {
            let slot = (area.h / 6.0).clamp(5.4, 14.0);
            let many = (area.w / slot).max(3.0) as usize;
            let wide = slot * 0.55;
            let left = area.x + (area.w - slot * many as f32 + slot - wide) / 2.0;
            for i in 0..many {
                let high = (area.h * soft(bands, i as f32 / (many - 1) as f32)).max(wide);
                p.fill(rect(left + slot * i as f32, line - high / 2.0, wide, high), wide / 2.0, tone);
            }
        }
        _ => {
            let steps = (area.w / 1.6).clamp(14.0, 260.0) as usize;
            for (by, light, shift) in [(1.0, 0.3, 0.06), (0.72, 0.75, 0.0)] {
                let top = |i: usize| {
                    let t = i as f32 / steps as f32;
                    let env = (PI * t).sin().max(0.0).powf(0.5);
                    (area.x + area.w * t, area.bottom() - 1.5 - (area.h - 2.0) * by * env * soft(bands, t * (1.0 - shift) + shift))
                };
                let steps = [Step::Move(area.x, area.bottom())].into_iter().chain((0..=steps).map(|i| { let (x, y) = top(i); Step::Line(x, y) })).chain([Step::Line(area.right(), area.bottom()), Step::Close]);
                p.shape(steps, None, alpha(tone, light));
            }
        }
    }
}

/// The accent, dark enough to lie behind white words.
fn deep(tone: Color) -> Color {
    let mut c = Color { r: tone.r * 0.9, g: tone.g * 0.9, b: tone.b * 0.9, a: 1.0 };
    while luminance(c) > 0.34 { c = Color { r: c.r * 0.94, g: c.g * 0.94, b: c.b * 0.94, a: 1.0 } }
    c
}

/// How much of a pill the sound takes when it is loudest.
const HIGH: f32 = 0.62;

/// The sound behind a whole pill: it stands on the lower edge from one end to the other and only rises. In silence nothing is left.
fn rise(p: &mut Painter, pill: Rect, kind: u8, bands: &Bands, phase: f32, tone: Color) {
    if bands.iter().all(|b| *b < 0.004) { return }
    // The pill may also stand upright.
    let r = pill.w.min(pill.h) / 2.0;
    let (first, last) = (pill.y + r, pill.bottom() - r);
    // How far the round ends reach beyond those two lines at a place.
    let half = |x: f32| { let from = (r - (x - pill.x).min(pill.right() - x)).max(0.0); (r * r - from * from).max(0.0).sqrt() };
    let steps = (pill.w / 1.5).clamp(40.0, 260.0) as usize;
    let xs = move |i: usize| pill.x + pill.w * i as f32 / steps as f32;
    let body = |high: &dyn Fn(f32) -> f32, c: Color| {
        // The highest never reaches the upper edge.
        let top = |i: usize| { let (x, h) = (xs(i), half(xs(i))); (x, (pill.bottom() - pill.h * HIGH * high(i as f32 / steps as f32).clamp(0.0, 1.0)).clamp(first - h, last + h)) };
        let low = (0..=steps).rev().map(|i| (xs(i), last + half(xs(i))));
        p.shape((0..=steps).map(top).chain(low).enumerate().map(|(i, (x, y))| if i == 0 { Step::Move(x, y) } else { Step::Line(x, y) }).chain([Step::Close]), None, c);
    };
    let loud = part(bands, 0.0, 1.0);
    match kind {
        // Peaks that wander along and are as high as what is heard there.
        1 => for (n, (by, light, speed)) in [(0.86, 0.42, -0.8), (1.0, 0.92, 1.0)].into_iter().enumerate() {
            let k = pill.w / 62.0;
            body(&|t| {
                let a = 2.0 * PI * k * t - phase * speed + n as f32 * 2.1;
                let swell = 0.5 + 0.28 * a.sin() + 0.22 * (a * 0.53 + phase * 0.6).sin();
                by * (0.10 * (loud * 5.0).min(1.0) + 1.35 * swell * (0.45 * soft(bands, t) + 0.35 * part(bands, 0.0, 0.3) + 0.25 * loud))
            }, alpha(tone, light));
        },
        2 => {
            let many = (pill.w / 8.0).max(5.0) as usize;
            let slot = pill.w / many as f32;
            for i in 0..many {
                let (x, t) = (pill.x + slot * (i as f32 + 0.5), (i as f32 + 0.5) / many as f32);
                let (h, high) = (half(x), pill.h * HIGH * soft(bands, t).clamp(0.0, 1.0));
                let (low, w) = (last + h, slot * 0.62);
                let top = (pill.bottom() - high).clamp(first - h, low);
                if low - top > 0.5 { p.clipped(rect(x - w / 2.0, top, w, low - top), |p| p.fill(rect(x - w / 2.0, top, w, low - top + w), (w / 2.0).min(3.0), alpha(tone, 0.92))) }
            }
        }
        _ => for (by, light, shift) in [(1.0, 0.42, 0.07), (0.8, 0.92, 0.0)] { body(&|t| by * 1.1 * soft(bands, t * (1.0 - shift) + shift), alpha(tone, light)) },
    }
}

impl App {
    pub fn wave_frame(&mut self, seconds: f32) -> bool {
        let plays = self.song.as_ref().is_some_and(|s| s.playing);
        let bar = self.st.bar.on && self.st.bar.wave > 0 && self.bars().any(|b| b.wave_at.is_some());
        let desk = self.shows(Kind::Waves);
        // Not where nobody sees it, and not behind a game.
        let seen = bar && plays && self.bars().any(|b| b.seen()) || desk && !self.covered();
        let runs = seen && !self.filled() && !self.games() && !self.moving.dark && crate::motion::MOVES.get();
        listen(runs);
        if !bar && !desk { self.wave.due = None; return false }
        let v = &mut self.wave;
        let to = if runs { *HEARD.lock().unwrap() } else { [0.0; BANDS] };
        let quiet = to.iter().chain(&v.bands).all(|b| *b < 0.004);
        if quiet && v.still && !v.stale { v.due = None; return false }
        let slow = !desk || self.status.battery.is_some_and(|b| !b.1);
        let now = Instant::now();
        if slow && !v.stale && v.due.is_some_and(|d| d > now) { return false }
        let seconds = if slow { v.last.elapsed().as_secs_f32().min(0.05) } else { seconds };
        v.last = now;
        crate::trace(|| "wave".into());
        // Windows wakes a program up to 15 ms later than it asked for.
        v.due = (slow && !quiet).then(|| now + Duration::from_millis(23));
        for (b, t) in v.bands.iter_mut().zip(to) { *b += (t - *b) * (1.0 - (-seconds * if t > *b { 26.0 } else { 7.5 }).exp()); if quiet { *b = 0.0 } }
        v.phase = (v.phase + seconds * (2.2 + 4.0 * part(&v.bands, 0.0, 0.4))) % (200.0 * PI);
        (v.still, v.stale) = (quiet, false);
        let (bands, phase, still) = (v.bands, v.phase, v.still);
        let App { bar, more, desk, st, gpu, scene, .. } = self;
        for b in std::iter::once(bar).chain(more) { if let (Some(layer), Some((area, fade))) = (&mut b.wave, b.wave_at) {
            let s = b.screen.scale;
            let _ = gpu.paint(layer, (area.w * s).round() as u32, (area.h * s).round() as u32, (0.0, 0.0), s, scene, |p| rise(p, rect(0.0, 0.0, area.w, area.h), st.bar.wave, &bands, phase, deep(scene.accent)));
            layer.put((area.x * s).round(), (area.y * s).round());
            layer.fade(gpu, fade);
        } }
        desk.waves(st, gpu, scene, |p, area, w| draw(p, area, w.face.min(2) + 1, &bands, phase, match w.ink { 1 => bright(scene.accent), 2 => rgb(NIGHT, 1.0), _ => bright(w.tint.map_or(scene.accent, |t| rgb(t, 1.0))) }));
        !still && !slow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(often: f32, loud: f32) -> [f32; SPAN] { std::array::from_fn(|i| (2.0 * PI * often * i as f32 / RATE).sin() * loud) }

    #[test]
    fn low_and_high_tones_are_told_apart() {
        let top = |b: Bands| b.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        // It needs a moment to get used to how loud it is. Until then many bands are at their most.
        let settled = |often| { let mut e = Ear::default(); let mut last = [0.0; BANDS]; for _ in 0..30 { last = e.look(&tone(often, 0.5), 0.016) } last };
        let (low, high) = (top(settled(110.0)), top(settled(6000.0)));
        assert!(low < 7 && high > 20, "{low} {high}");
    }

    #[test]
    fn a_quiet_song_moves_as_much_as_a_loud_one() {
        let most = |loud| { let mut e = Ear::default(); let mut last = 0.0; for _ in 0..900 { last = e.look(&tone(440.0, loud), 0.016).iter().copied().fold(0.0, f32::max) } last };
        assert!((most(0.5) - most(0.02)).abs() < 0.05);
    }

    #[test]
    fn silence_is_still() { assert_eq!(Ear::default().look(&[0.0; SPAN], 0.016), [0.0; BANDS]) }
}
