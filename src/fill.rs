//! The Fill tool: recolouring voxels with one colour, a pseudorandom mix or noise.
//!
//! Both mixes depend only on the voxel position and the seed, so filling the same
//! place twice gives the same result and neighbouring fills join up.

use std::sync::Arc;

use glam::{IVec3, Vec3};

use crate::model::Grid;
use crate::ops;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pattern {
    /// Every voxel gets the first colour.
    Solid,
    /// Each voxel gets a pseudorandom colour of the mix.
    Random,
    /// Smooth patches, running through the mix from first colour to last.
    Noise,
}

/// Which voxels a fill replaces, starting from the clicked one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    /// The connected area with the colour of the clicked voxel.
    SameColor,
    /// Every voxel connected to the clicked one, whatever its colour.
    Connected,
    /// Every voxel of the object.
    Object,
}

pub struct Fill<'a> {
    pub pattern: Pattern,
    pub scope: Scope,
    /// Palette indices to fill with.
    pub colors: &'a [u8],
    pub seed: u32,
    /// Size of the noise patches in voxels.
    pub scale: f32,
    /// Number of noise layers; more gives rougher edges.
    pub detail: u32,
    pub mirror: [bool; 3],
}

const NEIGHBOURS: [IVec3; 6] = [
    IVec3::X,
    IVec3::NEG_X,
    IVec3::Y,
    IVec3::NEG_Y,
    IVec3::Z,
    IVec3::NEG_Z,
];

/// Replaces voxels as described by `fill`, starting at the voxel `start`.
/// Returns true if anything changed.
pub fn fill(grid: &mut Arc<Grid>, start: IVec3, fill: &Fill) -> bool {
    if grid.get(start) == 0 || fill.colors.is_empty() || fill.colors.contains(&0) {
        return false;
    }
    let size = grid.size();
    let thresholds = match fill.pattern {
        Pattern::Noise => noise_thresholds(fill.colors.len(), fill.seed, fill.detail),
        _ => Vec::new(),
    };
    let changes: Vec<(IVec3, u8)> = targets(grid, start, fill)
        .into_iter()
        .filter_map(|p| {
            // Mirrored halves of the object get the same pattern.
            let mut q = p;
            for axis in 0..3 {
                if fill.mirror[axis] {
                    q[axis] = q[axis].min(size[axis] - 1 - q[axis]);
                }
            }
            let color = match fill.pattern {
                Pattern::Solid => fill.colors[0],
                Pattern::Random => {
                    fill.colors[hash(q, fill.seed) as usize % fill.colors.len()]
                }
                Pattern::Noise => {
                    let at = (q.as_vec3() + 0.5) / fill.scale.max(1.0);
                    let value = fractal(at, fill.seed, fill.detail);
                    fill.colors[thresholds.partition_point(|t| *t <= value)]
                }
            };
            (grid.get(p) != color).then_some((p, color))
        })
        .collect();
    // Only copy a shared grid when there really is something to write.
    if changes.is_empty() {
        return false;
    }
    let grid = Arc::make_mut(grid);
    for (p, color) in changes {
        grid.set(p, color);
    }
    true
}

/// The voxels with the colour of the one at `start`: those joined to it through
/// that colour, or every one in the grid.
pub fn same_colour(grid: &Grid, start: IVec3, connected: bool) -> Vec<IVec3> {
    let colour = grid.get(start);
    if colour == 0 {
        return Vec::new();
    }
    if !connected {
        return grid.voxels().filter(|(_, v)| *v == colour).map(|(p, _)| p).collect();
    }
    let area = Fill {
        pattern: Pattern::Solid,
        scope: Scope::SameColor,
        colors: &[],
        seed: 0,
        scale: 1.0,
        detail: 1,
        mirror: [false; 3],
    };
    targets(grid, start, &area)
}

