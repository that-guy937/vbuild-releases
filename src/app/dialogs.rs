//! Modal dialogs.

use eframe::egui::{self, Color32, Id, Key, Modal};
use vbuild::teardown::{Physics, Severity};

use super::{Dialog, VBuildApp};

const CONTROLS: &[(&str, &str)] = &[
    ("Orbit", "Right-drag"),
    ("Pan", "Middle-drag, or Shift + right-drag"),
    ("Zoom", "Mouse wheel"),
    ("Frame the object", "F"),
    ("Orthographic view", "O"),
    ("Attach, Erase, Paint", "A, E, P"),
    ("Fill, Pick", "G, I"),
    ("Select or move an object", "V, M"),
    ("Select or move voxels", "S, T"),
    ("Select by brush, box or colour", "1, 2, 3 with Select Voxels"),
    ("Add to the voxel selection", "Shift + select"),
    ("Select all voxels, deselect", "Ctrl+A, Esc"),
    ("Mirror or repeat voxels", "X, R"),
    ("Apply the mirror or repeat preview", "Enter"),
    ("Pick a colour quickly", "Ctrl + click"),
    ("Work on the object's walls", "Hold Alt (Attach, Erase, Paint, Fill, Select Voxels, Mirror, Repeat)"),
    ("Fill mix: range of colours", "Shift + click the palette"),
    ("Fill mix: add or remove one", "Ctrl + click the palette"),
    ("Close the application menu", "Escape"),
    ("Settings", "Alt+S"),
    ("Scale a panel's content", "Ctrl + wheel over it"),
    ("Brush, Box, Line", "1, 2, 3"),
    ("Box or line depth", "Mouse wheel while dragging"),
    ("Brush size", "[ and ]"),
    ("Nudge the object", "Arrow keys, Page Up / Down"),
    ("Hide or show", "H"),
    ("Duplicate, delete object", "Ctrl+D, Delete"),
    ("Undo, redo", "Ctrl+Z, Ctrl+Y"),
    ("New, open, save, save as", "Ctrl+N, Ctrl+O, Ctrl+S, Ctrl+Shift+S"),
];

