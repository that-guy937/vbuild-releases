//! The 3D view: camera control, the editing tools and their previews.

use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, CursorIcon, Event, FontId, MouseWheelUnit, PointerButton, Pos2, Rect,
    Sense, Stroke as Line, vec2,
};
use glam::{IVec3, Mat4, Vec3};
use vbuild::fill::{self, Fill, Pattern};
use vbuild::model::{Grid, Placement, Project};
use vbuild::ops::{self, Mode};
use vbuild::raycast::{self, Hit};

use super::modify::is_modify;
use super::renderer::{DrawObject, Lines, Scene};
use super::select::{SelectBy, VoxelSelection};
use super::{Shape, Tool, VBuildApp, theme};

/// A mouse drag that is editing the document.
pub struct Stroke {
    before: Project,
    tool: Tool,
    shape: Shape,
    object: u64,
    changed: bool,
    /// The grid when the stroke began. Brush strokes pick against this, so
    /// new voxels do not pile up towards the camera.
    base: Arc<Grid>,
    anchor: IVec3,
    current: IVec3,
    normal: IVec3,
    /// Position of the clicked face along the normal, for box and line drags.
    plane: f32,
    /// Extra layers chosen with the mouse wheel.
    depth: i32,
    wheel: f32,
    last: Option<(IVec3, IVec3)>,
    // Moving objects.
    start_point: Vec3,
    plane_normal: Vec3,
    vertical_only: bool,
    applied: IVec3,
    /// Started with Alt: the tool works on the walls of the object's box.
    walls: bool,
    /// What is being moved, for Move Voxels.
    selection: Option<VoxelSelection>,
}

/// Which cell a tool would act on, and the face normal that was hit.
type Target = (IVec3, IVec3);

fn mode_of(tool: Tool) -> Mode {
    match tool {
        Tool::Erase => Mode::Erase,
        Tool::Paint => Mode::Paint,
        _ => Mode::Add,
    }
}

/// Tools that drag something to a new place, rather than editing cells.
fn moves(tool: Tool) -> bool {
    matches!(tool, Tool::Move | Tool::MoveVoxels)
}

/// Tools that can be aimed at the walls of the object with Alt.
fn uses_walls(tool: Tool) -> bool {
    matches!(
        tool,
        Tool::Attach
            | Tool::Erase
            | Tool::Paint
            | Tool::Fill
            | Tool::SelectVoxels
            | Tool::Mirror
            | Tool::Repeat
    )
}

fn axis_of(normal: IVec3) -> usize {
    if normal.x != 0 {
        0
    } else if normal.y != 0 {
        1
    } else {
        2
    }
}

/// Picks the cell the current tool would affect.
fn pick_target(
    grid: &Grid,
    tool: Tool,
    origin: Vec3,
    dir: Vec3,
    walls: bool,
) -> Option<(Target, Hit)> {
    if walls {
        // The cell touching the wall the ray leaves through, whatever the tool.
        return raycast::walls(grid, origin, dir).map(|hit| ((hit.adjacent(), hit.normal), hit));
    }
    match raycast::voxels(grid, origin, dir) {
        Some(hit) => {
            // Starting inside a voxel gives no face to build against.
            if tool == Tool::Attach {
                (hit.normal != IVec3::ZERO).then(|| ((hit.adjacent(), hit.normal), hit))
            } else {
                Some(((hit.voxel, hit.normal), hit))
            }
        }
        None if tool == Tool::Attach => {
            raycast::floor(grid, origin, dir).map(|hit| ((hit.adjacent(), hit.normal), hit))
        }
        None => None,
    }
}

/// Moves a brush so that attaching rests it on the surface instead of half inside.
fn brush_centre(cell: IVec3, normal: IVec3, size: i32, tool: Tool) -> IVec3 {
    if tool != Tool::Attach {
        return cell;
    }
    let axis = axis_of(normal);
    let mut centre = cell;
    centre[axis] += if normal[axis] > 0 { (size - 1) / 2 } else { -(size / 2) };
    centre
}

/// Edges of the box covering cells `a` to `b` of a grid, in world space.
pub(super) fn box_lines(place: &Placement, a: IVec3, b: IVec3, grow: f32, out: &mut Vec<[f32; 3]>) {
    let lo = a.min(b).as_vec3() - Vec3::splat(grow);
    let hi = (a.max(b) + IVec3::ONE).as_vec3() + Vec3::splat(grow);
    let corner = |i: usize| {
        let p = Vec3::new(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        );
        place.grid_to_world(p).to_array()
    };
    for i in 0..8 {
        for bit in [1, 2, 4] {
            if i & bit == 0 {
                out.push(corner(i));
                out.push(corner(i | bit));
            }
        }
    }
}

