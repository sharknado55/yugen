//! What is playing, from whichever program plays it, and its buttons. One thread asks Windows.

use crate::index::Picture;
use crate::{send, Mail};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{mpsc, Mutex};
use windows::core::Result;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Playing};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Storage::Streams::DataReader;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub time: Time,
}

/// How far a song is, in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Time {
    /// Where it was, and when that was looked at.
    pub at: i64,
    pub seen: i64,
    /// 0 when the player does not tell.
    pub long: i64,
    /// Whether it can be sent somewhere else.
    pub seeks: bool,
}

impl Song {
    /// Where it is now.
    pub fn at(&self) -> i64 { (self.time.at + if self.playing { crate::day::now() - self.time.seen } else { 0 }).clamp(0, self.time.long) }

    /// The same song in the same state, however far it is.
    pub fn same(&self, other: &Song) -> bool { (&self.title, &self.artist, self.playing) == (&other.title, &other.artist, other.playing) }
}

/// The cover, a soft picture of its colours, and the one colour that stands out most.
pub struct Cover { pub picture: Picture, pub mix: Picture, pub tone: u32 }

pub enum Ask {
    Look,
    /// The name or the cover is another one.
    About,
    /// Only how far it is.
    Time,
    /// Everything, with the cover once more.
    Fresh,
    Toggle, Next, Last,
    /// To a place in the song, in milliseconds.
    Seek(i64),
}

static ASK: Mutex<Option<mpsc::Sender<Ask>>> = Mutex::new(None);

pub fn ask(what: Ask) {
    // While trying things out nobody's music is read or stopped.
    if !crate::pretended().is_empty() { return pretend(what) }
    let mut line = ASK.lock().unwrap();
    if line.is_none() {
        let (sender, questions) = mpsc::channel();
        *line = Some(sender);
        crate::aside(move || { let _ = work(questions); });
    }
    let _ = line.as_ref().unwrap().send(what);
}

/// A song that is not there: `SERENITY_SONG="title|artist|seconds"`, with the picture `SERENITY_COVER`. The next one is
/// no song at all for three seconds, as when the player was closed, and then the same again.
fn pretend(what: Ask) {
    static NOW: Mutex<Option<Song>> = Mutex::new(None);
    static GONE: AtomicBool = AtomicBool::new(false);
    if matches!(what, Ask::Next) && !GONE.fetch_xor(true, Relaxed) { crate::aside(|| { std::thread::sleep(std::time::Duration::from_secs(3)); ask(Ask::Next) }) }
    if GONE.load(Relaxed) { return send(Mail::Song(None, None)) }
    let mut now = NOW.lock().unwrap();
    let first = now.is_none() || matches!(what, Ask::Fresh);
    if now.is_none() {
        let Ok(text) = std::env::var("SERENITY_SONG") else { return send(Mail::Song(None, None)) };
        let mut parts = text.split('|');
        let mut next = || parts.next().unwrap_or("").to_string();
        let (title, artist, long) = (next(), next(), next().parse::<i64>().unwrap_or(0) * 1000);
        *now = Some(Song { title, artist, playing: true, time: Time { at: long / 3, seen: crate::day::now(), long, seeks: true } });
    }
    let song = now.as_mut().unwrap();
    (song.time.at, song.time.seen) = (song.at(), crate::day::now());
    match what { Ask::Toggle => song.playing = !song.playing, Ask::Seek(to) => song.time.at = to, _ => {} }
    let song = song.clone();
    crate::aside(move || {
        let cover = first.then(|| std::env::var("SERENITY_COVER").ok().and_then(|f| crate::wall::load(crate::wall::From::File(&f), 320).ok()).map(|p| dress(p, true)));
        send(Mail::Song(Some(song), cover));
    });
}

