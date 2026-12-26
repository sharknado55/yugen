//! Dragging: onto the shelf of the island, and from there to anywhere else. Files are never moved or copied for that, only
//! their names are kept. The bar only notices what is dragged over it.

use crate::gpu::wide;
use crate::clips::{self, What};
use crate::{send, Mail, Who};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use windows::core::{implement, w, Result, PCWSTR};
use windows::Win32::Foundation::{E_FAIL, HWND, POINT, POINTL};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{CoCreateInstance, IDataObject, CLSCTX_INPROC_SERVER, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL};
use windows::Win32::System::Ole::{IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, CF_DIB, CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{BHID_DataObject, CLSID_DragDropHelper, IDropTargetHelper, ILFree, SHCreateDataObject, SHCreateShellItemArrayFromIDLists, SHDoDragDrop, SHParseDisplayName, CFSTR_FILECONTENTS, CFSTR_FILEDESCRIPTORW, HDROP};

/// What is dragged comes from the shelf itself.
static OWN: AtomicBool = AtomicBool::new(false);

pub enum News {
    /// Something is held over the island, or not any more.
    Over(bool),
    Laid(Vec<What>),
}

#[implement(IDropTarget)]
struct Target { window: HWND, helper: Option<IDropTargetHelper>, takes: AtomicBool }

fn form(which: u16) -> FORMATETC { FORMATETC { cfFormat: which, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 } }

/// Whether any of it could be kept.
fn fits(data: &IDataObject) -> bool { [CF_HDROP.0, CF_UNICODETEXT.0, CF_DIB.0].iter().any(|f| unsafe { data.QueryGetData(&form(*f)) }.is_ok()) }

fn found(data: &IDataObject) -> Vec<What> {
    let get = |which: u16| unsafe {
        let mut held = data.GetData(&form(which)).ok()?;
        let all = if which == CF_HDROP.0 { Err(clips::files_of(HDROP(held.u.hGlobal.0))) } else { Ok(clips::bytes(held.u.hGlobal)) };
        ReleaseStgMedium(&mut held);
        Some(all)
    };
    if let Some(Err(files)) = get(CF_HDROP.0) { if !files.is_empty() { return files.into_iter().map(What::File).collect() } }
    // A picture from a page comes with its address, and the picture is what is wanted.
    let picture = get(clips::format(w!("PNG"))).and_then(|p| p.ok()).filter(|p| p.starts_with(b"\x89PNG")).or_else(|| get(CF_DIB.0)?.ok().and_then(|d| clips::from_dib(&d).ok()));
    if let Some(p) = picture { return vec![What::Picture(Arc::new(p))] }
    get(CF_UNICODETEXT.0).and_then(|t| t.ok()).and_then(|t| clips::said(clips::text_of(&t))).into_iter().collect()
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Option<&IDataObject>, _: MODIFIERKEYS_FLAGS, at: &POINTL, how: *mut DROPEFFECT) -> Result<()> {
        let takes = !OWN.load(Relaxed) && data.is_some_and(fits);
        self.takes.store(takes, Relaxed);
        unsafe {
            *how = if takes { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
            if let Some(h) = &self.helper { let _ = h.DragEnter(self.window, data, &POINT { x: at.x, y: at.y }, *how); }
        }
        if takes { send(Mail::Shelf(News::Over(true))) }
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, at: &POINTL, how: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            // Always a copy: after "move" the other program would delete what it gave.
            *how = if self.takes.load(Relaxed) { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
            if let Some(h) = &self.helper { let _ = h.DragOver(&POINT { x: at.x, y: at.y }, *how); }
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if let Some(h) = &self.helper { let _ = unsafe { h.DragLeave() }; }
        if self.takes.swap(false, Relaxed) { send(Mail::Shelf(News::Over(false))) }
        Ok(())
    }

    fn Drop(&self, data: Option<&IDataObject>, _: MODIFIERKEYS_FLAGS, at: &POINTL, how: *mut DROPEFFECT) -> Result<()> {
        let takes = self.takes.swap(false, Relaxed);
        unsafe {
            *how = if takes { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
            if let Some(h) = &self.helper { let _ = h.Drop(data, &POINT { x: at.x, y: at.y }, *how); }
        }
        if takes { send(Mail::Shelf(News::Laid(data.map(found).unwrap_or_default()))) }
        Ok(())
    }
}

/// From now on things can be dragged onto the window. The thread needs OLE for that.
pub fn listen(window: HWND) {
    unsafe {
        let helper = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok();
        let target: IDropTarget = Target { window, helper, takes: AtomicBool::new(false) }.into();
        let _ = RegisterDragDrop(window, &target);
    }
}

/// The bar and its previews: nothing can be laid there, but an app comes to the front when something is held over it.
#[implement(IDropTarget)]
struct Passage { window: HWND, who: Who, helper: Option<IDropTargetHelper>, last: Cell<(i32, i32)> }

impl Passage {
    fn tell(&self, at: &POINTL) {
        // While the shelf gives files away nothing here is drawn, so all of this would come too late.
        if OWN.load(Relaxed) || self.last.replace((at.x, at.y)) == (at.x, at.y) { return }
        let mut p = POINT { x: at.x, y: at.y };
        unsafe { let _ = ScreenToClient(self.window, &mut p); }
        send(Mail::Haul(self.who, Some((p.x as f32, p.y as f32))));
    }

    fn gone(&self) {
        self.last.set(NOWHERE);
        if !OWN.load(Relaxed) { send(Mail::Haul(self.who, None)) }
    }
}

const NOWHERE: (i32, i32) = (i32::MIN, i32::MIN);

impl IDropTarget_Impl for Passage_Impl {
    fn DragEnter(&self, data: Option<&IDataObject>, _: MODIFIERKEYS_FLAGS, at: &POINTL, how: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            *how = DROPEFFECT_NONE;
            if let Some(h) = &self.helper { let _ = h.DragEnter(self.window, data, &POINT { x: at.x, y: at.y }, *how); }
        }
        self.last.set(NOWHERE);
        self.tell(at);
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, at: &POINTL, how: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            *how = DROPEFFECT_NONE;
            if let Some(h) = &self.helper { let _ = h.DragOver(&POINT { x: at.x, y: at.y }, *how); }
        }
        self.tell(at);
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if let Some(h) = &self.helper { let _ = unsafe { h.DragLeave() }; }
        self.gone();
        Ok(())
    }

    fn Drop(&self, data: Option<&IDataObject>, _: MODIFIERKEYS_FLAGS, at: &POINTL, how: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            *how = DROPEFFECT_NONE;
            if let Some(h) = &self.helper { let _ = h.Drop(data, &POINT { x: at.x, y: at.y }, *how); }
        }
        self.gone();
        Ok(())
    }
}

