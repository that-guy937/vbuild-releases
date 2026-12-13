//! Editing operations on voxels, objects and the palette.

use std::sync::Arc;

use glam::IVec3;

use crate::model::{Grid, MAX_DIM, Project, Rot, Transform};
use crate::palette;
use crate::teardown::{self, Material};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Fill empty cells.
    Add,
    /// Remove voxels.
    Erase,
    /// Recolour existing voxels.
    Paint,
}

/// Cells covered by a brush of edge length / diameter `size` centred on `center`.
pub fn brush_cells(center: IVec3, size: i32, round: bool) -> Vec<IVec3> {
    let size = size.max(1);
    let lo = -(size - 1) / 2;
    let hi = lo + size - 1;
    // Distances are measured in half voxels from the middle of the brush.
    let middle = lo + hi;
    let mut out = Vec::new();
    for z in lo..=hi {
        for y in lo..=hi {
            for x in lo..=hi {
                let d = IVec3::new(x, y, z) * 2 - IVec3::splat(middle);
                if !round || d.length_squared() <= size * size {
                    out.push(center + IVec3::new(x, y, z));
                }
            }
        }
    }
    out
}

/// All cells in the box spanned by two corners (inclusive).
pub fn box_cells(a: IVec3, b: IVec3) -> impl Iterator<Item = IVec3> {
    let (lo, hi) = (a.min(b), a.max(b));
    (lo.z..=hi.z).flat_map(move |z| {
        (lo.y..=hi.y).flat_map(move |y| (lo.x..=hi.x).map(move |x| IVec3::new(x, y, z)))
    })
}

/// Cells on a straight line between two cells.
pub fn line_cells(a: IVec3, b: IVec3) -> Vec<IVec3> {
    let steps = (b - a).abs().max_element();
    if steps == 0 {
        return vec![a];
    }
    (0..=steps)
        .map(|i| a + ((b - a).as_vec3() * (i as f32 / steps as f32)).round().as_ivec3())
        .collect()
}

/// `p` and its reflections across the middle of the grid for each enabled axis.
pub fn mirrored(p: IVec3, size: IVec3, mirror: [bool; 3]) -> Vec<IVec3> {
    let mut out = vec![p];
    for axis in 0..3 {
        if mirror[axis] {
            for i in 0..out.len() {
                let mut q = out[i];
                q[axis] = size[axis] - 1 - q[axis];
                if !out.contains(&q) {
                    out.push(q);
                }
            }
        }
    }
    out
}

/// Applies `mode` to every cell (and its mirror images). Cells outside the grid are ignored.
pub fn apply(
    grid: &mut Arc<Grid>,
    cells: impl IntoIterator<Item = IVec3>,
    mode: Mode,
    color: u8,
    mirror: [bool; 3],
) -> bool {
    let size = grid.size();
    let mut changes = Vec::new();
    for cell in cells {
        for p in mirrored(cell, size, mirror) {
            if !grid.contains(p) {
                continue;
            }
            let current = grid.get(p);
            let wanted = match mode {
                Mode::Add if current == 0 => color,
                Mode::Erase if current != 0 => 0,
                Mode::Paint if current != 0 && current != color => color,
                _ => continue,
            };
            changes.push((p, wanted));
        }
    }
    // Only copy a shared grid when there really is something to write.
    if changes.is_empty() {
        return false;
    }
    let grid = Arc::make_mut(grid);
    for (p, value) in changes {
        grid.set(p, value);
    }
    true
}

/// A copy of `grid` with the selected voxels moved by `delta`. The cells they leave
/// are emptied, and they replace whatever they land on. Anything that would land
/// outside the grid is dropped. `selected` is non-zero in the selected cells.
pub fn shift_selected(grid: &Grid, selected: &Grid, delta: IVec3) -> Grid {
    let mut out = grid.clone();
    let moved: Vec<(IVec3, u8)> = grid.voxels().filter(|(p, _)| selected.get(*p) != 0).collect();
    for (p, _) in &moved {
        out.set(*p, 0);
    }
    for (p, value) in moved {
        out.set(p + delta, value);
    }
    out
}

// ---------------------------------------------------------------- mirror and repeat

