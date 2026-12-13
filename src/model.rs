//! The document model. Coordinates follow MagicaVoxel: right handed, Z up.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use glam::{IVec3, Mat3, Mat4, Vec3};

use crate::palette::{self, Palette};

/// Largest size of one object along any axis (limit of the `.vox` format and of Teardown).
pub const MAX_DIM: i32 = 256;
/// Edge length of the blocks used to track which parts of a grid changed.
pub const CHUNK: i32 = 32;

/// Ordered key/value dictionary as stored in `.vox` files.
pub type Dict = Vec<(String, String)>;

pub fn dict_get<'a>(dict: &'a Dict, key: &str) -> Option<&'a str> {
    dict.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

static STAMP: AtomicU64 = AtomicU64::new(1);

fn next_stamp() -> u64 {
    STAMP.fetch_add(1, Ordering::Relaxed)
}

/// Dense block of palette indices. Index 0 means empty.
#[derive(Clone)]
pub struct Grid {
    size: IVec3,
    data: Vec<u8>,
    count: usize,
    /// Voxels per palette index, so asking what is in use never scans the grid.
    tally: Box<[u32; 256]>,
    stamps: Vec<u64>,
}

impl PartialEq for Grid {
    fn eq(&self, other: &Self) -> bool {
        self.size == other.size && self.data == other.data
    }
}

impl std::fmt::Debug for Grid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Grid({} voxels in {:?})", self.count, self.size)
    }
}

impl Grid {
    pub fn new(size: IVec3) -> Self {
        let size = size.clamp(IVec3::ONE, IVec3::splat(MAX_DIM));
        let chunks = chunk_dims_for(size);
        let stamp = next_stamp();
        Self {
            size,
            data: vec![0; (size.x * size.y * size.z) as usize],
            count: 0,
            tally: Box::new([0; 256]),
            stamps: vec![stamp; (chunks.x * chunks.y * chunks.z) as usize],
        }
    }

    pub fn size(&self) -> IVec3 {
        self.size
    }

    /// Number of filled voxels.
    pub fn count(&self) -> usize {
        self.count
    }

    pub fn volume(&self) -> usize {
        self.data.len()
    }

    pub fn contains(&self, p: IVec3) -> bool {
        p.cmpge(IVec3::ZERO).all() && p.cmplt(self.size).all()
    }

    fn offset(&self, p: IVec3) -> usize {
        (p.x + self.size.x * (p.y + self.size.y * p.z)) as usize
    }

    /// Palette index at `p`; 0 when empty or outside the grid.
    pub fn get(&self, p: IVec3) -> u8 {
        if self.contains(p) { self.data[self.offset(p)] } else { 0 }
    }

    /// Writes a voxel. Returns true when something changed.
    pub fn set(&mut self, p: IVec3, value: u8) -> bool {
        if !self.contains(p) {
            return false;
        }
        let i = self.offset(p);
        let old = self.data[i];
        if old == value {
            return false;
        }
        self.data[i] = value;
        if old == 0 {
            self.count += 1;
        } else if value == 0 {
            self.count -= 1;
        }
        if old != 0 {
            self.tally[old as usize] -= 1;
        }
        if value != 0 {
            self.tally[value as usize] += 1;
        }
        self.touch(p);
        true
    }