fn work(questions: mpsc::Receiver<Ask>) -> Result<()> {
    let manager = Manager::RequestAsync()?.get()?;
    manager.CurrentSessionChanged(&TypedEventHandler::new(|_, _| { ask(Ask::Look); Ok(()) }))?;
    let mut session: Option<(Session, String)> = None;
    // The cover is only read when something about the song is new, and only shown when it is another one.
    let mut covered = Song::default();
    let (mut shown, mut tries) = (0, 0);
    let mut last = Song::default();
    while let Ok(ask_) = questions.recv() {
        let now = manager.GetCurrentSession().ok();
        let name = now.as_ref().and_then(|s| s.SourceAppUserModelId().ok()).map(|n| n.to_string()).unwrap_or_default();
        match now {
            None => session = None,
            Some(now) => if session.as_ref().map_or(true, |s| s.1 != name || s.0 != now) {
                let _ = now.MediaPropertiesChanged(&TypedEventHandler::new(|_, _| { ask(Ask::About); Ok(()) }));
                let _ = now.TimelinePropertiesChanged(&TypedEventHandler::new(|_, _| { ask(Ask::Time); Ok(()) }));
                let _ = now.PlaybackInfoChanged(&TypedEventHandler::new(|_, _| { ask(Ask::Look); Ok(()) }));
                session = Some((now, name));
            },
        }
        let Some((s, name)) = &session else { covered = Song::default(); send(Mail::Song(None, None)); continue };
        let about_it = matches!(ask_, Ask::About);
        match ask_ {
            Ask::Look | Ask::About => {}
            Ask::Time => { if !last.title.is_empty() { last.time = time(s); send(Mail::Song(Some(last.clone()), None)) } continue }
            Ask::Fresh => covered = Song::default(),
            Ask::Seek(to) => { let _ = s.TryChangePlaybackPositionAsync(to * 10_000); continue }
            // The answer comes as news of its own.
            Ask::Toggle => { let _ = s.TryTogglePlayPauseAsync(); continue }
            Ask::Next => { let _ = s.TrySkipNextAsync(); continue }
            Ask::Last => { let _ = s.TrySkipPreviousAsync(); continue }
        }
        let Ok(about) = s.TryGetMediaPropertiesAsync().and_then(|p| p.get()) else { send(Mail::Song(None, None)); continue };
        let song = Song {
            title: about.Title().map(|t| t.to_string()).unwrap_or_default(),
            artist: about.Artist().map(|t| t.to_string()).unwrap_or_default(),
            playing: s.GetPlaybackInfo().and_then(|p| p.PlaybackStatus()).is_ok_and(|p| p == Playing::Playing),
            time: time(s),
        };
        if song.title.is_empty() { send(Mail::Song(None, None)); continue }
        let same = (&song.title, &song.artist) == (&covered.title, &covered.artist);
        let spotify = name.to_lowercase().contains("spotify");
        let found = if same && !about_it { None } else { Some(cover(&about).ok().filter(|(_, p)| spotify || !badge(p))) };
        let cover = match found {
            // Browsers send their own icon with the name, and the cover of the last song or the right one a little later.
            Some(None) => {
                if (&song.title, &song.artist) != (&last.title, &last.artist) { tries = 0 }
                if !same && tries < 5 { tries += 1; crate::aside(|| { std::thread::sleep(std::time::Duration::from_millis(1200)); ask(Ask::Look) }) }
                // One that was there already stays.
                if same { None } else { Some(None) }
            }
            Some(Some((mark, _))) if same && mark == shown => None,
            Some(Some((mark, p))) => { (shown, covered) = (mark, song.clone()); Some(Some(dress(p, spotify))) }
            None => None,
        };
        last = song.clone();
        send(Mail::Song(Some(song), cover));
    }
    Ok(())
}

/// The picture that came with a song, and a number that is another one for another picture.
fn cover(about: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties) -> Result<(u64, Picture)> {
    let stream = about.Thumbnail()?.OpenReadAsync()?.get()?;
    let size = stream.Size()?.min(8 << 20) as u32;
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    reader.LoadAsync(size)?.get()?;
    let mut bytes = vec![0u8; reader.UnconsumedBufferLength()? as usize];
    reader.ReadBytes(&mut bytes)?;
    let mut mark = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&bytes, &mut mark);
    Ok((std::hash::Hasher::finish(&mark), crate::wall::load(crate::wall::From::Bytes(&bytes), 320)?))
}