/// The corners of a box of cells, both included.
pub type Region = (IVec3, IVec3);

/// A mirror plane square to one axis.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Plane {
    pub axis: usize,
    /// Twice the position in cells, so even values lie between two layers of
    /// voxels and odd values run through the middle of one.
    pub twice: i32,
    /// Copy the side with the higher coordinates onto the lower one.
    pub from_high: bool,
}

impl Plane {
    pub fn reflect(self, mut p: IVec3) -> IVec3 {
        p[self.axis] = self.twice - 1 - p[self.axis];
        p
    }

    /// Whether the cell is on the side that gets overwritten.
    fn receives(self, p: IVec3) -> bool {
        let side = 2 * p[self.axis] + 1 - self.twice;
        if self.from_high { side < 0 } else { side > 0 }
    }
}

/// The result of mirroring or repeating, which may be larger than the grid it came from.
pub struct Rebuilt {
    pub grid: Grid,
    /// How far the old voxels moved inside the grid to make room.
    pub shift: IVec3,
    /// New voxels left out because an object cannot be that large.
    pub dropped: usize,
}

/// Without a selection, everything counts as selected.
fn inside(selected: Option<&Grid>, p: IVec3) -> bool {
    selected.is_none_or(|cells| cells.get(p) != 0)
}

fn bounds(cells: impl Iterator<Item = IVec3>) -> Option<Region> {
    cells.fold(None, |acc, p| match acc {
        None => Some((p, p)),
        Some((lo, hi)) => Some((lo.min(p), hi.max(p))),
    })
}

/// Bounds of the selected voxels, or of all of them without a selection.
pub fn source_bounds(grid: &Grid, selected: Option<&Grid>) -> Option<Region> {
    bounds(grid.voxels().map(|(p, _)| p).filter(|p| inside(selected, *p)))
}

/// Copies `grid`, without the cells `clear` picks, into one large enough to also
/// hold the box `added`, then writes the new voxels. Coordinates given to `write`
/// are those of the old grid.
fn compose(
    grid: &Grid,
    added: Region,
    clear: impl Fn(IVec3) -> bool,
    write: impl FnOnce(&mut dyn FnMut(IVec3, u8)),
) -> Rebuilt {
    let size = grid.size();
    let lo = added.0.min(IVec3::ZERO);
    let end = (added.1 + IVec3::ONE).max(size);
    // The old voxels always stay, so the room to grow is what the limit leaves.
    let shift = (-lo).min(IVec3::splat(MAX_DIM) - size);
    let mut out = Grid::new((end + shift).min(IVec3::splat(MAX_DIM)));
    for (p, v) in grid.voxels() {
        if !clear(p) {
            out.set(p + shift, v);
        }
    }
    let mut dropped = 0;
    write(&mut |p, v| {
        if out.contains(p + shift) {
            out.set(p + shift, v);
        } else {
            dropped += 1;
        }
    });
    Rebuilt { grid: out, shift, dropped }
}

/// Reflects the voxels on one side of `plane` onto the other. Only selected voxels
/// are copied, if there is a selection. With `replace`, whatever was where the
/// reflection goes is removed, so the two sides end up identical. Returns `None`
/// when there is nothing to copy.
pub fn mirror(
    grid: &Grid,
    selected: Option<&Grid>,
    plane: Plane,
    replace: bool,
) -> Option<Rebuilt> {
    let source = || {
        grid.voxels()
            .filter(|(p, _)| inside(selected, *p) && !plane.receives(*p))
    };
    let (lo, hi) = bounds(source().map(|(p, _)| p))?;
    let (a, b) = (plane.reflect(lo), plane.reflect(hi));
    let clear = |p| replace && plane.receives(p) && inside(selected, plane.reflect(p));
    Some(compose(grid, (a.min(b), a.max(b)), clear, |put| {
        for (p, v) in source() {
            put(plane.reflect(p), v);
        }
    }))
}

