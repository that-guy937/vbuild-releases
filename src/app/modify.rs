//! The Mirror and Repeat tools: their settings, previews and guides in the view.
//! Both work on the selected voxels, or on the whole object without a selection.

use std::sync::Arc;

use eframe::egui::{Pos2, Rect};
use glam::{IVec3, Mat4, Vec3};
use vbuild::model::{Grid, MAX_DIM, Object, Placement};
use vbuild::ops::{self, Plane, Rebuilt, Region};
use vbuild::raycast;

use super::renderer::{Ghost, Lines};
use super::viewport::box_lines;
use super::{Tool, VBuildApp};

/// Mesh cache keys for the previews, far from any object id.
const ADDED_ID: u64 = u64::MAX;
const REMOVED_ID: u64 = u64::MAX - 1;
/// How many of the copies get an outline of their own.
const OUTLINED: u32 = 64;

pub struct Modify {
    pub plane: Plane,
    /// Mirroring removes what was where the reflection goes.
    pub replace: bool,
    /// Object the mirror plane was placed on; 0 to place it again.
    placed_for: u64,
    /// Repeat along this axis, towards the higher coordinates when `forward`.
    pub axis: usize,
    pub forward: bool,
    pub count: u32,
    /// Empty cells between copies; negative makes them overlap.
    pub gap: i32,
    preview: Option<Preview>,
    /// The object, grid size and grid origin last seen, to notice the grid being resized.
    seen: (u64, IVec3, IVec3),
    /// The state just applied, which is not previewed again.
    done: Option<Key>,
}

impl Default for Modify {
    fn default() -> Self {
        Self {
            plane: Plane { axis: 0, twice: 0, from_high: false },
            replace: true,
            placed_for: 0,
            axis: 0,
            forward: true,
            count: 1,
            gap: 0,
            preview: None,
            seen: (0, IVec3::ZERO, IVec3::ZERO),
            done: None,
        }
    }
}

/// Everything a preview depends on.
#[derive(Clone, Copy, PartialEq)]
struct Key {
    tool: Tool,
    object: u64,
    version: u64,
    region: Option<Region>,
    plane: Plane,
    replace: bool,
    step: IVec3,
    count: u32,
}

struct Preview {
    key: Key,
    result: Option<Rebuilt>,
    /// New and recoloured voxels, and those that would go, in the result's cells.
    added: Arc<Grid>,
    removed: Arc<Grid>,
    changes: bool,
}

pub fn is_modify(tool: Tool) -> bool {
    matches!(tool, Tool::Mirror | Tool::Repeat)
}

/// The voxels that differ between an object and what it would become.
fn difference(old: &Grid, new: &Rebuilt) -> (Grid, Grid, bool) {
    let size = new.grid.size();
    let (mut added, mut removed) = (Grid::new(size), Grid::new(size));
    for (p, v) in new.grid.voxels() {
        if old.get(p - new.shift) != v {
            added.set(p, v);
        }
    }
    for (p, v) in old.voxels() {
        if new.grid.get(p + new.shift) == 0 {
            removed.set(p + new.shift, v);
        }
    }
    let changes = added.count() > 0 || removed.count() > 0;
    (added, removed, changes)
}

impl VBuildApp {
    fn modify_object(&self) -> Option<&Object> {
        self.project.object(self.selected).filter(|o| !self.project.is_hidden(o))
    }

    /// The selected voxels of the current object, if there are any.
    pub(super) fn modify_region(&self) -> Option<Region> {
        self.voxel_selection
            .filter(|s| s.object == self.selected)
            .map(|s| (s.lo, s.hi))
    }

    /// Bounds of what is being mirrored or repeated, falling back to the whole grid.
    pub(super) fn modify_source(&self) -> Option<Region> {
        let object = self.modify_object()?;
        let region = self.modify_region();
        ops::source_bounds(&object.grid, region)
            .or(region)
            .or(Some((IVec3::ZERO, object.grid.size() - IVec3::ONE)))
    }

    /// Puts the mirror plane square to `axis` on the far edge of the voxels.
    pub(super) fn place_plane(&mut self, axis: usize) {
        let Some((_, hi)) = self.modify_source() else { return };
        self.modify.plane = Plane { axis, twice: 2 * (hi[axis] + 1), from_high: false };
        self.modify.placed_for = self.selected;
    }

