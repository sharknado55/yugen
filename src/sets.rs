//! Setups: the widgets, the look, the bar and the wallpaper together, kept under a name, and shared as a file.
//! Also Yugen's own wallpapers, and the windows of Windows for choosing a file.

use crate::lay::{Plan, Spot};
use crate::faces::{self, Fx};
use crate::geo::{rect, Rect};
use crate::gpu::*;
use crate::index::{self, Picture};
use crate::panel::Page;
use crate::store::{put, Isle, Bar, Edge, Glass, Kind, Look, Menu, Part, State, Widget};
use crate::{aside, day, pretended, send, signs, wall, App, Mail, Screen};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, path::{Path, PathBuf}};
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::UI::Shell::{Common::COMDLG_FILTERSPEC, *};

/// What a chosen file is for.
#[derive(Clone, Debug)]
pub enum For { Font, Photo(u32), Wall, Film, Import, Export(String) }

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Setup {
    pub name: String,
    pub look: Look,
    pub bar: Bar,
    pub menu: Menu,
    /// Nothing leaves the island as it is.
    pub isle: Option<Isle>,
    pub widgets: Vec<Widget>,
    /// What moves instead of the picture, as in [State::film]. Setups from before 1.1 don't know.
    pub film: Option<String>,
    /// Its picture. One that comes with Yugen has only a name.
    #[serde(skip)]
    pub wall: Option<PathBuf>,
    #[serde(skip)]
    pub own: Option<&'static str>,
}

#[derive(Default)]
pub struct Sets {
    pub list: Vec<Setup>,
    pub at: usize,
    /// Pictures of setups by "set:name", and of wallpapers by "wall:name". Nothing is one that is still made.
    pub pictures: HashMap<String, Option<ID2D1Bitmap1>>,
    pub said: String,
}

/// What Yugen brings along.
pub const WALLS: [(&str, &[u8]); 14] = [
    ("Ribbon", include_bytes!("../assets/wallpapers/ribbon.jpg")), ("Silk", include_bytes!("../assets/wallpapers/silk.jpg")), ("Verde", include_bytes!("../assets/wallpapers/verde.jpg")),
    ("Petal", include_bytes!("../assets/wallpapers/petal.jpg")), ("Drift", include_bytes!("../assets/wallpapers/drift.jpg")), ("Strand", include_bytes!("../assets/wallpapers/strand.jpg")),
    ("Dusk", include_bytes!("../assets/wallpapers/dusk.jpg")), ("Ember", include_bytes!("../assets/wallpapers/ember.jpg")), ("Bloom", include_bytes!("../assets/wallpapers/bloom.jpg")),
    ("Tide", include_bytes!("../assets/wallpapers/tide.jpg")), ("Lagoon", include_bytes!("../assets/wallpapers/lagoon.jpg")), ("Dune", include_bytes!("../assets/wallpapers/dune.jpg")),
    ("Pearl", include_bytes!("../assets/wallpapers/pearl.jpg")), ("Graphite", include_bytes!("../assets/wallpapers/graphite.jpg")),
];

pub const BEFORE: &str = "Before";
/// The name of the wallpaper that was there before one of Yugen's.
pub const YOURS: &str = "Yours";
const MARK: &[u8] = b"SERENITY1";