/// Places `count` further copies of the selected voxels (or of all of them), each
/// `step` on from the one before. Returns `None` when there is nothing to copy.
pub fn repeat(grid: &Grid, selected: Option<&Grid>, step: IVec3, count: u32) -> Option<Rebuilt> {
    let (lo, hi) = source_bounds(grid, selected)?;
    let last = step * count as i32;
    let source = || grid.voxels().filter(|(p, _)| inside(selected, *p));
    Some(compose(grid, (lo.min(lo + last), hi.max(hi + last)), |_| false, |put| {
        for i in 1..=count as i32 {
            for (p, v) in source() {
                put(p + step * i, v);
            }
        }
    }))
}

// ---------------------------------------------------------------- objects

/// Moves an object by `delta` in world space.
pub fn move_object(project: &mut Project, id: u64, delta: IVec3) {
    let Some(parent) = project.object(id).map(|o| o.parent) else { return };
    let local = project.parent_transform(parent).rot.transpose().apply(delta);
    if let Some(o) = project.object_mut(id) {
        o.local.pos += local;
    }
}

/// Turns an object a quarter turn about a world axis, around its own position.
pub fn rotate_object(project: &mut Project, id: u64, axis: usize) {
    let Some(parent) = project.object(id).map(|o| o.parent) else { return };
    let p = project.parent_transform(parent).rot;
    let turn = p.transpose().mul(Rot::quarter_turn(axis)).mul(p);
    if let Some(o) = project.object_mut(id) {
        o.local.rot = turn.mul(o.local.rot);
    }
}

/// Mirrors an object's voxels along a world axis.
pub fn flip_object(project: &mut Project, id: u64, axis: usize) {
    let Some(object) = project.object(id) else { return };
    let rot = project.world_transform(object).rot;
    // The grid axis that points along the requested world axis.
    let Some(grid_axis) = (0..3).find(|c| rot.0[axis][*c] != 0) else { return };
    let size = object.grid.size();
    let mut flipped = Grid::new(size);
    for (mut p, v) in object.grid.voxels() {
        p[grid_axis] = size[grid_axis] - 1 - p[grid_axis];
        flipped.set(p, v);
    }
    if let Some(o) = project.object_mut(id) {
        o.grid = Arc::new(flipped);
    }
}

/// Changes the grid size, moving voxels by `shift` inside the grid while keeping
/// them at the same place in the world. Voxels that no longer fit are dropped.
fn regrid(project: &mut Project, id: u64, size: IVec3, shift: IVec3) {
    let Some(object) = project.object(id) else { return };
    let size = size.clamp(IVec3::ONE, IVec3::splat(MAX_DIM));
    let old_size = object.grid.size();
    if size == old_size && shift == IVec3::ZERO {
        return;
    }
    let mut grid = Grid::new(size);
    for (p, v) in object.grid.voxels() {
        grid.set(p + shift, v);
    }
    set_grid(project, id, grid, shift);
}

/// Gives an object a new grid in which the old voxels sit `shift` cells further
/// on, moving the object so that they stay where they were in the world.
pub fn set_grid(project: &mut Project, id: u64, grid: Grid, shift: IVec3) {
    let Some(object) = project.object_mut(id) else { return };
    // See `Placement`: world = pos + rot * (cell - floor(size / 2)).
    let offset = object.local.rot.apply(shift - grid.size() / 2 + object.grid.size() / 2);
    object.local.pos -= offset;
    object.grid = Arc::new(grid);
}

/// Resizes an object, growing evenly on X and Y and upwards on Z.
pub fn resize_object(project: &mut Project, id: u64, size: IVec3) {
    let Some(old) = project.object(id).map(|o| o.grid.size()) else { return };
    let size = size.clamp(IVec3::ONE, IVec3::splat(MAX_DIM));
    let grow = size - old;
    regrid(project, id, size, IVec3::new(grow.x / 2, grow.y / 2, 0));
}

/// Shrinks the grid to fit its voxels.
pub fn trim_object(project: &mut Project, id: u64) {
    let Some((lo, hi)) = project.object(id).and_then(|o| o.grid.filled_bounds()) else { return };
    regrid(project, id, hi - lo + IVec3::ONE, -lo);
}

pub fn duplicate_object(project: &mut Project, id: u64) -> Option<u64> {
    let mut copy = project.object(id)?.clone();
    copy.id = project.allocate_id();
    copy.name = project.unique_name(&copy.name);
    // Offset sideways so the copy is visible.
    let width = copy.grid.filled_bounds().map_or(copy.grid.size().x, |(lo, hi)| hi.x - lo.x + 1);
    let new_id = copy.id;
    project.objects.push(copy);
    move_object(project, new_id, IVec3::new(width + 2, 0, 0));
    Some(new_id)
}