/// Whether this is the icon of a program instead of a cover. Icons are cut out, so nothing is in their corners. A cover fills all
/// of its picture, or has round corners at most.
fn badge((w, h, pixels): &Picture) -> bool {
    let empty = |x: u32, y: u32| pixels[((y * w + x) * 4 + 3) as usize] < 24;
    let corners = [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)].iter().all(|c| empty(c.0, c.1));
    corners && pixels.chunks_exact(4).filter(|p| p[3] < 24).count() * 12 > (w * h) as usize
}

/// How far the song is, as the player last told.
fn time(s: &Session) -> Time {
    let read = || -> Result<Time> {
        let t = s.GetTimelineProperties()?;
        let (start, end, at) = (t.StartTime()?.Duration, t.EndTime()?.Duration, t.Position()?.Duration);
        let now = |FILETIME { dwLowDateTime: low, dwHighDateTime: high }: FILETIME| (high as i64) << 32 | low as i64;
        let ago = (now(unsafe { GetSystemTimeAsFileTime() }) - t.LastUpdatedTime()?.UniversalTime) / 10_000;
        // Some never say when that was.
        let ago = if (0..24 * 3_600_000).contains(&ago) { ago } else { 0 };
        let seeks = s.GetPlaybackInfo()?.Controls()?.IsPlaybackPositionEnabled()?;
        Ok(Time { at: (at - start) / 10_000, seen: crate::day::now() - ago, long: ((end - start) / 10_000).max(0), seeks })
    };
    read().unwrap_or_default()
}

/// Makes everything out of a cover that is shown of it.
fn dress(picture: Picture, spotify: bool) -> Cover {
    let picture = if spotify { bare(picture) } else { picture };
    let (mix, tone) = colours(&picture);
    Cover { picture, mix, tone }
}

/// Spotify puts the cover on a card with its name below. Only the cover is kept.
fn bare((w, h, pixels): Picture) -> Picture {
    let at = |x: u32, y: u32| { let i = ((y * w + x) * 4) as usize; [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]] };
    let edge = w * 33 / 300;
    if w != h || edge < 4 { return (w, h, pixels) }
    // On such a card both sides have one single colour.
    let ground = at(1, 1);
    let plain = |x: u32| (1..h - 1).step_by(3).all(|y| at(x, y).iter().zip(ground).all(|(a, b)| a.abs_diff(b) < 10));
    if ![1, edge / 2, edge - 3, w - edge + 2, w - edge / 2, w - 2].iter().all(|x| plain(*x)) { return (w, h, pixels) }
    let side = w * 234 / 300;
    let mut cut = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side { let from = ((y * w + edge) * 4) as usize; cut.extend_from_slice(&pixels[from..from + (side * 4) as usize]) }
    (side, side, cut)
}