/// Where the widgets of the ready setups lie. The last ones are the first to go where there is little room.
pub const PLANS: [(&str, &[Plan]); 6] = [
    ("Calm evening", &[(Kind::Focus, Spot::Start(0), Spot::Start(0), 6, 4), (Kind::Weather, Spot::End(0), Spot::Start(0), 4, 2), (Kind::Todo, Spot::End(0), Spot::Start(2), 4, 3), (Kind::Timer, Spot::End(0), Spot::Start(5), 4, 2), (Kind::Water, Spot::End(2), Spot::Start(7), 2, 2), (Kind::Countdown, Spot::End(0), Spot::Start(7), 2, 2)]),
    ("Only the time", &[(Kind::Clock, Spot::Mid(0), Spot::Mid(-1), 9, 4), (Kind::Search, Spot::Mid(0), Spot::Mid(3), 5, 1)]),
    ("Sunrise", &[(Kind::Clock, Spot::Start(0), Spot::Start(0), 4, 4), (Kind::Weather, Spot::Start(0), Spot::Start(4), 4, 4), (Kind::Music, Spot::End(0), Spot::Start(0), 5, 2), (Kind::Routine, Spot::End(0), Spot::Start(2), 5, 4), (Kind::System, Spot::End(0), Spot::Start(6), 5, 2)]),
    ("Soft morning", &[(Kind::Clock, Spot::Start(0), Spot::Start(0), 6, 3), (Kind::Calendar, Spot::End(0), Spot::Start(0), 4, 4), (Kind::Note, Spot::Start(0), Spot::Start(3), 3, 3), (Kind::Todo, Spot::Start(3), Spot::Start(3), 3, 3), (Kind::Weather, Spot::End(0), Spot::Start(4), 4, 3)]),
    ("Deep water", &[(Kind::Clock, Spot::Mid(0), Spot::Start(1), 4, 4), (Kind::Water, Spot::Start(0), Spot::Start(0), 3, 3), (Kind::Routine, Spot::Start(0), Spot::Start(3), 3, 4), (Kind::Photo, Spot::End(0), Spot::Start(0), 4, 3), (Kind::Done, Spot::End(0), Spot::Start(3), 4, 4)]),
    ("Night shift", &[(Kind::Clock, Spot::Start(0), Spot::Start(0), 6, 2), (Kind::System, Spot::Start(0), Spot::Start(2), 6, 2), (Kind::Todo, Spot::Start(0), Spot::Start(4), 3, 4), (Kind::Note, Spot::Start(3), Spot::Start(4), 3, 4), (Kind::Calendar, Spot::End(0), Spot::Start(0), 4, 4), (Kind::Clock, Spot::End(0), Spot::Start(4), 4, 3)]),
];

fn folder() -> PathBuf { State::folder().join("setups") }

/// A name that can be a folder.
fn safe(name: &str) -> String {
    let s: String = name.trim().chars().take(40).map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' }).collect();
    // Windows keeps names such as CON for itself.
    format!("s-{}", s.trim())
}

/// The wallpaper as a file, and how such a file should end.
fn kind_of(bytes: &[u8]) -> &'static str { if bytes.starts_with(b"\x89PNG") { "png" } else if bytes.starts_with(b"BM") { "bmp" } else { "jpg" } }

/// The file of the wallpaper that is there now.
fn current() -> String {
    if !pretended().is_empty() { return wall::INSTEAD.lock().unwrap().clone().or(std::env::var("SERENITY_WALL").ok()).unwrap_or(wall::kept()) }
    unsafe {
        let shell: Result<IDesktopWallpaper> = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL);
        let file = shell.and_then(|s| s.GetWallpaper(PCWSTR::null())).map(|raw| { let t = raw.to_string().unwrap_or_default(); CoTaskMemFree(Some(raw.0 as *const _)); t }).unwrap_or_default();
        if Path::new(&file).is_file() { file } else { wall::kept() }
    }
}

/// One of Yugen's wallpapers as a file.
fn own(name: &str) -> Option<PathBuf> {
    let folder = State::folder().join("wallpapers");
    if name == YOURS { return fs::read_dir(folder).ok()?.flatten().map(|f| f.path()).find(|p| p.file_stem().is_some_and(|s| s == "yours")) }
    let (_, bytes) = WALLS.iter().find(|w| w.0 == name)?;
    let file = folder.join(format!("{}.jpg", name.to_lowercase()));
    // Not only its size, which stays the same when a power cut leaves nothing but zeros.
    if fs::read(&file).map_or(true, |b| b != *bytes) { put(&file, bytes).ok()? }
    Some(file)
}

/// Which of the wallpapers on the page is the one of Windows now, by its name, or nothing.
pub fn in_use() -> String {
    let now = PathBuf::from(current());
    if now.parent() != Some(&State::folder().join("wallpapers")) { return String::new() }
    let name = now.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    if name == "yours" { YOURS.into() } else { WALLS.iter().find(|w| w.0.to_lowercase() == name).map_or(String::new(), |w| w.0.into()) }
}

impl Setup {
    /// Holds everything from a file to what can be shown.
    fn checked(mut self) -> Setup {
        (self.look, self.bar, self.menu, self.isle) = (self.look.checked(), self.bar.checked(), self.menu.checked(), self.isle.map(Isle::checked));
        self.look.font.truncate(self.look.font.char_indices().nth(80).map_or(self.look.font.len(), |c| c.0));
        self.name = self.name.trim().chars().take(40).collect();
        self.widgets.truncate(60);
        for (i, w) in self.widgets.iter_mut().enumerate() {
            w.id = i as u32 + 1;
            for (n, most) in [(&mut w.x, 8000.0), (&mut w.y, 8000.0), (&mut w.w, 4000.0), (&mut w.h, 4000.0)] { *n = if n.is_finite() { n.clamp(0.0, most) } else { 100.0 } }
            (w.w, w.h) = (w.w.max(60.0), w.h.max(60.0));
            if !(w.room[..2].iter().all(|n| (200.0..20000.0).contains(n)) && (0.2..=1.0).contains(&w.room[2])) { w.room = [0.0; 3] }
            (w.words, w.minutes, w.goal, w.strong, w.dark) = (w.words.clamp(70, 160), w.minutes.clamp(1, 1439), w.goal.clamp(1, 20), w.strong.min(90), w.dark.min(80));
            w.round = w.round.map(|r| r.min(100));
        }
        self
    }

