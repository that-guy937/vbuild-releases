//! The settings window. Changes apply as they are made.

use eframe::egui::{self, Slider, Ui};
use vbuild::model::MAX_DIM;
use vbuild::{teardown, update};

use super::settings::{PanelState, Settings};
use super::theme::{PRESETS, RibbonStyle};
use super::{VBuildApp, theme};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Appearance,
    Panels,
    View,
    Editing,
    Files,
    Updates,
}

const PAGES: [(Page, &str); 6] = [
    (Page::Appearance, "Appearance"),
    (Page::Panels, "Panels"),
    (Page::View, "3D view"),
    (Page::Editing, "Editing"),
    (Page::Files, "Files and window"),
    (Page::Updates, "Updates"),
];

fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.strong(text);
}

fn panel_rows(ui: &mut Ui, name: &str, panel: &mut PanelState) {
    heading(ui, name);
    ui.checkbox(&mut panel.visible, "Show");
    ui.checkbox(&mut panel.detached, "Detached into its own window");
    ui.add(Slider::new(&mut panel.scale, 0.7..=2.0).text("Content scale"));
}

impl VBuildApp {
    pub(super) fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut open = true;
        egui::Window::new("Settings")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([580.0, 470.0])
            .default_pos([240.0, 140.0])
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(120.0);
                        for (page, name) in PAGES {
                            ui.selectable_value(&mut self.settings_page, page, name);
                        }
                    });
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .id_salt("settings page")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.vertical(|ui| match self.settings_page {
                                Page::Appearance => self.appearance_page(ui),
                                Page::Panels => self.panels_page(ui),
                                Page::View => self.view_page(ui),
                                Page::Editing => self.editing_page(ui),
                                Page::Files => self.files_page(ui),
                                Page::Updates => self.updates_page(ui),
                            });
                        });
                });
            });
        self.settings_open = open;
    }

    fn appearance_page(&mut self, ui: &mut Ui) {
        let s = &mut self.settings;
        heading(ui, "Ribbon style");
        for style in RibbonStyle::ALL {
            if ui.radio(s.look.style == style, style.label()).clicked() && s.look.style != style {
                // A new style brings its own colours and corners.
                s.look = style.look();
            }
        }
        ui.checkbox(&mut s.quick_access, "Quick access buttons beside the File button");
        ui.checkbox(&mut s.captions, "Group captions");

        heading(ui, "Size and shape");
        ui.add(
            Slider::new(&mut s.ui_scale, 0.6..=2.5)
                .step_by(0.05)
                .text("Interface scale"),
        )
        .on_hover_text("Takes effect when you let go");
        ui.add(Slider::new(&mut s.look.rounding, 0.0..=12.0).step_by(1.0).text("Corner rounding"));

        heading(ui, "Colour presets");
        ui.horizontal_wrapped(|ui| {
            for (name, style, preset) in PRESETS {
                if style == s.look.style
                    && ui.selectable_label(s.look.theme == preset, name).clicked()
                {
                    s.look.theme = preset;
                }
            }
        });
        heading(ui, "Colours");
        egui::Grid::new("colours")
            .num_columns(4)
            .spacing([10.0, 6.0])
            .show(ui, |ui| {
                for (i, (_, name, colour)) in s.look.theme.colours_mut().into_iter().enumerate() {
                    let mut rgb = [colour.r(), colour.g(), colour.b()];
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        *colour = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                    }
                    ui.label(name);
                    if i % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
        ui.add_space(6.0);
        if ui.button("Reset colours for this style").clicked() {
            s.look = s.look.style.look();
        }
    }

    fn panels_page(&mut self, ui: &mut Ui) {
        let s = &mut self.settings;
        ui.label("Drag a panel's edge to resize it. Ctrl + wheel over a panel scales its content.");
        panel_rows(ui, "Palette", &mut s.palette);
        ui.horizontal(|ui| {
            ui.label("Dock on the");
            ui.selectable_value(&mut s.palette_left, true, "left");
            ui.selectable_value(&mut s.palette_left, false, "right");
        });
        panel_rows(ui, "Objects", &mut s.objects);
        ui.horizontal(|ui| {
            ui.label("Dock on the");
            ui.selectable_value(&mut s.objects_left, true, "left");
            ui.selectable_value(&mut s.objects_left, false, "right");
        });
        panel_rows(ui, "Properties", &mut s.properties);
        heading(ui, "Status bar");
        ui.checkbox(&mut s.status_bar, "Show");
    }

    fn view_page(&mut self, ui: &mut Ui) {
        let s = &mut self.settings;
        heading(ui, "Show");
        ui.checkbox(&mut s.show_grid, "Floor grid");
        ui.checkbox(&mut s.show_bounds, "Bounding box of the selected object");
        ui.checkbox(&mut s.show_other_bounds, "Bounding boxes of the other objects");
        ui.checkbox(&mut s.show_others, "Objects other than the selected one");
        ui.checkbox(&mut s.start_flat, "Start in flat (orthographic) view");
        heading(ui, "Drawing");
        ui.add(Slider::new(&mut s.grid_opacity, 0.0..=3.0).text("Grid strength"));
        ui.add(Slider::new(&mut s.occlusion, 0.0..=1.5).text("Corner shading"));
        ui.add(Slider::new(&mut s.other_brightness, 0.2..=1.0).text("Brightness of other objects"));
        heading(ui, "Mouse");
        ui.add(Slider::new(&mut s.orbit_speed, 0.2..=3.0).text("Orbit speed"));
        ui.add(Slider::new(&mut s.zoom_speed, 0.2..=3.0).text("Zoom speed"));
        ui.checkbox(&mut s.invert_x, "Invert orbit left and right");
        ui.checkbox(&mut s.invert_y, "Invert orbit up and down");
        ui.checkbox(&mut s.invert_zoom, "Invert zoom");
    }

    fn editing_page(&mut self, ui: &mut Ui) {
        let s = &mut self.settings;
        heading(ui, "Starting object size");
        ui.horizontal(|ui| {
            for (value, prefix) in s.start_size.iter_mut().zip(["X ", "Y ", "Z "]) {
                ui.add(egui::DragValue::new(value).prefix(prefix).range(1..=MAX_DIM));
            }
        });
        ui.weak("Used for new projects and new objects.");
        heading(ui, "New projects");
        ui.horizontal(|ui| {
            ui.label("Palette");
            ui.selectable_value(&mut s.start_teardown, true, "Teardown");
            ui.selectable_value(&mut s.start_teardown, false, "MagicaVoxel default");
        });
        ui.horizontal(|ui| {
            ui.label("Starting colour index");
            ui.add(egui::DragValue::new(&mut s.start_colour).range(1..=255));
            ui.weak(if s.start_teardown {
                teardown::material_of(s.start_colour).label()
            } else {
                ""
            });
        });
        if s.start_colour == teardown::HOLE_INDEX {
            ui.colored_label(theme::warning(), "Index 255 adds holes to objects.");
        }
        heading(ui, "Brush at startup");
        ui.add(Slider::new(&mut s.start_brush_size, 1..=32).text("Size"));
        ui.horizontal(|ui| {
            ui.selectable_value(&mut s.start_brush_round, false, "Cube");
            ui.selectable_value(&mut s.start_brush_round, true, "Sphere");
        });
        heading(ui, "Undo");
        ui.add(Slider::new(&mut s.undo_steps, 1..=1000).logarithmic(true).text("Steps kept"));
    }

    fn updates_page(&mut self, ui: &mut Ui) {
        heading(ui, "Updates");
        ui.checkbox(&mut self.settings.auto_update, "Check for updates when VBuild starts")
            .on_hover_text("You are asked before anything is downloaded or installed");
        ui.weak(format!("New installers are looked for at {}", update::REPOSITORY));
        ui.add_space(6.0);
        ui.label(format!("Installed version: {}", self.updater.version));
        let idle = !self.updater.busy();
        if ui.add_enabled(idle, egui::Button::new("Check now")).clicked() {
            self.updater.check(ui.ctx(), true);
        }
        if !self.updater.status.is_empty() {
            ui.add(egui::Label::new(&self.updater.status).wrap());
        }
    }

    fn files_page(&mut self, ui: &mut Ui) {
        heading(ui, "Recent files");
        ui.add(Slider::new(&mut self.settings.recent_files, 0..=9).text("Shown in the File menu"));
        if ui.button("Clear the list").clicked() {
            self.recent.clear();
        }
        heading(ui, "Teardown export");
        ui.horizontal(|ui| {
            ui.label("Default author");
            ui.add(
                egui::TextEdit::singleline(&mut self.settings.author)
                    .hint_text("your Windows user name"),
            );
        });
        heading(ui, "Window");
        ui.checkbox(&mut self.settings.maximized, "Start maximised");
        heading(ui, "All settings");
        if let Some(path) = Settings::path() {
            ui.weak(format!("Saved in {}", path.display()));
        }
        if ui.button("Restore every default").clicked() {
            // What GitHub said is not a preference, so it stays.
            let released = std::mem::take(&mut self.settings.released);
            self.settings = Settings { released, ..Settings::default() };
        }
    }
}