/// The colours of a picture as one soft gradient, dark enough for white words, and its strongest colour.
fn colours((w, h, pixels): &Picture) -> (Picture, u32) {
    const N: usize = 8;
    const BIG: usize = 64;
    let (w, h) = (*w as usize, *h as usize);
    let mut spots = [[0.0f32; 3]; N * N];
    let mut strongest = ([1.0f32; 3], 0.0);
    for (i, spot) in spots.iter_mut().enumerate() {
        let (x0, x1, y0, y1) = (i % N * w / N, (i % N + 1) * w / N, i / N * h / N, (i / N + 1) * h / N);
        let mut n = 0.0;
        for y in (y0..y1).step_by(2) { for x in (x0..x1).step_by(2) { let k = (y * w + x) * 4; for c in 0..3 { spot[c] += pixels[k + 2 - c] as f32 / 255.0 } n += 1.0 } }
        for c in spot.iter_mut() { *c /= f32::max(n, 1.0) }
        let (most, least) = (spot.iter().fold(0.0, |a: f32, b| a.max(*b)), spot.iter().fold(1.0, |a: f32, b| a.min(*b)));
        let force = (most - least) * (0.3 + most);
        if force > strongest.1 { strongest = (*spot, force) }
        // Richer, and never so bright that white words get lost.
        let grey = spot[0] * 0.3 + spot[1] * 0.59 + spot[2] * 0.11;
        for c in spot.iter_mut() { *c = (grey + (*c - grey) * 1.7).clamp(0.0, 1.0) }
        let light = spot[0] * 0.3 + spot[1] * 0.59 + spot[2] * 0.11;
        let to = 0.10 + 0.34 * light;
        for c in spot.iter_mut() { *c = (*c * to / light.max(0.02)).min(0.75) }
    }
    // Each point takes from all spots, the near ones most.
    let mut mix = vec![255u8; BIG * BIG * 4];
    for y in 0..BIG { for x in 0..BIG {
        let (px, py) = ((x as f32 + 0.5) / BIG as f32 * N as f32, (y as f32 + 0.5) / BIG as f32 * N as f32);
        let (mut all, mut sum) = ([0.0f32; 3], 0.0);
        for (i, spot) in spots.iter().enumerate() {
            let (dx, dy) = (px - (i % N) as f32 - 0.5, py - (i / N) as f32 - 0.5);
            let near = (-(dx * dx + dy * dy) / 1.9).exp();
            for c in 0..3 { all[c] += spot[c] * near }
            sum += near;
        }
        for c in 0..3 { mix[(y * BIG + x) * 4 + 2 - c] = (all[c] / sum * 255.0) as u8 }
    } }
    let most = strongest.0.iter().fold(0.01, |a: f32, b| a.max(*b));
    let part = |c: f32| (c / most * 255.0) as u32;
    let tone = if strongest.1 < 0.08 { 0xFFFFFF } else { part(strongest.0[0]) << 16 | part(strongest.0[1]) << 8 | part(strongest.0[2]) };
    ((BIG as u32, BIG as u32, mix), tone)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(strip: bool) -> Picture {
        let mut p = vec![20u8; 300 * 300 * 4];
        for y in 0..300 { for x in 0..300 { if !strip || (33..267).contains(&x) && y < 234 { let i = (y * 300 + x) * 4; p[i + 2] = (x % 250) as u8; p[i + 1] = 200; } } }
        (300, 300, p)
    }

    #[test]
    fn only_the_card_of_spotify_is_cut() {
        let cut = bare(card(true));
        assert_eq!((cut.0, cut.1, cut.2.len()), (234, 234, 234 * 234 * 4));
        assert!(cut.2.chunks(4).all(|c| c[1] == 200));
        assert_eq!(bare(card(false)).0, 300);
    }

    #[test]
    fn the_icon_of_a_browser_is_no_cover() {
        let cut = |full: &dyn Fn(f32, f32) -> bool| -> Picture { (64, 64, (0..64 * 64).flat_map(|i| [90, 90, 90, if full((i % 64) as f32 - 31.5, (i / 64) as f32 - 31.5) { 255 } else { 0 }]).collect()) };
        assert!(badge(&cut(&|x, y| x.hypot(y) < 32.0)));
        assert!(!badge(&cut(&|_, _| true)));
        // A cover with round corners.
        assert!(!badge(&cut(&|x, y| (x.abs() - 20.0).max(0.0).hypot((y.abs() - 20.0).max(0.0)) < 12.0)));
    }

    /// What plays on this PC right now. Only looks, and says nothing about the song itself.
    #[test]
    #[ignore]
    fn what_plays_now() {
        let about = Manager::RequestAsync().unwrap().get().unwrap().GetCurrentSession().unwrap();
        let p = cover(&about.TryGetMediaPropertiesAsync().unwrap().get().unwrap()).unwrap();
        println!("{} {}x{} badge {}", about.SourceAppUserModelId().unwrap(), p.1.0, p.1.1, badge(&p.1));
    }

    #[test]
    fn white_words_can_be_read_on_any_cover() {
        for c in [[255u8, 255, 255, 255], [0, 0, 0, 255], [0, 255, 255, 255], [60, 40, 230, 255]] {
            let (mix, _) = colours(&(64, 64, c.repeat(64 * 64)));
            for p in mix.2.chunks(4) { assert!(p[2] as f32 * 0.3 + p[1] as f32 * 0.59 + p[0] as f32 * 0.11 < 118.0) }
        }
    }

    #[test]
    fn a_song_goes_on_until_its_end() {
        let mut s = Song { playing: true, time: Time { at: 1000, seen: crate::day::now() - 5000, long: 3000, seeks: true }, ..Default::default() };
        assert_eq!(s.at(), 3000);
        s.playing = false;
        assert_eq!(s.at(), 1000);
    }
}