    /// Without anything that is somebody's own: words, photos, places and apps.
    fn bare(mut self) -> Setup {
        for w in &mut self.widgets {
            let kept = Widget::default();
            (w.text, w.day, w.picture, w.apps, w.steps, w.ticked, w.place, w.screen) = (kept.text, kept.day, kept.picture, kept.apps, kept.steps, kept.ticked, None, String::new());
        }
        // A video lies only on this computer.
        self.film = self.film.filter(|f| crate::glow::of(f).is_some());
        self
    }

    fn file(&self) -> Option<PathBuf> { self.own.and_then(own).or_else(|| self.wall.clone()) }

    /// Keeps it in its folder, with a copy of the wallpaper. [but] is a picture that is still needed.
    fn write(&mut self, wall: &[u8], but: Option<&Path>) -> std::io::Result<()> {
        let folder = folder().join(safe(&self.name));
        fs::create_dir_all(&folder)?;
        let name = folder.join(format!("wallpaper-{}.{}", day::now(), kind_of(wall)));
        put(&name, wall)?;
        for old in fs::read_dir(&folder)?.flatten().map(|f| f.path()) {
            let picture = old.file_name().is_some_and(|n| n.to_string_lossy().starts_with("wallpaper-"));
            if picture && old != name && Some(old.as_path()) != but { let _ = fs::remove_file(old); }
        }
        put(&folder.join("setup.json"), serde_json::to_string_pretty(self)?.as_bytes())?;
        self.wall = Some(name);
        Ok(())
    }

    fn read(folder: &Path) -> Option<Setup> {
        let mut s: Setup = serde_json::from_str(&fs::read_to_string(folder.join("setup.json")).ok()?).ok()?;
        s.wall = fs::read_dir(folder).ok()?.flatten().map(|f| f.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("wallpaper-"))).max();
        Some(s)
    }

    /// As one file for somebody else.
    pub fn pack(&self, wall: &[u8]) -> Vec<u8> {
        let about = serde_json::to_vec(&self.clone().bare()).unwrap_or_default();
        [MARK, &(about.len() as u32).to_le_bytes(), &about, wall].concat()
    }

    pub fn unpack(bytes: &[u8]) -> std::result::Result<(Setup, &[u8]), &'static str> {
        const WRONG: &str = "This file is not a setup of Yugen.";
        if bytes.starts_with(b"PK") { return Err("This setup is from Serenity for Android, which has other widgets. It can't be used here.") }
        let rest = bytes.strip_prefix(MARK).ok_or(WRONG)?;
        let (size, rest) = rest.split_at_checked(4).ok_or(WRONG)?;
        let size = u32::from_le_bytes(size.try_into().unwrap()) as usize;
        if size > 1 << 20 || size > rest.len() || rest[0] != b'{' { return Err(WRONG) }
        let (about, wall) = rest.split_at(size);
        let s: Setup = serde_json::from_slice(about).map_err(|_| WRONG)?;
        Ok((s.checked().bare(), wall))
    }
}

/// Asks for a file. The answer comes as mail, or never.
pub fn choose(what: For) {
    if !pretended().is_empty() {
        if let Ok(file) = std::env::var("SERENITY_FILE") { send(Mail::Chosen(what, file)) }
        return;
    }
    index::shell(move || unsafe {
        let _ = (|| -> Result<()> {
            let saves = matches!(what, For::Export(_));
            let ask: IFileDialog = CoCreateInstance(if saves { &FileSaveDialog } else { &FileOpenDialog }, None, CLSCTX_ALL)?;
            let (name, ends) = if matches!(what, For::Font) { (w!("Fonts"), w!("*.ttf;*.otf;*.ttc")) } else if matches!(what, For::Film) { (w!("Videos"), w!("*.mp4;*.m4v;*.mov;*.wmv;*.avi;*.mkv;*.webm")) } else if matches!(what, For::Photo(_) | For::Wall) { (w!("Pictures"), w!("*.jpg;*.jpeg;*.png;*.webp;*.bmp;*.gif;*.tif;*.tiff;*.heic")) } else { (w!("Yugen setups"), w!("*.yugen;*.serenity")) };
            ask.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: name, pszSpec: ends }])?;
            if let For::Export(name) = &what { ask.SetDefaultExtension(w!("yugen"))?; ask.SetFileName(pcw(&wide(&safe(name)[2..])))? }
            ask.SetOptions(ask.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR)?;
            crate::hotkeys::nudge(None);
            ask.Show(None)?;
            let raw = ask.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let file = raw.to_string().unwrap_or_default();
            CoTaskMemFree(Some(raw.0 as *const _));
            send(Mail::Chosen(what, file));
            Ok(())
        })();
    });
}