impl VBuildApp {
    /// The ray under the pointer in the selected object's grid coordinates.
    fn grid_ray(&self, pos: Pos2, rect: Rect) -> Option<(Placement, Vec3, Vec3)> {
        let object = self.project.object(self.selected)?;
        if self.project.is_hidden(object) {
            return None;
        }
        let place = self.project.placement(object);
        let (origin, dir) = self.camera.ray(pos, rect);
        Some((place, place.world_to_grid(origin), place.world_dir_to_grid(dir)))
    }

    /// Nearest voxel of any visible object: `(object id, palette index, hit, world point)`.
    fn pick_any(&self, pos: Pos2, rect: Rect) -> Option<(u64, u8, Hit, Vec3)> {
        let (origin, dir) = self.camera.ray(pos, rect);
        self.project
            .objects
            .iter()
            .filter(|o| !self.project.is_hidden(o))
            .filter(|o| self.settings.show_others || o.id == self.selected)
            .filter_map(|o| {
                let place = self.project.placement(o);
                let hit = raycast::voxels(
                    &o.grid,
                    place.world_to_grid(origin),
                    place.world_dir_to_grid(dir),
                )?;
                Some((o.id, o.grid.get(hit.voxel), hit, origin + dir * hit.distance))
            })
            .min_by(|a, b| a.2.distance.total_cmp(&b.2.distance))
    }

    /// Applies the Fill tool to the voxel under the pointer.
    fn fill_at(&mut self, pos: Pos2, rect: Rect, walls: bool) {
        let Some((_, origin, dir)) = self.grid_ray(pos, rect) else { return };
        let colors: Vec<u8> = match self.fill_pattern {
            Pattern::Solid => vec![self.color],
            _ => self.fill_mix.iter().copied().collect(),
        };
        if colors.is_empty() {
            self.status = "Add colours to the mix first: Shift or Ctrl + click the palette".into();
            return;
        }
        let settings = Fill {
            pattern: self.fill_pattern,
            scope: self.fill_scope,
            colors: &colors,
            seed: self.fill_seed,
            scale: self.noise_scale,
            detail: self.noise_detail,
            mirror: self.mirror,
        };
        let selected = self.selected;
        self.edit(|project| {
            let Some(object) = project.object_mut(selected) else { return false };
            let start = if walls {
                raycast::walls(&object.grid, origin, dir).map(|hit| hit.adjacent())
            } else {
                raycast::voxels(&object.grid, origin, dir).map(|hit| hit.voxel)
            };
            let Some(start) = start else { return false };
            fill::fill(&mut object.grid, start, &settings)
        });
    }

