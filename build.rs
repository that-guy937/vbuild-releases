//! Puts VBuild's icons into the executable, so that the taskbar, the Start menu
//! and `.vox` files in Explorer show them. The pictures are drawn by the same code
//! the program uses, and written as a Windows resource file for the linker.

#[path = "src/app/appicon.rs"]
mod appicon;

use std::path::PathBuf;

/// Resource numbers of the two icons. Explorer shows the lowest as the program's.
const APP: u16 = 1;
const VOX_FILE: u16 = 2;

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/app/appicon.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os != "windows") {
        return;
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let path = out.join("vbuild.res");

    // A resource file starts with an empty entry.
    let mut res = Vec::new();
    resource(&mut res, 0, 0, &[]);
    let mut next = 1u16;
    for (group, draw) in [(APP, appicon::app_icon as fn(u32) -> Vec<u8>), (VOX_FILE, appicon::file_icon)] {
        // GRPICONDIR: the list of sizes, naming the image of each.
        let mut directory = Vec::new();
        for value in [0u16, 1, appicon::SIZES.len() as u16] {
            directory.extend(value.to_le_bytes());
        }
        for size in appicon::SIZES {
            let image = image(size, &draw(size));
            let side = if size >= 256 { 0 } else { size as u8 };
            directory.extend([side, side, 0, 0]);
            directory.extend(1u16.to_le_bytes());
            directory.extend(32u16.to_le_bytes());
            directory.extend((image.len() as u32).to_le_bytes());
            directory.extend(next.to_le_bytes());
            resource(&mut res, RT_ICON, next, &image);
            next += 1;
        }
        resource(&mut res, RT_GROUP_ICON, group, &directory);
    }
    std::fs::write(&path, res).expect("could not write the icon resources");
    println!("cargo:rustc-link-arg-bins={}", path.display());
}

/// Appends one entry of a `.res` file. Type and name are numbers.
fn resource(res: &mut Vec<u8>, kind: u16, name: u16, data: &[u8]) {
    res.extend((data.len() as u32).to_le_bytes());
    res.extend(32u32.to_le_bytes()); // Header size.
    for id in [kind, name] {
        res.extend(0xFFFFu16.to_le_bytes());
        res.extend(id.to_le_bytes());
    }
    let (flags, language): (u16, u16) = if kind == 0 { (0, 0) } else { (0x1030, 0x0409) };
    res.extend(0u32.to_le_bytes()); // Data version.
    res.extend(flags.to_le_bytes());
    res.extend(language.to_le_bytes());
    res.extend([0; 8]); // Version and characteristics.
    res.extend_from_slice(data);
    while !res.len().is_multiple_of(4) {
        res.push(0);
    }
}

/// One size of an icon: PNG for the largest, and the older bitmap form for the rest.
fn image(size: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    if size >= 256 {
        let mut encoder = png::Encoder::new(&mut out, size, size);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("PNG header");
        writer.write_image_data(rgba).expect("PNG data");
        writer.finish().expect("PNG end");
        return out;
    }
    // BITMAPINFOHEADER; the height counts the mask as well as the picture.
    for value in [40, size, size * 2] {
        out.extend(value.to_le_bytes());
    }
    out.extend(1u16.to_le_bytes());
    out.extend(32u16.to_le_bytes());
    out.extend([0; 24]);
    // Rows run from the bottom up, in blue, green, red, alpha order.
    for row in rgba.chunks(size as usize * 4).rev() {
        for p in row.chunks(4) {
            out.extend([p[2], p[1], p[0], p[3]]);
        }
    }
    // The mask of see-through pixels, each row padded to 32 bits.
    for row in rgba.chunks(size as usize * 4).rev() {
        let mut bits = vec![0u8; size.div_ceil(32) as usize * 4];
        for (x, p) in row.chunks(4).enumerate() {
            if p[3] == 0 {
                bits[x / 8] |= 0x80 >> (x % 8);
            }
        }
        out.extend(bits);
    }
    out
}
