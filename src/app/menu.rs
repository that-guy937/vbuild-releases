//! The application menu that drops down from the FILE button: file commands on
//! the left, recent files on the right and Exit underneath.

use std::path::PathBuf;

use eframe::egui::{
    self, Align2, Color32, FontId, Id, Key, Modifiers, Order, Rect, Sense, Stroke, StrokeKind, Ui,
    pos2, vec2,
};

use super::icons::{self, Icon};
use super::theme;
use super::{Command, Pending, VBuildApp};

const LEFT: f32 = 256.0;
const RIGHT: f32 = 300.0;
const ROW: f32 = 22.0;
const SEPARATOR: f32 = 11.0;
const FOOTER: f32 = 28.0;

/// Icon, label, shortcut and command; `None` is a separator.
type Entry = Option<(Icon, &'static str, &'static str, Command)>;

const ENTRIES: &[Entry] = &[
    Some((Icon::New, "New", "Ctrl+N", Command::New)),
    Some((Icon::Open, "Open from File...", "Ctrl+O", Command::Open)),
    Some((Icon::Import, "Import Objects...", "", Command::Import)),
    None,
    Some((Icon::Save, "Save to File", "Ctrl+S", Command::Save)),
    Some((Icon::SaveAs, "Save to File As...", "Ctrl+Shift+S", Command::SaveAs)),
    Some((Icon::Export, "Export Object...", "", Command::ExportSelected)),
    Some((Icon::Hammer, "Export Teardown Mod...", "", Command::ExportTeardown)),
    None,
    Some((Icon::Settings, "Settings...", "Alt+S", Command::Settings)),
    Some((Icon::Help, "Help and Shortcuts...", "F1", Command::Help)),
];

fn label(ui: &Ui, at: egui::Pos2, text: &str, color: Color32) -> Rect {
    ui.painter()
        .text(at, Align2::LEFT_CENTER, text, FontId::proportional(12.5), color)
}

/// A clickable line of the menu with its hover highlight.
fn row(ui: &mut Ui, rect: Rect, id: impl std::hash::Hash + std::fmt::Debug) -> egui::Response {
    let response = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    if response.hovered() {
        let look = theme::current();
        ui.painter().rect_filled(rect, look.radius(), look.theme.hover);
    }
    response
}