    fn begin_stroke(&mut self, pos: Pos2, rect: Rect, alt: bool, ctrl: bool, shift: bool) {
        self.flush_edit();
        self.status.clear();
        // Ctrl + click takes a colour, whatever the tool.
        let tool = if ctrl { Tool::Pick } else { self.tool };
        let walls = alt && uses_walls(tool);
        match tool {
            Tool::Pick => {
                if let Some((_, index, _, _)) = self.pick_any(pos, rect) {
                    self.color = index;
                    self.status = format!("Picked colour {index}");
                }
                return;
            }
            Tool::Select => {
                if let Some((id, ..)) = self.pick_any(pos, rect) {
                    self.selected = id;
                }
                return;
            }
            Tool::Fill => {
                self.fill_at(pos, rect, walls);
                return;
            }
            Tool::Mirror | Tool::Repeat => {
                self.aim_modify(pos, rect, walls);
                return;
            }
            _ => {}
        }

        let before = self.project.clone();
        let mut stroke = Stroke {
            before,
            tool,
            shape: match (tool, self.select_by) {
                (Tool::SelectVoxels, SelectBy::Brush) => Shape::Brush,
                (Tool::SelectVoxels, _) => Shape::Box,
                _ => self.shape,
            },
            object: self.selected,
            changed: false,
            base: Arc::new(Grid::new(IVec3::ONE)),
            anchor: IVec3::ZERO,
            current: IVec3::ZERO,
            normal: IVec3::Z,
            plane: 0.0,
            depth: 0,
            wheel: 0.0,
            last: None,
            start_point: Vec3::ZERO,
            plane_normal: Vec3::Z,
            vertical_only: shift,
            applied: IVec3::ZERO,
            walls,
            selection: None,
        };

        if tool == Tool::MoveVoxels {
            let Some(selection) = self.selection().cloned() else {
                self.status = "Select some voxels first with Select Voxels".into();
                return;
            };
            let Some(object) = self.project.object(self.selected) else { return };
            let place = self.project.placement(object);
            let middle = (selection.lo.as_vec3() + (selection.hi + IVec3::ONE).as_vec3()) * 0.5;
            let middle = place.grid_to_world(middle);
            // Drag over the ground, unless the camera looks along it.
            let (origin, dir) = self.camera.ray(pos, rect);
            let facing = Vec3::new(dir.x, dir.y, 0.0).normalize_or(Vec3::Y);
            let normal = if shift || dir.z.abs() < 0.25 { facing } else { Vec3::Z };
            let denom = dir.dot(normal);
            if denom.abs() < 1e-3 {
                return;
            }
            let t = (middle - origin).dot(normal) / denom;
            if t <= 0.0 {
                return;
            }
            stroke.base = object.grid.clone();
            stroke.selection = Some(selection);
            stroke.start_point = origin + dir * t;
            stroke.plane_normal = normal;
            self.stroke = Some(stroke);
            return;
        }

        if tool == Tool::Move {
            let Some((id, _, _, point)) = self.pick_any(pos, rect) else { return };
            self.selected = id;
            stroke.object = id;
            stroke.start_point = point;
            // Drag over the ground, unless the camera looks along it.
            let (_, dir) = self.camera.ray(pos, rect);
            let facing = Vec3::new(dir.x, dir.y, 0.0).normalize_or(Vec3::Y);
            stroke.plane_normal = if shift || dir.z.abs() < 0.25 { facing } else { Vec3::Z };
            self.stroke = Some(stroke);
            return;
        }

        let Some(object) = self.project.object(self.selected) else { return };
        stroke.base = object.grid.clone();
        let Some((_, origin, dir)) = self.grid_ray(pos, rect) else {
            self.status = "The selected object is hidden".into();
            return;
        };
        if tool == Tool::SelectVoxels {
            if self.select_by == SelectBy::Colour {
                self.select_colour(origin, dir, walls, shift);
                return;
            }
            // Without Shift a new selection replaces the old one, so clicking away
            // from the object clears it.
            if !shift {
                self.voxel_selection = None;
            }
            // The brush can start off the object and be dragged onto it.
            if self.select_by == SelectBy::Brush {
                self.stroke = Some(stroke);
                return;
            }
        }
        let Some(((cell, normal), hit)) = pick_target(&stroke.base, tool, origin, dir, walls)
        else {
            return;
        };
        if !stroke.base.contains(cell) {
            self.status = "That is outside the object. Enlarge it on the Object tab.".into();
            return;
        }
        stroke.anchor = cell;
        stroke.current = cell;
        stroke.normal = if normal == IVec3::ZERO { IVec3::Z } else { normal };
        let axis = axis_of(stroke.normal);
        // The surface of the face that was clicked.
        stroke.plane = if hit.floor {
            0.0
        } else {
            (hit.voxel[axis] + i32::from(stroke.normal[axis] > 0)) as f32
        };
        self.stroke = Some(stroke);
    }

    fn update_stroke(&mut self, pos: Pos2, rect: Rect) {
        let Some(mut stroke) = self.stroke.take() else { return };
        if stroke.tool == Tool::Move {
            self.drag_object(&mut stroke, pos, rect);
        } else if stroke.tool == Tool::MoveVoxels {
            self.drag_voxels(&mut stroke, pos, rect);
        } else if let Some((_, origin, dir)) = self.grid_ray(pos, rect) {
            match stroke.shape {
                Shape::Brush => self.paint_brush(&mut stroke, origin, dir),
                Shape::Box | Shape::Line => {
                    let axis = axis_of(stroke.normal);
                    if dir[axis].abs() > 1e-5 {
                        let t = (stroke.plane - origin[axis]) / dir[axis];
                        if t > 0.0 {
                            let mut cell = (origin + dir * t).floor().as_ivec3();
                            cell[axis] = stroke.anchor[axis];
                            stroke.current =
                                cell.clamp(IVec3::ZERO, stroke.base.size() - IVec3::ONE);
                        }
                    }
                }
            }
        }
        self.stroke = Some(stroke);
    }