/// The voxels in the fill's scope.
fn targets(grid: &Grid, start: IVec3, fill: &Fill) -> Vec<IVec3> {
    if fill.scope == Scope::Object {
        return grid.voxels().map(|(p, _)| p).collect();
    }
    let size = grid.size();
    let from = grid.get(start);
    let wanted = |p: IVec3| {
        grid.contains(p)
            && match fill.scope {
                Scope::SameColor => grid.get(p) == from,
                _ => grid.get(p) != 0,
            }
    };
    let index = |p: IVec3| (p.x + size.x * (p.y + size.y * p.z)) as usize;
    let mut seen = vec![false; (size.x * size.y * size.z) as usize];
    let mut stack = Vec::new();
    for p in ops::mirrored(start, size, fill.mirror) {
        if wanted(p) && !seen[index(p)] {
            seen[index(p)] = true;
            stack.push(p);
        }
    }
    let mut out = Vec::new();
    while let Some(p) = stack.pop() {
        out.push(p);
        for n in NEIGHBOURS {
            let q = p + n;
            if wanted(q) && !seen[index(q)] {
                seen[index(q)] = true;
                stack.push(q);
            }
        }
    }
    out
}

fn hash(p: IVec3, seed: u32) -> u32 {
    let mut h = seed ^ 0x9E37_79B9;
    for v in p.to_array() {
        h = (h ^ v as u32).wrapping_mul(0x85EB_CA6B);
        h ^= h >> 13;
        h = h.wrapping_mul(0xC2B2_AE35);
        h ^= h >> 16;
    }
    h
}

/// A new seed that looks unrelated to the old one.
pub fn next_seed(seed: u32) -> u32 {
    hash(IVec3::ZERO, seed) % 100_000
}

/// Gradient noise (Perlin) at `p`, roughly in -1..1.
fn perlin(p: Vec3, seed: u32) -> f32 {
    let cell = p.floor();
    let f = p - cell;
    let cell = cell.as_ivec3();
    let corner = |x: i32, y: i32, z: i32| {
        let h = hash(cell + IVec3::new(x, y, z), seed);
        let d = f - Vec3::new(x as f32, y as f32, z as f32);
        // One of the twelve directions towards the edges of a cube.
        let (u, v) = match h % 12 / 4 {
            0 => (d.x, d.y),
            1 => (d.x, d.z),
            _ => (d.y, d.z),
        };
        (if h & 16 == 0 { u } else { -u }) + (if h & 32 == 0 { v } else { -v })
    };
    let s = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let face = |z: i32| {
        lerp(
            lerp(corner(0, 0, z), corner(1, 0, z), s.x),
            lerp(corner(0, 1, z), corner(1, 1, z), s.x),
            s.y,
        )
    };
    lerp(face(0), face(1), s.z)
}

/// Layers of noise, each twice as fine and half as strong as the one before.
fn fractal(p: Vec3, seed: u32, detail: u32) -> f32 {
    let (mut sum, mut total, mut strength, mut frequency) = (0.0, 0.0, 1.0, 1.0);
    for layer in 0..detail.clamp(1, 5) {
        sum += perlin(p * frequency, seed.wrapping_add(layer)) * strength;
        total += strength;
        strength *= 0.5;
        frequency *= 2.0;
    }
    sum / total
}

/// Values that split the noise into `count` equally common bands, so every colour
/// of the mix gets about the same share.
fn noise_thresholds(count: usize, seed: u32, detail: u32) -> Vec<f32> {
    const SAMPLES: usize = 4096;
    let mut samples: Vec<f32> = (0..SAMPLES as i32)
        .map(|i| {
            let coordinate = |axis| (hash(IVec3::new(i, axis, 0), seed) % 100_000) as f32 / 1000.0;
            fractal(Vec3::new(coordinate(0), coordinate(1), coordinate(2)), seed, detail)
        })
        .collect();
    samples.sort_unstable_by(f32::total_cmp);
    (1..count).map(|k| samples[k * SAMPLES / count]).collect()
}
