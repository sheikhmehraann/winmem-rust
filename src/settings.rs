use crate::constants;
use crate::types::{MemoryAreas, Priority};
use crate::win32;
use std::collections::BTreeSet;
use std::mem::zeroed;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_DWORD,
    REG_OPTION_NON_VOLATILE, REG_SZ,
};

#[derive(Clone, Debug)]
pub struct Settings {
    pub always_on_top: bool,
    pub auto_optimization_interval: u32,
    pub auto_optimization_memory_usage: u32,
    pub auto_update: bool,
    pub close_after_optimization: bool,
    pub close_to_the_notification_area: bool,
    pub compact_mode: bool,
    pub create_start_menu_shortcut: bool,
    pub font_size: f32,
    pub language: String,
    pub memory_areas: MemoryAreas,
    pub optimization_key: u32,
    pub optimization_modifiers: u32,
    pub process_exclusion_list: BTreeSet<String>,
    pub run_on_priority: Priority,
    pub run_on_startup: bool,
    pub show_optimization_notifications: bool,
    pub show_virtual_memory: bool,
    pub start_minimized: bool,
    pub tray_icon_background_color: String,
    pub tray_icon_danger_color: String,
    pub tray_icon_danger_level: u8,
    pub tray_icon_optimize_on_middle_mouse_click: bool,
    pub tray_icon_optimizing_color: String,
    pub tray_icon_show_memory_usage: bool,
    pub tray_icon_text_color: String,
    pub tray_icon_use_transparent_background: bool,
    pub tray_icon_warning_color: String,
    pub tray_icon_warning_level: u8,
    pub use_hotkey: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            always_on_top: false,
            auto_optimization_interval: 0,
            auto_optimization_memory_usage: 0,
            auto_update: true,
            close_after_optimization: false,
            close_to_the_notification_area: false,
            compact_mode: false,
            create_start_menu_shortcut: true,
            font_size: 14.0,
            language: "en".to_string(),
            memory_areas: MemoryAreas::DEFAULT,
            optimization_key: 0x4D,       // 'M'
            optimization_modifiers: 0x06, // MOD_CONTROL (2) | MOD_SHIFT (4)
            process_exclusion_list: BTreeSet::new(),
            run_on_priority: Priority::Low,
            run_on_startup: false,
            show_optimization_notifications: true,
            show_virtual_memory: false,
            start_minimized: false,
            tray_icon_background_color: "#FF006400".to_string(),
            tray_icon_danger_color: "#FF8B0000".to_string(),
            tray_icon_danger_level: 90,
            tray_icon_optimize_on_middle_mouse_click: false,
            tray_icon_optimizing_color: "#FF696969".to_string(),
            tray_icon_show_memory_usage: false,
            tray_icon_text_color: "#FFFFFFFF".to_string(),
            tray_icon_use_transparent_background: false,
            tray_icon_warning_color: "#FFB8860B".to_string(),
            tray_icon_warning_level: 80,
            use_hotkey: false,
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        let mut settings = Self::default();

        if let Some(hkey) = open_key(HKEY_LOCAL_MACHINE, constants::REG_EXCLUSION_KEY, KEY_READ) {
            let mut index = 0u32;
            loop {
                let mut name_buf = [0u16; 256];
                let mut name_len = name_buf.len() as u32;
                let res = unsafe {
                    RegEnumValueW(
                        hkey,
                        index,
                        name_buf.as_mut_ptr(),
                        &mut name_len,
                        null_mut(),
                        null_mut(),
                        null_mut(),
                        null_mut(),
                    )
                };
                if res != ERROR_SUCCESS {
                    break;
                }
                let name = win32::from_wide(&name_buf[..name_len as usize]);
                let normalized = win32::normalize_process_name(&name);
                if !normalized.is_empty() {
                    settings.process_exclusion_list.insert(normalized);
                }
                index += 1;
            }
            unsafe { RegCloseKey(hkey) };
        }