impl VBuildApp {
    pub(super) fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.dialog.take() else { return };
        // Each arm returns the dialog if it should stay open.
        let keep = match dialog {
            Dialog::Unsaved(pending) => {
                let mut choice = None;
                let response = Modal::new(Id::unique("unsaved")).show(ctx, |ui| {
                    ui.set_width(340.0);
                    ui.heading("Save changes?");
                    ui.label(format!("{} has unsaved changes.", self.file_name()));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() {
                            choice = Some(Some(true));
                        }
                        if ui.button("Don't save").clicked() {
                            choice = Some(Some(false));
                        }
                        if ui.button("Cancel").clicked() {
                            choice = Some(None);
                        }
                    });
                });
                if response.should_close() {
                    choice = choice.or(Some(None));
                }
                match choice {
                    None => Some(Dialog::Unsaved(pending)),
                    Some(None) => None,
                    Some(Some(save)) => {
                        if !save || self.save(false) {
                            self.proceed(pending);
                        }
                        // `save` or `proceed` may have opened a dialog of their own.
                        None
                    }
                }
            }
            Dialog::Export(mut options) => {
                let (mut export, mut cancel) = (false, false);
                let response = Modal::new(Id::unique("export")).show(ctx, |ui| {
                    ui.set_width(420.0);
                    ui.heading("Export Teardown mod");
                    ui.add_space(6.0);
                    egui::Grid::new("export fields")
                        .num_columns(2)
                        .spacing([10.0, 6.0])
                        .show(ui, |ui| {
                            ui.label("Mod name");
                            ui.add(egui::TextEdit::singleline(&mut options.mod_name).desired_width(280.0));
                            ui.end_row();
                            ui.label("Author");
                            ui.add(egui::TextEdit::singleline(&mut options.author).desired_width(280.0));
                            ui.end_row();
                            ui.label("Description");
                            ui.add(egui::TextEdit::singleline(&mut options.description).desired_width(280.0));
                            ui.end_row();
                            ui.label("Physics");
                            ui.vertical(|ui| {
                                for (value, label) in [
                                    (Physics::Static, "Static: fixed to the world"),
                                    (Physics::OneBody, "Movable as one piece"),
                                    (Physics::SeparateBodies, "Each object moves on its own"),
                                ] {
                                    ui.radio_value(&mut options.physics, value, label);
                                }
                            });
                            ui.end_row();
                        });
                    ui.add_space(6.0);
                    ui.weak(
                        "Writes info.txt, a test level, a spawnable prefab and the model. \
                         Hidden and empty objects are left out.",
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let named = !options.mod_name.trim().is_empty();
                        if ui
                            .add_enabled(named, egui::Button::new("Choose folder and export"))
                            .clicked()
                        {
                            export = true;
                        }
                        cancel = ui.button("Cancel").clicked();
                    });
                });
                self.export_options = options.clone();
                if export {
                    self.write_teardown_mod();
                    None
                } else if cancel || response.should_close() {
                    None
                } else {
                    Some(Dialog::Export(options))
                }
            }
            Dialog::Check(issues) => {
                let mut close = false;
                let mut select = None;
                let response = Modal::new(Id::unique("check")).show(ctx, |ui| {
                    ui.set_width(480.0);
                    ui.heading("Teardown check");
                    if issues.is_empty() {
                        ui.label("No problems found. The model is ready to export.");
                    } else {
                        ui.label(format!("{} notes. Click one to select its object.", issues.len()));
                        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                            for issue in &issues {
                                let (tag, color) = match issue.severity {
                                    Severity::Warning => ("Warning", Color32::from_rgb(240, 190, 80)),
                                    Severity::Info => ("Note", Color32::from_rgb(130, 180, 240)),
                                };
                                ui.horizontal_wrapped(|ui| {
                                    ui.colored_label(color, tag);
                                    let line = ui.add(
                                        egui::Label::new(&issue.message).wrap().sense(egui::Sense::click()),
                                    );
                                    if line.clicked() && issue.object.is_some() {
                                        select = issue.object;
                                        close = true;
                                    }
                                });
                            }
                        });
                    }
                    ui.add_space(8.0);
                    close |= ui.button("Close").clicked();
                });
                if let Some(id) = select {
                    self.selected = id;
                }
                (!close && !response.should_close()).then_some(Dialog::Check(issues))
            }
            Dialog::Help => {
                let mut close = false;
                let response = Modal::new(Id::unique("help")).show(ctx, |ui| {
                    ui.set_width(460.0);
                    ui.heading(format!("VBuild {}", self.updater.version));
                    ui.label("A voxel editor for MagicaVoxel projects and Teardown mods.");
                    ui.add_space(8.0);
                    egui::Grid::new("controls")
                        .num_columns(2)
                        .striped(true)
                        .spacing([24.0, 3.0])
                        .show(ui, |ui| {
                            for (action, keys) in CONTROLS {
                                ui.label(*action);
                                ui.strong(*keys);
                                ui.end_row();
                            }
                        });
                    ui.add_space(8.0);
                    close = ui.button("Close").clicked();
                });
                (!close && !response.should_close()).then_some(Dialog::Help)
            }
            Dialog::Message { title, text } => {
                let mut close = false;
                let response = Modal::new(Id::unique("message")).show(ctx, |ui| {
                    ui.set_width(420.0);
                    ui.heading(&title);
                    egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                        ui.add(egui::Label::new(&text).wrap().selectable(true));
                    });
                    ui.add_space(8.0);
                    close = ui.button("OK").clicked() || ui.input(|i| i.key_pressed(Key::Enter));
                });
                (!close && !response.should_close()).then_some(Dialog::Message { title, text })
            }
            Dialog::Update(update) => {
                let (mut install, mut later) = (false, false);
                let response = Modal::new(Id::unique("update")).show(ctx, |ui| {
                    ui.set_width(420.0);
                    ui.heading("Update available");
                    ui.label(format!(
                        "VBuild {} is available. You have {}.",
                        update.version, self.updater.version
                    ));
                    ui.add_space(6.0);
                    ui.label(
                        "Installing closes VBuild, after offering to save your work, and \
                         Windows will ask for administrator approval.",
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        install = ui.button("Download and install").clicked();
                        later = ui.button("Not now").clicked();
                    });
                });
                if install {
                    self.updater.download(ctx, update);
                    self.status.clone_from(&self.updater.status);
                    None
                } else {
                    (!later && !response.should_close()).then_some(Dialog::Update(update))
                }
            }
        };
        // Do not overwrite a dialog opened while handling this one.
        if self.dialog.is_none() {
            self.dialog = keep;
        }
    }
}
