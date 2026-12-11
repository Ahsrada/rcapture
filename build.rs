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

fn main() {
    println!("cargo:rerun-if-changed=assets/RCapture.ico");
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
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("RCapture.res");
    fs::write(&path, res).unwrap();
    println!("cargo:rustc-link-arg={}", path.display());
}