impl App {
    pub fn pick_photo(&mut self, id: u32) { choose(For::Photo(id)) }

    pub fn chosen_file(&mut self, what: For, file: String) {
        match what {
            For::Photo(id) => if let Some(w) = self.st.widget_mut(id) { w.picture = file },
            For::Wall => self.set_wall(file),
            For::Font => self.add_font(file),
            For::Film => { self.set_film(file); self.panel.stale = true }
            For::Export(name) => {
                let Some(s) = self.sets.list.iter().find(|s| s.name == name) else { return };
                let done = s.file().and_then(|w| fs::read(w).ok()).and_then(|wall| put(Path::new(&file), &s.pack(&wall)).ok());
                self.sets.said = if done.is_some() { "Saved. Notes, photos, places and apps are not in it.".into() } else { "It could not be saved there.".into() };
                self.panel.stale = true;
            }
            For::Import => aside(move || {
                let read = || -> std::result::Result<Setup, String> {
                    let much = fs::metadata(&file).map_err(|_| "The file could not be read.")?.len();
                    if much > 80 << 20 { return Err("This file is far too large for a setup.".into()) }
                    let bytes = fs::read(&file).map_err(|_| "The file could not be read.")?;
                    let (mut s, wall) = Setup::unpack(&bytes)?;
                    // Only what really is a picture becomes a wallpaper.
                    wall::load(wall::From::Bytes(wall), 64).map_err(|_| "The wallpaper in this file is damaged.")?;
                    if s.name.is_empty() || s.name == BEFORE { s.name = "Imported".into() }
                    let base = s.name.clone();
                    let mut n = 2;
                    while folder().join(safe(&s.name)).exists() || WALLS.iter().any(|w| w.0 == s.name) { s.name = format!("{base} {n}"); n += 1 }
                    s.write(wall, None).map_err(|_| "The setup could not be saved.")?;
                    Ok(s)
                };
                send(Mail::Setup(read()));
            }),
        }
    }

    pub fn imported(&mut self, setup: std::result::Result<Setup, String>) {
        match setup {
            Ok(s) => { self.sets.said.clear(); self.sets_read(); self.sets_show(&s.name); self.sets_picture(); }
            Err(why) => self.sets.said = why,
        }
        self.panel.stale = true;
    }

    /// Changes the wallpaper of Windows. Only ever after somebody clicked on one.
    pub fn set_wall(&mut self, file: String) {
        let before = current();
        // What it looks like now is needed for the way there.
        let flows = (before != file || !self.st.film.is_empty()) && self.ink_goes(crate::ink::Goal::Picture(Some(file.clone())));
        self.st.film.clear();
        let mine = State::folder().join("wallpapers");
        // The one from before stays at hand.
        if !Path::new(&before).starts_with(&mine) && !Path::new(&before).starts_with(State::old()) && !Path::new(&before).starts_with(folder()) && before != file {
            if let Ok(bytes) = fs::read(&before) {
                // The older one goes only when the new one is safe.
                let new = mine.join(format!("yours.{}", kind_of(&bytes)));
                if put(&new, &bytes).is_ok() {
                    for old in fs::read_dir(&mine).into_iter().flatten().flatten().map(|f| f.path()) { if old != new && old.file_stem().is_some_and(|s| s == "yours") { let _ = fs::remove_file(old); } }
                }
                self.sets.pictures.remove(&format!("wall:{YOURS}"));
            }
        }
        if !flows { self.wall_goes(file) }
    }

    pub fn wall_goes(&mut self, file: String) {
        if !pretended().is_empty() {
            *wall::INSTEAD.lock().unwrap() = Some(file);
            return self.read_wallpaper();
        }
        index::shell(move || unsafe {
            if let Ok(shell) = CoCreateInstance::<_, IDesktopWallpaper>(&DesktopWallpaper, None, CLSCTX_ALL) {
                let _ = shell.SetWallpaper(PCWSTR::null(), pcw(&wide(&file)));
            }
        });
    }

