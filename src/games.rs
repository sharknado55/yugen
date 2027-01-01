//! Which running programs are games, so that everything live can stand still for them.

use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HWND};
use windows::Win32::System::Registry::{RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_SZ};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

/// Folders that hold little else than games.
const HOMES: [&str; 5] = ["\\steamapps\\common\\", "\\xboxgames\\", "\\epic games\\", "\\riot games\\", "\\gog galaxy\\games\\"];
/// What lies there or is listed by Windows, and is none.
const NONE: [&str; 9] = ["robloxstudiobeta.exe", "\\wallpaper_engine\\", "\\blender\\", "\\obs studio\\", "\\soundpad\\", "\\epic games\\launcher\\", "\\epic games\\ue_", "\\riot client\\", "\\steamvr\\"];
/// Their folder has a new name after each update, so the list of Windows is always late.
const ALWAYS: [&str; 1] = ["\\robloxplayerbeta.exe"];

/// How long something counts as no game. Windows only lists a new one some time after its first start.
const AGAIN: Duration = Duration::from_secs(30);

/// Whether the program at [path] is a game. [listed] are those Windows knows, in small letters.
fn is(path: &str, listed: &[String]) -> bool {
    let path = path.to_lowercase();
    if NONE.iter().any(|n| path.contains(n)) { return false }
    listed.contains(&path) || ALWAYS.iter().any(|a| path.ends_with(a)) || HOMES.iter().any(|h| path.contains(h))
}

/// The games that the Game Bar of Windows has found on this computer. It is only read.
fn listed() -> Vec<String> {
    let mut all: Vec<String> = std::env::var("SERENITY_GAMES").map(|g| g.split('|').map(str::to_lowercase).collect()).unwrap_or_default();
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!("System\\GameConfigStore\\Children"), 0, KEY_READ, &mut key) != ERROR_SUCCESS { return all }
        for i in 0.. {
            let mut name = [0u16; 128];
            let mut n = name.len() as u32;
            if RegEnumKeyExW(key, i, PWSTR(name.as_mut_ptr()), &mut n, None, PWSTR::null(), None, None) != ERROR_SUCCESS { break }
            let mut path = [0u16; 1024];
            let mut size = size_of_val(&path) as u32;
            if RegGetValueW(key, PCWSTR(name.as_ptr()), w!("MatchedExeFullPath"), RRF_RT_REG_SZ, None, Some(path.as_mut_ptr() as *mut _), Some(&mut size)) == ERROR_SUCCESS {
                all.push(String::from_utf16_lossy(&path[..(size as usize / 2).saturating_sub(1)]).to_lowercase());
            }
        }
        let _ = RegCloseKey(key);
    }
    all
}

pub fn program(process: u32) -> String {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) else { return String::new() };
        let mut text = [0u16; 1024];
        let mut n = text.len() as u32;
        let known = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(text.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(p);
        if known { String::from_utf16_lossy(&text[..n as usize]) } else { String::new() }
    }
}

/// What was found out about each running program.
#[derive(Default)]
pub struct Games { known: HashMap<u32, (bool, Instant)>, listed: Option<(Vec<String>, Instant)> }

impl Games {
    /// Whether this one does. It has to be one of those that [any] was asked about last.
    pub fn is(&self, window: HWND) -> bool {
        let mut p = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut p)); }
        self.known.get(&p).is_some_and(|k| k.0)
    }

    /// Whether one of [windows] belongs to a game.
    pub fn any(&mut self, windows: impl Iterator<Item = HWND>) -> bool {
        let mut now: Vec<u32> = windows.map(|w| { let mut p = 0; unsafe { GetWindowThreadProcessId(w, Some(&mut p)); } p }).collect();
        now.sort_unstable();
        now.dedup();
        self.known.retain(|p, k| now.binary_search(p).is_ok() && (k.0 || k.1.elapsed() < AGAIN));
        let mut any = false;
        for p in now {
            let game = match self.known.get(&p) {
                Some(k) => k.0,
                None => {
                    if self.listed.as_ref().map_or(true, |l| l.1.elapsed() > Duration::from_secs(5)) { self.listed = Some((listed(), Instant::now())) }
                    let game = is(&program(p), &self.listed.as_ref().unwrap().0);
                    self.known.insert(p, (game, Instant::now()));
                    game
                }
            };
            any |= game;
        }
        any
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_are_told_from_tools() {
        let listed = vec!["c:\\games\\stardew valley.exe".to_string(), "c:\\r\\version-1\\robloxstudiobeta.exe".to_string()];
        for (path, game) in [
            ("C:\\Games\\Stardew Valley.exe", true), ("C:\\Users\\a\\Roblox\\Versions\\version-9\\RobloxPlayerBeta.exe", true),
            ("D:\\Steam\\steamapps\\common\\Hades\\Hades.exe", true), ("C:\\r\\version-1\\RobloxStudioBeta.exe", false),
            ("D:\\Steam\\steamapps\\common\\wallpaper_engine\\wallpaper64.exe", false), ("C:\\Program Files\\Epic Games\\Launcher\\Portal\\EpicGamesLauncher.exe", false),
            ("C:\\Windows\\explorer.exe", false), ("", false),
        ] { assert_eq!(is(path, &listed), game, "{path}") }
    }
}
