//! User settings, kept as `key=value` lines in `%APPDATA%\VBuild\settings.txt`.

use std::path::PathBuf;

use eframe::egui::Color32;
use glam::IVec3;
use vbuild::model::MAX_DIM;

use super::theme::{Look, PRESETS, RibbonStyle};

#[derive(Clone, PartialEq)]
pub struct PanelState {
    pub visible: bool,
    /// Shown in a window of its own.
    pub detached: bool,
    /// Size of the text and controls inside.
    pub scale: f32,
}

impl Default for PanelState {
    fn default() -> Self {
        Self { visible: true, detached: false, scale: 1.0 }
    }
}

#[derive(Clone, PartialEq)]
pub struct Settings {
    pub look: Look,
    pub ui_scale: f32,
    pub quick_access: bool,
    pub captions: bool,
    pub status_bar: bool,

    pub palette: PanelState,
    pub objects: PanelState,
    pub properties: PanelState,
    pub palette_left: bool,
    pub objects_left: bool,
    pub palette_width: f32,
    pub objects_width: f32,

    pub show_grid: bool,
    pub show_bounds: bool,
    pub show_other_bounds: bool,
    pub show_others: bool,
    pub start_flat: bool,
    pub grid_opacity: f32,
    pub occlusion: f32,
    pub other_brightness: f32,
    pub orbit_speed: f32,
    pub zoom_speed: f32,
    pub invert_x: bool,
    pub invert_y: bool,
    pub invert_zoom: bool,

    pub start_size: [i32; 3],
    pub start_teardown: bool,
    pub start_colour: u8,
    pub start_brush_size: i32,
    pub start_brush_round: bool,
    pub undo_steps: usize,

    pub recent_files: usize,
    pub author: String,
    pub maximized: bool,

    /// Check for a newer version at startup.
    pub auto_update: bool,
    /// The last version of VBuild found among the releases. Not a setting the user
    /// picks; it is kept here so that being offline does not mark a release as a
    /// development build.
    pub released: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            look: RibbonStyle::Default.look(),
            ui_scale: 1.0,
            quick_access: true,
            captions: true,
            status_bar: true,
            palette: PanelState::default(),
            objects: PanelState::default(),
            properties: PanelState::default(),
            palette_left: true,
            objects_left: false,
            palette_width: 252.0,
            objects_width: 250.0,
            show_grid: true,
            show_bounds: true,
            show_other_bounds: true,
            show_others: true,
            start_flat: false,
            grid_opacity: 1.0,
            occlusion: 1.0,
            other_brightness: 0.72,
            orbit_speed: 1.0,
            zoom_speed: 1.0,
            invert_x: false,
            invert_y: false,
            invert_zoom: false,
            start_size: [40; 3],
            start_teardown: true,
            start_colour: 57,
            start_brush_size: 1,
            start_brush_round: false,
            undo_steps: 100,
            recent_files: 5,
            author: String::new(),
            maximized: false,
            auto_update: true,
            released: String::new(),
        }
    }
}

/// A value that can be written to and read from one line of the settings file.
trait Field {
    fn write(&self) -> String;
    /// Leaves the value alone if the text makes no sense.
    fn read(&mut self, text: &str);
}

macro_rules! parsed_field {
    ($($type:ty),*) => {$(
        impl Field for $type {
            fn write(&self) -> String {
                self.to_string()
            }
            fn read(&mut self, text: &str) {
                if let Ok(value) = text.parse() {
                    *self = value;
                }
            }
        }
    )*};
}
parsed_field!(bool, i32, u8, usize, f32);

impl Field for String {
    fn write(&self) -> String {
        self.clone()
    }
    fn read(&mut self, text: &str) {
        text.clone_into(self);
    }
}

impl Field for Color32 {
    fn write(&self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r(), self.g(), self.b())
    }
    fn read(&mut self, text: &str) {
        let hex = text.strip_prefix('#').filter(|h| h.len() == 6);
        if let Some(value) = hex.and_then(|h| u32::from_str_radix(h, 16).ok()) {
            *self = Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8);
        }
    }
}

impl Field for RibbonStyle {
    fn write(&self) -> String {
        format!("{self:?}")
    }
    fn read(&mut self, text: &str) {
        if let Some(style) = RibbonStyle::ALL.into_iter().find(|s| format!("{s:?}") == text) {
            *self = style;
        }
    }
}

