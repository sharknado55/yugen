//! Fonts from a file that somebody added. They lie in Yugen's own folder and are only there for Yugen: Windows doesn't get them.

use crate::gpu::FONT;
use crate::store::State;
use crate::{aside, send, App, Mail};
use std::{fs, path::{Path, PathBuf}};

pub fn folder() -> PathBuf { State::folder().join("fonts") }

/// All of them. One that was still in use when it was taken away goes for good now.
pub fn files() -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = fs::read_dir(folder()).into_iter().flatten().flatten().map(|f| f.path()).collect();
    all.retain(|f| {
        if f.extension().is_some_and(|e| e == "gone") { let _ = fs::remove_file(f); }
        f.extension().is_some_and(|e| ["ttf", "otf", "ttc"].iter().any(|k| e.eq_ignore_ascii_case(k)))
    });
    all.sort();
    all
}

/// Puts a copy of a file into the folder. The same font a second time stays the one that is there.
fn copy(file: &Path) -> Result<PathBuf, String> {
    const READ: &str = "The file could not be read.";
    let ends = file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !["ttf", "otf", "ttc"].contains(&ends.as_str()) { return Err("Only .ttf, .otf and .ttc files are fonts that work here.".into()) }
    let long = fs::metadata(file).map_err(|_| READ)?.len();
    if long > 100 << 20 { return Err("This file is far too large for a font.".into()) }
    let bytes = fs::read(file).map_err(|_| READ)?;
    if let Some(there) = files().into_iter().find(|f| fs::metadata(f).is_ok_and(|m| m.len() == long) && fs::read(f).is_ok_and(|b| b == bytes)) { return Ok(there) }
    let name: String = file.file_stem().unwrap_or_default().to_string_lossy().chars().take(60).map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' }).collect();
    let to = (1..).map(|n| folder().join(if n == 1 { format!("f-{name}.{ends}") } else { format!("f-{name} {n}.{ends}") })).find(|f| !f.exists()).unwrap();
    let part = to.with_extension("part");
    let kept = fs::create_dir_all(folder()).and_then(|_| fs::write(&part, bytes)).and_then(|_| fs::OpenOptions::new().write(true).open(&part)?.sync_all()).and_then(|_| fs::rename(&part, &to));
    if kept.is_err() { let _ = fs::remove_file(&part); return Err("The font could not be kept.".into()) }
    Ok(to)
}

/// Windows may still hold a font that was just in use. Then it goes the next time.
fn remove(file: &Path) {
    if fs::remove_file(file).is_err() { let _ = fs::rename(file, file.with_extension("gone")); }
}

impl App {
    pub fn add_font(&mut self, file: String) { aside(move || send(Mail::Font(copy(Path::new(&file))))) }

    pub fn font_came(&mut self, file: Result<PathBuf, String>) {
        let named = file.and_then(|file| {
            self.gpu.gather();
            let name = self.gpu.added.iter().find(|a| a.1 == file).map(|a| a.0.clone());
            name.ok_or_else(|| { remove(&file); "This font is damaged, or not one that Windows can read.".into() })
        });
        match named {
            Ok(name) => { self.panel.said.clear(); self.new_font(if name == FONT { String::new() } else { name }) }
            Err(why) => self.panel.said = why,
        }
        self.panel.stale = true;
    }

    pub fn remove_font(&mut self, name: &str) {
        let files: Vec<PathBuf> = self.gpu.added.iter().filter(|a| a.0 == name).map(|a| a.1.clone()).collect();
        for f in files { remove(&f) }
        self.gpu.gather();
        self.panel.said.clear();
        let now = self.st.look.font.clone();
        self.new_font(if self.gpu.knows(&now) { now } else { String::new() });
    }

    fn new_font(&mut self, name: String) {
        self.gpu.write_in(&name);
        self.st.look.font = name;
        self.panel.names = self.gpu.installed();
        self.all_stale();
    }
}