    /// How far each repeat is from the one before.
    fn repeat_step(&self) -> IVec3 {
        let Some((lo, hi)) = self.modify_source() else { return IVec3::ZERO };
        let axis = self.modify.axis;
        let pitch = (hi[axis] - lo[axis] + 1 + self.modify.gap).max(1);
        let mut step = IVec3::ZERO;
        step[axis] = if self.modify.forward { pitch } else { -pitch };
        step
    }

    fn modify_key(&self) -> Option<Key> {
        if !is_modify(self.tool) {
            return None;
        }
        let object = self.modify_object()?;
        let mirror = self.tool == Tool::Mirror;
        Some(Key {
            tool: self.tool,
            object: object.id,
            version: object.grid.version(),
            region: self.modify_region(),
            // Settings of the other tool must not make the preview stale.
            plane: if mirror { self.modify.plane } else { Plane { axis: 0, twice: 0, from_high: false } },
            replace: mirror && self.modify.replace,
            step: if mirror { IVec3::ZERO } else { self.repeat_step() },
            count: if mirror { 0 } else { self.modify.count },
        })
    }

    /// Keeps the mirror plane on the same spot when the object's grid changes size,
    /// which renumbers the cells.
    fn follow_resize(&mut self) {
        let Some(object) = self.project.object(self.selected) else { return };
        let (rot, size) = (object.local.rot, object.grid.size());
        let origin = object.local.pos - rot.apply(size / 2);
        let (id, old_size, old_origin) = self.modify.seen;
        if id == object.id && size != old_size {
            let shift = rot.transpose().apply(old_origin - origin);
            self.modify.plane.twice += 2 * shift[self.modify.plane.axis];
        }
        self.modify.seen = (object.id, size, origin);
    }

    /// Recomputes the preview if anything it depends on has changed, and says
    /// whether it did.
    pub(super) fn refresh_preview(&mut self) -> bool {
        self.follow_resize();
        if is_modify(self.tool) && self.modify.placed_for != self.selected {
            self.place_plane(self.modify.plane.axis);
        }
        let Some(key) = self.modify_key() else {
            return self.modify.preview.take().is_some();
        };
        if self.modify.preview.as_ref().is_some_and(|p| p.key == key) {
            return false;
        }
        let Some(object) = self.project.object(key.object) else { return false };
        let result = match key.tool {
            Tool::Mirror => ops::mirror(&object.grid, key.region, key.plane, key.replace),
            _ => ops::repeat(&object.grid, key.region, key.step, key.count),
        };
        let (added, removed, changes) = match &result {
            Some(result) => difference(&object.grid, result),
            None => (Grid::new(IVec3::ONE), Grid::new(IVec3::ONE), false),
        };
        self.modify.preview = Some(Preview {
            key,
            result,
            added: Arc::new(added),
            removed: Arc::new(removed),
            changes,
        });
        true
    }

    /// The preview, unless it is out of date or has just been applied.
    fn current_preview(&self) -> Option<&Preview> {
        let preview = self.modify.preview.as_ref()?;
        (is_modify(self.tool) && self.modify.done != Some(preview.key)).then_some(preview)
    }

    pub(super) fn can_apply(&self) -> bool {
        self.current_preview().is_some_and(|p| p.changes)
    }

    pub(super) fn apply_modify(&mut self) {
        self.refresh_preview();
        if !self.can_apply() {
            return;
        }
        let Some(preview) = self.modify.preview.take() else { return };
        let (Some(result), key) = (preview.result, preview.key) else { return };
        let (shift, dropped, grid) = (result.shift, result.dropped, result.grid);
        self.edit(|p| {
            ops::set_grid(p, key.object, grid, shift);
            true
        });
        // Cell coordinates moved if the object had to grow.
        if let Some(s) = &mut self.voxel_selection
            && s.object == key.object
        {
            s.lo += shift;
            s.hi += shift;
        }
        self.follow_resize();
        self.modify.done = self.modify_key();
        let what = if key.tool == Tool::Mirror { "Mirrored" } else { "Repeated" };
        self.status = if dropped > 0 {
            format!("{what}; {dropped} voxels were left out because an object is at most {MAX_DIM} on a side")
        } else {
            what.into()
        };
    }