        if let Some(hkey) = open_key(HKEY_LOCAL_MACHINE, constants::REG_SETTINGS_KEY, KEY_READ) {
            settings.always_on_top = read_bool(hkey, "AlwaysOnTop", settings.always_on_top);
            settings.auto_optimization_interval =
                read_u32(hkey, "AutoOptimizationInterval", settings.auto_optimization_interval);
            settings.auto_optimization_memory_usage = read_u32(
                hkey,
                "AutoOptimizationMemoryUsage",
                settings.auto_optimization_memory_usage,
            );
            settings.auto_update = read_bool(hkey, "AutoUpdate", settings.auto_update);
            settings.close_after_optimization = read_bool(
                hkey,
                "CloseAfterOptimization",
                settings.close_after_optimization,
            );
            settings.close_to_the_notification_area = read_bool(
                hkey,
                "CloseToTheNotificationArea",
                settings.close_to_the_notification_area,
            );
            settings.compact_mode = read_bool(hkey, "CompactMode", settings.compact_mode);
            settings.create_start_menu_shortcut = read_bool(
                hkey,
                "CreateStartMenuShortcut",
                settings.create_start_menu_shortcut,
            );
            settings.font_size = read_f32(hkey, "FontSize", settings.font_size);
            settings.language = read_string(hkey, "Language", &settings.language);

            let areas_raw = read_u32(hkey, "MemoryAreas", settings.memory_areas.0);
            let mut areas = MemoryAreas(areas_raw);
            if areas.contains(MemoryAreas::STANDBY_LIST)
                && areas.contains(MemoryAreas::STANDBY_LIST_LOW_PRIORITY)
            {
                areas.set(MemoryAreas::STANDBY_LIST_LOW_PRIORITY, false);
            }
            settings.memory_areas = areas;

            settings.optimization_key =
                read_u32(hkey, "OptimizationKey", settings.optimization_key);
            settings.optimization_modifiers =
                read_u32(hkey, "OptimizationModifiers", settings.optimization_modifiers);
            settings.run_on_priority =
                Priority::from_u32(read_u32(hkey, "RunOnPriority", settings.run_on_priority as u32));
            settings.run_on_startup = read_bool(hkey, "RunOnStartup", settings.run_on_startup);
            settings.show_optimization_notifications = read_bool(
                hkey,
                "ShowOptimizationNotifications",
                settings.show_optimization_notifications,
            );
            settings.show_virtual_memory =
                read_bool(hkey, "ShowVirtualMemory", settings.show_virtual_memory);
            settings.start_minimized =
                read_bool(hkey, "StartMinimized", settings.start_minimized);
            settings.tray_icon_background_color = read_string(
                hkey,
                "TrayIconBackgroundColor",
                &settings.tray_icon_background_color,
            );
            settings.tray_icon_danger_color =
                read_string(hkey, "TrayIconDangerColor", &settings.tray_icon_danger_color);
            settings.tray_icon_danger_level = read_u32(
                hkey,
                "TrayIconDangerLevel",
                settings.tray_icon_danger_level as u32,
            )
            .min(100) as u8;
            settings.tray_icon_optimize_on_middle_mouse_click = read_bool(
                hkey,
                "TrayIconOptimizeOnMiddleMouseClick",
                settings.tray_icon_optimize_on_middle_mouse_click,
            );
            settings.tray_icon_optimizing_color = read_string(
                hkey,
                "TrayIconOptimizingColor",
                &settings.tray_icon_optimizing_color,
            );
            settings.tray_icon_show_memory_usage = read_bool(
                hkey,
                "TrayIconShowMemoryUsage",
                settings.tray_icon_show_memory_usage,
            );
            settings.tray_icon_text_color =
                read_string(hkey, "TrayIconTextColor", &settings.tray_icon_text_color);
            settings.tray_icon_use_transparent_background = read_bool(
                hkey,
                "TrayIconUseTransparentBackground",
                settings.tray_icon_use_transparent_background,
            );
            settings.tray_icon_warning_color = read_string(
                hkey,
                "TrayIconWarningColor",
                &settings.tray_icon_warning_color,
            );
            settings.tray_icon_warning_level = read_u32(
                hkey,
                "TrayIconWarningLevel",
                settings.tray_icon_warning_level as u32,
            )
            .min(100) as u8;
            settings.use_hotkey = read_bool(hkey, "UseHotkey", settings.use_hotkey);

            unsafe { RegCloseKey(hkey) };
        }

