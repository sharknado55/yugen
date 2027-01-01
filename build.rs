//! Compiles the glass shader with the compiler that is part of Windows, so Yugen itself never has to load it.

use std::{env, ffi::c_void, fs, path::Path, ptr};

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryA(name: *const u8) -> *mut c_void;
    fn GetProcAddress(library: *mut c_void, name: *const u8) -> *mut c_void;
}

type Compile = unsafe extern "system" fn(*const u8, usize, *const u8, *const c_void, *const c_void, *const u8, *const u8, u32, u32, *mut *mut Blob, *mut *mut Blob) -> i32;

#[repr(C)]
struct Blob(*const Methods);

#[repr(C)]
struct Methods {
    unknown: [usize; 3],
    pointer: unsafe extern "system" fn(*mut Blob) -> *const u8,
    size: unsafe extern "system" fn(*mut Blob) -> usize,
}

unsafe fn bytes(blob: *mut Blob) -> Vec<u8> {
    if blob.is_null() { return Vec::new() }
    let methods = &*(*blob).0;
    std::slice::from_raw_parts((methods.pointer)(blob), (methods.size)(blob)).to_vec()
}

/// The icon and what Windows says about the file, as an object that goes into the program. No resource compiler is needed.
fn about(ico: &[u8]) -> Vec<u8> {
    let u16_at = |i: usize| u16::from_le_bytes([ico[i], ico[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes(ico[i..i + 4].try_into().unwrap());
    let count = u16_at(4);
    // Kind, number and content. The list of the pictures points to them by their numbers.
    let mut all: Vec<(u32, u32, Vec<u8>)> = Vec::new();
    let mut list = ico[..6].to_vec();
    for n in 0..count as usize {
        let at = 6 + 16 * n;
        list.extend(&ico[at..at + 12]);
        list.extend((n as u16 + 1).to_le_bytes());
        let (size, from) = (u32_at(at + 8) as usize, u32_at(at + 12) as usize);
        all.push((3, n as u32 + 1, ico[from..from + size].to_vec()));
    }
    all.push((14, 1, list));
    all.push((16, 1, version()));

    // Three levels of folders: kind, number, language. Then where each one lies, and all of them.
    let kinds = [3u32, 14, 16];
    let mut out: Vec<u8> = Vec::new();
    let folder = |out: &mut Vec<u8>, n: usize| { out.extend([0u8; 12]); out.extend(0u16.to_le_bytes()); out.extend((n as u16).to_le_bytes()) };
    let of = |k: u32| all.iter().filter(move |a| a.0 == k).count();
    let (first, second) = (16 + 8 * kinds.len(), kinds.iter().map(|k| 16 + 8 * of(*k)).sum::<usize>());
    let (third, about) = (first + second, first + second + 24 * all.len());
    let mut content = about + 16 * all.len();
    folder(&mut out, kinds.len());
    let mut at = first;
    for k in kinds { out.extend(k.to_le_bytes()); out.extend((at as u32 | 1 << 31).to_le_bytes()); at += 16 + 8 * of(k) }
    let mut n = 0;
    for k in kinds {
        folder(&mut out, of(k));
        for a in all.iter().filter(|a| a.0 == k) { out.extend(a.1.to_le_bytes()); out.extend(((third + 24 * n) as u32 | 1 << 31).to_le_bytes()); n += 1 }
    }
    for i in 0..all.len() { folder(&mut out, 1); out.extend(1033u32.to_le_bytes()); out.extend(((about + 16 * i) as u32).to_le_bytes()) }
    let mut moves = Vec::new();
    for a in &all {
        moves.push(out.len() as u32);
        out.extend((content as u32).to_le_bytes()); out.extend((a.2.len() as u32).to_le_bytes()); out.extend([0u8; 8]);
        content += a.2.len().next_multiple_of(8);
    }
    for a in &all { out.extend(&a.2); out.resize(out.len().next_multiple_of(8), 0) }

    // The object: one section, its places that move with the program, and one name.
    let mut o: Vec<u8> = Vec::new();
    let signs = 60 + out.len() + 10 * moves.len();
    o.extend(0x8664u16.to_le_bytes()); o.extend(1u16.to_le_bytes()); o.extend(0u32.to_le_bytes()); o.extend((signs as u32).to_le_bytes()); o.extend(1u32.to_le_bytes()); o.extend([0u8; 4]);
    o.extend(b".rsrc\0\0\0"); o.extend([0u8; 8]); o.extend((out.len() as u32).to_le_bytes()); o.extend(60u32.to_le_bytes()); o.extend((60 + out.len() as u32).to_le_bytes()); o.extend([0u8; 4]);
    o.extend((moves.len() as u16).to_le_bytes()); o.extend(0u16.to_le_bytes()); o.extend(0x4030_0040u32.to_le_bytes());
    o.extend(&out);
    for m in moves { o.extend(m.to_le_bytes()); o.extend(0u32.to_le_bytes()); o.extend(3u16.to_le_bytes()) }
    o.extend(b".rsrc\0\0\0"); o.extend(0u32.to_le_bytes()); o.extend(1u16.to_le_bytes()); o.extend(0u16.to_le_bytes()); o.extend([3, 0]);
    o.extend(4u32.to_le_bytes());
    o
}

/// What the properties of the file and the task manager show.
fn version() -> Vec<u8> {
    let number = env::var("CARGO_PKG_VERSION").unwrap();
    let parts: Vec<u16> = number.split('.').map(|n| n.parse().unwrap_or(0)).collect();
    fn block(name: &str, value: &[u8], long: u16, text: bool, inside: &[Vec<u8>]) -> Vec<u8> {
        let mut b = vec![0, 0];
        b.extend(long.to_le_bytes()); b.extend((text as u16).to_le_bytes());
        for c in name.encode_utf16().chain([0]) { b.extend(c.to_le_bytes()) }
        b.resize(b.len().next_multiple_of(4), 0);
        b.extend(value);
        for i in inside { b.resize(b.len().next_multiple_of(4), 0); b.extend(i) }
        let n = b.len() as u16;
        b[..2].copy_from_slice(&n.to_le_bytes());
        b
    }
    let mut fixed: Vec<u8> = Vec::new();
    let (high, low) = ((parts[0] as u32) << 16 | parts[1] as u32, (parts[2] as u32) << 16);
    for n in [0xFEEF_04BDu32, 0x10000, high, low, high, low, 0x3F, 0, 0x40004, 1, 0, 0, 0] { fixed.extend(n.to_le_bytes()) }
    let says = |name: &str, text: &str| { let t: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect(); block(name, &t, t.len() as u16 / 2, true, &[]) };
    let strings = block("040904B0", &[], 0, true, &[says("CompanyName", "sharknado55"), says("FileDescription", "Yugen"), says("FileVersion", &number), says("InternalName", "yugen"), says("LegalCopyright", "GPL-3.0"), says("OriginalFilename", "yugen.exe"), says("ProductName", "Yugen"), says("ProductVersion", &number)]);
    block("VS_VERSION_INFO", &fixed, 52, false, &[block("StringFileInfo", &[], 0, true, &[strings]), block("VarFileInfo", &[], 0, true, &[block("Translation", &[9, 4, 0xB0, 4], 4, false, &[])])])
}

fn main() {
    println!("cargo:rerun-if-changed=assets/yugen.ico");
    println!("cargo:rerun-if-changed=src/pane.hlsl");
    println!("cargo:rerun-if-changed=src/live.hlsl");
    println!("cargo:rerun-if-changed=src/afterglow.hlsl");
    println!("cargo:rerun-if-changed=src/ink.hlsl");
    println!("cargo:rerun-if-changed=build.rs");
    let ink = fs::read("src/ink.hlsl").unwrap();
    let (glass, live, glow) = (fs::read("src/pane.hlsl").unwrap(), fs::read("src/live.hlsl").unwrap(), fs::read_to_string("src/afterglow.hlsl").unwrap());
    // Each scene of Afterglow is a shader of its own.
    let scenes: Vec<(Vec<u8>, String)> = (0..12).map(|i| (format!("#define SCENE {i}\n{glow}").into_bytes(), format!("glow{i}.cso"))).collect();
    let out = env::var("OUT_DIR").unwrap();
    let about_file = Path::new(&out).join("about.o");
    fs::write(&about_file, about(&fs::read("assets/yugen.ico").unwrap())).unwrap();
    println!("cargo:rustc-link-arg-bins={}", about_file.display());
    unsafe {
        let library = LoadLibraryA(b"d3dcompiler_47.dll\0".as_ptr());
        let found = GetProcAddress(library, b"D3DCompile\0".as_ptr());
        assert!(!found.is_null(), "Windows has no shader compiler");
        let compile: Compile = std::mem::transmute(found);
        let (corner, pixel) = (&b"vs_4_0\0"[..], &b"ps_4_0\0"[..]);
        let mut all = vec![
            (&glass, &b"corners\0"[..], corner, "corners.cso"), (&glass, &b"pane\0"[..], pixel, "pane.cso"), (&glass, &b"words\0"[..], pixel, "words.cso"),
            (&live, &b"whole\0"[..], corner, "whole.cso"), (&live, &b"lay\0"[..], pixel, "lay.cso"), (&live, &b"lay_row\0"[..], pixel, "lay_row.cso"), (&live, &b"small\0"[..], pixel, "small.cso"), (&live, &b"soft\0"[..], pixel, "soft.cso"), (&live, &b"stir\0"[..], pixel, "stir.cso"),
        ];
        all.push((&ink, &b"main\0"[..], pixel, "ink.cso"));
        all.extend(scenes.iter().map(|(code, file)| (code, &b"main\0"[..], pixel, file.as_str())));
        for (code, entry, target, file) in all {
            let (mut made, mut errors) = (ptr::null_mut(), ptr::null_mut());
            // 1 << 15 asks for the best optimisation.
            let result = compile(code.as_ptr(), code.len(), b"glass\0".as_ptr(), ptr::null(), ptr::null(), entry.as_ptr(), target.as_ptr(), 1 << 15, 0, &mut made, &mut errors);
            assert!(result >= 0, "{}", String::from_utf8_lossy(&bytes(errors)));
            fs::write(Path::new(&out).join(file), bytes(made)).unwrap();
        }
    }
}