/// Removes an object, unless it is the last one.
pub fn delete_object(project: &mut Project, id: u64) -> bool {
    if project.objects.len() <= 1 {
        return false;
    }
    let before = project.objects.len();
    project.objects.retain(|o| o.id != id);
    prune_empty_groups(project);
    project.objects.len() != before
}

fn prune_empty_groups(project: &mut Project) {
    loop {
        let empty: Vec<u64> = project
            .groups
            .iter()
            .map(|g| g.id)
            .filter(|id| {
                !project.objects.iter().any(|o| o.parent == Some(*id))
                    && !project.groups.iter().any(|g| g.parent == Some(*id))
            })
            .collect();
        if empty.is_empty() {
            return;
        }
        project.groups.retain(|g| !empty.contains(&g.id));
    }
}

/// Combines all visible objects into one. Later objects win where they overlap.
pub fn merge_visible(project: &mut Project) -> Result<u64, String> {
    let visible: Vec<u64> = project
        .objects
        .iter()
        .filter(|o| !project.is_hidden(o))
        .map(|o| o.id)
        .collect();
    if visible.len() < 2 {
        return Err("Merging needs at least two visible objects.".into());
    }
    let mut parts = Vec::new();
    let (mut lo, mut hi) = (IVec3::MAX, IVec3::MIN);
    let mut name = None;
    for id in &visible {
        let Some(object) = project.object(*id) else { continue };
        name.get_or_insert_with(|| object.name.clone());
        let Some((grid, translation)) = teardown::bake(project, object) else { continue };
        let min = translation - grid.size() / 2;
        lo = lo.min(min);
        hi = hi.max(min + grid.size());
        parts.push((grid, min));
    }
    if parts.is_empty() {
        return Err("The visible objects are all empty.".into());
    }
    let size = hi - lo;
    if size.max_element() > MAX_DIM {
        return Err(format!(
            "The result would be {} x {} x {}; one object can be at most {MAX_DIM} on a side.",
            size.x, size.y, size.z
        ));
    }
    let mut merged = Grid::new(size);
    for (grid, min) in parts {
        for (p, v) in grid.voxels() {
            merged.set(p + min - lo, v);
        }
    }
    project.objects.retain(|o| !visible.contains(&o.id));
    prune_empty_groups(project);
    let name = name.unwrap_or_else(|| "merged".into());
    Ok(project.add_object(&name, merged, Transform::at(lo + size / 2)))
}

// ---------------------------------------------------------------- palette

/// Finds a palette slot for `color`/`material` among the indices of one Teardown
/// material. `taken` marks slots whose current meaning must not change.
fn find_slot(
    project: &Project,
    group: Material,
    color: [u8; 4],
    appearance: Option<&crate::model::Dict>,
    taken: &[bool; 256],
) -> Option<u8> {
    group
        .indices()
        .find(|i| {
            project.palette[*i as usize] == color
                && project.materials.get(&(*i as i32)) == appearance
        })
        .or_else(|| group.indices().find(|i| !taken[*i as usize]))
}

fn set_entry(project: &mut Project, index: u8, color: [u8; 4], appearance: Option<crate::model::Dict>) {
    project.palette[index as usize] = color;
    match appearance {
        Some(m) => {
            project.materials.insert(index as i32, m);
        }
        None => {
            project.materials.remove(&(index as i32));
        }
    }
}

fn distance(a: [u8; 4], b: [u8; 4]) -> i32 {
    (0..3).map(|i| (a[i] as i32 - b[i] as i32).pow(2)).sum()
}

