//! VBuild's own icons, drawn here so the program needs no image files. The build
//! script includes this file too, to put the same pictures into the executable.

/// Sizes stored in an icon file or an executable.
#[allow(dead_code)] // Used by the build script.
pub const SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];

type Rgb = [u8; 3];
type Point = (f32, f32);

/// `p` in the coordinates of the parallelogram at `origin` with sides to `a` and `b`,
/// if it is inside.
fn within(p: Point, origin: Point, a: Point, b: Point) -> Option<Point> {
    let (ax, ay) = (a.0 - origin.0, a.1 - origin.1);
    let (bx, by) = (b.0 - origin.0, b.1 - origin.1);
    let (px, py) = (p.0 - origin.0, p.1 - origin.1);
    let area = ax * by - ay * bx;
    let u = (px * by - py * bx) / area;
    let v = (ax * py - ay * px) / area;
    ((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)).then_some((u, v))
}

/// An isometric block of 2 x 2 x 2 voxels, the nearest upper one picked out.
/// `radius` is half its height; `seams` draws the gaps between voxels.
fn cube(p: Point, centre: Point, radius: f32, seams: bool) -> Option<Rgb> {
    let at = |x: f32, y: f32| (centre.0 + x * radius * 0.87, centre.1 + y * radius);
    let middle = at(0.0, 0.0);
    let top = at(0.0, -1.0);
    let (upper_left, upper_right) = (at(-1.0, -0.5), at(1.0, -0.5));
    let lower_left = at(-1.0, 0.5);
    let bottom = at(0.0, 1.0);

    // Each face with its plain and highlighted colour, and which quarter is lit.
    let faces = [
        (top, upper_right, upper_left, [120, 195, 255], [255, 200, 90], (true, true)),
        (upper_left, middle, lower_left, [60, 135, 220], [240, 155, 50], (true, false)),
        (middle, upper_right, bottom, [35, 90, 165], [195, 112, 35], (false, false)),
    ];
    for (origin, a, b, plain, lit, (far_u, far_v)) in faces {
        let Some((u, v)) = within(p, origin, a, b) else { continue };
        let color = if (u > 0.5) == far_u && (v > 0.5) == far_v { lit } else { plain };
        let seam = seams && ((u - 0.5).abs() < 0.025 || (v - 0.5).abs() < 0.025);
        return Some(if seam { color.map(|c: u8| (c as f32 * 0.55) as u8) } else { color });
    }
    None
}

/// Letters of "VOX" on a 17 x 5 raster.
const VOX: [&str; 5] = [
    "#...#..###..#...#",
    "#...#.#...#..#.#.",
    "#...#.#...#...#..",
    ".#.#..#...#..#.#.",
    "..#....###..#...#",
];

fn app_sample(p: Point, size: u32) -> Option<Rgb> {
    cube(p, (0.5, 0.5), 0.48, size >= 32)
}

/// A sheet of paper with a folded corner, the cube on it and, where there is
/// room, the file type.
fn file_sample(p: Point, size: u32) -> Option<Rgb> {
    let (x, y) = p;
    let (left, right, top, bottom, fold) = (0.13, 0.87, 0.02, 0.98, 0.24);
    if x < left || x > right || y < top || y > bottom {
        return None;
    }
    // Distance past the cut corner.
    let cut = (x - (right - fold)) - (y - top);
    if cut > 0.0 {
        return None;
    }
    let edge = (1.0 / size as f32).max(0.014);
    let flap = x > right - fold && y < top + fold;
    let border = x < left + edge || x > right - edge || y < top + edge || y > bottom - edge;
    if border || cut > -edge || (flap && (x < right - fold + edge || y > top + fold - edge)) {
        return Some([105, 115, 130]);
    }
    if flap {
        return Some([200, 208, 220]);
    }
    let labelled = size >= 32;
    let (centre, radius) = if labelled { ((0.5, 0.43), 0.26) } else { ((0.5, 0.6), 0.33) };
    if let Some(color) = cube(p, centre, radius, size >= 64) {
        return Some(color);
    }
    if labelled && (0.73..0.93).contains(&y) {
        let (u, v) = ((x - 0.215) / 0.57, (y - 0.765) / 0.13);
        if (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) {
            let row = VOX[(v * 5.0) as usize].as_bytes();
            if row[(u * 17.0) as usize] == b'#' {
                return Some([255, 255, 255]);
            }
        }
        return Some([35, 90, 165]);
    }
    Some([246, 248, 251])
}

/// Renders `sample` over the unit square, smoothing edges, as RGBA rows from the top.
fn render(size: u32, sample: fn(Point, u32) -> Option<Rgb>) -> Vec<u8> {
    const N: u32 = 4;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let mut sum = [0u32; 3];
            let mut hits = 0;
            for sy in 0..N {
                for sx in 0..N {
                    let at = |pixel: u32, part: u32| {
                        (pixel as f32 + (part as f32 + 0.5) / N as f32) / size as f32
                    };
                    if let Some(c) = sample((at(px, sx), at(py, sy)), size) {
                        hits += 1;
                        for i in 0..3 {
                            sum[i] += u32::from(c[i]);
                        }
                    }
                }
            }
            let color = sum.map(|s| (s / hits.max(1)) as u8);
            rgba.extend_from_slice(&color);
            rgba.push((hits * 255 / (N * N)) as u8);
        }
    }
    rgba
}

/// The program's icon.
pub fn app_icon(size: u32) -> Vec<u8> {
    render(size, app_sample)
}

/// The icon of the `.vox` files VBuild opens.
#[allow(dead_code)] // Used by the build script.
pub fn file_icon(size: u32) -> Vec<u8> {
    render(size, file_sample)
}