    /// How far the pointer has taken the grabbed point across its plane, in world space.
    fn drag_offset(&self, stroke: &Stroke, pos: Pos2, rect: Rect) -> Option<Vec3> {
        let (origin, dir) = self.camera.ray(pos, rect);
        let denom = dir.dot(stroke.plane_normal);
        if denom.abs() < 1e-3 {
            return None;
        }
        let t = (stroke.start_point - origin).dot(stroke.plane_normal) / denom;
        if t <= 0.0 {
            return None;
        }
        let delta = origin + dir * t - stroke.start_point;
        Some(if stroke.vertical_only { Vec3::new(0.0, 0.0, delta.z) } else { delta })
    }

    /// Moves the selected voxels with the pointer, as one undo step.
    fn drag_voxels(&mut self, stroke: &mut Stroke, pos: Pos2, rect: Rect) {
        let Some(offset) = self.drag_offset(stroke, pos, rect) else { return };
        let Some(object) = self.project.object(stroke.object) else { return };
        let place = self.project.placement(object);
        let Some(selection) = &stroke.selection else { return };
        let (lo, hi) = (selection.lo, selection.hi);
        // They stay inside the object, so nothing is lost off its edge.
        let delta = place
            .world_dir_to_grid(offset)
            .round()
            .as_ivec3()
            .clamp(-lo, stroke.base.size() - IVec3::ONE - hi);
        if delta == stroke.applied {
            return;
        }
        let moved = ops::shift_selected(&stroke.base, &selection.mask, delta);
        if let Some(object) = self.project.object_mut(stroke.object) {
            object.grid = Arc::new(moved);
        }
        stroke.applied = delta;
        stroke.changed = delta != IVec3::ZERO;
        self.voxel_selection = selection.moved(delta, stroke.base.size());
    }

    fn drag_object(&mut self, stroke: &mut Stroke, pos: Pos2, rect: Rect) {
        let Some(delta) = self.drag_offset(stroke, pos, rect) else { return };
        let delta = delta.round().as_ivec3().clamp(IVec3::splat(-2048), IVec3::splat(2048));
        if delta != stroke.applied {
            ops::move_object(&mut self.project, stroke.object, delta - stroke.applied);
            stroke.applied = delta;
            stroke.changed = delta != IVec3::ZERO;
        }
    }

    fn paint_brush(&mut self, stroke: &mut Stroke, origin: Vec3, dir: Vec3) {
        let Some(((cell, normal), _)) =
            pick_target(&stroke.base, stroke.tool, origin, dir, stroke.walls)
        else {
            stroke.last = None;
            return;
        };
        if !stroke.base.contains(cell) || stroke.last == Some((cell, normal)) {
            return;
        }
        // Join up with the previous cell when both lie on the same surface.
        let axis = axis_of(normal);
        let path = match stroke.last {
            Some((last, n)) if n == normal && last[axis] == cell[axis] => ops::line_cells(last, cell),
            _ => vec![cell],
        };
        stroke.last = Some((cell, normal));
        stroke.current = cell;
        stroke.normal = if normal == IVec3::ZERO { stroke.normal } else { normal };
        let (size, round) = (self.brush_size, self.brush_round);
        let cells = path.into_iter().flat_map(|c| {
            ops::brush_cells(brush_centre(c, stroke.normal, size, stroke.tool), size, round)
        });
        if stroke.tool == Tool::SelectVoxels {
            // The brush takes voxels, not the empty cells around them.
            let voxels = cells.filter(|p| stroke.base.get(*p) != 0);
            let current = self.voxel_selection.take();
            self.voxel_selection =
                VoxelSelection::with_cells(current, stroke.object, stroke.base.size(), voxels);
        } else if let Some(object) = self.project.object_mut(stroke.object) {
            stroke.changed |= ops::apply(
                &mut object.grid,
                cells,
                mode_of(stroke.tool),
                self.color,
                self.mirror,
            );
        }
    }

    /// The far corner or end point of a box or line drag.
    fn drag_end(stroke: &Stroke) -> IVec3 {
        // Depth goes into the object, which for a wall is along its normal.
        let direction = if stroke.tool == Tool::Attach || stroke.walls { 1 } else { -1 };
        let end = stroke.current + stroke.normal * (stroke.depth * direction);
        end.clamp(IVec3::ZERO, stroke.base.size() - IVec3::ONE)
    }