        settings
    }

    pub fn save(&self) {
        let excl_wide = win32::to_wide(constants::REG_EXCLUSION_KEY);
        unsafe {
            RegDeleteKeyW(HKEY_LOCAL_MACHINE, excl_wide.as_ptr());
        }

        if !self.process_exclusion_list.is_empty() {
            if let Some(hkey) = create_key(HKEY_LOCAL_MACHINE, constants::REG_EXCLUSION_KEY) {
                for proc_name in &self.process_exclusion_list {
                    let normalized = win32::normalize_process_name(proc_name);
                    if !normalized.is_empty() {
                        write_string(hkey, &normalized, "");
                    }
                }
                unsafe { RegCloseKey(hkey) };
            }
        }

        if let Some(hkey) = create_key(HKEY_LOCAL_MACHINE, constants::REG_SETTINGS_KEY) {
            write_bool(hkey, "AlwaysOnTop", self.always_on_top);
            write_u32(
                hkey,
                "AutoOptimizationInterval",
                self.auto_optimization_interval,
            );
            write_u32(
                hkey,
                "AutoOptimizationMemoryUsage",
                self.auto_optimization_memory_usage,
            );
            write_bool(hkey, "AutoUpdate", self.auto_update);
            write_bool(
                hkey,
                "CloseAfterOptimization",
                self.close_after_optimization,
            );
            write_bool(
                hkey,
                "CloseToTheNotificationArea",
                self.close_to_the_notification_area,
            );
            write_bool(hkey, "CompactMode", self.compact_mode);
            write_bool(
                hkey,
                "CreateStartMenuShortcut",
                self.create_start_menu_shortcut,
            );
            write_string(hkey, "FontSize", &format!("{}", self.font_size));
            write_string(hkey, "Language", &self.language);
            write_u32(hkey, "MemoryAreas", self.memory_areas.0);
            write_u32(hkey, "OptimizationKey", self.optimization_key);
            write_u32(hkey, "OptimizationModifiers", self.optimization_modifiers);
            write_u32(hkey, "RunOnPriority", self.run_on_priority as u32);
            write_bool(hkey, "RunOnStartup", self.run_on_startup);
            write_bool(
                hkey,
                "ShowOptimizationNotifications",
                self.show_optimization_notifications,
            );
            write_bool(hkey, "ShowVirtualMemory", self.show_virtual_memory);
            write_bool(hkey, "StartMinimized", self.start_minimized);
            write_string(
                hkey,
                "TrayIconBackgroundColor",
                &self.tray_icon_background_color,
            );
            write_string(hkey, "TrayIconDangerColor", &self.tray_icon_danger_color);
            write_u32(
                hkey,
                "TrayIconDangerLevel",
                self.tray_icon_danger_level as u32,
            );
            write_bool(
                hkey,
                "TrayIconOptimizeOnMiddleMouseClick",
                self.tray_icon_optimize_on_middle_mouse_click,
            );
            write_string(
                hkey,
                "TrayIconOptimizingColor",
                &self.tray_icon_optimizing_color,
            );
            write_bool(
                hkey,
                "TrayIconShowMemoryUsage",
                self.tray_icon_show_memory_usage,
            );
            write_string(hkey, "TrayIconTextColor", &self.tray_icon_text_color);
            write_bool(
                hkey,
                "TrayIconUseTransparentBackground",
                self.tray_icon_use_transparent_background,
            );
            write_string(hkey, "TrayIconWarningColor", &self.tray_icon_warning_color);
            write_u32(
                hkey,
                "TrayIconWarningLevel",
                self.tray_icon_warning_level as u32,
            );
            write_bool(hkey, "UseHotkey", self.use_hotkey);
            unsafe { RegCloseKey(hkey) };
        }
    }

    pub fn reset(&mut self, keep_language: bool) {
        let lang = self.language.clone();
        *self = Self::default();
        if keep_language {
            self.language = lang;
        }
        self.save();
    }
}

fn open_key(root: HKEY, subkey: &str, access: u32) -> Option<HKEY> {
    let wide = win32::to_wide(subkey);
    let mut hkey: HKEY = null_mut();
    let res = unsafe { RegOpenKeyExW(root, wide.as_ptr(), 0, access, &mut hkey) };
    if res == ERROR_SUCCESS {
        Some(hkey)
    } else {
        None
    }
}

fn create_key(root: HKEY, subkey: &str) -> Option<HKEY> {
    let wide = win32::to_wide(subkey);
    let mut hkey: HKEY = null_mut();
    let mut disp = 0u32;
    let res = unsafe {
        RegCreateKeyExW(
            root,
            wide.as_ptr(),
            0,
            null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            null(),
            &mut hkey,
            &mut disp,
        )
    };
    if res == ERROR_SUCCESS {
        Some(hkey)
    } else {
        None
    }
}

