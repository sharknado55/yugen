//! Text that can be typed in: one line, or several.

use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const TEXT: u32 = 13;

#[derive(Clone, Default, Debug)]
pub struct Field {
    pub text: String,
    /// The caret, and the other end of what is selected. Both are places between characters, in bytes.
    pub at: usize,
    pub mark: usize,
    /// Whether it can have several lines.
    pub long: bool,
}

impl Field {
    pub fn new(text: &str) -> Field { Field { text: text.into(), at: text.len(), mark: 0, long: false } }

    /// Several lines, with nothing selected.
    pub fn long(text: &str) -> Field { Field { text: text.into(), at: text.len(), mark: text.len(), long: true } }

    pub fn span(&self) -> (usize, usize) { (self.at.min(self.mark), self.at.max(self.mark)) }

    fn before(&self, at: usize, word: bool) -> usize {
        let mut i = at;
        loop {
            i = self.text[..i].char_indices().next_back().map_or(0, |c| c.0);
            if !word || i == 0 || self.text[i..].starts_with(|c: char| !c.is_whitespace()) && self.text[..i].ends_with(char::is_whitespace) { return i }
        }
    }

    fn after(&self, at: usize, word: bool) -> usize {
        let mut i = at;
        loop {
            i += self.text[i..].chars().next().map_or(0, char::len_utf8);
            if !word || i >= self.text.len() || self.text[i..].starts_with(|c: char| !c.is_whitespace()) && self.text[..i].ends_with(char::is_whitespace) { return i }
        }
    }

    pub fn put(&mut self, new: &str) {
        let (from, to) = self.span();
        let new: String = new.chars().filter(|c| *c != '\r').map(|c| if c == '\n' && self.long { c } else if c.is_control() { ' ' } else { c }).collect();
        self.text.replace_range(from..to, &new);
        self.at = from + new.len();
        self.mark = self.at;
    }

    pub fn go(&mut self, to: usize, select: bool) {
        self.at = to;
        if !select { self.mark = to }
    }

    /// A key that is not a letter. True when it did something here.
    pub fn key(&mut self, key: VIRTUAL_KEY, ctrl: bool, shift: bool, window: HWND) -> bool {
        let (from, to) = self.span();
        match key {
            VK_LEFT => self.go(if from != to && !shift { from } else { self.before(self.at, ctrl) }, shift),
            VK_RIGHT => self.go(if from != to && !shift { to } else { self.after(self.at, ctrl) }, shift),
            VK_HOME => self.go(0, shift),
            VK_END => self.go(self.text.len(), shift),
            VK_BACK => { if from == to { self.mark = self.before(self.at, ctrl) } self.put("") }
            VK_DELETE => { if from == to { self.mark = self.after(self.at, ctrl) } self.put("") }
            VK_A if ctrl => (self.mark, self.at) = (0, self.text.len()),
            VK_C if ctrl => copy(window, &self.text[from..to]),
            VK_X if ctrl => { copy(window, &self.text[from..to]); self.put("") }
            VK_V if ctrl => if let Some(text) = paste(window) { self.put(text.trim_end()) },
            _ => return false,
        }
        true
    }
}

fn copy(window: HWND, text: &str) {
    if text.is_empty() { return }
    let units = crate::gpu::wide(text);
    unsafe {
        if OpenClipboard(window).is_err() { return }
        let _ = EmptyClipboard();
        if let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2) {
            std::ptr::copy_nonoverlapping(units.as_ptr(), GlobalLock(memory) as *mut u16, units.len());
            let _ = GlobalUnlock(memory);
            let _ = SetClipboardData(TEXT, HANDLE(memory.0));
        }
        let _ = CloseClipboard();
    }
}

fn paste(window: HWND) -> Option<String> {
    unsafe {
        OpenClipboard(window).ok()?;
        let text = GetClipboardData(TEXT).ok().and_then(|data| {
            let memory = HGLOBAL(data.0);
            let from = GlobalLock(memory) as *const u16;
            if from.is_null() { return None }
            let units = std::slice::from_raw_parts(from, GlobalSize(memory) / 2);
            let text = String::from_utf16_lossy(&units[..units.iter().position(|u| *u == 0).unwrap_or(units.len()).min(2000)]);
            let _ = GlobalUnlock(memory);
            Some(text)
        });
        let _ = CloseClipboard();
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_and_deletes() {
        let none = HWND::default();
        let mut f = Field::default();
        f.put("büro heute");
        f.key(VK_LEFT, true, false, none);
        assert_eq!(f.at, "büro ".len());
        f.key(VK_BACK, false, false, none);
        f.key(VK_HOME, false, false, none);
        f.key(VK_RIGHT, false, false, none);
        f.key(VK_DELETE, false, false, none);
        assert_eq!(f.text, "broheute");
        f.key(VK_A, true, false, none);
        f.put("neu\n");
        assert_eq!((f.text.as_str(), f.at), ("neu ", 4));
    }
}