    /// Applies anything still pending and records the undo step.
    pub(super) fn finish_stroke(&mut self) {
        let Some(mut stroke) = self.stroke.take() else { return };
        if stroke.tool == Tool::SelectVoxels {
            // The brush has selected as it went; a box is added on release.
            if stroke.shape == Shape::Box {
                let end = Self::drag_end(&stroke);
                let current = self.voxel_selection.take();
                let size = stroke.base.size();
                self.voxel_selection =
                    VoxelSelection::with_box(current, stroke.object, size, stroke.anchor, end);
            }
            self.describe_selection();
            return;
        }
        if !moves(stroke.tool) && stroke.shape != Shape::Brush {
            // Drop the size readout shown during the drag.
            self.status.clear();
            let end = Self::drag_end(&stroke);
            let (size, round) = (self.brush_size, self.brush_round);
            let cells: Vec<IVec3> = if stroke.shape == Shape::Box {
                ops::box_cells(stroke.anchor, end).collect()
            } else {
                ops::line_cells(stroke.anchor, end)
                    .into_iter()
                    .flat_map(|c| ops::brush_cells(c, size, round))
                    .collect()
            };
            if let Some(object) = self.project.object_mut(stroke.object) {
                stroke.changed |= ops::apply(
                    &mut object.grid,
                    cells,
                    mode_of(stroke.tool),
                    self.color,
                    self.mirror,
                );
            }
        }
        if stroke.changed {
            self.history.commit(stroke.before);
        }
    }

    fn handle_input(&mut self, ui: &egui::Ui, response: &egui::Response, rect: Rect) {
        let (pointer, modifiers, pressed, down, delta, scroll) = ui.input(|i| {
            (
                i.pointer.latest_pos(),
                i.modifiers,
                i.pointer.button_pressed(PointerButton::Primary),
                i.pointer.button_down(PointerButton::Primary),
                i.pointer.delta(),
                i.smooth_scroll_delta().y,
            )
        });

        // Camera.
        if response.dragged_by(PointerButton::Secondary) {
            if modifiers.shift {
                self.camera.pan(delta, rect.height());
            } else {
                let speed = self.settings.orbit_speed;
                let flip = |on: bool| if on { -speed } else { speed };
                self.camera
                    .orbit(delta * vec2(flip(self.settings.invert_x), flip(self.settings.invert_y)));
            }
        }
        if response.dragged_by(PointerButton::Middle) {
            self.camera.pan(delta, rect.height());
        }

        // The wheel sets the depth of a box or line drag, and zooms otherwise.
        let dragging_shape = self
            .stroke
            .as_ref()
            .is_some_and(|s| !moves(s.tool) && s.shape != Shape::Brush);
        if dragging_shape {
            let notches: f32 = ui.input(|i| {
                i.events
                    .iter()
                    .filter_map(|e| match e {
                        Event::MouseWheel { unit, delta, .. } => Some(match unit {
                            MouseWheelUnit::Point => delta.y / 40.0,
                            _ => delta.y,
                        }),
                        _ => None,
                    })
                    .sum()
            });
            if let Some(stroke) = &mut self.stroke {
                stroke.wheel += notches;
                let steps = stroke.wheel.trunc();
                stroke.wheel -= steps;
                stroke.depth = (stroke.depth + steps as i32).clamp(0, 255);
            }
        } else if response.hovered() && scroll != 0.0 {
            let direction = if self.settings.invert_zoom { -1.0 } else { 1.0 };
            self.camera.zoom(scroll * direction * self.settings.zoom_speed);
        }

        // Tools.
        if let Some(pos) = pointer {
            if pressed && response.hovered() && self.dialog.is_none() && !self.menu_open {
                self.begin_stroke(pos, rect, modifiers.alt, modifiers.command, modifiers.shift);
            }
            // A quick click can press and release within one frame.
            if down || pressed {
                self.update_stroke(pos, rect);
            }
        }
        if !down {
            self.finish_stroke();
        }
    }