    /// Writes `value` to every cell of the box `lo..=hi` that is inside the grid.
    pub fn fill_box(&mut self, lo: IVec3, hi: IVec3, value: u8) {
        let (lo, hi) = (lo.max(IVec3::ZERO), hi.min(self.size - IVec3::ONE));
        if !lo.cmple(hi).all() {
            return;
        }
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                let start = self.offset(IVec3::new(lo.x, y, z));
                for cell in &mut self.data[start..=start + (hi.x - lo.x) as usize] {
                    let old = std::mem::replace(cell, value);
                    if old != 0 {
                        self.count -= 1;
                        self.tally[old as usize] -= 1;
                    }
                    if value != 0 {
                        self.count += 1;
                        self.tally[value as usize] += 1;
                    }
                }
            }
        }
        let stamp = next_stamp();
        self.stamps.fill(stamp);
    }

    /// Marks the chunk holding `p`, and neighbours that share a face or corner with it,
    /// so that meshes (including ambient occlusion) get rebuilt.
    fn touch(&mut self, p: IVec3) {
        let stamp = next_stamp();
        let dims = self.chunk_dims();
        let lo = (p - IVec3::ONE).max(IVec3::ZERO) / CHUNK;
        let hi = (p + IVec3::ONE).min(self.size - IVec3::ONE) / CHUNK;
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    self.stamps[(x + dims.x * (y + dims.y * z)) as usize] = stamp;
                }
            }
        }
    }

    pub fn chunk_dims(&self) -> IVec3 {
        chunk_dims_for(self.size)
    }

    /// Changes whenever anything in the grid changes.
    pub fn version(&self) -> u64 {
        self.stamps.iter().copied().max().unwrap_or(0)
    }

    /// Changes whenever the chunk's contents (or its border) change.
    pub fn chunk_stamp(&self, index: usize) -> u64 {
        self.stamps[index]
    }

    /// All filled voxels as `(position, palette index)`.
    pub fn voxels(&self) -> impl Iterator<Item = (IVec3, u8)> + '_ {
        let size = self.size;
        self.data
            .iter()
            .enumerate()
            .filter(|(_, v)| **v != 0)
            .map(move |(i, v)| {
                let i = i as i32;
                let p = IVec3::new(i % size.x, (i / size.x) % size.y, i / (size.x * size.y));
                (p, *v)
            })
    }

    /// Inclusive bounds of the filled voxels.
    pub fn filled_bounds(&self) -> Option<(IVec3, IVec3)> {
        self.voxels().fold(None, |acc, (p, _)| match acc {
            None => Some((p, p)),
            Some((lo, hi)) => Some((lo.min(p), hi.max(p))),
        })
    }

    /// Which palette indices are in use.
    pub fn used_indices(&self) -> [bool; 256] {
        std::array::from_fn(|i| self.tally[i] > 0)
    }

    /// Replaces every voxel index through `table`. Empty voxels stay empty.
    pub fn remap(&mut self, table: &[u8; 256]) {
        let mut changed = false;
        for v in &mut self.data {
            if *v != 0 && table[*v as usize] != *v && table[*v as usize] != 0 {
                self.tally[*v as usize] -= 1;
                *v = table[*v as usize];
                self.tally[*v as usize] += 1;
                changed = true;
            }
        }
        if changed {
            let stamp = next_stamp();
            self.stamps.fill(stamp);
        }
    }
}

fn chunk_dims_for(size: IVec3) -> IVec3 {
    (size + IVec3::splat(CHUNK - 1)) / CHUNK
}

/// A rotation (or mirrored rotation) made of 90 degree steps, stored as matrix rows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rot(pub [[i8; 3]; 3]);

impl Default for Rot {
    fn default() -> Self {
        Rot::IDENTITY
    }
}

impl Rot {
    pub const IDENTITY: Rot = Rot([[1, 0, 0], [0, 1, 0], [0, 0, 1]]);

    /// Decodes the `_r` byte used by MagicaVoxel.
    pub fn from_byte(b: u8) -> Option<Rot> {
        let first = (b & 3) as usize;
        let second = ((b >> 2) & 3) as usize;
        if first > 2 || second > 2 || first == second {
            return None;
        }
        let third = 3 - first - second;
        let mut m = [[0i8; 3]; 3];
        for (row, col) in [first, second, third].into_iter().enumerate() {
            m[row][col] = if b & (1 << (4 + row)) != 0 { -1 } else { 1 };
        }
        Some(Rot(m))
    }

    pub fn to_byte(self) -> u8 {
        let mut b = 0u8;
        for (row, values) in self.0.iter().enumerate() {
            let col = values.iter().position(|v| *v != 0).unwrap_or(row) as u8;
            if row < 2 {
                b |= col << (2 * row);
            }
            if values[col as usize] < 0 {
                b |= 1 << (4 + row);
            }
        }
        b
    }

    /// Right handed quarter turn around axis 0 (X), 1 (Y) or 2 (Z).
    pub fn quarter_turn(axis: usize) -> Rot {
        match axis {
            0 => Rot([[1, 0, 0], [0, 0, -1], [0, 1, 0]]),
            1 => Rot([[0, 0, 1], [0, 1, 0], [-1, 0, 0]]),
            _ => Rot([[0, -1, 0], [1, 0, 0], [0, 0, 1]]),
        }
    }

    pub fn apply(self, v: IVec3) -> IVec3 {
        let row = |r: [i8; 3]| r[0] as i32 * v.x + r[1] as i32 * v.y + r[2] as i32 * v.z;
        IVec3::new(row(self.0[0]), row(self.0[1]), row(self.0[2]))
    }

    pub fn apply_f(self, v: Vec3) -> Vec3 {
        self.to_mat3() * v
    }

    /// `self * other`: apply `other` first.
    #[allow(clippy::should_implement_trait)]
    pub fn mul(self, other: Rot) -> Rot {
        let mut m = [[0i8; 3]; 3];
        for (r, row) in m.iter_mut().enumerate() {
            for (c, value) in row.iter_mut().enumerate() {
                *value = (0..3).map(|k| self.0[r][k] * other.0[k][c]).sum();
            }
        }
        Rot(m)
    }

    /// The inverse, since the matrix is orthogonal.
    pub fn transpose(self) -> Rot {
        let m = self.0;
        Rot([
            [m[0][0], m[1][0], m[2][0]],
            [m[0][1], m[1][1], m[2][1]],
            [m[0][2], m[1][2], m[2][2]],
        ])
    }