/// Appends the objects of `source` to `project`, translating palette indices so
/// colours survive and each voxel keeps its Teardown material where possible.
/// Returns the new object ids and how many colours had to be approximated.
pub fn import_objects(project: &mut Project, source: &Project) -> (Vec<u64>, usize) {
    let used = source.used_indices();
    let mut taken = project.used_indices();
    let mut table = [0u8; 256];
    let mut approximated = 0;

    // Settle colours that already match first, so they are never overwritten.
    for i in (1..=255usize).filter(|i| used[*i]) {
        if project.palette[i] == source.palette[i]
            && project.materials.get(&(i as i32)) == source.materials.get(&(i as i32))
        {
            table[i] = i as u8;
            taken[i] = true;
        }
    }
    for i in (1..=255u8).filter(|i| used[*i as usize]) {
        if table[i as usize] != 0 {
            continue;
        }
        let group = teardown::material_of(i);
        let color = source.palette[i as usize];
        let appearance = source.materials.get(&(i as i32));
        let slot = if !taken[i as usize] {
            Some(i)
        } else {
            find_slot(project, group, color, appearance, &taken)
        };
        let slot = match slot {
            Some(slot) => {
                set_entry(project, slot, color, appearance.cloned());
                slot
            }
            None => {
                approximated += 1;
                group
                    .indices()
                    .min_by_key(|j| distance(project.palette[*j as usize], color))
                    .unwrap_or(i)
            }
        };
        table[i as usize] = slot;
        taken[slot as usize] = true;
    }

    let mut remapped: Vec<(*const Grid, Arc<Grid>)> = Vec::new();
    let mut ids = Vec::new();
    for object in &source.objects {
        let key = Arc::as_ptr(&object.grid);
        let grid = match remapped.iter().find(|(k, _)| *k == key) {
            Some((_, g)) => g.clone(),
            None => {
                let mut g = (*object.grid).clone();
                g.remap(&table);
                let g = Arc::new(g);
                remapped.push((key, g.clone()));
                g
            }
        };
        let mut copy = object.clone();
        copy.id = project.allocate_id();
        copy.name = project.unique_name(&object.name);
        copy.parent = None;
        copy.local = source.world_transform(object);
        copy.hidden = source.is_hidden(object);
        copy.layer = 0;
        copy.grid = grid;
        ids.push(copy.id);
        project.objects.push(copy);
    }
    (ids, approximated)
}