/// From now on the window says when something is dragged over it.
pub fn notice(window: HWND, who: Who) {
    unsafe {
        let helper = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok();
        let target: IDropTarget = Passage { window, who, helper, last: Cell::new(NOWHERE) }.into();
        let _ = RegisterDragDrop(window, &target);
    }
}

/// Lets the user carry files, a text or a picture away. Comes back when they are let go, and says whether somebody took them.
pub fn carry(window: HWND, things: &[What]) -> bool {
    let paths: Vec<&String> = things.iter().filter_map(|t| if let What::File(f) = t { Some(f) } else { None }).collect();
    if !crate::pretended().is_empty() {
        let said: Vec<String> = things.iter().map(|t| match t { What::File(x) | What::Text(x) | What::Link(x) => x.clone(), What::Picture(p) => format!("a picture of {} bytes", p.len()) }).collect();
        let _ = std::fs::write(crate::store::State::folder().join("opened.txt"), format!("carried {}", said.join("|")));
        return false;
    }
    OWN.store(true, Relaxed);
    let done = unsafe {
        let mut lists = Vec::new();
        for path in &paths {
            let mut list = std::ptr::null_mut();
            let name = wide(path);
            if SHParseDisplayName(PCWSTR(name.as_ptr()), None, &mut list, 0, None).is_ok() { lists.push(list as *const _) }
        }
        let data = if paths.is_empty() { things.first().ok_or(E_FAIL.into()).and_then(|t| parcel(t)) } else { SHCreateShellItemArrayFromIDLists(&lists).and_then(|all| all.BindToHandler::<_, IDataObject>(None, &BHID_DataObject)) };
        let how = if paths.is_empty() { DROPEFFECT_COPY } else { DROPEFFECT(DROPEFFECT_COPY.0 | DROPEFFECT_MOVE.0 | DROPEFFECT_LINK.0) };
        let done = data.and_then(|data| SHDoDragDrop(window, &data, None, how));
        for l in lists { ILFree(Some(l)) }
        done
    };
    OWN.store(false, Relaxed);
    done.is_ok_and(|how| how != DROPEFFECT_NONE)
}

/// A text or a picture in every form a program could want.
unsafe fn parcel(what: &What) -> Result<IDataObject> {
    let data: IDataObject = SHCreateDataObject(None, None, None)?;
    let put = |f: FORMATETC, bytes: &[u8]| -> Result<()> { data.SetData(&f, &STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: clips::global(bytes)? }, pUnkForRelease: std::mem::ManuallyDrop::new(None) }, true) };
    for (which, bytes) in clips::forms(what) { put(form(which), &bytes)? }
    // Folders and most programs want a picture as a file, also when there is none.
    if let What::Picture(p) = what {
        let mut about = vec![0u8; 596];
        about[0] = 1;
        for (i, c) in "Picture.png".encode_utf16().enumerate() { about[76 + i * 2..78 + i * 2].copy_from_slice(&c.to_le_bytes()) }
        put(form(clips::format(CFSTR_FILEDESCRIPTORW)), &about)?;
        put(FORMATETC { lindex: 0, ..form(clips::format(CFSTR_FILECONTENTS)) }, p)?;
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_carried_can_be_kept_again() {
        unsafe { let _ = windows::Win32::System::Ole::OleInitialize(None); }
        let png = Arc::new(clips::to_png(2, 1, &[9, 8, 7, 255, 1, 2, 3, 255]).unwrap());
        for what in [What::Text("Gr\u{fc}\u{df}e\r\nzwei".into()), What::Link("https://example.org".into()), What::Picture(png.clone())] {
            let data = unsafe { parcel(&what) }.unwrap();
            assert!(fits(&data));
            assert_eq!(found(&data), [what]);
        }
        // As Explorer asks for it.
        let data = unsafe { parcel(&What::Picture(png.clone())) }.unwrap();
        let file = unsafe { data.GetData(&FORMATETC { lindex: 0, ..form(clips::format(CFSTR_FILECONTENTS)) }) }.unwrap();
        assert!(unsafe { clips::bytes(file.u.hGlobal) }.starts_with(&png));
    }
}