    /// A film or one of the wallpapers that move by themselves.
    pub fn set_film(&mut self, file: String) {
        self.moving.said.clear();
        if self.st.film != file { self.ink_goes(crate::ink::Goal::Film); }
        self.st.film = file;
    }

    /// Back to the wallpaper of Windows.
    pub fn film_ends(&mut self) { self.ink_goes(crate::ink::Goal::Picture(None)); self.st.film.clear() }

    pub fn use_wall(&mut self, name: &str) { if let Some(file) = own(name) { self.set_wall(file.display().to_string()) } }

    /// Asks for the small pictures of the wallpapers. Gives back their names.
    pub fn walls(&mut self) -> Vec<String> {
        let mut names: Vec<String> = WALLS.iter().map(|w| w.0.to_string()).collect();
        if own(YOURS).is_some() { names.push(YOURS.into()) }
        for name in &names {
            let key = format!("wall:{name}");
            if self.sets.pictures.contains_key(&key) { continue }
            self.sets.pictures.insert(key.clone(), None);
            let name = name.clone();
            aside(move || {
                let made = match WALLS.iter().find(|w| w.0 == name) { Some(w) => wall::load(wall::From::Bytes(w.1), 420), None => own(&name).ok_or(windows::Win32::Foundation::E_FAIL.into()).and_then(|f| wall::load(wall::From::File(&f.display().to_string()), 420)) };
                send(Mail::Photo(key, made.ok()));
            });
        }
        for (id, _, small) in crate::glow::SCENES {
            let key = format!("glow:{id}");
            if self.sets.pictures.contains_key(&key) { continue }
            self.sets.pictures.insert(key.clone(), None);
            aside(move || send(Mail::Photo(key, wall::load(wall::From::Bytes(small), 420).ok())));
        }
        names
    }

    /// Reads what was kept. The ones of Yugen follow.
    pub fn sets_read(&mut self) {
        let mut list: Vec<Setup> = fs::read_dir(folder()).into_iter().flatten().flatten().filter_map(|f| Setup::read(&f.path())).collect();
        // The one from before stands last among them.
        list.sort_by_key(|s| (s.name == BEFORE, s.name.to_lowercase()));
        list.extend(self.ready());
        self.sets.list = list;
        self.sets.at = self.sets.at.min(self.sets.list.len() - 1);
    }

    pub fn sets_show(&mut self, name: &str) {
        self.sets.pictures.remove(&format!("set:{name}"));
        self.sets.at = self.sets.list.iter().position(|s| s.name == name).unwrap_or(0);
    }

    /// Everything as it is now, under a name.
    fn as_setup(&self, name: &str) -> Setup { Setup { name: name.into(), look: self.st.look.clone(), bar: self.st.bar.clone(), menu: self.st.menu.clone(), isle: Some(crate::store::Isle { files: Vec::new(), ..self.st.isle.clone() }), widgets: self.st.widgets.clone(), film: Some(self.st.film.clone()), wall: None, own: None } }

    pub fn sets_keep(&mut self, name: &str) {
        let mut s = self.as_setup(name);
        let kept = fs::read(current()).and_then(|wall| s.write(&wall, None));
        self.sets.said = if kept.is_ok() { String::new() } else { "It could not be saved.".into() };
        if kept.is_ok() { self.st.setup = name.into() }
        self.sets_read();
        self.sets_show(name);
    }

    pub fn sets_remove(&mut self) {
        let Some(s) = self.sets.list.get(self.sets.at).filter(|s| s.own.is_none()) else { return };
        let _ = fs::remove_dir_all(folder().join(safe(&s.name)));
        self.sets_read();
    }