/// Gives palette colour `index` a different Teardown material by moving it, and
/// every voxel using it, to an index in that material's range.
pub fn assign_material(project: &mut Project, index: u8, material: Material) -> Result<u8, String> {
    if index == 0 || teardown::material_of(index) == material {
        return Ok(index);
    }
    let color = project.palette[index as usize];
    let mut appearance = project.materials.get(&(index as i32)).cloned();
    // Glass should look like glass, and nothing else should.
    if material == Material::Glass {
        appearance = Some(palette::glass_material());
    } else if project.is_glass(index) {
        appearance = None;
    }
    let used = project.used_indices();
    let slot = find_slot(project, material, color, appearance.as_ref(), &used).ok_or_else(|| {
        format!(
            "All {} colour slots are in use. Repaint some voxels first.",
            material.label().to_lowercase()
        )
    })?;
    set_entry(project, slot, color, appearance);
    let mut table: [u8; 256] = std::array::from_fn(|i| i as u8);
    table[index as usize] = slot;
    let mut done: Vec<(*const Grid, Arc<Grid>)> = Vec::new();
    for object in &mut project.objects {
        if !object.grid.used_indices()[index as usize] {
            continue;
        }
        let key = Arc::as_ptr(&object.grid);
        match done.iter().find(|(k, _)| *k == key) {
            Some((_, g)) => object.grid = g.clone(),
            None => {
                let mut g = (*object.grid).clone();
                g.remap(&table);
                object.grid = Arc::new(g);
                done.push((key, object.grid.clone()));
            }
        }
    }
    Ok(slot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fill::{Fill, Pattern, Scope, fill};

    fn world_cell(project: &Project, id: u64, p: IVec3) -> IVec3 {
        let o = project.object(id).unwrap();
        project.placement(o).grid_to_world(p.as_vec3() + 0.5).floor().as_ivec3()
    }

    fn one_voxel() -> (Project, u64) {
        let mut project = Project::new();
        let id = project.objects[0].id;
        apply(&mut project.object_mut(id).unwrap().grid, [IVec3::new(3, 4, 5)], Mode::Add, 57, [false; 3]);
        (project, id)
    }

    #[test]
    fn resize_and_trim_keep_world_position() {
        let (mut project, id) = one_voxel();
        let before = world_cell(&project, id, IVec3::new(3, 4, 5));
        for turns in 0..3 {
            rotate_object(&mut project, id, turns);
            let before = world_cell(&project, id, IVec3::new(3, 4, 5));
            let mut copy = project.clone();
            resize_object(&mut copy, id, IVec3::new(51, 47, 63));
            assert_eq!(world_cell(&copy, id, IVec3::new(8, 7, 5)), before);
            trim_object(&mut copy, id);
            assert_eq!(copy.object(id).unwrap().grid.size(), IVec3::ONE);
            assert_eq!(world_cell(&copy, id, IVec3::ZERO), before);
        }
        let _ = before;
    }

    #[test]
    fn mirror_and_fill() {
        let mut project = Project::new();
        let grid = &mut project.objects[0].grid;
        apply(grid, [IVec3::new(0, 0, 0)], Mode::Add, 57, [true, true, false]);
        assert_eq!(grid.count(), 4);
        apply(grid, box_cells(IVec3::ZERO, IVec3::new(39, 0, 0)), Mode::Add, 57, [false; 3]);
        let solid = Fill {
            pattern: Pattern::Solid,
            scope: Scope::SameColor,
            colors: &[60],
            seed: 0,
            scale: 8.0,
            detail: 1,
            mirror: [false; 3],
        };
        assert!(fill(grid, IVec3::ZERO, &solid));
        assert_eq!(grid.get(IVec3::new(39, 0, 0)), 60);
        assert_eq!(grid.get(IVec3::new(0, 39, 0)), 57);
    }

    #[test]
    fn brush_sizes() {
        assert_eq!(brush_cells(IVec3::ZERO, 1, true), vec![IVec3::ZERO]);
        assert_eq!(brush_cells(IVec3::ZERO, 3, false).len(), 27);
        assert!(brush_cells(IVec3::ZERO, 5, true).len() < 125);
        assert_eq!(line_cells(IVec3::ZERO, IVec3::new(4, 2, 0)).len(), 5);
    }

    #[test]
    fn assigning_a_material_moves_voxels() {
        let (mut project, id) = one_voxel();
        let color = project.palette[57];
        let slot = assign_material(&mut project, 57, Material::Brick).unwrap();
        assert_eq!(teardown::material_of(slot), Material::Brick);
        assert_eq!(project.palette[slot as usize], color);
        assert_eq!(project.object(id).unwrap().grid.get(IVec3::new(3, 4, 5)), slot);
    }

    #[test]
    fn import_keeps_colour_and_material() {
        let (mut project, _) = one_voxel();
        let (mut source, sid) = one_voxel();
        source.palette[57] = [1, 2, 3, 255];
        let (ids, approximated) = import_objects(&mut project, &source);
        assert_eq!(approximated, 0);
        let v = project.object(ids[0]).unwrap().grid.get(IVec3::new(3, 4, 5));
        assert_ne!(v, 57);
        assert_eq!(teardown::material_of(v), Material::Wood);
        assert_eq!(project.palette[v as usize], [1, 2, 3, 255]);
        assert_ne!(project.palette[57], [1, 2, 3, 255]);
        let _ = sid;
    }

    #[test]
    fn moving_a_region_replaces_what_it_lands_on() {
        let mut grid = Grid::new(IVec3::splat(8));
        grid.set(IVec3::new(1, 1, 1), 5);
        grid.set(IVec3::new(2, 1, 1), 6);
        grid.set(IVec3::new(3, 1, 1), 7);
        // Move the first two one cell along X; they land on the third.
        let mut selected = Grid::new(IVec3::splat(8));
        selected.fill_box(IVec3::new(1, 1, 1), IVec3::new(2, 1, 1), 1);
        assert_eq!(selected.count(), 2);
        let moved = shift_selected(&grid, &selected, IVec3::X);
        assert_eq!(moved.get(IVec3::new(1, 1, 1)), 0);
        assert_eq!(moved.get(IVec3::new(2, 1, 1)), 5);
        assert_eq!(moved.get(IVec3::new(3, 1, 1)), 6);
        assert_eq!(moved.count(), 2);
        // The original is untouched, and a zero move changes nothing.
        assert_eq!(grid.count(), 3);
        selected.fill_box(IVec3::splat(-4), IVec3::splat(40), 1);
        assert_eq!(selected.count(), 512);
        assert!(shift_selected(&grid, &selected, IVec3::ZERO) == grid);
        // A selection need not be a box.
        let mut some = Grid::new(IVec3::splat(8));
        some.set(IVec3::new(1, 1, 1), 1);
        some.set(IVec3::new(3, 1, 1), 1);
        let moved = shift_selected(&grid, &some, IVec3::Y);
        assert_eq!(moved.get(IVec3::new(2, 1, 1)), 6);
        assert_eq!((moved.get(IVec3::new(1, 2, 1)), moved.get(IVec3::new(3, 2, 1))), (5, 7));
        let out = repeat(&grid, Some(&some), IVec3::Z, 1).unwrap();
        assert_eq!(out.grid.count(), 5);
    }

    #[test]
    fn mirroring_copies_one_side_and_grows_the_grid() {
        let mut grid = Grid::new(IVec3::splat(4));
        grid.set(IVec3::new(0, 0, 0), 1);
        grid.set(IVec3::new(3, 0, 0), 2);
        // About the middle: the low side replaces the high one.
        let middle = Plane { axis: 0, twice: 4, from_high: false };
        let out = mirror(&grid, None, middle, true).unwrap();
        assert_eq!((out.grid.get(IVec3::new(0, 0, 0)), out.grid.get(IVec3::new(3, 0, 0))), (1, 1));
        assert_eq!(out.shift, IVec3::ZERO);
        // The other direction.
        let out = mirror(&grid, None, Plane { from_high: true, ..middle }, true).unwrap();
        assert_eq!(out.grid.get(IVec3::new(0, 0, 0)), 2);
        // About the low face, which needs room below.
        let low = Plane { axis: 0, twice: 0, from_high: true };
        let out = mirror(&grid, None, low, true).unwrap();
        assert_eq!(out.grid.size().x, 8);
        assert_eq!(out.shift, IVec3::new(4, 0, 0));
        assert_eq!(out.grid.count(), 4);
        assert_eq!(out.grid.get(IVec3::new(0, 0, 0)), 2);
        // Through a layer of voxels, that layer stays single.
        let through = Plane { axis: 0, twice: 7, from_high: false };
        let out = mirror(&grid, None, through, true).unwrap();
        assert_eq!(out.grid.count(), 3);
        assert_eq!(out.grid.get(IVec3::new(6, 0, 0)), 1);
        // Nothing on the side to be copied.
        assert!(mirror(&grid, None, Plane { axis: 0, twice: -2, from_high: false }, true).is_none());
    }

    #[test]
    fn repeating_places_copies_and_keeps_the_object_still() {
        let (mut project, id) = one_voxel();
        let at = IVec3::new(3, 4, 5);
        let before = world_cell(&project, id, at);
        let out = repeat(&project.object(id).unwrap().grid, None, IVec3::new(-2, 0, 0), 3).unwrap();
        assert_eq!(out.grid.count(), 4);
        assert_eq!(out.shift, IVec3::new(3, 0, 0));
        assert_eq!(out.dropped, 0);
        let shift = out.shift;
        set_grid(&mut project, id, out.grid, shift);
        assert_eq!(world_cell(&project, id, at + shift), before);
        // An object cannot grow past the limit.
        let mut grid = Grid::new(IVec3::new(MAX_DIM, 1, 1));
        grid.set(IVec3::ZERO, 1);
        let out = repeat(&grid, None, IVec3::new(200, 0, 0), 2).unwrap();
        assert_eq!((out.grid.size().x, out.grid.count(), out.dropped), (MAX_DIM, 2, 1));
    }

    #[test]
    fn merge_combines_objects() {
        let (mut project, id) = one_voxel();
        let copy = duplicate_object(&mut project, id).unwrap();
        assert_ne!(copy, id);
        let merged = merge_visible(&mut project).unwrap();
        assert_eq!(project.objects.len(), 1);
        assert_eq!(project.object(merged).unwrap().grid.count(), 2);
        assert!(!delete_object(&mut project, merged));
    }
}
