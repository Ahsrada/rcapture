use std::{env, fs, path::PathBuf};

// Numeric Win32 resources have a fixed 32-byte header and DWORD-aligned data.
fn resource(out: &mut Vec<u8>, kind: u32, id: u32, data: &[u8]) {
    let header = [
        data.len() as u32,
        32,
        kind << 16 | 0xffff,
        id << 16 | 0xffff,
        0,
        0,
        0,
        0,
    ];
    for word in header {
        out.extend(word.to_le_bytes());
    }
    out.extend_from_slice(data);
    out.resize(out.len().next_multiple_of(4), 0);
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

// VERSIONINFO counts text values in UTF-16 units and binary values in bytes.
fn block(key: &str, text: bool, value: &[u8], children: &[u8]) -> Vec<u8> {
    let size = if text { value.len() / 2 } else { value.len() };
    let mut data = Vec::new();
    for word in [0, size as u16, u16::from(text)] {
        data.extend(word.to_le_bytes());
    }
    data.extend(wide(key));
    data.resize(data.len().next_multiple_of(4), 0);
    data.extend(value);
    if !children.is_empty() {
        data.resize(data.len().next_multiple_of(4), 0);
        data.extend(children);
    }
    let length = data.len() as u16;
    data[..2].copy_from_slice(&length.to_le_bytes());
    data.resize(data.len().next_multiple_of(4), 0);
    data
}

fn version_info() -> Vec<u8> {
    let major = env!("CARGO_PKG_VERSION_MAJOR").parse::<u16>().unwrap();
    let minor = env!("CARGO_PKG_VERSION_MINOR").parse::<u16>().unwrap();
    let patch = env!("CARGO_PKG_VERSION_PATCH").parse::<u16>().unwrap();
    let high = (u32::from(major) << 16) | u32::from(minor);
    let low = u32::from(patch) << 16;
    let fixed: Vec<_> = [
        0xfeef04bd, 0x10000, // VS_FIXEDFILEINFO signature and structure version
        high, low, // file version
        high, low, // product version
        0x3f, 0, 0x40004, 1, 0, 0, 0, // flags, Windows NT, application, subtype, date
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    let mut strings = Vec::new();
    for (name, value) in [
        ("CompanyName", env!("CARGO_PKG_AUTHORS")),
        ("FileDescription", env!("CARGO_PKG_DESCRIPTION")),
        ("FileVersion", env!("CARGO_PKG_VERSION")),
        ("InternalName", "RCapture"),
        ("LegalCopyright", "Copyright (c) 2026 Ahsrada"),
        ("OriginalFilename", "RCapture.exe"),
        ("ProductName", "RCapture"),
        ("ProductVersion", env!("CARGO_PKG_VERSION")),
    ] {
        strings.extend(block(name, true, &wide(value), &[]));
    }
    // US English, Unicode. The string table key and translation must agree.
    let table = block("040904B0", true, &[], &strings);
    let translation = block("Translation", false, &[0x09, 0x04, 0xb0, 0x04], &[]);
    let mut children = block("StringFileInfo", true, &[], &table);
    children.extend(block("VarFileInfo", true, &[], &translation));
    block("VS_VERSION_INFO", false, &fixed, &children)
}

fn main() {
    println!("cargo:rerun-if-changed=assets/RCapture.ico");
    println!("cargo:rerun-if-changed=LICENSE");
    let ico = include_bytes!("assets/RCapture.ico");
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    let mut res = Vec::new();
    resource(&mut res, 0, 0, &[]); // .res signature
    let mut group = ico[..6].to_vec();
    let (entries, _) = ico[6..6 + 16 * usize::from(count)].as_chunks::<16>();
    for (i, entry) in entries.iter().enumerate() {
        let id = i as u16 + 1;
        let size = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
        resource(&mut res, 3, u32::from(id), &ico[offset..offset + size]); // RT_ICON
        // In RT_GROUP_ICON each image ID replaces the ICO file offset.
        group.extend_from_slice(&entry[..12]);
        group.extend(id.to_le_bytes());
    }
    resource(&mut res, 14, 101, &group);
    resource(&mut res, 16, 1, &version_info()); // RT_VERSION
    let notices = concat!(
        include_str!("LICENSE"),
        "\nThe same MIT terms apply to windows-rs. Copyright (c) Microsoft Corporation.\n"
    );
    resource(&mut res, 10, 1, notices.as_bytes()); // RT_RCDATA
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("RCapture.res");
    fs::write(&path, res).unwrap();
    println!("cargo:rustc-link-arg={}", path.display());
}
