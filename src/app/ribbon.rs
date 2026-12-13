//! The ribbon bar: tabs of grouped, captioned commands, drawn in one of three
//! styles (see [`RibbonStyle`]).

use std::cell::Cell;

use eframe::egui::{
    self, Align, Align2, Color32, FontId, Layout, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, pos2, vec2,
};
use glam::IVec3;
use vbuild::fill::{self, Pattern, Scope};
use vbuild::ops::Plane;
use vbuild::teardown::{self, HOLE_INDEX, Material};

use super::camera::View;
use super::icons::{self, Icon};
use super::select::SelectBy;
use super::theme::{self, RibbonStyle};
use super::{Command, Shape, Tab, Tool, VBuildApp, panels};

const CONTENT_HEIGHT: f32 = 68.0;
const SMALL_HEIGHT: f32 = 21.0;
const ROW_HEIGHT: f32 = 29.0;

thread_local! {
    /// Whether groups are labelled underneath.
    static CAPTIONS: Cell<bool> = const { Cell::new(true) };
}

fn background(ui: &Ui, rect: Rect, response: &Response, selected: bool) {
    let look = theme::current();
    let t = look.theme;
    let fill = if selected {
        t.accent.gamma_multiply(0.25)
    } else if response.is_pointer_button_down_on() {
        theme::mix(t.hover, t.edge, 0.5)
    } else if response.hovered() {
        t.hover
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, look.radius(), fill);
    // The Windows ribbon also outlines the button under the pointer.
    let outline = if selected {
        Some(t.accent)
    } else if response.hovered() && look.style == RibbonStyle::Windows {
        Some(theme::mix(t.hover, t.accent, 0.35))
    } else {
        None
    };
    if let Some(color) = outline {
        ui.painter()
            .rect_stroke(rect, look.radius(), Stroke::new(1.0, color), StrokeKind::Inside);
    }
}

fn text_color(enabled: bool) -> Color32 {
    let t = theme::current().theme;
    if enabled {
        t.text
    } else {
        t.muted.gamma_multiply(0.55)
    }
}

/// A tall button with its icon above the label.
fn large(ui: &mut Ui, icon: Icon, label: &str, selected: bool, enabled: bool, tip: &str) -> bool {
    let font = FontId::proportional(11.5);
    let width = label
        .split('\n')
        .map(|line| {
            ui.painter()
                .layout_no_wrap(line.into(), font.clone(), Color32::WHITE)
                .size()
                .x
        })
        .fold(40.0, f32::max)
        + 10.0;
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(width, CONTENT_HEIGHT), sense);
    background(ui, rect, &response, selected);
    let color = text_color(enabled);
    let icon_rect = Rect::from_center_size(rect.center_top() + vec2(0.0, 20.0), vec2(28.0, 28.0));
    icons::draw(ui.painter(), icon_rect, icon, color, !enabled);
    for (i, line) in label.split('\n').enumerate() {
        ui.painter().text(
            pos2(rect.center().x, rect.top() + 43.0 + i as f32 * 12.5),
            Align2::CENTER_CENTER,
            line,
            font.clone(),
            color,
        );
    }
    response.on_hover_text(tip).clicked() && enabled
}

/// A one line button with a little icon; three of them stack into a column.
fn small(ui: &mut Ui, icon: Option<Icon>, label: &str, selected: bool, enabled: bool, tip: &str) -> bool {
    let font = FontId::proportional(12.0);
    let color = text_color(enabled);
    let text = ui.painter().layout_no_wrap(label.into(), font, color);
    let icon_width = if icon.is_some() { 20.0 } else { 0.0 };
    let width = (text.size().x + icon_width + 12.0).max(26.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(width, SMALL_HEIGHT), sense);
    background(ui, rect, &response, selected);
    if let Some(icon) = icon {
        let icon_rect =
            Rect::from_center_size(pos2(rect.left() + 13.0, rect.center().y), vec2(14.0, 14.0));
        icons::draw(ui.painter(), icon_rect, icon, color, !enabled);
    }
    let x = if icon.is_some() {
        rect.left() + icon_width + 5.0
    } else {
        rect.center().x - text.size().x * 0.5
    };
    ui.painter()
        .galley(pos2(x, rect.center().y - text.size().y * 0.5), text, color);
    response.on_hover_text(tip).clicked() && enabled
}