fn read_u32(hkey: HKEY, name: &str, default: u32) -> u32 {
    let wide_name = win32::to_wide(name);
    let mut data_type = 0u32;
    let mut buf = [0u8; 64];
    let mut size = buf.len() as u32;
    let res = unsafe {
        RegQueryValueExW(
            hkey,
            wide_name.as_ptr(),
            null_mut(),
            &mut data_type,
            buf.as_mut_ptr(),
            &mut size,
        )
    };
    if res != ERROR_SUCCESS {
        return default;
    }
    if data_type == REG_DWORD && size >= 4 {
        u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]])
    } else if data_type == REG_SZ && size >= 2 {
        let u16s: Vec<u16> = buf[..size as usize]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        win32::from_wide(&u16s).trim().parse::<u32>().unwrap_or(default)
    } else {
        default
    }
}

fn read_bool(hkey: HKEY, name: &str, default: bool) -> bool {
    let s = read_string(hkey, name, "");
    if s.eq_ignore_ascii_case("true") {
        return true;
    }
    if s.eq_ignore_ascii_case("false") {
        return false;
    }
    let val = read_u32(hkey, name, if default { 1 } else { 0 });
    val != 0
}

fn read_f32(hkey: HKEY, name: &str, default: f32) -> f32 {
    let s = read_string(hkey, name, "");
    if let Ok(v) = s.trim().parse::<f32>() {
        return v;
    }
    let u = read_u32(hkey, name, 0);
    if u > 0 {
        u as f32
    } else {
        default
    }
}

fn read_string(hkey: HKEY, name: &str, default: &str) -> String {
    let wide_name = win32::to_wide(name);
    let mut data_type = 0u32;
    let mut size = 0u32;
    let res = unsafe {
        RegQueryValueExW(
            hkey,
            wide_name.as_ptr(),
            null_mut(),
            &mut data_type,
            null_mut(),
            &mut size,
        )
    };
    if res != ERROR_SUCCESS || size == 0 || data_type != REG_SZ {
        return default.to_string();
    }
    let mut buf = vec![0u16; (size as usize + 1) / 2];
    let res = unsafe {
        RegQueryValueExW(
            hkey,
            wide_name.as_ptr(),
            null_mut(),
            &mut data_type,
            buf.as_mut_ptr() as *mut u8,
            &mut size,
        )
    };
    if res != ERROR_SUCCESS {
        return default.to_string();
    }
    let s = win32::from_wide(&buf);
    if s.is_empty() {
        default.to_string()
    } else {
        s
    }
}

fn write_u32(hkey: HKEY, name: &str, value: u32) {
    let wide_name = win32::to_wide(name);
    let bytes = value.to_le_bytes();
    unsafe {
        let _ = zeroed::<u32>();
        RegSetValueExW(
            hkey,
            wide_name.as_ptr(),
            0,
            REG_DWORD,
            bytes.as_ptr(),
            bytes.len() as u32,
        );
    }
}

fn write_bool(hkey: HKEY, name: &str, value: bool) {
    write_u32(hkey, name, if value { 1 } else { 0 });
}

fn write_string(hkey: HKEY, name: &str, value: &str) {
    let wide_name = win32::to_wide(name);
    let wide_val = win32::to_wide(value);
    unsafe {
        RegSetValueExW(
            hkey,
            wide_name.as_ptr(),
            0,
            REG_SZ,
            wide_val.as_ptr() as *const u8,
            (wide_val.len() * 2) as u32,
        );
    }
}

pub fn parse_hex_color(hex: &str, fallback: [u8; 3]) -> [u8; 3] {
    let s = hex.trim().trim_start_matches('#');
    match s.len() {
        6 => {
            let r = u8::from_str_radix(&s[0..2], 16).unwrap_or(fallback[0]);
            let g = u8::from_str_radix(&s[2..4], 16).unwrap_or(fallback[1]);
            let b = u8::from_str_radix(&s[4..6], 16).unwrap_or(fallback[2]);
            [r, g, b]
        }
        8 => {
            let r = u8::from_str_radix(&s[2..4], 16).unwrap_or(fallback[0]);
            let g = u8::from_str_radix(&s[4..6], 16).unwrap_or(fallback[1]);
            let b = u8::from_str_radix(&s[6..8], 16).unwrap_or(fallback[2]);
            [r, g, b]
        }
        _ => fallback,
    }
}