    pub fn to_mat3(self) -> Mat3 {
        let col = |c: usize| {
            Vec3::new(self.0[0][c] as f32, self.0[1][c] as f32, self.0[2][c] as f32)
        };
        Mat3::from_cols(col(0), col(1), col(2))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Transform {
    pub rot: Rot,
    pub pos: IVec3,
}

impl Transform {
    pub fn at(pos: IVec3) -> Self {
        Self { rot: Rot::IDENTITY, pos }
    }

    /// Combines a parent transform with a child expressed relative to it.
    pub fn then(self, child: Transform) -> Transform {
        Transform {
            rot: self.rot.mul(child.rot),
            pos: self.pos + self.rot.apply(child.pos),
        }
    }
}

/// Where a grid sits in the world. MagicaVoxel puts an object's position at the
/// voxel corner `floor(size / 2)`, which this type encapsulates.
#[derive(Clone, Copy, Debug)]
pub struct Placement {
    pub transform: Transform,
    pub half: IVec3,
}

impl Placement {
    pub fn new(transform: Transform, size: IVec3) -> Self {
        Self { transform, half: size / 2 }
    }

    pub fn grid_to_world(&self, p: Vec3) -> Vec3 {
        self.transform.pos.as_vec3() + self.transform.rot.apply_f(p - self.half.as_vec3())
    }

    pub fn world_to_grid(&self, w: Vec3) -> Vec3 {
        self.transform.rot.transpose().apply_f(w - self.transform.pos.as_vec3())
            + self.half.as_vec3()
    }

    pub fn world_dir_to_grid(&self, d: Vec3) -> Vec3 {
        self.transform.rot.transpose().apply_f(d)
    }

    pub fn matrix(&self) -> Mat4 {
        Mat4::from_translation(self.transform.pos.as_vec3())
            * Mat4::from_mat3(self.transform.rot.to_mat3())
            * Mat4::from_translation(-self.half.as_vec3())
    }

    /// World space bounding box of a grid of `size`.
    pub fn world_bounds(&self, size: IVec3) -> (Vec3, Vec3) {
        let a = self.grid_to_world(Vec3::ZERO);
        let b = self.grid_to_world(size.as_vec3());
        (a.min(b), a.max(b))
    }
}

#[derive(Clone, Debug)]
pub struct Object {
    pub id: u64,
    pub name: String,
    /// Group this object belongs to, if any.
    pub parent: Option<u64>,
    pub local: Transform,
    pub hidden: bool,
    pub layer: i32,
    /// Extra node attributes preserved from the source file.
    pub attrs: Dict,
    /// Shared between instances and undo snapshots; copied on first write.
    pub grid: Arc<Grid>,
}

#[derive(Clone, Debug)]
pub struct Group {
    pub id: u64,
    pub name: String,
    pub parent: Option<u64>,
    pub local: Transform,
    pub hidden: bool,
    pub layer: i32,
    pub attrs: Dict,
}

#[derive(Clone, Debug)]
pub struct Layer {
    pub id: i32,
    pub attrs: Dict,
}

#[derive(Clone)]
pub struct Project {
    pub objects: Vec<Object>,
    pub groups: Vec<Group>,
    pub palette: Palette,
    /// `MATL` entries keyed by palette index.
    pub materials: BTreeMap<i32, Dict>,
    pub layers: Vec<Layer>,
    /// Chunks VBuild does not edit (camera, render settings, palette notes, ...).
    pub extra_chunks: Vec<([u8; 4], Vec<u8>)>,
    next_id: u64,
}

impl Project {
    /// A document with no objects, MagicaVoxel's default palette and nothing else.
    pub fn empty() -> Self {
        Self {
            objects: Vec::new(),
            groups: Vec::new(),
            palette: palette::magicavoxel_default(),
            materials: BTreeMap::new(),
            layers: Vec::new(),
            extra_chunks: Vec::new(),
            next_id: 1,
        }
    }

    /// The usual starting document: Teardown palette and one empty 40x40x40 object.
    pub fn new() -> Self {
        Self::starting(IVec3::splat(40), true)
    }

    /// A new document with one empty object of the given size.
    pub fn starting(size: IVec3, teardown_palette: bool) -> Self {
        let mut project = Self::empty();
        if teardown_palette {
            palette::apply_teardown(&mut project);
        }
        let size = size.clamp(IVec3::ONE, IVec3::splat(MAX_DIM));
        project.add_object("object", Grid::new(size), Transform::at(IVec3::new(0, 0, size.z / 2)));
        project
    }

    pub fn allocate_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Adds a top level object and returns its id.
    pub fn add_object(&mut self, name: &str, grid: Grid, local: Transform) -> u64 {
        let id = self.allocate_id();
        let name = self.unique_name(name);
        self.objects.push(Object {
            id,
            name,
            parent: None,
            local,
            hidden: false,
            layer: 0,
            attrs: Vec::new(),
            grid: Arc::new(grid),
        });
        id
    }

    pub fn object(&self, id: u64) -> Option<&Object> {
        self.objects.iter().find(|o| o.id == id)
    }

    pub fn object_mut(&mut self, id: u64) -> Option<&mut Object> {
        self.objects.iter_mut().find(|o| o.id == id)
    }

    pub fn group(&self, id: u64) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    /// `base`, or `base 2`, `base 3`, ... if the name is taken.
    pub fn unique_name(&self, base: &str) -> String {
        let taken = |n: &str| self.objects.iter().any(|o| o.name == n);
        if !taken(base) {
            return base.to_owned();
        }
        (2..)
            .map(|i| format!("{base} {i}"))
            .find(|n| !taken(n))
            .unwrap_or_else(|| base.to_owned())
    }

    /// Groups from the given one up to the root. Stops on cycles.
    fn ancestors(&self, parent: Option<u64>) -> impl Iterator<Item = &Group> {
        let mut next = parent;
        let mut steps = 0;
        std::iter::from_fn(move || {
            if steps > self.groups.len() {
                return None;
            }
            steps += 1;
            let group = self.group(next?)?;
            next = group.parent;
            Some(group)
        })
    }

    pub fn parent_transform(&self, parent: Option<u64>) -> Transform {
        self.ancestors(parent)
            .fold(Transform::default(), |child, group| group.local.then(child))
    }

    pub fn world_transform(&self, object: &Object) -> Transform {
        self.parent_transform(object.parent).then(object.local)
    }

    pub fn placement(&self, object: &Object) -> Placement {
        Placement::new(self.world_transform(object), object.grid.size())
    }

    fn layer_hidden(&self, id: i32) -> bool {
        self.layers
            .iter()
            .any(|l| l.id == id && dict_get(&l.attrs, "_hidden") == Some("1"))
    }

    /// Hidden directly, through a parent group, or through its layer.
    pub fn is_hidden(&self, object: &Object) -> bool {
        object.hidden
            || self.layer_hidden(object.layer)
            || self
                .ancestors(object.parent)
                .any(|g| g.hidden || self.layer_hidden(g.layer))
    }

    pub fn voxel_count(&self) -> usize {
        self.objects.iter().map(|o| o.grid.count()).sum()
    }

    /// Palette indices used by any object.
    pub fn used_indices(&self) -> [bool; 256] {
        let mut used = [false; 256];
        for object in &self.objects {
            for (u, o) in used.iter_mut().zip(object.grid.used_indices()) {
                *u |= o;
            }
        }
        used
    }

    /// True when the palette entry renders as glass.
    pub fn is_glass(&self, index: u8) -> bool {
        self.materials
            .get(&(index as i32))
            .is_some_and(|m| dict_get(m, "_type") == Some("_glass"))
    }

    pub fn is_emissive(&self, index: u8) -> bool {
        self.materials
            .get(&(index as i32))
            .is_some_and(|m| dict_get(m, "_type") == Some("_emit"))
    }
}

impl Default for Project {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_bytes_round_trip() {
        assert_eq!(Rot::from_byte(4), Some(Rot::IDENTITY));
        let mut valid = 0;
        for b in 0..128u8 {
            if let Some(r) = Rot::from_byte(b) {
                assert_eq!(r.to_byte(), b);
                assert_eq!(r.mul(r.transpose()), Rot::IDENTITY);
                valid += 1;
            }
        }
        assert_eq!(valid, 48);
    }

    #[test]
    fn placement_inverts() {
        let t = Transform { rot: Rot::quarter_turn(2), pos: IVec3::new(5, -3, 7) };
        let p = Placement::new(t, IVec3::new(9, 4, 6));
        let g = Vec3::new(1.5, 2.5, 3.5);
        assert!((p.world_to_grid(p.grid_to_world(g)) - g).length() < 1e-4);
    }

    #[test]
    fn grid_counts_voxels() {
        let mut g = Grid::new(IVec3::splat(4));
        assert!(g.set(IVec3::ONE, 3));
        assert!(!g.set(IVec3::ONE, 3));
        assert!(g.set(IVec3::ONE, 4));
        assert_eq!(g.count(), 1);
        assert!(!g.used_indices()[3] && g.used_indices()[4]);
        let mut table: [u8; 256] = std::array::from_fn(|i| i as u8);
        table[4] = 9;
        g.remap(&table);
        assert!(!g.used_indices()[4] && g.used_indices()[9]);
        assert!(!g.set(IVec3::splat(4), 1));
        assert!(g.set(IVec3::ONE, 0));
        assert_eq!(g.count(), 0);
    }
}