    /// Outlines for the grid, bounds, mirrors and the tool preview.
    fn guide_lines(
        &mut self,
        hover: Option<Pos2>,
        rect: Rect,
        alt: bool,
        sheets: &mut Vec<Lines>,
    ) -> Vec<Lines> {
        let mut lines = Vec::new();
        self.hover = None;
        if self.settings.show_other_bounds {
            let mut points = Vec::new();
            for o in &self.project.objects {
                if o.id != self.selected && !self.project.is_hidden(o) {
                    let place = self.project.placement(o);
                    box_lines(&place, IVec3::ZERO, o.grid.size() - IVec3::ONE, 0.0, &mut points);
                }
            }
            lines.push(Lines { points, color: [0.95, 0.7, 0.35, 0.4], on_top: false });
        }
        let Some(object) = self.project.object(self.selected) else { return lines };
        if self.project.is_hidden(object) {
            return lines;
        }
        let place = self.project.placement(object);
        let size = object.grid.size();
        let tool = self.stroke.as_ref().map_or(self.tool, |s| s.tool);
        let walls = self.stroke.as_ref().map_or(alt && uses_walls(tool), |s| s.walls);

        // Dark lines on a light background and the other way round.
        let ink = if theme::is_light(theme::current().theme.viewport) { 0.0 } else { 1.0 };
        let strength = self.settings.grid_opacity;
        if self.settings.show_grid {
            let step = if size.x.max(size.y) <= 64 { 1 } else { 8 };
            let (mut fine, mut coarse) = (Vec::new(), Vec::new());
            for (axis, other) in [(0usize, 1usize), (1, 0)] {
                let mut v = 0;
                while v <= size[axis] {
                    let mut a = Vec3::ZERO;
                    a[axis] = v as f32;
                    let mut b = a;
                    b[other] = size[other] as f32;
                    let target = if v % 8 == 0 || v == size[axis] { &mut coarse } else { &mut fine };
                    target.push(place.grid_to_world(a).to_array());
                    target.push(place.grid_to_world(b).to_array());
                    v = if v < size[axis] { (v + step).min(size[axis]) } else { v + 1 };
                }
            }
            let line = |alpha: f32| [ink, ink, ink, (alpha * strength).min(1.0)];
            lines.push(Lines { points: fine, color: line(0.07), on_top: false });
            lines.push(Lines { points: coarse, color: line(0.18), on_top: false });
        }
        if walls {
            // With Alt held, the walls of this box are what the tool works on.
            let mut points = Vec::new();
            box_lines(&place, IVec3::ZERO, size - IVec3::ONE, 0.0, &mut points);
            lines.push(Lines { points, color: [1.0, 0.8, 0.3, 0.8], on_top: true });
        } else if self.settings.show_bounds {
            let mut points = Vec::new();
            box_lines(&place, IVec3::ZERO, size - IVec3::ONE, 0.0, &mut points);
            lines.push(Lines { points, color: [0.35, 0.65, 1.0, 0.35], on_top: false });
        }
        if let Some(selection) = self.selection() {
            let mut points = Vec::new();
            box_lines(&place, selection.lo, selection.hi, 0.04, &mut points);
            lines.push(Lines { points, color: [1.0, 0.9, 0.3, 1.0], on_top: true });
        }

        for axis in (0..3).filter(|a| self.mirror[*a]) {
            let middle = size[axis] as f32 * 0.5;
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let corner = |a: bool, b: bool| {
                let mut p = Vec3::ZERO;
                p[axis] = middle;
                p[u] = if a { size[u] as f32 } else { 0.0 };
                p[v] = if b { size[v] as f32 } else { 0.0 };
                place.grid_to_world(p).to_array()
            };
            let ring = [(false, false), (true, false), (true, true), (false, true)];
            let points = (0..4)
                .flat_map(|i| {
                    let (a, b) = (ring[i], ring[(i + 1) % 4]);
                    [corner(a.0, a.1), corner(b.0, b.1)]
                })
                .collect();
            let mut color = [0.15, 0.15, 0.15, 0.8];
            color[axis] = 1.0;
            lines.push(Lines { points, color, on_top: false });
        }

        if is_modify(tool) {
            self.modify_guides(&place, &mut lines, sheets);
        }

        // What the next click, or the drag in progress, will affect.
        let mut cells: Option<(IVec3, IVec3)> = None;
        let mut inside = true;
        if let Some(stroke) = &self.stroke
            && !moves(stroke.tool)
            && stroke.shape != Shape::Brush
        {
            let end = Self::drag_end(stroke);
            cells = Some((stroke.anchor, end));
            let d = (end - stroke.anchor).abs() + IVec3::ONE;
            self.status = format!("{} x {} x {}  (wheel adds depth)", d.x, d.y, d.z);
        }
        if cells.is_none()
            && !moves(tool)
            && let Some(pos) = hover
            && let Some((_, origin, dir)) = self.grid_ray(pos, rect)
        {
            // While painting, follow the same snapshot the stroke picks against.
            let grid = self
                .stroke
                .as_ref()
                .map_or_else(|| self.project.object(self.selected).map(|o| &*o.grid), |s| {
                    Some(&*s.base)
                });
            let picked = grid.and_then(|g| {
                let aim = if matches!(tool, Tool::Attach) { Tool::Attach } else { Tool::Paint };
                pick_target(g, aim, origin, dir, walls)
            });
            if let Some(((cell, normal), _)) = picked {
                inside = (0..3).all(|a| cell[a] >= 0 && cell[a] < size[a]);
                self.hover = Some((cell, inside));
                let brush = match tool {
                    Tool::Attach | Tool::Erase | Tool::Paint => self.shape != Shape::Box,
                    Tool::SelectVoxels => self.select_by == SelectBy::Brush,
                    _ => false,
                };
                let n = if brush { self.brush_size } else { 1 };
                let normal = if normal == IVec3::ZERO { IVec3::Z } else { normal };
                let centre = brush_centre(cell, normal, n, tool);
                let lo = centre - IVec3::splat((n - 1) / 2);
                cells = Some((lo, lo + IVec3::splat(n - 1)));
            }
        }
        if let Some((a, b)) = cells {
            // Symmetry is for edits; aiming and selecting stay where they are.
            let symmetry = if is_modify(tool) || tool == Tool::SelectVoxels {
                [false; 3]
            } else {
                self.mirror
            };
            let color = match tool {
                _ if !inside => [1.0, 0.3, 0.3, 0.9],
                Tool::Erase => [1.0, 0.45, 0.4, 1.0],
                Tool::SelectVoxels => [1.0, 0.9, 0.3, 1.0],
                Tool::Attach | Tool::Paint | Tool::Fill => {
                    let c = self.project.palette[self.color as usize];
                    // Brighten so dark colours still show against the scene.
                    let lift = |v: u8| 0.35 + v as f32 / 255.0 * 0.65;
                    [lift(c[0]), lift(c[1]), lift(c[2]), 1.0]
                }
                _ => [1.0, 1.0, 1.0, 0.9],
            };
            let mut points = Vec::new();
            let mirror_a = ops::mirrored(a, size, symmetry);
            let mirror_b = ops::mirrored(b, size, symmetry);
            if mirror_a.len() == mirror_b.len() {
                for (a, b) in mirror_a.into_iter().zip(mirror_b) {
                    box_lines(&place, a, b, 0.03, &mut points);
                }
            } else {
                box_lines(&place, a, b, 0.03, &mut points);
            }
            lines.push(Lines { points, color, on_top: true });
        }
        lines
    }