    /// Changes everything to a setup. What was there before can always be brought back.
    pub fn sets_use(&mut self) {
        let Some(new) = self.sets.list.get(self.sets.at).cloned() else { return };
        let (file, film) = (new.file(), self.film_of(&new));
        // What was written since then in the setup in use goes along with it.
        if self.st.setup != new.name {
            if let Some(mut old) = self.sets.list.iter().find(|s| s.name == self.st.setup && s.own.is_none()).cloned() {
                for w in &mut old.widgets {
                    if let Some(now) = self.st.widgets.iter().find(|n| n.id == w.id && n.kind == w.kind) {
                        (w.text, w.day, w.steps, w.ticked, w.picture, w.apps, w.place) = (now.text.clone(), now.day.clone(), now.steps.clone(), now.ticked.clone(), now.picture.clone(), now.apps.clone(), now.place.clone());
                    }
                }
                let _ = serde_json::to_string_pretty(&old).map(|t| put(&folder().join(safe(&old.name)).join("setup.json"), t.as_bytes()));
            }
        }
        let mut before = self.as_setup(BEFORE);
        if let Ok(wall) = fs::read(current()) { let _ = before.write(&wall, file.as_deref()); }

        let place = self.st.widgets.iter().find_map(|w| w.place.clone());
        let mut new = new.checked_ids();
        for w in new.widgets.iter_mut().filter(|w| w.kind == Kind::Weather && w.place.is_none()) { w.place = place.clone() }
        let on = self.st.bar.on;
        (self.st.look, self.st.menu, self.st.widgets, self.st.bar) = (new.look, new.menu, new.widgets, Bar { on, ..new.bar });
        // The files on the shelf are nobody else's, so they stay.
        if let Some(isle) = new.isle { let files = std::mem::take(&mut self.st.isle.files); self.st.isle = crate::store::Isle { files, ..isle } }
        self.st.setup = if new.own.is_some() || new.name == BEFORE { String::new() } else { new.name.clone() };
        self.bar.arranged();
        if self.st.snap { self.tidy() }
        if let Some(file) = file { self.set_wall(file.display().to_string()) }
        if let Some(film) = film { self.set_film(film) }
        let name = new.name;
        self.sets_read();
        self.sets_show(if name == BEFORE { BEFORE } else { &name });
        self.sets.pictures.remove(&format!("set:{BEFORE}"));
    }

