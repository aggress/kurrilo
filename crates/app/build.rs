//! Gives kurrilo.exe its version for Windows' file Properties, Details, and its icon: a VERSIONINFO resource and the
//! pictures of `assets/kurrilo.ico` written as a compiled `.res` file, which lld-link takes as an input, so the build
//! needs no resource compiler.

use std::env::var;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../assets/kurrilo.ico");
    if var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let version = var("CARGO_PKG_VERSION").unwrap();
    let part = |name: &str| var(name).unwrap().parse::<u32>().unwrap();
    let (major, minor, patch) = (
        part("CARGO_PKG_VERSION_MAJOR"),
        part("CARGO_PKG_VERSION_MINOR"),
        part("CARGO_PKG_VERSION_PATCH"),
    );

    let mut fixed = Vec::new();
    for dword in [
        0xFEEF04BD,          // the signature
        0x0001_0000,         // the structure's version
        major << 16 | minor, // the file's version
        patch << 16,
        major << 16 | minor, // the product's version
        patch << 16,
        0x3F,        // which flags are meaningful
        0,           // none set: a release build
        0x0004_0004, // VOS_NT_WINDOWS32
        1,           // VFT_APP
        0,
        0,
        0,
    ] {
        fixed.extend(u32::to_le_bytes(dword));
    }
    let strings = |desc: &str, orig: &str| {
        let items: Vec<Vec<u8>> = [
            ("FileDescription", desc),
            ("FileVersion", version.as_str()),
            ("ProductName", "kurrilo"),
            ("ProductVersion", version.as_str()),
            ("OriginalFilename", orig),
            ("LegalCopyright", "MIT OR Apache-2.0"),
        ]
        .iter()
        .map(|(key, value)| block(key, &wide(value), value.encode_utf16().count() as u16 + 1, 1, &[]))
        .collect();
        let table = block("040904b0", &[], 0, 1, &items);
        let text = block("StringFileInfo", &[], 0, 1, &[table]);
        // US English, Unicode: the language the strings above are in.
        let translation = block("Translation", &0x04B0_0409u32.to_le_bytes(), 4, 0, &[]);
        let languages = block("VarFileInfo", &[], 0, 1, &[translation]);
        block("VS_VERSION_INFO", &fixed, fixed.len() as u16, 0, &[text, languages])
    };
    let info = strings("kurrilo", "kurrilo.exe");
    let ctl_info = strings("kurrilo control client", "kurrilo-ctl.exe");

    // The icon file's pictures become RT_ICON resources 1 to n, and its directory RT_GROUP_ICON 1, the same entries
    // with each picture's offset replaced by its resource ID.
    let ico = std::fs::read("../../assets/kurrilo.ico").unwrap();
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    let mut group = ico[..6].to_vec();
    let mut resources = vec![(Vec::new(), 0, 0, 0, 0)];
    for id in 1..=count {
        let entry = &ico[6 + 16 * usize::from(id - 1)..][..16];
        let field = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap()) as usize;
        let (length, offset) = (field(8), field(12));
        resources.push((ico[offset..offset + length].to_vec(), 3, id, 0x1010, 0x0409));
        group.extend(&entry[..12]);
        group.extend(id.to_le_bytes());
    }
    resources.push((group, 14, 1, 0x1030, 0x0409));
    resources.push((info, 16, 1, 0x30, 0x0409));

    let out_dir = std::path::PathBuf::from(var("OUT_DIR").unwrap());
    let write_res = |name: &str, items: &[(Vec<u8>, u16, u16, u16, u16)]| {
        let mut res = Vec::new();
        for (data, kind, id, flags, language) in items {
            res.extend((data.len() as u32).to_le_bytes());
            res.extend(32u32.to_le_bytes());
            for word in [0xFFFF, *kind, 0xFFFF, *id] {
                res.extend(u16::to_le_bytes(word));
            }
            res.extend(0u32.to_le_bytes());
            res.extend([*flags, *language].map(u16::to_le_bytes).concat());
            res.extend([0u8; 8]);
            res.extend(data);
            res.resize(res.len().next_multiple_of(4), 0);
        }
        let path = out_dir.join(name);
        std::fs::write(&path, res).unwrap();
        path
    };
    let path = write_res("kurrilo.res", &resources);
    println!("cargo:rustc-link-arg-bin=kurrilo={}", path.display());
    let ctl_resources = vec![(Vec::new(), 0, 0, 0, 0), (ctl_info, 16, 1, 0x30, 0x0409)];
    let ctl_path = write_res("kurrilo-ctl.res", &ctl_resources);
    println!("cargo:rustc-link-arg-bin=kurrilo-ctl={}", ctl_path.display());
}

/// UTF-16, ending in a nul.
fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// One of VERSIONINFO's nested blocks: its length, its value's length, its type (1 for text), its key, its value, then
/// its children, each starting on a 4-byte boundary.
fn block(key: &str, value: &[u8], value_length: u16, kind: u16, children: &[Vec<u8>]) -> Vec<u8> {
    let pad = |out: &mut Vec<u8>| out.resize(out.len().next_multiple_of(4), 0);
    let mut out = [0, value_length, kind].map(u16::to_le_bytes).concat();
    out.extend(wide(key));
    pad(&mut out);
    out.extend(value);
    for child in children {
        pad(&mut out);
        out.extend(child);
    }
    let length = (out.len() as u16).to_le_bytes();
    out[..2].copy_from_slice(&length);
    out
}