    fn scene(&mut self, hover: Option<Pos2>, rect: Rect, alt: bool) -> Scene {
        let mut sheets = Vec::new();
        let lines = self.guide_lines(hover, rect, alt, &mut sheets);
        let mut ghosts: Vec<_> = self.highlight_ghost().into_iter().collect();
        ghosts.extend(self.modify_ghosts());
        let mut palette = Box::new(self.project.palette);
        let mut glass = [false; 256];
        for i in 1..=255u8 {
            palette[i as usize][3] = if self.project.is_emissive(i) { 128 } else { 255 };
            glass[i as usize] = self.project.is_glass(i);
        }
        let objects: Vec<&vbuild::model::Object> = self
            .project
            .objects
            .iter()
            .filter(|o| !self.project.is_hidden(o))
            .filter(|o| self.settings.show_others || o.id == self.selected)
            .collect();
        let several = objects.len() > 1;
        let objects = objects
            .into_iter()
            .map(|o| {
                let place = self.project.placement(o);
                DrawObject {
                    id: o.id,
                    grid: o.grid.clone(),
                    model: place.matrix(),
                    rotation: place.transform.rot.to_mat3(),
                    brightness: if several && o.id != self.selected {
                        self.settings.other_brightness
                    } else {
                        1.0
                    },
                }
            })
            .collect();
        Scene {
            objects,
            ghosts,
            sheets,
            palette,
            glass,
            view_projection: self.camera.view_projection(rect.width() / rect.height()),
            lines,
            occlusion: self.settings.occlusion,
        }
    }