impl Settings {
    fn fields(&mut self) -> Vec<(&'static str, &mut dyn Field)> {
        let Settings {
            look,
            ui_scale,
            quick_access,
            captions,
            status_bar,
            palette,
            objects,
            properties,
            palette_left,
            objects_left,
            palette_width,
            objects_width,
            show_grid,
            show_bounds,
            show_other_bounds,
            show_others,
            start_flat,
            grid_opacity,
            occlusion,
            other_brightness,
            orbit_speed,
            zoom_speed,
            invert_x,
            invert_y,
            invert_zoom,
            start_size: [width, depth, height],
            start_teardown,
            start_colour,
            start_brush_size,
            start_brush_round,
            undo_steps,
            recent_files,
            author,
            maximized,
            auto_update,
            released,
        } = self;
        let mut fields: Vec<(&'static str, &mut dyn Field)> = vec![
            ("ribbon.style", &mut look.style),
            ("ribbon.rounding", &mut look.rounding),
            ("ribbon.quick_access", quick_access),
            ("ribbon.captions", captions),
            ("ui.scale", ui_scale),
            ("ui.status_bar", status_bar),
            ("palette.visible", &mut palette.visible),
            ("palette.detached", &mut palette.detached),
            ("palette.scale", &mut palette.scale),
            ("palette.left", palette_left),
            ("palette.width", palette_width),
            ("objects.visible", &mut objects.visible),
            ("objects.detached", &mut objects.detached),
            ("objects.scale", &mut objects.scale),
            ("objects.left", objects_left),
            ("objects.width", objects_width),
            ("properties.visible", &mut properties.visible),
            ("properties.detached", &mut properties.detached),
            ("properties.scale", &mut properties.scale),
            ("view.grid", show_grid),
            ("view.bounds", show_bounds),
            ("view.other_bounds", show_other_bounds),
            ("view.others", show_others),
            ("view.start_flat", start_flat),
            ("view.grid_opacity", grid_opacity),
            ("view.occlusion", occlusion),
            ("view.other_brightness", other_brightness),
            ("view.orbit_speed", orbit_speed),
            ("view.zoom_speed", zoom_speed),
            ("view.invert_x", invert_x),
            ("view.invert_y", invert_y),
            ("view.invert_zoom", invert_zoom),
            ("new.width", width),
            ("new.depth", depth),
            ("new.height", height),
            ("new.teardown_palette", start_teardown),
            ("new.colour", start_colour),
            ("new.brush_size", start_brush_size),
            ("new.brush_round", start_brush_round),
            ("edit.undo_steps", undo_steps),
            ("files.recent", recent_files),
            ("files.author", author),
            ("window.maximized", maximized),
            ("update.automatic", auto_update),
            ("update.released", released),
        ];
        for (key, _, colour) in look.theme.colours_mut() {
            fields.push((key, colour));
        }
        fields
    }

    /// Keeps hand edited values within the ranges the settings window allows.
    fn sanitize(&mut self) {
        let clamp = |v: &mut f32, lo: f32, hi: f32| {
            *v = if v.is_finite() { v.clamp(lo, hi) } else { lo };
        };
        clamp(&mut self.look.rounding, 0.0, 12.0);
        clamp(&mut self.ui_scale, 0.6, 2.5);
        for panel in [&mut self.palette, &mut self.objects, &mut self.properties] {
            clamp(&mut panel.scale, 0.7, 2.0);
        }
        clamp(&mut self.palette_width, 190.0, 700.0);
        clamp(&mut self.objects_width, 190.0, 700.0);
        clamp(&mut self.grid_opacity, 0.0, 3.0);
        clamp(&mut self.occlusion, 0.0, 1.5);
        clamp(&mut self.other_brightness, 0.2, 1.0);
        clamp(&mut self.orbit_speed, 0.2, 3.0);
        clamp(&mut self.zoom_speed, 0.2, 3.0);
        self.start_size = self.start_size.map(|v| v.clamp(1, MAX_DIM));
        self.start_colour = self.start_colour.max(1);
        self.start_brush_size = self.start_brush_size.clamp(1, 32);
        self.undo_steps = self.undo_steps.clamp(1, 1000);
        self.recent_files = self.recent_files.min(9);
        // Earlier versions let one style take another's preset; put that right.
        let theme = self.look.theme;
        if PRESETS.iter().any(|(_, style, preset)| *preset == theme && *style != self.look.style) {
            self.look.theme = self.look.style.look().theme;
        }
    }

    pub fn start_size(&self) -> IVec3 {
        IVec3::from_array(self.start_size)
    }

    pub fn path() -> Option<PathBuf> {
        std::env::var_os("APPDATA")
            .map(|dir| PathBuf::from(dir).join("VBuild").join("settings.txt"))
    }

    pub fn load() -> Self {
        let text = Self::path()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .unwrap_or_default();
        Self::from_text(&text)
    }

    fn from_text(text: &str) -> Self {
        let lines: Vec<(&str, &str)> = text.lines().filter_map(|l| l.split_once('=')).collect();
        let mut settings = Settings::default();
        // The style decides the starting colours, so it is applied first.
        if let Some((_, value)) = lines.iter().find(|(k, _)| *k == "ribbon.style") {
            let mut style = RibbonStyle::Default;
            style.read(value);
            settings.look = style.look();
        }
        let mut fields = settings.fields();
        for (key, value) in lines {
            if let Some((_, field)) = fields.iter_mut().find(|(k, _)| *k == key) {
                field.read(value);
            }
        }
        drop(fields);
        settings.sanitize();
        settings
    }

    fn to_text(&self) -> String {
        self.clone()
            .fields()
            .iter()
            .map(|(key, field)| format!("{key}={}\n", field.write().replace(['\r', '\n'], " ")))
            .collect()
    }

    /// Settings are a convenience, so failing to write them is not reported.
    pub fn save(&self) {
        let Some(path) = Self::path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, self.to_text());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_being_written() {
        let mut settings = Settings {
            look: RibbonStyle::Office.look(),
            start_size: [12, 34, 56],
            author: "A name = with signs".into(),
            ..Settings::default()
        };
        settings.look.theme.accent = Color32::from_rgb(1, 2, 3);
        settings.palette.detached = true;
        assert!(Settings::from_text(&settings.to_text()) == settings);
        assert!(Settings::from_text("nonsense\nui.scale=wide\n") == Settings::default());
    }

    #[test]
    fn a_preset_from_another_style_is_not_kept() {
        let mut settings = Settings::default();
        settings.look.theme = RibbonStyle::Office.look().theme;
        let loaded = Settings::from_text(&settings.to_text());
        assert!(loaded.look.theme == RibbonStyle::Default.look().theme);
    }
}
