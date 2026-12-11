//! Turns one chunk of a voxel grid into triangles with baked ambient occlusion.

use bytemuck::{Pod, Zeroable};
use glam::IVec3;

use crate::model::{CHUNK, Grid};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct Vertex {
    /// Position in grid coordinates.
    pub pos: [u16; 3],
    /// Palette index.
    pub color: u8,
    /// Face number times 4, plus occlusion (0 darkest to 3).
    pub shade: u8,
}

impl Vertex {
    pub fn face(self) -> usize {
        (self.shade / 4) as usize
    }

    pub fn occlusion(self) -> u8 {
        self.shade % 4
    }
}

/// `(normal, u, v)` with `u x v = normal`, so quads wind counter clockwise.
const FACES: [(IVec3, IVec3, IVec3); 6] = [
    (IVec3::X, IVec3::Y, IVec3::Z),
    (IVec3::NEG_X, IVec3::Z, IVec3::Y),
    (IVec3::Y, IVec3::Z, IVec3::X),
    (IVec3::NEG_Y, IVec3::X, IVec3::Z),
    (IVec3::Z, IVec3::X, IVec3::Y),
    (IVec3::NEG_Z, IVec3::Y, IVec3::X),
];

#[derive(Default)]
pub struct ChunkMesh {
    pub opaque: Vec<Vertex>,
    pub glass: Vec<Vertex>,
}

/// Meshes chunk `chunk` (in chunk coordinates). `glass` marks see-through indices.
pub fn build_chunk(grid: &Grid, chunk: IVec3, glass: &[bool; 256]) -> ChunkMesh {
    let mut mesh = ChunkMesh::default();
    let lo = chunk * CHUNK;
    let hi = (lo + IVec3::splat(CHUNK)).min(grid.size());
    let solid = |p: IVec3| {
        let v = grid.get(p);
        v != 0 && !glass[v as usize]
    };
    for z in lo.z..hi.z {
        for y in lo.y..hi.y {
            for x in lo.x..hi.x {
                let p = IVec3::new(x, y, z);
                let index = grid.get(p);
                if index == 0 {
                    continue;
                }
                let see_through = glass[index as usize];
                for (face, (normal, u, v)) in FACES.iter().enumerate() {
                    let front = p + *normal;
                    let neighbour = grid.get(front);
                    // A face shows against empty space, or an opaque face against glass.
                    let visible =
                        neighbour == 0 || (!see_through && glass[neighbour as usize]);
                    if !visible {
                        continue;
                    }
                    let base = p + normal.max(IVec3::ZERO);
                    let corners = [(0, 0), (1, 0), (1, 1), (0, 1)];
                    let quad = corners.map(|(a, b)| {
                        let su = *u * (2 * a - 1);
                        let sv = *v * (2 * b - 1);
                        let side1 = solid(front + su);
                        let side2 = solid(front + sv);
                        let corner = solid(front + su + sv);
                        let ao = if side1 && side2 {
                            0
                        } else {
                            3 - (side1 as u8 + side2 as u8 + corner as u8)
                        };
                        let corner = base + *u * a + *v * b;
                        Vertex {
                            pos: [corner.x as u16, corner.y as u16, corner.z as u16],
                            color: index,
                            shade: face as u8 * 4 + ao,
                        }
                    });
                    // Split along the diagonal that interpolates occlusion smoothly.
                    let ao = quad.map(Vertex::occlusion);
                    let order = if ao[0] + ao[2] >= ao[1] + ao[3] {
                        [0, 1, 2, 0, 2, 3]
                    } else {
                        [1, 2, 3, 1, 3, 0]
                    };
                    let target = if see_through { &mut mesh.glass } else { &mut mesh.opaque };
                    target.extend(order.map(|i| quad[i]));
                }
            }
        }
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn culls_hidden_faces_and_winds_outwards() {
        let mut grid = Grid::new(IVec3::splat(4));
        grid.set(IVec3::new(1, 1, 1), 1);
        let glass = [false; 256];
        let one = build_chunk(&grid, IVec3::ZERO, &glass);
        assert_eq!(one.opaque.len(), 36);
        for tri in one.opaque.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(tri[i].pos.map(f32::from)));
            let normal = FACES[tri[0].face()].0.as_vec3();
            assert!((b - a).cross(c - a).dot(normal) > 0.0);
        }
        grid.set(IVec3::new(2, 1, 1), 1);
        assert_eq!(build_chunk(&grid, IVec3::ZERO, &glass).opaque.len(), 60);
    }
}