    pub(super) fn viewport(&mut self, ui: &mut egui::Ui) {
        let (rect, response) =
            ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        if rect.width() < 2.0 || rect.height() < 2.0 {
            return;
        }
        self.handle_input(ui, &response, rect);
        let hover = response
            .hover_pos()
            .filter(|_| self.dialog.is_none() && !self.menu_open);

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, theme::current().theme.viewport);
        match self.renderer.clone() {
            Some(renderer) => {
                let alt = ui.input(|i| i.modifiers.alt);
                // The ribbon was drawn before this, so draw it again if Apply changed.
                if self.refresh_highlight() | self.refresh_preview() {
                    ui.ctx().request_repaint();
                }
                let scene = self.scene(hover, rect, alt);
                painter.add(egui::PaintCallback {
                    rect,
                    callback: Arc::new(egui_glow::CallbackFn::new(move |info, glow| {
                        if let Ok(mut renderer) = renderer.lock() {
                            renderer.paint(glow.gl(), &scene, info);
                        }
                    })),
                });
            }
            None => {
                painter.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    &self.status,
                    FontId::proportional(14.0),
                    Color32::LIGHT_RED,
                );
            }
        }
        self.overlay(&painter, rect);

        if response.hovered() {
            let icon = match self.tool {
                _ if response.dragged_by(PointerButton::Secondary)
                    || response.dragged_by(PointerButton::Middle) =>
                {
                    CursorIcon::Grabbing
                }
                Tool::Move | Tool::MoveVoxels => CursorIcon::Move,
                Tool::Select => CursorIcon::Default,
                Tool::Mirror | Tool::Repeat => CursorIcon::PointingHand,
                _ => CursorIcon::Crosshair,
            };
            ui.ctx().set_cursor_icon(icon);
        }
    }

    /// Text and the axis indicator drawn over the 3D view.
    fn overlay(&self, painter: &egui::Painter, rect: Rect) {
        let ink = theme::contrast(theme::current().theme.viewport);
        let faint = ink.gamma_multiply(0.45);
        if let Some(object) = self.project.object(self.selected) {
            let size = object.grid.size();
            let name = if object.name.is_empty() { "(unnamed)" } else { &object.name };
            let hidden = if self.project.is_hidden(object) { "  -  hidden" } else { "" };
            painter.text(
                rect.left_top() + vec2(10.0, 8.0),
                Align2::LEFT_TOP,
                format!("{name}   {} x {} x {}{hidden}", size.x, size.y, size.z),
                FontId::proportional(14.0),
                ink.gamma_multiply(0.75),
            );
        }
        painter.text(
            rect.right_bottom() + vec2(-10.0, -8.0),
            Align2::RIGHT_BOTTOM,
            "Right-drag: orbit    Middle-drag: pan    Wheel: zoom    F: frame",
            FontId::proportional(11.5),
            faint,
        );

        if self.is_devbuild() {
            painter.text(
                rect.right_bottom() + vec2(-10.0, -26.0),
                Align2::RIGHT_BOTTOM,
                "DEVBUILD",
                FontId::proportional(26.0),
                ink.gamma_multiply(0.35),
            );
        }

        // Which way X, Y and Z point right now.
        let view: Mat4 = self.camera.view_projection(1.0);
        let origin = rect.left_bottom() + vec2(36.0, -36.0);
        let centre = view.project_point3(self.camera.target);
        let step = self.camera.distance * 0.05;
        let mut axes: Vec<(Vec3, Color32, &str)> = vec![
            (Vec3::X, Color32::from_rgb(235, 90, 90), "X"),
            (Vec3::Y, Color32::from_rgb(110, 210, 110), "Y"),
            (Vec3::Z, Color32::from_rgb(100, 160, 255), "Z"),
        ];
        let projected: Vec<(egui::Vec2, f32, Color32, &str)> = axes
            .drain(..)
            .map(|(axis, color, label)| {
                let p = view.project_point3(self.camera.target + axis * step) - centre;
                (vec2(p.x, -p.y), p.z, color, label)
            })
            .collect();
        let longest = projected.iter().map(|a| a.0.length()).fold(1e-6, f32::max);
        let mut sorted = projected;
        sorted.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (direction, _, color, label) in sorted {
            let end = origin + direction * (22.0 / longest);
            painter.line_segment([origin, end], Line::new(2.0, color));
            painter.text(
                end + direction.normalized() * 7.0,
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(11.0),
                color,
            );
        }
    }
}
