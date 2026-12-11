//! Picking voxels with a ray, in grid coordinates.

use glam::{IVec3, Vec3};

use crate::model::Grid;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// The voxel that was hit. For floor hits this is the cell just below the grid.
    pub voxel: IVec3,
    /// Outward normal of the face that was hit.
    pub normal: IVec3,
    /// Distance along the ray.
    pub distance: f32,
    pub floor: bool,
}

impl Hit {
    /// The empty cell touching the hit face.
    pub fn adjacent(&self) -> IVec3 {
        self.voxel + self.normal
    }
}

/// First filled voxel along the ray.
pub fn voxels(grid: &Grid, origin: Vec3, dir: Vec3) -> Option<Hit> {
    let size = grid.size().as_vec3();
    // Clip the ray to the grid's box.
    let mut t_enter = 0.0f32;
    let mut t_exit = f32::MAX;
    let mut normal = IVec3::ZERO;
    for axis in 0..3 {
        if dir[axis].abs() < 1e-8 {
            if origin[axis] < 0.0 || origin[axis] >= size[axis] {
                return None;
            }
            continue;
        }
        let a = (0.0 - origin[axis]) / dir[axis];
        let b = (size[axis] - origin[axis]) / dir[axis];
        let (near, far) = if a < b { (a, b) } else { (b, a) };
        if near > t_enter {
            t_enter = near;
            normal = IVec3::ZERO;
            normal[axis] = if dir[axis] > 0.0 { -1 } else { 1 };
        }
        t_exit = t_exit.min(far);
    }
    if t_enter > t_exit {
        return None;
    }

    // Walk the grid cell by cell.
    let start = origin + dir * (t_enter + 1e-4);
    let mut cell = start.floor().as_ivec3().clamp(IVec3::ZERO, grid.size() - IVec3::ONE);
    let mut step = IVec3::ZERO;
    let mut next = Vec3::splat(f32::MAX);
    let mut delta = Vec3::splat(f32::MAX);
    for axis in 0..3 {
        if dir[axis].abs() >= 1e-8 {
            step[axis] = if dir[axis] > 0.0 { 1 } else { -1 };
            let boundary = cell[axis] + i32::from(dir[axis] > 0.0);
            next[axis] = (boundary as f32 - origin[axis]) / dir[axis];
            delta[axis] = 1.0 / dir[axis].abs();
        }
    }
    let mut distance = t_enter;
    while grid.contains(cell) {
        if grid.get(cell) != 0 {
            return Some(Hit { voxel: cell, normal, distance, floor: false });
        }
        let axis = if next.x < next.y && next.x < next.z {
            0
        } else if next.y < next.z {
            1
        } else {
            2
        };
        distance = next[axis];
        cell[axis] += step[axis];
        next[axis] += delta[axis];
        normal = IVec3::ZERO;
        normal[axis] = -step[axis];
    }
    None
}

/// Where the ray meets the bottom face of the grid, seen from above.
pub fn floor(grid: &Grid, origin: Vec3, dir: Vec3) -> Option<Hit> {
    if dir.z >= -1e-6 || origin.z <= 0.0 {
        return None;
    }
    let distance = -origin.z / dir.z;
    let p = origin + dir * distance;
    let cell = IVec3::new(p.x.floor() as i32, p.y.floor() as i32, 0);
    grid.contains(cell).then_some(Hit {
        voxel: cell - IVec3::Z,
        normal: IVec3::Z,
        distance,
        floor: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hits_faces_and_floor() {
        let mut grid = Grid::new(IVec3::splat(10));
        grid.set(IVec3::new(5, 5, 5), 1);
        let hit = voxels(&grid, Vec3::new(5.5, 5.5, 30.0), Vec3::NEG_Z).unwrap();
        assert_eq!((hit.voxel, hit.normal), (IVec3::new(5, 5, 5), IVec3::Z));
        let hit = voxels(&grid, Vec3::new(-5.0, 5.5, 5.5), Vec3::X).unwrap();
        assert_eq!((hit.voxel, hit.normal), (IVec3::new(5, 5, 5), IVec3::NEG_X));
        assert!(voxels(&grid, Vec3::new(2.5, 2.5, 30.0), Vec3::NEG_Z).is_none());
        let hit = floor(&grid, Vec3::new(2.5, 3.5, 30.0), Vec3::NEG_Z).unwrap();
        assert_eq!(hit.adjacent(), IVec3::new(2, 3, 0));
    }
}