impl VBuildApp {
    pub(super) fn application_menu(&mut self, ctx: &egui::Context) {
        if !self.menu_open {
            return;
        }
        if self.dialog.is_some() {
            self.menu_open = false;
            return;
        }
        let mut command = None;
        let mut open: Option<PathBuf> = None;
        let position = pos2(self.menu_button.left(), self.menu_button.bottom() - 1.0);
        let area = egui::Area::new(Id::unique("application menu"))
            .order(Order::Foreground)
            .fixed_pos(position)
            .show(ctx, |ui| {
                let look = theme::current();
                let t = look.theme;
                egui::Frame::new()
                    .fill(t.ribbon)
                    .stroke(Stroke::new(1.0, theme::mix(t.ribbon, t.text, 0.11)))
                    .corner_radius(look.radius())
                    .inner_margin(6.0)
                    .show(ui, |ui| self.menu_contents(ui, &mut command, &mut open));
            });

        // The digits next to the recent files open them.
        let digits = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ];
        for (key, path) in digits
            .into_iter()
            .zip(self.recent.files().iter().take(self.settings.recent_files))
        {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                open = Some(path.clone());
            }
        }

        let menu = area.response.rect;
        let button = self.menu_button;
        let outside = ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| !menu.contains(p) && !button.contains(p))
        });
        if outside || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.menu_open = false;
        }
        if let Some(command) = command {
            self.menu_open = false;
            self.commands.push(command);
            ctx.request_repaint();
        }
        if let Some(path) = open {
            self.menu_open = false;
            self.request(Pending::Open(Some(path)));
            ctx.request_repaint();
        }
    }

    fn menu_contents(
        &mut self,
        ui: &mut Ui,
        command: &mut Option<Command>,
        open: &mut Option<PathBuf>,
    ) {
        let rows: f32 = ENTRIES
            .iter()
            .map(|e| if e.is_some() { ROW } else { SEPARATOR })
            .sum();
        let shown = self.recent.files().len().min(self.settings.recent_files);
        // Whichever column is taller sets the height.
        let columns = (rows + 10.0).max(36.0 + shown.max(1) as f32 * ROW);
        let t = theme::current().theme;
        let (area, _) =
            ui.allocate_exact_size(vec2(LEFT + RIGHT, columns + FOOTER), Sense::hover());
        let edge = Stroke::new(1.0, t.edge);
        let upper = Rect::from_min_size(area.min, vec2(LEFT + RIGHT, columns));
        ui.painter().rect_stroke(upper, 0.0, edge, StrokeKind::Inside);
        ui.painter()
            .vline(area.left() + LEFT, upper.y_range(), edge);

        let mut y = area.top() + 5.0;
        for (i, entry) in ENTRIES.iter().enumerate() {
            let Some((icon, name, shortcut, action)) = entry else {
                ui.painter().hline(
                    area.left() + 8.0..=area.left() + LEFT - 8.0,
                    y + SEPARATOR * 0.5,
                    edge,
                );
                y += SEPARATOR;
                continue;
            };
            let rect = Rect::from_min_size(pos2(area.left() + 1.0, y), vec2(LEFT - 2.0, ROW));
            if row(ui, rect, ("command", i)).clicked() {
                *command = Some(*action);
            }
            let middle = rect.center().y;
            let square = Rect::from_center_size(pos2(area.left() + 19.0, middle), vec2(14.0, 14.0));
            icons::draw(ui.painter(), square, *icon, t.text, false);
            label(ui, pos2(area.left() + 40.0, middle), name, t.text);
            label(ui, pos2(area.left() + 178.0, middle), shortcut, t.text);
            y += ROW;
        }

        // Recent files.
        let left = area.left() + LEFT;
        ui.painter().text(
            pos2(left + 9.0, area.top() + 14.0),
            Align2::LEFT_CENTER,
            "Recent Files",
            FontId::proportional(13.0),
            theme::contrast(t.ribbon),
        );
        ui.painter()
            .hline(left..=area.right(), area.top() + 27.0, edge);
        let mut y = area.top() + 30.0;
        if shown == 0 {
            label(ui, pos2(left + 9.0, y + ROW * 0.5), "No recent files yet", t.muted);
        }
        for (i, path) in self.recent.files().iter().take(shown).enumerate() {
            let rect = Rect::from_min_size(pos2(left + 1.0, y), vec2(RIGHT - 2.0, ROW));
            let response = row(ui, rect, ("recent", i));
            let middle = rect.center().y;
            let digit = label(ui, pos2(left + 9.0, middle), &(i + 1).to_string(), t.text);
            ui.painter().hline(
                digit.x_range(),
                digit.bottom() - 1.0,
                Stroke::new(1.0, t.text),
            );
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            ui.painter_at(rect.shrink2(vec2(6.0, 0.0))).text(
                pos2(digit.right() + 5.0, middle),
                Align2::LEFT_CENTER,
                name,
                FontId::proportional(12.5),
                t.text,
            );
            if response.on_hover_text(path.display().to_string()).clicked() {
                *open = Some(path.clone());
            }
            y += ROW;
        }

        let exit = Rect::from_min_max(
            pos2(area.right() - 52.0, upper.bottom() + 6.0),
            area.right_bottom(),
        );
        if row(ui, exit, "exit").clicked() {
            *command = Some(Command::Exit);
        }
        ui.painter().text(
            exit.center(),
            Align2::CENTER_CENTER,
            "Exit",
            FontId::proportional(12.5),
            t.text,
        );
    }
}
