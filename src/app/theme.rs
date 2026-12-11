//! Ribbon styles and colours, and how they carry over to the rest of the interface.

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, Visuals,
};

/// The shape of the ribbon. Each style also has colours of its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RibbonStyle {
    /// Modelled on Roblox Studio 2019.
    Default,
    /// Modelled on Microsoft Office: coloured tab strip, borderless tabs.
    Office,
    /// Modelled on the Windows Ribbon framework (UIRibbon.dll), as in Explorer.
    Windows,
}

impl RibbonStyle {
    pub const ALL: [RibbonStyle; 3] =
        [RibbonStyle::Default, RibbonStyle::Office, RibbonStyle::Windows];

    pub fn label(self) -> &'static str {
        match self {
            RibbonStyle::Default => "Default",
            RibbonStyle::Office => "Microsoft Office",
            RibbonStyle::Windows => "UIRibbon.dll (Windows)",
        }
    }

    /// The look this style starts with.
    pub fn look(self) -> Look {
        let (theme, rounding) = match self {
            RibbonStyle::Default => (DEFAULT_DARK, 1.0),
            RibbonStyle::Office => (OFFICE_COLOURFUL, 2.0),
            RibbonStyle::Windows => (WINDOWS, 0.0),
        };
        Look { style: self, theme, rounding }
    }
}

macro_rules! theme {
    ($($field:ident: $label:literal,)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub struct Theme {
            $(pub $field: Color32,)*
        }

        impl Theme {
            /// Every colour with its settings key and its name in the settings window.
            pub fn colours_mut(&mut self) -> Vec<(&'static str, &'static str, &mut Color32)> {
                vec![$((concat!("colour.", stringify!($field)), $label, &mut self.$field),)*]
            }
        }
    };
}

theme! {
    accent: "Accent",
    tab_row: "Tab row",
    tab_text: "Tab row text",
    ribbon: "Ribbon",
    edge: "Borders",
    text: "Text",
    muted: "Captions",
    hover: "Hover",
    file: "File button",
    file_text: "File button text",
    panel: "Panels",
    viewport: "3D view background",
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

#[allow(clippy::too_many_arguments)]
const fn palette(
    accent: u32,
    tab_row: u32,
    tab_text: u32,
    ribbon: u32,
    edge: u32,
    text: u32,
    muted: u32,
    hover: u32,
    file: u32,
    file_text: u32,
    panel: u32,
    viewport: u32,
) -> Theme {
    Theme {
        accent: rgb(accent),
        tab_row: rgb(tab_row),
        tab_text: rgb(tab_text),
        ribbon: rgb(ribbon),
        edge: rgb(edge),
        text: rgb(text),
        muted: rgb(muted),
        hover: rgb(hover),
        file: rgb(file),
        file_text: rgb(file_text),
        panel: rgb(panel),
        viewport: rgb(viewport),
    }
}

const DEFAULT_DARK: Theme = palette(
    0x35B5FF, 0x353535, 0xCCCCCC, 0x2E2E2E, 0x222222, 0xCCCCCC, 0xA0A0A0, 0x424242, 0x353535,
    0xFFFFFF, 0x2E2E2E, 0x16181E,
);
const DEFAULT_LIGHT: Theme = palette(
    0x00A2FF, 0xE8E8E8, 0x222222, 0xFFFFFF, 0xC8C8C8, 0x222222, 0x666666, 0xDCEBFC, 0xE8E8E8,
    0x222222, 0xF5F5F5, 0xC9CED6,
);
const OFFICE_COLOURFUL: Theme = palette(
    0x2B579A, 0x2B579A, 0xFFFFFF, 0xF3F2F1, 0xD2D0CE, 0x252423, 0x605E5C, 0xE1DFDD, 0x2B579A,
    0xFFFFFF, 0xFAF9F8, 0xE6E6E6,
);
const OFFICE_DARK: Theme = palette(
    0x5AA7E8, 0x262626, 0xFFFFFF, 0x363636, 0x555555, 0xEEEEEE, 0xAAAAAA, 0x505050, 0x262626,
    0xFFFFFF, 0x2D2D2D, 0x1E1E1E,
);
const WINDOWS: Theme = palette(
    0x1979CA, 0xFFFFFF, 0x1E1E1E, 0xF5F6F7, 0xDADBDC, 0x1E1E1E, 0x6D6D6D, 0xE8EFF7, 0x1979CA,
    0xFFFFFF, 0xFFFFFF, 0xEEF1F5,
);

/// Ready made colour sets, each belonging to one ribbon style.
pub const PRESETS: [(&str, RibbonStyle, Theme); 5] = [
    ("Default dark", RibbonStyle::Default, DEFAULT_DARK),
    ("Default light", RibbonStyle::Default, DEFAULT_LIGHT),
    ("Office colourful", RibbonStyle::Office, OFFICE_COLOURFUL),
    ("Office dark", RibbonStyle::Office, OFFICE_DARK),
    ("Windows", RibbonStyle::Windows, WINDOWS),
];

/// Everything about the appearance that drawing code needs.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub style: RibbonStyle,
    pub theme: Theme,
    pub rounding: f32,
}

