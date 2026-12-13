//! The palette, object list and properties panels, which can be docked or
//! detached into windows of their own, and the status bar.

use eframe::egui::{
    self, Align, Align2, Color32, FontId, Layout, Rect, Sense, Stroke, StrokeKind, Ui,
    ViewportBuilder, ViewportClass, ViewportId, pos2, vec2,
};
use vbuild::fill::Pattern;
use vbuild::model::{Dict, dict_get};
use vbuild::teardown::{self, HOLE_INDEX, Material};
use vbuild::{ops, palette};

use super::icons::{self, Icon};
use super::settings::PanelState;
use super::{Command, Shape, Tool, VBuildApp, theme};

const HOLE_NOTE: &str = "Index 255 adds holes to objects: voxels in this colour cut holes.";

#[derive(Clone, Copy, PartialEq, Eq)]
enum PanelId {
    Palette,
    Objects,
    Properties,
}

impl PanelId {
    const ALL: [PanelId; 3] = [PanelId::Palette, PanelId::Objects, PanelId::Properties];

    fn title(self) -> &'static str {
        match self {
            PanelId::Palette => "Palette",
            PanelId::Objects => "Objects",
            PanelId::Properties => "Properties",
        }
    }

    fn window_size(self) -> [f32; 2] {
        match self {
            PanelId::Palette => [280.0, 660.0],
            PanelId::Objects => [300.0, 460.0],
            PanelId::Properties => [300.0, 260.0],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    Diffuse,
    Metal,
    Glass,
    Emissive,
}

impl Look {
    const ALL: [(Look, &'static str); 4] = [
        (Look::Diffuse, "Matte"),
        (Look::Metal, "Metal"),
        (Look::Glass, "Glass"),
        (Look::Emissive, "Emissive"),
    ];

    fn of(material: Option<&Dict>) -> Look {
        match material.and_then(|m| dict_get(m, "_type")) {
            Some("_metal") => Look::Metal,
            Some("_glass") => Look::Glass,
            Some("_emit") => Look::Emissive,
            _ => Look::Diffuse,
        }
    }

    fn material(self) -> Option<Dict> {
        match self {
            Look::Diffuse => None,
            Look::Metal => Some(palette::metal_material()),
            Look::Glass => Some(palette::glass_material()),
            Look::Emissive => Some(palette::emissive_material()),
        }
    }
}

/// The name of a palette index's material, with the hole index called out.
pub fn index_label(index: u8) -> &'static str {
    if index == HOLE_INDEX {
        "Hole"
    } else {
        teardown::material_of(index).label()
    }
}

/// Enlarges or shrinks the text and controls of everything added afterwards.
fn scale_ui(ui: &mut Ui, factor: f32) {
    if factor == 1.0 {
        return;
    }
    let style = ui.style_mut();
    for font in style.text_styles.values_mut() {
        font.size *= factor;
    }
    let spacing = &mut style.spacing;
    spacing.item_spacing *= factor;
    spacing.button_padding *= factor;
    spacing.interact_size *= factor;
    spacing.icon_width *= factor;
    spacing.icon_width_inner *= factor;
}

/// A button that moves a panel out into a window, or back.
fn detach_button(ui: &mut Ui, state: &mut PanelState) {
    let (label, tip) = if state.detached {
        ("Dock", "Put this panel back in the main window")
    } else {
        ("Detach", "Move this panel into a window of its own")
    };
    if ui.small_button(label).on_hover_text(tip).clicked() {
        state.detached = !state.detached;
    }
}

impl VBuildApp {
    fn panel_state(&mut self, id: PanelId) -> &mut PanelState {
        match id {
            PanelId::Palette => &mut self.settings.palette,
            PanelId::Objects => &mut self.settings.objects,
            PanelId::Properties => &mut self.settings.properties,
        }
    }

    /// The contents of one panel, wherever it is.
    fn panel_body(&mut self, ui: &mut Ui, id: PanelId) {
        let scale = self.panel_state(id).scale;
        let area = ui.max_rect();
        ui.scope(|ui| {
            scale_ui(ui, scale);
            match id {
                PanelId::Palette => self.palette_panel(ui),
                PanelId::Objects => self.objects_panel(ui),
                PanelId::Properties => self.properties_panel(ui),
            }
        });
        if ui.rect_contains_pointer(area) {
            let zoom = ui.input(|i| i.zoom_delta());
            if zoom != 1.0 {
                let state = self.panel_state(id);
                state.scale = (state.scale * zoom).clamp(0.7, 2.0);
            }
        }
    }

    /// Lays out the panels that are docked in the main window.
    pub(super) fn docked_panels(&mut self, ui: &mut Ui) {
        let docked = |state: &PanelState| state.visible && !state.detached;
        let side = |left: bool, id: &'static str| {
            if left {
                egui::Panel::left(id)
            } else {
                egui::Panel::right(id)
            }
        };

        if docked(&self.settings.palette) {
            let panel = side(self.settings.palette_left, "palette")
                .resizable(true)
                .default_size(self.settings.palette_width)
                .size_range(190.0..=700.0)
                .show(ui, |ui| self.panel_body(ui, PanelId::Palette));
            self.settings.palette_width = panel.response.rect.width().round();
        }

        let objects = docked(&self.settings.objects);
        let properties = docked(&self.settings.properties);
        if objects || properties {
            let panel = side(self.settings.objects_left, "objects")
                .resizable(true)
                .default_size(self.settings.objects_width)
                .size_range(190.0..=700.0)
                .show(ui, |ui| {
                    if !objects {
                        self.panel_body(ui, PanelId::Properties);
                        return;
                    }
                    if properties {
                        egui::Panel::bottom("properties")
                            .resizable(false)
                            .show(ui, |ui| self.panel_body(ui, PanelId::Properties));
                    }
                    self.panel_body(ui, PanelId::Objects);
                });
            self.settings.objects_width = panel.response.rect.width().round();
        }
    }

    /// Shows each detached panel in its own window.
    pub(super) fn detached_panels(&mut self, ctx: &egui::Context) {
        self.panel_busy = false;
        for id in PanelId::ALL {
            let state = self.panel_state(id);
            if !(state.visible && state.detached) {
                continue;
            }
            let builder = ViewportBuilder::default()
                .with_title(format!("{} - VBuild", id.title()))
                .with_inner_size(id.window_size())
                .with_min_inner_size([200.0, 180.0])
                .with_icon(super::window_icon());
            let viewport = ViewportId::from_hash_of(("vbuild panel", id.title()));
            ctx.show_viewport_immediate(viewport, builder, |ui, class| {
                // Closing the window docks the panel again.
                if ui.input(|i| i.viewport().close_requested()) {
                    self.panel_state(id).detached = false;
                }
                egui::CentralPanel::default().show(ui, |ui| self.panel_body(ui, id));
                // Keyboard shortcuts work from these windows too.
                if class != ViewportClass::EmbeddedWindow {
                    let ctx = ui.ctx().clone();
                    self.shortcuts(&ctx);
                    // Keep one drag or one typed name as one undo step.
                    self.panel_busy |=
                        ctx.input(|i| i.pointer.any_down()) || ctx.text_edit_focused();
                }
            });
        }
    }

    fn palette_panel(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.heading("Palette");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                detach_button(ui, &mut self.settings.palette);
            });
        });
        let index = self.color;
        let current = self.project.palette[index as usize];
        let material = teardown::material_of(index);

        ui.horizontal(|ui| {
            let mut rgb = [current[0], current[1], current[2]];
            if ui
                .color_edit_button_srgb(&mut rgb)
                .on_hover_text("Edit this colour")
                .changed()
            {
                self.begin_edit();
                self.project.palette[index as usize] = [rgb[0], rgb[1], rgb[2], 255];
            }
            ui.strong(format!("{index}  {}", index_label(index)));
        });
        ui.horizontal(|ui| {
            ui.label("Looks");
            let look = Look::of(self.project.materials.get(&(index as i32)));
            let name = Look::ALL.iter().find(|l| l.0 == look).map_or("", |l| l.1);
            let mut chosen = look;
            egui::ComboBox::from_id_salt("look")
                .selected_text(name)
                .show_ui(ui, |ui| {
                    for (value, label) in Look::ALL {
                        ui.selectable_value(&mut chosen, value, label);
                    }
                });
            if chosen != look {
                let appearance = chosen.material();
                self.edit(|p| {
                    match appearance {
                        Some(m) => p.materials.insert(index as i32, m),
                        None => p.materials.remove(&(index as i32)),
                    };
                    true
                });
            }
        });
        let note = if index == HOLE_INDEX {
            egui::RichText::new(HOLE_NOTE).color(theme::warning())
        } else {
            egui::RichText::new(material.behaviour()).weak()
        };
        ui.add(egui::Label::new(note.small()).wrap());
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("swatches")
            .auto_shrink([false, false])
            .show(ui, |ui| self.swatches(ui));
    }

    /// MagicaVoxel's layout: 8 columns, index 1 at the bottom left. The swatches
    /// grow with the width of the panel.
    fn swatches(&mut self, ui: &mut Ui) {
        let scale = self.settings.palette.scale;
        let label_width = (78.0 * scale).min(ui.available_width() * 0.42);
        let width = ((ui.available_width() - label_width - 4.0) / 8.0).clamp(12.0, 72.0);
        let swatch = vec2(width.floor(), (width * 0.78).max(12.0).floor());
        let size = vec2(label_width + swatch.x * 8.0, swatch.y * 32.0);
        let (area, response) = ui.allocate_exact_size(size, Sense::click());
        let painter = ui.painter_at(area);
        let used = self.project.used_indices();
        let cell = |index: u8| {
            let i = index as usize - 1;
            let (column, row) = (i % 8, 31 - i / 8);
            Rect::from_min_size(
                area.min + vec2(label_width + column as f32 * swatch.x, row as f32 * swatch.y),
                swatch,
            )
        };
        let look = theme::current();
        let line = theme::veil(look.theme.panel);
        let rounding = (look.rounding * 0.5).min(swatch.y * 0.3);

        for material in Material::ALL {
            for (first, last) in material.ranges() {
                let top = cell(*last).top();
                let bottom = cell(*first).bottom();
                painter.line_segment(
                    [pos2(area.left(), top), pos2(area.right(), top)],
                    Stroke::new(1.0, line),
                );
                painter.text(
                    pos2(area.left() + 2.0, (top + bottom) * 0.5),
                    Align2::LEFT_CENTER,
                    material.label(),
                    FontId::proportional(11.0 * scale),
                    if teardown::material_of(self.color) == material {
                        theme::contrast(look.theme.panel)
                    } else {
                        look.theme.muted
                    },
                );
            }
        }

        for index in 1..=255u8 {
            let rect = cell(index).shrink(1.0);
            let c = self.project.palette[index as usize];
            let fill = Color32::from_rgb(c[0], c[1], c[2]);
            painter.rect_filled(rect, rounding, fill);
            if used[index as usize] {
                // A corner tick marks colours the model uses.
                painter.circle_filled(
                    rect.right_bottom() - vec2(3.0, 3.0),
                    1.8,
                    theme::contrast(fill),
                );
            }
        }
        if self.tool == Tool::Fill && self.fill_pattern != Pattern::Solid {
            for index in &self.fill_mix {
                painter.rect_stroke(
                    cell(*index),
                    rounding,
                    Stroke::new(1.5, look.theme.accent),
                    StrokeKind::Inside,
                );
            }
        }
        if self.color != 0 {
            painter.rect_stroke(
                cell(self.color),
                rounding,
                Stroke::new(2.0, theme::contrast(look.theme.panel)),
                StrokeKind::Inside,
            );
        }

        let under = response.hover_pos().and_then(|p| {
            let local = p - area.min - vec2(label_width, 0.0);
            if local.x < 0.0 || local.y < 0.0 {
                return None;
            }
            let (column, row) = ((local.x / swatch.x) as usize, (local.y / swatch.y) as usize);
            if column >= 8 || row >= 32 {
                return None;
            }
            u8::try_from((31 - row) * 8 + column + 1).ok()
        });
        if let Some(index) = under {
            if response.clicked() {
                let modifiers = ui.input(|i| i.modifiers);
                if modifiers.shift {
                    self.fill_mix = (index.min(self.color).max(1)..=index.max(self.color)).collect();
                } else if modifiers.command {
                    if !self.fill_mix.remove(&index) {
                        self.fill_mix.insert(index);
                    }
                } else {
                    self.color = index;
                }
                if modifiers.shift || modifiers.command {
                    self.status = format!("{} colours in the fill mix", self.fill_mix.len());
                }
            }
            let mut tip = format!("Index {index}: {}", index_label(index));
            if index == HOLE_INDEX {
                tip.push('\n');
                tip.push_str(HOLE_NOTE);
            }
            tip.push_str("\nShift + click: mix from the current colour to here");
            tip.push_str("\nCtrl + click: add to or remove from the mix");
            response.on_hover_text(tip);
        }
    }

    fn objects_panel(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.heading("Objects");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                detach_button(ui, &mut self.settings.objects);
            });
        });
        ui.horizontal(|ui| {
            for (command, label, tip) in [
                (Command::NewObject, "New", "Add an empty object"),
                (Command::Duplicate, "Copy", "Duplicate the selected object"),
                (Command::Delete, "Delete", "Delete the selected object"),
            ] {
                if ui.small_button(label).on_hover_text(tip).clicked() {
                    self.commands.push(command);
                }
            }
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("object list")
            .auto_shrink([false, false])
            .show(ui, |ui| self.object_tree(ui, None, 0));
    }

    fn eye_button(ui: &mut Ui, hidden: bool) -> bool {
        let (rect, response) = ui.allocate_exact_size(vec2(20.0, 18.0), Sense::click());
        let color = if hidden {
            ui.visuals().weak_text_color()
        } else {
            ui.visuals().text_color()
        };
        let icon = if hidden { Icon::EyeOff } else { Icon::Eye };
        let square = Rect::from_center_size(rect.center(), vec2(14.0, 14.0));
        icons::draw(ui.painter(), square, icon, color, hidden);
        response
            .on_hover_text(if hidden { "Show" } else { "Hide" })
            .clicked()
    }

    fn object_tree(&mut self, ui: &mut Ui, parent: Option<u64>, depth: usize) {
        if depth > 64 {
            return;
        }
        // Groups and objects interleaved in the order they were created.
        let mut children: Vec<(u64, bool)> = self
            .project
            .groups
            .iter()
            .filter(|g| g.parent == parent)
            .map(|g| (g.id, true))
            .chain(
                self.project
                    .objects
                    .iter()
                    .filter(|o| o.parent == parent)
                    .map(|o| (o.id, false)),
            )
            .collect();
        children.sort_unstable();

        for (id, is_group) in children {
            if is_group {
                let Some(group) = self.project.group(id) else { continue };
                let (hidden, name) = (group.hidden, group.name.clone());
                let name = if name.is_empty() { "(group)".to_owned() } else { name };
                ui.horizontal(|ui| {
                    ui.add_space(depth as f32 * 12.0);
                    if Self::eye_button(ui, hidden) {
                        self.edit(|p| {
                            let Some(g) = p.groups.iter_mut().find(|g| g.id == id) else {
                                return false;
                            };
                            g.hidden = !g.hidden;
                            true
                        });
                    }
                    ui.label(egui::RichText::new(name).strong());
                });
                self.object_tree(ui, Some(id), depth + 1);
                continue;
            }

            let Some(object) = self.project.object(id) else { continue };
            let (hidden, count) = (object.hidden, object.grid.count());
            let name = if object.name.is_empty() {
                "(unnamed)".to_owned()
            } else {
                object.name.clone()
            };
            ui.horizontal(|ui| {
                ui.add_space(depth as f32 * 12.0);
                if Self::eye_button(ui, hidden) {
                    self.edit(|p| {
                        let Some(o) = p.object_mut(id) else { return false };
                        o.hidden = !o.hidden;
                        true
                    });
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.weak(count.to_string()).on_hover_text("Voxels");
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let row = ui.add(
                            egui::Button::selectable(self.selected == id, name).truncate(),
                        );
                        if row.clicked() {
                            self.selected = id;
                        }
                        if row.double_clicked() {
                            self.selected = id;
                            self.commands.push(Command::Frame);
                        }
                    });
                });
            });
        }
    }

    /// Keeps the resize fields in step with the selected object.
    pub(super) fn sync_size_input(&mut self) {
        if let Some(o) = self.project.object(self.selected) {
            let state = (o.id, o.grid.size());
            if self.size_input_for != state {
                self.size_input = state.1;
                self.size_input_for = state;
            }
        }
    }

    fn properties_panel(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.strong("Properties");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                detach_button(ui, &mut self.settings.properties);
            });
        });
        let Some(object) = self.project.object(self.selected) else { return };
        let id = object.id;
        let mut name = object.name.clone();
        let world = self.project.world_transform(object).pos;
        let size = object.grid.size();
        let count = object.grid.count();
        let layer = object.layer;

        egui::Grid::new("properties grid").num_columns(2).show(ui, |ui| {
            ui.label("Name");
            if ui
                .add(egui::TextEdit::singleline(&mut name).hint_text("unnamed").desired_width(f32::INFINITY))
                .on_hover_text("Teardown scripts and XML refer to objects by name")
                .changed()
            {
                self.begin_edit();
                if let Some(o) = self.project.object_mut(id) {
                    o.name = name.clone();
                }
            }
            ui.end_row();

            ui.label("Position");
            let mut position = world;
            ui.horizontal(|ui| {
                let mut changed = false;
                for (axis, prefix) in ["x ", "y ", "z "].iter().enumerate() {
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut position[axis])
                                .prefix(*prefix)
                                .range(-8192..=8192)
                                .speed(0.2),
                        )
                        .changed();
                }
                if changed {
                    self.begin_edit();
                    ops::move_object(&mut self.project, id, position - world);
                }
            });
            ui.end_row();

            ui.label("Size");
            ui.label(format!("{} x {} x {}", size.x, size.y, size.z));
            ui.end_row();
            ui.label("In game");
            let m = size.as_vec3() * teardown::VOXEL_METRES;
            ui.label(format!("{:.1} x {:.1} x {:.1} m", m.x, m.y, m.z));
            ui.end_row();
            ui.label("Voxels");
            ui.label(count.to_string());
            ui.end_row();
            ui.label("Layer");
            ui.label(layer.to_string());
            ui.end_row();
        });
        ui.add_space(4.0);
    }

    pub(super) fn status_bar(&mut self, ui: &mut Ui) {
        let hint = match (self.tool, self.shape) {
            (Tool::Attach, Shape::Brush) => {
                "Attach: click or drag on a face or the floor to add voxels; hold Alt for the object's walls"
            }
            (Tool::Erase, Shape::Brush) => {
                "Erase: click or drag over voxels to remove them; hold Alt for the object's walls"
            }
            (Tool::Paint, Shape::Brush) => {
                "Paint: click or drag over voxels to recolour them; hold Alt for the object's walls"
            }
            (Tool::Attach | Tool::Erase | Tool::Paint, Shape::Box) => {
                "Box: drag across a face; turn the wheel while dragging for depth"
            }
            (Tool::Attach | Tool::Erase | Tool::Paint, Shape::Line) => {
                "Line: drag from one end to the other"
            }
            (Tool::Fill, _) if self.fill_pattern == Pattern::Solid => {
                "Fill: click a voxel to recolour it and its surroundings"
            }
            (Tool::Fill, _) => {
                "Fill: click a voxel; Shift or Ctrl + click the palette to choose the mix"
            }
            (Tool::Pick, _) => "Pick: click a voxel to use its colour (Ctrl + click works with any tool)",
            (Tool::SelectVoxels, _) => {
                "Select Voxels: box (2), brush (1) or colour (3); hold Shift to add, Alt for the object's walls"
            }
            (Tool::MoveVoxels, _) => "Move Voxels: drag the selection; hold Shift for height",
            (Tool::Mirror, _) => "Mirror: click a face to put the plane there, then Enter to apply; hold Alt for the object's walls",
            (Tool::Repeat, _) => "Repeat: click a face to say which way the copies go, then Enter to apply",
            (Tool::Select, _) => "Select: click an object",
            (Tool::Move, _) => "Move: drag an object; hold Shift for height",
        };
        let mixed = self.tool == Tool::Fill && self.fill_pattern != Pattern::Solid;
        let holes = self.color == HOLE_INDEX || (mixed && self.fill_mix.contains(&HOLE_INDEX));
        ui.horizontal(|ui| {
            if holes {
                ui.colored_label(theme::warning(), "Index 255 adds holes to objects");
                ui.separator();
            }
            ui.label(hint);
            if !self.status.is_empty() {
                ui.separator();
                ui.weak(&self.status);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(format!(
                    "{} objects, {} voxels",
                    self.project.objects.len(),
                    self.project.voxel_count()
                ));
                if let Some((cell, inside)) = self.hover {
                    ui.separator();
                    let note = if inside { "" } else { " (outside)" };
                    ui.monospace(format!("{}, {}, {}{note}", cell.x, cell.y, cell.z));
                }
            });
        });
    }
}
