use crate::types::ThemeKind;
use eframe::egui::Color32;

pub struct ThemePalette {
    pub accent: Color32,
    pub memory_bar_indicator: Color32,
    pub memory_bar_track: Color32,
    pub primary_bg: Color32,
    pub primary_border: Color32,
    pub secondary_bg: Color32,
    pub secondary_border: Color32,
    pub secondary_disabled: Color32,
    pub secondary_fg: Color32,
}

impl ThemePalette {
    pub fn for_kind(kind: ThemeKind) -> Self {
        match kind {
            ThemeKind::Dark => Self {
                accent: Color32::from_rgb(0x00, 0xAE, 0xF7),
                memory_bar_indicator: Color32::from_rgb(0xE0, 0x36, 0x0A),
                memory_bar_track: Color32::from_rgb(0x00, 0xAA, 0x41),
                primary_bg: Color32::from_rgb(0x20, 0x20, 0x20),
                primary_border: Color32::from_rgb(0x30, 0x30, 0x30),
                secondary_bg: Color32::from_rgb(0x2C, 0x2C, 0x2C),
                secondary_border: Color32::from_rgb(0x70, 0x70, 0x70),
                secondary_disabled: Color32::from_rgb(0x99, 0x99, 0x99),
                secondary_fg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            },
            ThemeKind::Light => Self {
                accent: Color32::from_rgb(0x00, 0x78, 0xD4),
                memory_bar_indicator: Color32::from_rgb(0xD1, 0x34, 0x38),
                memory_bar_track: Color32::from_rgb(0x10, 0x7C, 0x10),
                primary_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                primary_border: Color32::from_rgb(0xCC, 0xCC, 0xCC),
                secondary_bg: Color32::from_rgb(0xF5, 0xF5, 0xF5),
                secondary_border: Color32::from_rgb(0xE0, 0xE0, 0xE0),
                secondary_disabled: Color32::from_rgb(0x66, 0x66, 0x66),
                secondary_fg: Color32::from_rgb(0x00, 0x00, 0x00),
            },
        }
    }
}