impl Look {
    pub fn radius(&self) -> CornerRadius {
        CornerRadius::same(self.rounding.round() as u8)
    }

    /// Rounded at the top only, for tabs that sit on the ribbon.
    pub fn tab_radius(&self) -> CornerRadius {
        let r = self.rounding.round() as u8;
        CornerRadius { nw: r, ne: r, sw: 0, se: 0 }
    }
}

thread_local! {
    static CURRENT: Cell<Look> = Cell::new(RibbonStyle::Default.look());
}

pub fn current() -> Look {
    CURRENT.get()
}

pub fn set_current(look: Look) {
    CURRENT.set(look);
}

pub fn is_light(c: Color32) -> bool {
    u32::from(c.r()) * 3 + u32::from(c.g()) * 6 + u32::from(c.b()) > 1300
}

/// Blends `amount` of `b` into `a`.
pub fn mix(a: Color32, b: Color32, amount: f32) -> Color32 {
    let channel = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * amount).round() as u8;
    Color32::from_rgb(channel(a.r(), b.r()), channel(a.g(), b.g()), channel(a.b(), b.b()))
}

/// Black or white, whichever stands out against `background`.
pub fn contrast(background: Color32) -> Color32 {
    if is_light(background) { Color32::BLACK } else { Color32::WHITE }
}

/// A faint highlight that works on both light and dark surfaces.
pub fn veil(background: Color32) -> Color32 {
    if is_light(background) {
        Color32::from_black_alpha(22)
    } else {
        Color32::from_white_alpha(28)
    }
}

pub fn warning() -> Color32 {
    if is_light(current().theme.panel) {
        Color32::from_rgb(165, 90, 0)
    } else {
        Color32::from_rgb(245, 190, 70)
    }
}

thread_local! {
    /// Whether the interface was last switched to Segoe UI.
    static SEGOE: Cell<bool> = const { Cell::new(false) };
}

/// Office and the Windows ribbon are set in Segoe UI, as the real ones are; the
/// default style keeps egui's own font. Segoe UI is read from Windows, and egui's
/// fonts stay behind it for symbols it lacks, or in case it is missing.
fn apply_font(ctx: &egui::Context, style: RibbonStyle) {
    let segoe = style != RibbonStyle::Default;
    // Replacing fonts is costly, and this runs on every colour change.
    if SEGOE.replace(segoe) == segoe {
        return;
    }
    let mut fonts = FontDefinitions::default();
    if segoe {
        let windows = std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into());
        if let Ok(data) = std::fs::read(PathBuf::from(windows).join(r"Fonts\segoeui.ttf")) {
            let name = "Segoe UI".to_owned();
            fonts.font_data.insert(name.clone(), Arc::new(FontData::from_owned(data)));
            fonts.families.entry(FontFamily::Proportional).or_default().insert(0, name);
        }
    }
    ctx.set_fonts(fonts);
    ctx.request_repaint();
}

/// Restyles egui's own widgets, panels, windows and font to match.
pub fn apply(ctx: &egui::Context, look: Look) {
    apply_font(ctx, look.style);
    let t = look.theme;
    let light = is_light(t.panel);
    ctx.set_theme(if light { egui::Theme::Light } else { egui::Theme::Dark });
    let strong = contrast(t.panel);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(6.0, 4.0);
        style.interaction.selectable_labels = false;
        let mut v = if light { Visuals::light() } else { Visuals::dark() };
        v.panel_fill = t.panel;
        v.window_fill = t.panel;
        v.extreme_bg_color = mix(t.panel, if light { Color32::WHITE } else { Color32::BLACK }, 0.5);
        v.window_stroke = Stroke::new(1.0, mix(t.panel, t.text, 0.25));
        v.selection.bg_fill = mix(t.panel, t.accent, 0.45);
        v.selection.stroke = Stroke::new(1.0, strong);
        v.hyperlink_color = t.accent;
        v.window_corner_radius = look.radius();
        v.menu_corner_radius = look.radius();
        let widgets = &mut v.widgets;
        widgets.noninteractive.bg_fill = t.panel;
        widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.edge);
        widgets.noninteractive.fg_stroke.color = t.text;
        let resting = mix(t.panel, t.text, 0.10);
        let pressed = mix(t.panel, t.text, 0.22);
        for (widget, fill, text) in [
            (&mut widgets.inactive, resting, t.text),
            (&mut widgets.hovered, t.hover, strong),
            (&mut widgets.active, pressed, strong),
            (&mut widgets.open, resting, t.text),
        ] {
            widget.bg_fill = fill;
            widget.weak_bg_fill = fill;
            widget.fg_stroke.color = text;
        }
        for widget in [
            &mut widgets.noninteractive,
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
            &mut widgets.open,
        ] {
            widget.corner_radius = look.radius();
        }
        style.visuals = v;
    });
}