    /// A click or drag in the view: a face places the mirror plane, or says which
    /// way to repeat.
    pub(super) fn aim_modify(&mut self, pos: Pos2, rect: Rect, walls: bool) {
        let Some(object) = self.modify_object() else { return };
        let place = self.project.placement(object);
        let (origin, dir) = self.camera.ray(pos, rect);
        let (origin, dir) = (place.world_to_grid(origin), place.world_dir_to_grid(dir));
        let hit = if walls {
            raycast::walls(&object.grid, origin, dir)
        } else {
            raycast::voxels(&object.grid, origin, dir)
        };
        let Some(hit) = hit.filter(|h| h.normal != IVec3::ZERO) else { return };
        let axis = if hit.normal.x != 0 { 0 } else if hit.normal.y != 0 { 1 } else { 2 };
        let up = hit.normal[axis] > 0;
        // A wall's cell lies outside the object and its normal points back in.
        let boundary = hit.voxel[axis] + i32::from(up);
        let outward = up != walls;
        match self.tool {
            Tool::Mirror => {
                self.modify.plane = Plane { axis, twice: 2 * boundary, from_high: !outward };
                self.modify.placed_for = self.selected;
            }
            _ => {
                self.modify.axis = axis;
                self.modify.forward = outward;
            }
        }
        self.modify.done = None;
    }

    /// Forget what was last applied, so that its preview may show again.
    pub(super) fn reset_modify(&mut self) {
        self.modify.done = None;
    }

    pub(super) fn modify_ghosts(&self) -> Vec<Ghost> {
        let Some(preview) = self.current_preview() else { return Vec::new() };
        let Some(result) = &preview.result else { return Vec::new() };
        let Some(object) = self.project.object(preview.key.object) else { return Vec::new() };
        let place = self.project.placement(object);
        let model = place.matrix() * Mat4::from_translation(-result.shift.as_vec3());
        let rotation = place.transform.rot.to_mat3();
        [
            (ADDED_ID, &preview.added, [0.55, 0.8, 1.0, 0.25]),
            (REMOVED_ID, &preview.removed, [1.0, 0.15, 0.1, 0.85]),
        ]
        .into_iter()
        .filter(|(_, grid, _)| grid.count() > 0)
        .map(|(id, grid, tint)| Ghost { id, grid: grid.clone(), model, rotation, tint })
        .collect()
    }

    /// The mirror plane, or outlines of where the copies will be.
    pub(super) fn modify_guides(
        &self,
        place: &Placement,
        lines: &mut Vec<Lines>,
        sheets: &mut Vec<Lines>,
    ) {
        let Some((lo, hi)) = self.modify_source() else { return };
        match self.tool {
            Tool::Mirror => {
                let Plane { axis, twice, .. } = self.modify.plane;
                let at = twice as f32 * 0.5;
                let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                let margin = 2.0;
                // Just big enough to frame the voxels being mirrored.
                let near = |a: bool, b: bool| {
                    let mut p = Vec3::ZERO;
                    p[axis] = at;
                    p[u] = if a { hi[u] as f32 + 1.0 + margin } else { lo[u] as f32 - margin };
                    p[v] = if b { hi[v] as f32 + 1.0 + margin } else { lo[v] as f32 - margin };
                    place.grid_to_world(p).to_array()
                };
                let ring = [near(false, false), near(true, false), near(true, true), near(false, true)];
                let mut color = [0.2, 0.2, 0.2, 0.22];
                color[axis] = 1.0;
                sheets.push(Lines {
                    points: [0, 1, 2, 0, 2, 3].map(|i| ring[i]).to_vec(),
                    color,
                    on_top: false,
                });
                color[3] = 0.95;
                lines.push(Lines {
                    points: [0, 1, 1, 2, 2, 3, 3, 0].map(|i| ring[i]).to_vec(),
                    color,
                    on_top: true,
                });
            }
            _ => {
                if self.current_preview().is_none() {
                    return;
                }
                let step = self.repeat_step();
                let mut points = Vec::new();
                for i in 1..=self.modify.count.min(OUTLINED) as i32 {
                    box_lines(place, lo + step * i, hi + step * i, 0.02, &mut points);
                }
                lines.push(Lines { points, color: [0.55, 0.8, 1.0, 0.7], on_top: false });
            }
        }
    }
}