/// A button on the tab row, which has colours of its own.
fn quick(ui: &mut Ui, icon: Option<Icon>, label: &str, enabled: bool, tip: &str) -> bool {
    let look = theme::current();
    let t = look.theme;
    let color = if enabled { t.tab_text } else { t.tab_text.gamma_multiply(0.4) };
    let text = ui
        .painter()
        .layout_no_wrap(label.into(), FontId::proportional(12.0), color);
    let width = if icon.is_some() { 26.0 } else { text.size().x + 14.0 };
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(width, SMALL_HEIGHT), sense);
    if enabled && response.hovered() {
        ui.painter()
            .rect_filled(rect, look.radius(), theme::veil(t.tab_row));
    }
    match icon {
        Some(icon) => {
            let square = Rect::from_center_size(rect.center(), vec2(14.0, 14.0));
            // On a coloured strip the icons are drawn in one colour so they show.
            let plain = !enabled || look.style == RibbonStyle::Office;
            icons::draw(ui.painter(), square, icon, color, plain);
        }
        None => {
            ui.painter()
                .galley(rect.center() - text.size() * 0.5, text, color);
        }
    }
    response.on_hover_text(tip).clicked() && enabled
}

fn column(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        add(ui);
    });
}

/// A captioned block of controls followed by a divider.
fn group(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    let t = theme::current().theme;
    let captions = CAPTIONS.get();
    let font = FontId::proportional(11.0);
    let caption_width = ui
        .painter()
        .layout_no_wrap(title.into(), font.clone(), Color32::WHITE)
        .size()
        .x;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        let inner = ui.horizontal_top(|ui| {
            ui.set_height(CONTENT_HEIGHT);
            ui.spacing_mut().item_spacing.x = 3.0;
            add(ui);
        });
        if captions {
            let width = inner.response.rect.width().max(caption_width);
            let (rect, _) = ui.allocate_exact_size(vec2(width, 14.0), Sense::hover());
            ui.painter()
                .text(rect.center(), Align2::CENTER_CENTER, title, font, t.muted);
        }
    });
    // A full height line between groups.
    let height = CONTENT_HEIGHT + if captions { 15.0 } else { 0.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(7.0, height), Sense::hover());
    ui.painter()
        .vline(rect.center().x, rect.y_range(), Stroke::new(1.0, t.edge));
}

/// One of the tabs along the top. The selected one is joined to the ribbon below.
fn tab_button(ui: &mut Ui, name: &str, active: bool) -> Response {
    let look = theme::current();
    let t = look.theme;
    let color = match look.style {
        RibbonStyle::Office if active => t.accent,
        RibbonStyle::Default if active => theme::contrast(t.ribbon),
        _ if active => t.text,
        _ => t.tab_text,
    };
    let name = if look.style == RibbonStyle::Default {
        name.to_uppercase()
    } else {
        name.to_owned()
    };
    let size = if look.style == RibbonStyle::Default { 12.0 } else { 12.5 };
    let text = ui.painter().layout_no_wrap(name, FontId::proportional(size), color);
    let (slot, response) =
        ui.allocate_exact_size(vec2(text.size().x + 22.0, ROW_HEIGHT), Sense::click());
    let tab = Rect::from_min_max(pos2(slot.left(), slot.top() + 4.0), slot.right_bottom());
    let radius = look.tab_radius();
    let painter = ui.painter();
    if active {
        // Covering the line under the row makes the tab and ribbon one surface.
        painter.rect_filled(tab, radius, t.ribbon);
        if look.style != RibbonStyle::Office {
            painter.rect_stroke(tab, radius, Stroke::new(1.0, t.edge), StrokeKind::Inside);
            // Remove the bottom side of that outline.
            painter.rect_filled(
                Rect::from_min_max(
                    pos2(tab.left() + 1.0, tab.bottom() - 1.5),
                    pos2(tab.right() - 1.0, tab.bottom()),
                ),
                0.0,
                t.ribbon,
            );
        }
        if look.style == RibbonStyle::Default {
            let inset = look.rounding.max(1.0);
            painter.hline(
                tab.left() + inset..=tab.right() - inset,
                tab.top() + 1.75,
                Stroke::new(1.5, t.accent),
            );
        }
    } else if response.hovered() {
        let hover = match look.style {
            RibbonStyle::Default => t.hover,
            _ => theme::veil(t.tab_row),
        };
        painter.rect_filled(tab.with_max_y(tab.bottom() - 1.0), radius, hover);
    }
    painter.galley(tab.center() - text.size() * 0.5, text, color);
    response
}

