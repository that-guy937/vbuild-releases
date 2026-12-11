//! Built-in palettes.

use crate::model::{Dict, Project};
use crate::teardown::{self, Material};

/// 256 RGBA colours. Entry 0 is "empty" and never drawn.
pub type Palette = [[u8; 4]; 256];

/// The palette MagicaVoxel uses for files without an `RGBA` chunk.
pub fn magicavoxel_default() -> Palette {
    let mut palette = [[0u8; 4]; 256];
    let mut i = 1;
    // A 6x6x6 colour cube without black, brightest first, blue changing fastest.
    let steps = [0xff, 0xcc, 0x99, 0x66, 0x33, 0x00];
    for r in steps {
        for g in steps {
            for b in steps {
                if (r, g, b) != (0, 0, 0) {
                    palette[i] = [r, g, b, 255];
                    i += 1;
                }
            }
        }
    }
    let ramp = [0xee, 0xdd, 0xbb, 0xaa, 0x88, 0x77, 0x55, 0x44, 0x22, 0x11];
    for channels in [[1, 0, 0], [0, 1, 0], [0, 0, 1], [1, 1, 1]] {
        for v in ramp {
            palette[i] = [channels[0] * v, channels[1] * v, channels[2] * v, 255];
            i += 1;
        }
    }
    palette
}

/// Teardown's colours: one pixel for each palette index, starting at index 1.
const TEARDOWN_PNG: &[u8] = include_bytes!("../teardown_palette.png");

fn teardown_colours() -> Palette {
    // The image is built into the program, so a failure here is a build mistake.
    let mut reader = png::Decoder::new(std::io::Cursor::new(TEARDOWN_PNG))
        .read_info()
        .expect("teardown_palette.png is a PNG");
    let mut pixels = [0u8; 256 * 4];
    let frame = reader
        .next_frame(&mut pixels)
        .expect("teardown_palette.png is 256 x 1");
    assert!(
        (frame.width, frame.height) == (256, 1) && frame.color_type == png::ColorType::Rgba,
        "teardown_palette.png must be a 256 x 1 RGBA image"
    );
    let mut palette = [[0u8; 4]; 256];
    for (entry, pixel) in palette.iter_mut().skip(1).zip(pixels.as_chunks::<4>().0) {
        *entry = [pixel[0], pixel[1], pixel[2], 255];
    }
    palette
}

/// Replaces the palette with Teardown's, whose rows follow its material layout.
///
/// Voxel indices are left alone, so existing voxels take the material of their index.
pub fn apply_teardown(project: &mut Project) {
    project.palette = teardown_colours();
    project.materials.clear();
    for index in Material::Glass.indices() {
        project.materials.insert(index as i32, glass_material());
    }
    // Row labels shown beside the palette in MagicaVoxel, top row first.
    let mut note = Vec::new();
    note.extend_from_slice(&32i32.to_le_bytes());
    for row in 0..32 {
        let first = (31 - row) * 8 + 1;
        let name = teardown::material_of(first.min(255) as u8).label();
        note.extend_from_slice(&(name.len() as i32).to_le_bytes());
        note.extend_from_slice(name.as_bytes());
    }
    // `IMAP` describes the old palette's display order, so it goes too.
    project.extra_chunks.retain(|(id, _)| id != b"NOTE" && id != b"IMAP");
    project.extra_chunks.push((*b"NOTE", note));
}

pub fn glass_material() -> Dict {
    [("_type", "_glass"), ("_weight", "0.5"), ("_rough", "0.1"), ("_ior", "0.3"), ("_trans", "0.5")]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

pub fn emissive_material() -> Dict {
    // Teardown needs a power ("_flux") of at least 2 for a visible glow.
    [("_type", "_emit"), ("_weight", "0.5"), ("_emit", "0.5"), ("_flux", "2")]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

pub fn metal_material() -> Dict {
    [("_type", "_metal"), ("_weight", "0.2"), ("_rough", "0.3"), ("_metal", "0.2")]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn teardown_palette_is_read_from_the_image() {
        let p = teardown_colours();
        assert_eq!(p[1], [0x80, 0x80, 0x80, 255]);
        assert_eq!(p[57], [0x80, 0x5C, 0x40, 255]);
        assert_eq!(p[255], [255, 0, 0, 255]);
    }

    #[test]
    fn default_palette_matches_magicavoxel() {
        let p = magicavoxel_default();
        assert_eq!(p[1], [255, 255, 255, 255]);
        assert_eq!(p[2], [255, 255, 204, 255]);
        assert_eq!(p[7], [255, 204, 255, 255]);
        assert_eq!(p[215], [0, 0, 0x33, 255]);
        assert_eq!(p[216], [0xee, 0, 0, 255]);
        assert_eq!(p[255], [0x11, 0x11, 0x11, 255]);
    }
}