    /// The setups that come with Yugen, laid out for this screen.
    fn ready(&self) -> Vec<Setup> {
        use Kind::*;
        let make = |name: &str, own: &'static str, look: Look, bar: Bar, places: &[Plan], f: fn(&mut Widget)| {
            let mut widgets = self.arrange(places);
            for w in &mut widgets { f(w) }
            Setup { name: name.into(), look, bar: bar.checked(), menu: Menu::default(), isle: None, widgets, film: None, wall: None, own: Some(own) }
        };
        // Only the first one has the colour of Yugen, the others take theirs from the picture.
        let look = Look { accent: None, ..Look::default() };
        let bar = Bar::default();
        vec![
            make("Calm evening", "Ribbon", Look::default(), bar.clone(), PLANS[0].1, |_| {}),
            make("Only the time", "Silk", Look { bend: 0.7, font: "Outfit".into(), icons: crate::store::Icons::Accent, ..look.clone() }, Bar { high: 48.0, long: 0.3, icon: 22.0, ..bar.clone() },
                PLANS[1].1, |w| { if w.kind == Clock { (w.face, w.glass, w.middle) = (4, 3, true) } }),
            make("Sunrise", "Petal", Look { shine: 0.7, stain: 0.15, ..look.clone() }, bar.clone(),
                PLANS[2].1, |w| { if w.kind == Clock { (w.face, w.seconds) = (6, false) } }),
            make("Soft morning", "Verde", Look { glass: Glass::Frosted, real: true, blur: 0.3, vivid: 0.85, round: 0.75, font: "Quicksand".into(), ..look.clone() }, Bar { high: 60.0, lift: 12.0, ..bar.clone() },
                PLANS[3].1, |w| { if w.kind == Clock { (w.face, w.middle) = (5, false) } }),
            make("Deep water", "Drift", Look { haze: 0.25, rainbow: 0.8, font: "Lexend".into(), ..look.clone() }, Bar { grows: false, ..bar.clone() },
                PLANS[4].1, |w| { if w.kind == Clock { (w.face, w.middle, w.glass) = (1, true, 3) } }),
            make("Night shift", "Strand", Look { glass: Glass::Frosted, dark: 0.35, round: 0.3, vivid: 0.6, font: "Inter".into(), ..look }, Bar { lift: 0.0, long: 1.0, high: 48.0, seconds: true, parts: [vec![Part::Start, Part::Search, Part::Apps], vec![], vec![Part::Chip, Part::Music, Part::Net, Part::Sound, Part::Battery, Part::Clock]], ..bar },
                PLANS[5].1, |w| { if w.kind == Clock { w.face = if w.w < 480.0 { 7 } else { 3 } } }),
        ]
    }

    /// The live wallpaper of a setup, if it has one that is still there. The setup in use has the one that plays now.
    fn film_of(&self, s: &Setup) -> Option<String> {
        s.film.clone().or_else(|| (self.st.setup == s.name && s.own.is_none()).then(|| self.st.film.clone())).filter(|f| crate::glow::of(f).is_some() || !f.is_empty() && Path::new(f).exists())
    }

    /// Asks for the picture of the setup that is looked at.
    pub fn sets_picture(&mut self) -> Option<String> {
        let s = self.sets.list.get(self.sets.at)?;
        let key = format!("set:{}", s.name);
        if !self.sets.pictures.contains_key(&key) {
            self.sets.pictures.insert(key.clone(), None);
            let (file, look, at, size, film) = (s.file()?.display().to_string(), s.look.clone(), self.sets.at, self.small(), self.film_of(s));
            let clear = look.glass == Glass::Liquid || s.widgets.iter().any(|w| w.glass == 1);
            let clear_look = if clear { look } else { Look { glass: Glass::Frosted, ..look } };
            // One that moves is shown by a picture of it.
            if let Some(film) = film {
                index::shell(move || {
                    let still = match crate::glow::of(&film) { Some(n) => wall::load(wall::From::Bytes(crate::glow::SCENES[n].2), 960), None => index::picture(&film, 960, SIIGBF_RESIZETOFIT | SIIGBF_THUMBNAILONLY) };
                    let made = still.or_else(|_| wall::load(wall::From::File(&file), 960)).ok();
                    send(Mail::Preview(at, made.map(|p| wall::filled(&p, size.area.right, size.area.bottom, &clear_look))));
                });
                return Some(key);
            }
            aside(move || {
                let raw = wall::picture(&file, size.area.right, size.area.bottom, &clear_look);
                let plain = wall::load(wall::From::File(&file), 960).ok();
                send(Mail::Preview(at, raw.zip(plain)));
            });
        }
        Some(key)
    }

    /// The main screen, made smaller.
    fn small(&self) -> Screen {
        let s = self.screen_named("");
        let by = 960.0 / (s.area.right - s.area.left).max(1) as f32;
        let at = |r: RECT| RECT { left: ((r.left - s.area.left) as f32 * by) as i32, top: ((r.top - s.area.top) as f32 * by) as i32, right: ((r.right - s.area.left) as f32 * by) as i32, bottom: ((r.bottom - s.area.top) as f32 * by) as i32 };
        Screen { name: String::new(), area: at(s.area), work: at(s.work), scale: s.scale * by, main: true }
    }

    /// Draws a setup as it would look on this screen.
    pub fn preview(&mut self, at: usize, made: Option<(wall::Raw, Picture)>) {
        let (Some(s), Some((raw, plain))) = (self.sets.list.get(at).cloned().map(Setup::checked_ids), made) else { return };
        let mut small = self.small();
        // The widgets keep clear of the bar where that setup has it.
        if s.bar.edge != self.st.bar.edge && !s.bar.hides {
            let (a, deep) = (small.area, ((s.bar.high + s.bar.lift) * small.scale) as i32);
            small.work = a;
            match s.bar.edge { Edge::Bottom => small.work.bottom -= deep, Edge::Top => small.work.top += deep, Edge::Left => small.work.left += deep, Edge::Right => small.work.right -= deep }
        }
        let Ok(scene) = wall::Scene::new(&self.gpu, &raw, s.look.clone()) else { return };
        let Ok(plain) = self.gpu.bitmap(plain.0, plain.1, &plain.2) else { return };
        let font = self.gpu.write_in(&s.look.font);
        let App { gpu, st, desk, bar, weather, song, eased, status, screens, .. } = self;
        let (w, h, k) = (small.area.right, small.area.bottom, small.scale);
        let (less, places) = crate::desk::on_screen(&s.widgets, &small, screens, st.snap);
        let picture = gpu.still(w as u32, h as u32, k, &scene, |p| {
            let all: Rect = rect(0.0, 0.0, w as f32 / k, h as f32 / k);
            p.photo(&plain, all, 0.0);
            for w in &s.widgets {
                let Some(&(_, r)) = places.iter().find(|p| p.0 == w.id) else { continue };
                let shape = Widget { w: r.w / k / less, h: r.h / k / less, ..w.clone() };
                let fx = Fx {
                    level: 0.6, poured: None, rise: 1.0, ticked: &[], weather: w.place.as_ref().and_then(|p| weather.iter().find(|f| f.place == *p)).or(weather.first()),
                    round: 0.0, month: 0, photo: desk.photo_of(&w.picture), song: song.as_ref(), cover: desk.cover.as_ref(), words: None, pulse: eased.now, battery: status.battery, icons: &desk.icons, bare: false,
                };
                p.shrunk(r.x / k, r.y / k, less, |p| { faces::whole(p, &shape, st, fx, None, None); });
            }
            // The bar in short: where it lies, how large it is and what stands at its ends.
            let b = &s.bar;
            // In its own measures it always lies along the lower edge.
            let side = b.edge.side();
            let (far, deep) = if side { (all.h, all.w) } else { (all.w, all.h) };
            let long = (far * b.long).min(far - 32.0);
            let lies = rect((far - long) / 2.0, deep - b.high - b.lift, long, b.high);
            let out = |r: Rect| b.edge.out(r, deep);
            p.glass(out(lies), b.high / 2.0, Behind::Clear, NONE);
            let line = lies.y + b.high / 2.0;
            let icons = bar.glyphs();
            let room = icons.len() as f32 * b.slot;
            // The apps stand with the parts they stand with.
            let from = if b.parts[0].contains(&Part::Apps) { lies.x + b.high } else if b.parts[2].contains(&Part::Apps) { lies.right() - 150.0 - room } else { lies.middle().0 - room / 2.0 };
            let place = |x: f32, size: f32| { let (x, y) = out(rect(x - size / 2.0, line - size / 2.0, size, size)).middle(); rect(x - size / 2.0, y - size / 2.0, size, size) };
            for (i, icon) in icons.iter().enumerate() { p.glyph(icon, place(from + b.slot * (i as f32 + 0.5), b.icon)) }
            let start = place(lies.x + b.high * 0.28 + 12.0, 24.0);
            p.icon(signs::DRAWER, start.x, start.y, 24.0, white(1.0));
            let time = day::local();
            let (hour, minute) = (day::hour(time.wHour, crate::store::whole_day()), format!("{:02}", time.wMinute));
            if side {
                let at = place(lies.right() - b.high * 0.28 - 20.0, 40.0);
                for (n, t) in [hour, minute].iter().enumerate() { p.text(t, at.x - 10.0, at.y + 1.0 + LABEL.high() * n as f32, at.w + 20.0, LABEL, white(1.0), Side::Middle, 1); }
            } else {
                let at = out(rect(lies.right() - 130.0, line - LABEL.high() / 2.0, 106.0, LABEL.high()));
                p.text(&format!("{hour}:{minute}"), at.x, at.y, at.w, LABEL, white(1.0), Side::Right, 1);
            }
        });
        self.gpu.write_in(&font);
        self.sets.pictures.insert(format!("set:{}", s.name), picture.ok());
        self.panel.stale = true;
    }

    pub fn open_sets(&mut self) {
        self.sets.said.clear();
        self.sets_read();
        self.open(Page::Setups);
    }
}