impl VBuildApp {
    pub(super) fn ribbon(&mut self, ui: &mut Ui) {
        CAPTIONS.set(self.settings.captions);
        let t = theme::current().theme;
        ui.spacing_mut().item_spacing.y = 0.0;
        self.tab_row(ui);
        if !self.ribbon_open {
            return;
        }
        let body = egui::Frame::new()
            .fill(t.ribbon)
            .inner_margin(egui::Margin { left: 4, right: 4, top: 4, bottom: 3 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 4.0;
                egui::ScrollArea::horizontal()
                    .id_salt("ribbon scroll")
                    .show(ui, |ui| {
                        ui.horizontal_top(|ui| match self.tab {
                            Tab::Home => self.home_tab(ui),
                            Tab::Object => self.object_tab(ui),
                            Tab::View => self.view_tab(ui),
                            Tab::Teardown => self.teardown_tab(ui),
                        });
                    });
            });
        let rect = body.response.rect;
        ui.painter()
            .hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, t.edge));
    }

    /// The button that opens the application menu.
    fn menu_button(&mut self, ui: &mut Ui) {
        let look = theme::current();
        let t = look.theme;
        let (slot, response) = ui.allocate_exact_size(vec2(50.0, ROW_HEIGHT), Sense::click());
        self.menu_button = slot;
        let painter = ui.painter();
        let tab = Rect::from_min_max(pos2(slot.left(), slot.top() + 4.0), slot.right_bottom());
        let (area, label, text) = match look.style {
            RibbonStyle::Default => (slot, "FILE", theme::contrast(t.file)),
            RibbonStyle::Office => (tab, "File", t.tab_text),
            RibbonStyle::Windows => (tab, "File", t.file_text),
        };
        let inside = area.with_max_y(area.bottom() - 1.0);
        let mut text = text;
        if self.menu_open && look.style != RibbonStyle::Windows {
            painter.rect_filled(area, look.tab_radius(), t.ribbon);
            painter.rect_stroke(
                area,
                look.tab_radius(),
                Stroke::new(1.0, theme::mix(t.ribbon, t.text, 0.11)),
                StrokeKind::Inside,
            );
            text = t.text;
        } else if look.style == RibbonStyle::Windows {
            let strength = if self.menu_open {
                -0.2
            } else if response.hovered() {
                0.15
            } else {
                0.0
            };
            let toward = if strength < 0.0 { Color32::BLACK } else { Color32::WHITE };
            painter.rect_filled(inside, look.tab_radius(), theme::mix(t.file, toward, f32::abs(strength)));
        } else {
            if look.style == RibbonStyle::Default && t.file != t.tab_row {
                painter.rect_filled(inside, 0.0, t.file);
            }
            if response.hovered() {
                painter.rect_filled(inside, look.tab_radius(), theme::veil(t.tab_row));
            }
        }
        painter.text(
            area.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(12.0),
            text,
        );
        if response.clicked() {
            self.menu_open = !self.menu_open;
        }
    }

    /// The File button, quick access buttons and the tab names.
    fn tab_row(&mut self, ui: &mut Ui) {
        let look = theme::current();
        let t = look.theme;
        let (row, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
        ui.painter().rect_filled(row, 0.0, t.tab_row);
        if look.style != RibbonStyle::Office {
            ui.painter()
                .hline(row.x_range(), row.bottom() - 0.5, Stroke::new(1.0, t.edge));
        }
        let mut ui = ui.new_child(
            UiBuilder::new()
                .max_rect(row)
                .layout(Layout::left_to_right(Align::Center)),
        );
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.x = 0.0;

        self.menu_button(ui);

        if self.settings.quick_access {
            ui.add_space(6.0);
            if quick(ui, Some(Icon::New), "", true, "New (Ctrl+N)") {
                self.commands.push(Command::New);
            }
            if quick(ui, Some(Icon::Save), "", true, "Save (Ctrl+S)") {
                self.commands.push(Command::Save);
            }
            let undo = self.history.can_undo();
            if quick(ui, Some(Icon::Undo), "", undo, "Undo (Ctrl+Z)") {
                self.commands.push(Command::Undo);
            }
            let redo = self.history.can_redo();
            if quick(ui, Some(Icon::Redo), "", redo, "Redo (Ctrl+Y)") {
                self.commands.push(Command::Redo);
            }
            ui.add_space(10.0);
        } else {
            ui.add_space(2.0);
        }

        for (tab, name) in [
            (Tab::Home, "Home"),
            (Tab::Object, "Object"),
            (Tab::View, "View"),
            (Tab::Teardown, "Teardown"),
        ] {
            let response = tab_button(ui, name, self.tab == tab && self.ribbon_open);
            if response.double_clicked() {
                self.ribbon_open = !self.ribbon_open;
            } else if response.clicked() {
                self.tab = tab;
                self.ribbon_open = true;
            }
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(4.0);
            if quick(ui, Some(Icon::Help), "", true, "Help and shortcuts (F1)") {
                self.commands.push(Command::Help);
            }
            if quick(ui, Some(Icon::Settings), "", true, "Settings (Alt+S)") {
                self.commands.push(Command::Settings);
            }
            let label = if self.ribbon_open { "Hide ribbon" } else { "Show ribbon" };
            if quick(ui, None, label, true, "Or double-click a tab") {
                self.ribbon_open = !self.ribbon_open;
            }
        });
    }

    fn command(&mut self, ui: &mut Ui, command: Command, icon: Icon, label: &str, tip: &str) {
        if large(ui, icon, label, false, true, tip) {
            self.commands.push(command);
        }
    }

    fn small_command(&mut self, ui: &mut Ui, command: Command, icon: Option<Icon>, label: &str, tip: &str) {
        if small(ui, icon, label, false, true, tip) {
            self.commands.push(command);
        }
    }

    fn home_tab(&mut self, ui: &mut Ui) {
        group(ui, "History", |ui| {
            let undo = self.history.can_undo();
            if large(ui, Icon::Undo, "Undo", false, undo, "Undo (Ctrl+Z)") {
                self.commands.push(Command::Undo);
            }
            let redo = self.history.can_redo();
            if large(ui, Icon::Redo, "Redo", false, redo, "Redo (Ctrl+Y)") {
                self.commands.push(Command::Redo);
            }
        });
        group(ui, "Tools", |ui| {
            for (tool, icon, label, tip) in [
                (Tool::Attach, Icon::Attach, "Attach", "Add voxels (A)"),
                (Tool::Erase, Icon::Erase, "Erase", "Remove voxels (E)"),
                (Tool::Paint, Icon::Paint, "Paint", "Recolour voxels (P)"),
                (Tool::Fill, Icon::Fill, "Fill", "Recolour areas: solid, random or noise (G)"),
                (Tool::Pick, Icon::Pick, "Pick", "Take the colour of a voxel (I, or Ctrl + click with any tool)"),
                (Tool::SelectVoxels, Icon::SelectVoxels, "Select\nVoxels", "Select by box, brush or colour; Shift adds (S)"),
                (Tool::MoveVoxels, Icon::MoveVoxels, "Move\nVoxels", "Drag the selected voxels; hold Shift to move up and down (T)"),
            ] {
                if large(ui, icon, label, self.tool == tool, true, tip) {
                    self.set_tool(tool);
                }
            }
        });
        group(ui, "Modify", |ui| {
            for (tool, icon, label, tip) in [
                (Tool::Mirror, Icon::Mirror, "Mirror", "Reflect voxels across a plane, with a preview (X)"),
                (Tool::Repeat, Icon::Repeat, "Repeat", "Place copies of voxels in a row, with a preview (R)"),
            ] {
                if large(ui, icon, label, self.tool == tool, true, tip) {
                    self.set_tool(tool);
                }
            }
        });
        match self.tool {
            Tool::Mirror => return self.mirror_tool_groups(ui),
            Tool::Repeat => return self.repeat_groups(ui),
            Tool::Fill => self.fill_groups(ui),
            Tool::SelectVoxels => {
                self.select_by_groups(ui);
                self.selection_groups(ui);
            }
            Tool::MoveVoxels => self.selection_groups(ui),
            _ => self.shape_groups(ui),
        }
        self.mirror_and_colour_groups(ui);
    }

    /// What the Mirror and Repeat tools will work on.
    fn scope_label(&self) -> String {
        match self.selection() {
            Some(_) => format!("Selection\n{} voxels", self.selected_count()),
            None => "Whole\nobject".into(),
        }
    }

    fn apply_group(&mut self, ui: &mut Ui, clear: &str) {
        let scope = self.scope_label();
        group(ui, "Apply", |ui| {
            let ready = self.can_apply();
            if large(ui, Icon::Check, "Apply", false, ready, "Make the previewed change (Enter)") {
                self.commands.push(Command::ApplyModify);
            }
            column(ui, |ui| {
                ui.label(scope);
                if self.selection().is_some() && small(ui, None, clear, false, true, "Clear the selection (Esc)") {
                    self.commands.push(Command::Deselect);
                }
            });
        });
    }

    fn mirror_tool_groups(&mut self, ui: &mut Ui) {
        group(ui, "Plane", |ui| {
            column(ui, |ui| {
                for (axis, label) in ["Across X", "Across Y", "Across Z"].iter().enumerate() {
                    let tip = "Which way the mirror faces. Clicking a face in the view also sets it.";
                    if small(ui, None, label, self.modify.plane.axis == axis, true, tip) {
                        self.place_plane(axis);
                        self.reset_modify();
                    }
                }
            });
        });
        let Some((lo, hi)) = self.modify_source() else { return };
        group(ui, "Where it mirrors", |ui| {
            let axis = self.modify.plane.axis;
            column(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Position");
                    let mut at = self.modify.plane.twice as f32 * 0.5;
                    let drag = egui::DragValue::new(&mut at)
                        .range(-256.0..=512.0)
                        .speed(0.1)
                        .fixed_decimals(1);
                    let tip = "Whole numbers lie between voxels, halves run through a layer";
                    if ui.add(drag).on_hover_text(tip).changed() {
                        self.modify.plane.twice = (at * 2.0).round() as i32;
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if small(ui, None, "-", false, true, "Half a voxel down") {
                        self.modify.plane.twice -= 1;
                    }
                    if small(ui, None, "+", false, true, "Half a voxel up") {
                        self.modify.plane.twice += 1;
                    }
                    if small(ui, None, "Middle", false, true, "Through the middle of the voxels") {
                        self.modify.plane.twice = lo[axis] + hi[axis] + 1;
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if small(ui, None, "Low edge", false, true, "Mirror outwards from the low side") {
                        self.modify.plane = Plane { axis, twice: 2 * lo[axis], from_high: true };
                    }
                    if small(ui, None, "High edge", false, true, "Mirror outwards from the high side") {
                        self.modify.plane = Plane { axis, twice: 2 * (hi[axis] + 1), from_high: false };
                    }
                });
            });
        });
        group(ui, "Direction", |ui| {
            let Plane { axis, from_high, .. } = self.modify.plane;
            let name = ["X", "Y", "Z"][axis];
            let label = if from_high {
                format!("+{name} to -{name}")
            } else {
                format!("-{name} to +{name}")
            };
            if large(ui, Icon::Flip, &label, false, true, "Copy the other side instead") {
                self.modify.plane.from_high = !from_high;
            }
            column(ui, |ui| {
                let tip = "Remove what was on the other side, so both sides match";
                if small(ui, None, "Replace", self.modify.replace, true, tip) {
                    self.modify.replace = true;
                }
                if small(ui, None, "Add to it", !self.modify.replace, true, "Keep what is already there") {
                    self.modify.replace = false;
                }
            });
        });
        self.apply_group(ui, "Use whole object");
    }

    fn repeat_groups(&mut self, ui: &mut Ui) {
        group(ui, "Direction", |ui| {
            for (axis, name) in ["X", "Y", "Z"].iter().enumerate() {
                column(ui, |ui| {
                    for (forward, sign) in [(true, "+"), (false, "-")] {
                        let on = self.modify.axis == axis && self.modify.forward == forward;
                        let tip = "Which way the copies go. Clicking a face in the view also sets it.";
                        if small(ui, None, &format!("{sign} {name}"), on, true, tip) {
                            self.modify.axis = axis;
                            self.modify.forward = forward;
                        }
                    }
                });
            }
        });
        group(ui, "Copies", |ui| {
            column(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Count");
                    ui.add(egui::DragValue::new(&mut self.modify.count).range(1..=255).speed(0.1));
                });
                ui.horizontal(|ui| {
                    ui.label("Gap");
                    ui.add(egui::DragValue::new(&mut self.modify.gap).range(-255..=255).speed(0.1))
                        .on_hover_text("Empty cells between copies; negative makes them overlap");
                });
            });
        });
        self.apply_group(ui, "Use whole object");
    }

    /// How Select Voxels picks, and the settings of that way of picking.
    fn select_by_groups(&mut self, ui: &mut Ui) {
        group(ui, "Select by", |ui| {
            column(ui, |ui| {
                for (by, icon, label, tip) in [
                    (SelectBy::Brush, Icon::Brush, "Brush", "Paint over voxels (1)"),
                    (SelectBy::Box, Icon::BoxShape, "Box", "Drag out a box; wheel adds depth (2)"),
                    (SelectBy::Colour, Icon::Palette, "Colour", "Click a voxel to take its colour (3)"),
                ] {
                    if small(ui, Some(icon), label, self.select_by == by, true, tip) {
                        self.select_by = by;
                    }
                }
            });
        });
        match self.select_by {
            SelectBy::Brush => self.brush_group(ui, true),
            SelectBy::Colour => group(ui, "Colour", |ui| {
                column(ui, |ui| {
                    let tip = "Every voxel of the clicked colour";
                    if small(ui, None, "Everywhere", !self.colour_connected, true, tip) {
                        self.colour_connected = false;
                    }
                    let tip = "Only those joined to the clicked voxel through that colour";
                    if small(ui, None, "Touching", self.colour_connected, true, tip) {
                        self.colour_connected = true;
                    }
                });
            }),
            SelectBy::Box => {}
        }
    }

    fn selection_groups(&mut self, ui: &mut Ui) {
        let selection = self.selection().map(|s| s.hi - s.lo + IVec3::ONE);
        group(ui, "Selection", |ui| {
            column(ui, |ui| {
                if small(ui, Some(Icon::SelectVoxels), "Select all", false, true, "Select the whole object (Ctrl+A)") {
                    self.commands.push(Command::SelectAllVoxels);
                }
                let has = selection.is_some();
                if small(ui, None, "Deselect", false, has, "Clear the selection (Esc)") {
                    self.commands.push(Command::Deselect);
                }
                if small(ui, Some(Icon::Delete), "Delete voxels", false, has, "Remove the selected voxels (Del)") {
                    self.commands.push(Command::DeleteVoxels);
                }
            });
            ui.label(match selection {
                Some(d) => {
                    let count = self.selected_count();
                    format!("{count} voxels\nwithin\n{} x {} x {}", d.x, d.y, d.z)
                }
                None => "Nothing\nselected".into(),
            });
        });
        group(ui, "Keys", |ui| {
            ui.label("Shift: add to the\nselection\nAlt: the object's walls");
        });
    }

    fn shape_groups(&mut self, ui: &mut Ui) {
        let shaped = matches!(self.tool, Tool::Attach | Tool::Erase | Tool::Paint);
        group(ui, "Shape", |ui| {
            column(ui, |ui| {
                for (shape, icon, label, tip) in [
                    (Shape::Brush, Icon::Brush, "Brush", "Draw freehand (1)"),
                    (Shape::Box, Icon::BoxShape, "Box", "Drag out a box; wheel adds depth (2)"),
                    (Shape::Line, Icon::Line, "Line", "Drag out a straight line (3)"),
                ] {
                    if small(ui, Some(icon), label, self.shape == shape, shaped, tip) {
                        self.shape = shape;
                    }
                }
            });
        });
        self.brush_group(ui, shaped && self.shape != Shape::Box);
    }

    fn brush_group(&mut self, ui: &mut Ui, sized: bool) {
        group(ui, "Brush", |ui| {
            column(ui, |ui| {
                ui.add_enabled_ui(sized, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Size");
                        ui.add(egui::DragValue::new(&mut self.brush_size).range(1..=32).speed(0.15))
                            .on_hover_text("Brush size in voxels ( [ and ] )");
                    });
                    if small(ui, None, "Cube", !self.brush_round, sized, "Square brush") {
                        self.brush_round = false;
                    }
                    if small(ui, None, "Sphere", self.brush_round, sized, "Round brush") {
                        self.brush_round = true;
                    }
                });
            });
        });
    }

    fn fill_groups(&mut self, ui: &mut Ui) {
        group(ui, "Pattern", |ui| {
            column(ui, |ui| {
                for (pattern, label, tip) in [
                    (Pattern::Solid, "Solid", "Fill with the current colour"),
                    (Pattern::Random, "Random", "Each voxel gets a pseudorandom colour of the mix"),
                    (Pattern::Noise, "Noise", "Smooth patches that run through the mix"),
                ] {
                    if small(ui, None, label, self.fill_pattern == pattern, true, tip) {
                        self.fill_pattern = pattern;
                    }
                }
            });
        });
        group(ui, "Replace", |ui| {
            column(ui, |ui| {
                for (scope, label, tip) in [
                    (Scope::SameColor, "Same colour", "The connected area of the clicked colour"),
                    (Scope::Connected, "Connected", "Everything touching the clicked voxel"),
                    (Scope::Object, "Whole object", "Every voxel of the object"),
                ] {
                    if small(ui, None, label, self.fill_scope == scope, true, tip) {
                        self.fill_scope = scope;
                    }
                }
            });
        });
        if self.fill_pattern == Pattern::Solid {
            return;
        }
        group(ui, "Colour mix", |ui| {
            column(ui, |ui| {
                self.mix_strip(ui);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let tip = "Use the eight shades in the current colour's palette row";
                    if small(ui, None, "Row", false, true, tip) {
                        let first = (self.color.max(1) - 1) / 8 * 8 + 1;
                        self.fill_mix = (first..=first.saturating_add(7)).collect();
                    }
                    let tip = "Use every index of the current colour's Teardown material";
                    if small(ui, None, "Material", false, true, tip) {
                        self.fill_mix = teardown::material_of(self.color).indices().collect();
                    }
                });
                ui.label(format!("{} colours", self.fill_mix.len()));
            });
        });
        group(ui, "Variation", |ui| {
            column(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Seed");
                    ui.add(egui::DragValue::new(&mut self.fill_seed).range(0..=99_999));
                    if small(ui, None, "New", false, true, "Pick another seed") {
                        self.fill_seed = fill::next_seed(self.fill_seed);
                    }
                });
                ui.add_enabled_ui(self.fill_pattern == Pattern::Noise, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Scale");
                        ui.add(
                            egui::DragValue::new(&mut self.noise_scale)
                                .range(1.0..=64.0)
                                .speed(0.2)
                                .max_decimals(1),
                        )
                        .on_hover_text("Size of the patches in voxels");
                    });
                    ui.horizontal(|ui| {
                        ui.label("Detail");
                        ui.add(
                            egui::DragValue::new(&mut self.noise_detail)
                                .range(1..=5)
                                .speed(0.05),
                        )
                        .on_hover_text("More detail gives rougher edges");
                    });
                });
            });
        });
    }

    /// The colours of the fill mix side by side.
    fn mix_strip(&self, ui: &mut Ui) {
        let (rect, response) = ui.allocate_exact_size(vec2(112.0, 22.0), Sense::hover());
        let width = rect.width() / self.fill_mix.len().max(1) as f32;
        for (i, index) in self.fill_mix.iter().enumerate() {
            let c = self.project.palette[*index as usize];
            let min = rect.min + vec2(i as f32 * width, 0.0);
            ui.painter().rect_filled(
                Rect::from_min_size(min, vec2(width, rect.height())),
                0.0,
                Color32::from_rgb(c[0], c[1], c[2]),
            );
        }
        ui.painter().rect_stroke(
            rect,
            0.0,
            Stroke::new(1.0, theme::veil(theme::current().theme.ribbon)),
            StrokeKind::Inside,
        );
        response.on_hover_text("Shift or Ctrl + click colours in the palette to change the mix");
    }

    fn mirror_and_colour_groups(&mut self, ui: &mut Ui) {
        group(ui, "Symmetry", |ui| {
            column(ui, |ui| {
                for (axis, label) in ["Mirror X", "Mirror Y", "Mirror Z"].iter().enumerate() {
                    let tip = "Repeat every edit on the other side of the object";
                    if small(ui, Some(Icon::Flip), label, self.mirror[axis], true, tip) {
                        self.mirror[axis] = !self.mirror[axis];
                    }
                }
            });
        });
        group(ui, "Colour", |ui| {
            column(ui, |ui| {
                let c = self.project.palette[self.color as usize];
                let (rect, _) = ui.allocate_exact_size(vec2(96.0, 30.0), Sense::hover());
                let radius = theme::current().radius();
                ui.painter()
                    .rect_filled(rect, radius, Color32::from_rgb(c[0], c[1], c[2]));
                ui.painter().rect_stroke(
                    rect,
                    radius,
                    Stroke::new(1.0, theme::veil(theme::current().theme.ribbon)),
                    StrokeKind::Inside,
                );
                ui.label(format!("Index {}", self.color));
                if self.color == HOLE_INDEX {
                    ui.colored_label(theme::warning(), "Adds holes")
                        .on_hover_text("Voxels in index 255 add holes to objects");
                } else {
                    ui.label(panels::index_label(self.color));
                }
            });
        });
    }

    fn object_tab(&mut self, ui: &mut Ui) {
        group(ui, "Objects", |ui| {
            self.command(ui, Command::NewObject, Icon::New, "New", "Add an empty object");
            self.command(ui, Command::Duplicate, Icon::Duplicate, "Duplicate", "Copy the selected object (Ctrl+D)");
            let several = self.project.objects.len() > 1;
            if large(ui, Icon::Delete, "Delete", false, several, "Delete the selected object (Del)") {
                self.commands.push(Command::Delete);
            }
            self.command(ui, Command::Merge, Icon::Merge, "Merge\nvisible", "Combine all visible objects into one");
        });
        group(ui, "Select and move", |ui| {
            for (tool, icon, label, tip) in [
                (Tool::Select, Icon::Select, "Select", "Click an object to work on it (V)"),
                (Tool::Move, Icon::Move, "Move", "Drag objects; hold Shift to move up and down (M)"),
            ] {
                if large(ui, icon, label, self.tool == tool, true, tip) {
                    self.set_tool(tool);
                }
            }
        });
        group(ui, "Rotate 90°", |ui| {
            column(ui, |ui| {
                for (axis, label) in ["About X", "About Y", "About Z"].iter().enumerate() {
                    self.small_command(ui, Command::Rotate(axis), Some(Icon::Rotate), label, "Quarter turn");
                }
            });
        });
        group(ui, "Flip", |ui| {
            column(ui, |ui| {
                for (axis, label) in ["Along X", "Along Y", "Along Z"].iter().enumerate() {
                    self.small_command(ui, Command::Flip(axis), Some(Icon::Flip), label, "Mirror the voxels");
                }
            });
        });
        group(ui, "Nudge", |ui| {
            for (minus, plus, labels) in [
                (IVec3::NEG_X, IVec3::X, ["- X", "+ X"]),
                (IVec3::NEG_Y, IVec3::Y, ["- Y", "+ Y"]),
                (IVec3::NEG_Z, IVec3::Z, ["- Z", "+ Z"]),
            ] {
                column(ui, |ui| {
                    let tip = "Move one voxel (arrow keys, Page Up and Page Down)";
                    self.small_command(ui, Command::Nudge(plus), None, labels[1], tip);
                    self.small_command(ui, Command::Nudge(minus), None, labels[0], tip);
                });
            }
        });
        group(ui, "Place", |ui| {
            self.command(ui, Command::DropToGround, Icon::Ground, "Drop to\nground", "Rest the lowest voxel on height 0");
            self.command(ui, Command::Recentre, Icon::Frame, "Centre", "Move over the middle of the world");
        });
        group(ui, "Size", |ui| {
            column(ui, |ui| {
                for (axis, label) in ["X", "Y", "Z"].iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(*label);
                        ui.add(egui::DragValue::new(&mut self.size_input[axis]).range(1..=256));
                    });
                }
            });
            self.command(ui, Command::ApplySize, Icon::Resize, "Resize", "Apply the size on the left");
            self.command(ui, Command::Trim, Icon::Trim, "Fit to\nvoxels", "Shrink the object around its voxels");
        });
        group(ui, "Visibility", |ui| {
            column(ui, |ui| {
                self.small_command(ui, Command::ToggleHidden, Some(Icon::EyeOff), "Hide or show", "Toggle the selected object (H)");
                self.small_command(ui, Command::Isolate, Some(Icon::Isolate), "Only this", "Hide every other object");
                self.small_command(ui, Command::ShowAll, Some(Icon::Eye), "Show all", "Unhide everything");
            });
        });
    }

    fn view_tab(&mut self, ui: &mut Ui) {
        group(ui, "Camera", |ui| {
            self.command(ui, Command::SetView(View::Iso), Icon::Iso, "Angled", "Three quarter view");
            self.command(ui, Command::SetView(View::Front), Icon::Front, "Front", "Look along +Y");
            self.command(ui, Command::SetView(View::Right), Icon::Side, "Right", "Look from +X");
            self.command(ui, Command::SetView(View::Top), Icon::Top, "Top", "Look down");
            column(ui, |ui| {
                self.small_command(ui, Command::SetView(View::Back), Some(Icon::Front), "Back", "Look along -Y");
                self.small_command(ui, Command::SetView(View::Left), Some(Icon::Side), "Left", "Look from -X");
            });
            self.command(ui, Command::Frame, Icon::Frame, "Frame\nobject", "Centre the selected object (F)");
            let ortho = self.camera.orthographic;
            if large(ui, Icon::Perspective, "Flat\n(ortho)", ortho, true, "Orthographic projection (O)") {
                self.camera.orthographic = !ortho;
            }
        });
        group(ui, "Show", |ui| {
            if large(ui, Icon::Grid, "Floor\ngrid", self.settings.show_grid, true, "Grid under the selected object") {
                self.settings.show_grid = !self.settings.show_grid;
            }
            if large(ui, Icon::Bounds, "Object\nbounds", self.settings.show_bounds, true, "Outline of the editable volume") {
                self.settings.show_bounds = !self.settings.show_bounds;
            }
            let tip = "Outlines of the objects besides the selected one";
            if large(ui, Icon::Bounds, "Other\nbounds", self.settings.show_other_bounds, true, tip) {
                self.settings.show_other_bounds = !self.settings.show_other_bounds;
            }
            if large(ui, Icon::Eye, "Other\nobjects", self.settings.show_others, true, "Show objects besides the selected one") {
                self.settings.show_others = !self.settings.show_others;
            }
        });
        group(ui, "Panels", |ui| {
            if large(ui, Icon::Palette, "Palette", self.settings.palette.visible, true, "Show the palette panel") {
                self.settings.palette.visible = !self.settings.palette.visible;
            }
            if large(ui, Icon::Panel, "Objects", self.settings.objects.visible, true, "Show the object list") {
                self.settings.objects.visible = !self.settings.objects.visible;
            }
            let shown = self.settings.properties.visible;
            if large(ui, Icon::Panel, "Properties", shown, true, "Show the properties panel") {
                self.settings.properties.visible = !shown;
            }
        });
    }

    fn teardown_tab(&mut self, ui: &mut Ui) {
        group(ui, "Palette", |ui| {
            self.command(
                ui,
                Command::TeardownPalette,
                Icon::Hammer,
                "Teardown\npalette",
                "Replace the colours with a palette laid out by material",
            );
            self.command(
                ui,
                Command::DefaultPalette,
                Icon::Palette,
                "Magica\ndefault",
                "Replace the colours with MagicaVoxel's default palette",
            );
        });
        let current = teardown::material_of(self.color);
        group(ui, "Material of the current colour", |ui| {
            let usable: Vec<Material> = Material::ALL
                .into_iter()
                .filter(|m| *m != Material::Reserved)
                .collect();
            for chunk in usable.chunks(3) {
                column(ui, |ui| {
                    for material in chunk {
                        if small(ui, None, material.label(), current == *material, true, material.behaviour()) {
                            self.commands.push(Command::AssignMaterial(*material));
                        }
                    }
                });
            }
        });
        group(ui, "Publish", |ui| {
            self.command(ui, Command::CheckModel, Icon::Check, "Check\nmodel", "Look for problems before exporting");
            self.command(ui, Command::ExportTeardown, Icon::Export, "Export\nmod", "Write a ready to play Teardown mod folder");
        });
    }
}