impl Setup {
    /// Every widget has a number of its own, whatever the file says.
    fn checked_ids(self) -> Setup {
        let mut seen = std::collections::HashSet::new();
        if self.widgets.iter().all(|w| w.id > 0 && seen.insert(w.id)) { self } else { self.checked() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some() -> Setup {
        let note = Widget { id: 7, kind: Kind::Note, text: "secret".into(), picture: "C:\\me.jpg".into(), x: 40.0, w: 300.0, h: 200.0, ..Default::default() };
        Setup { name: "Mine".into(), bar: Bar { high: 60.0, ..Default::default() }.checked(), widgets: vec![note], ..Default::default() }
    }

    #[test]
    fn a_file_brings_the_look_and_nothing_private() {
        let file = some().pack(b"picture");
        assert!(!file.windows(6).any(|w| w == b"secret") && !file.windows(6).any(|w| w == b"me.jpg"));
        let (s, wall) = Setup::unpack(&file).unwrap();
        assert_eq!((s.name.as_str(), s.bar.high, s.widgets[0].x, wall), ("Mine", 60.0, 40.0, &b"picture"[..]));
    }

    #[test]
    fn broken_files_are_refused() {
        for bad in [&b""[..], b"PK\x03\x04", b"SERENITY1", b"SERENITY1\xff\xff\xff\xff{}", b"SERENITY1\x02\x00\x00\x00[]"] { assert!(Setup::unpack(bad).is_err()) }
        let wild = Setup { widgets: vec![Widget { x: f32::INFINITY, w: -5.0, words: 9999, ..Default::default() }; 500], ..some() };
        let s = wild.checked();
        assert_eq!((s.widgets.len(), s.widgets[0].x, s.widgets[0].w, s.widgets[59].id), (60, 100.0, 60.0, 60));
    }

    #[test]
    fn names_become_folders() { assert_eq!((safe("a/b\\..\\c"), safe("CON")), ("s-a_b____c".into(), "s-CON".into())) }
}
