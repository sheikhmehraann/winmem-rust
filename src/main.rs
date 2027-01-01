#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod constants;
mod hotkey;
mod icon;
mod logger;
mod memory;
mod service;
mod settings;
mod startup;
mod theme;
mod tray;
mod types;
mod ui;
mod win32;

use settings::Settings;
use std::ptr::null;
use types::{MemoryAreas, OptimizationReason, StartupMode};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsWindowVisible, SetForegroundWindow, ShowWindowAsync, SW_RESTORE,
};

fn parse_startup_mode(args: &[String]) -> StartupMode {
    let mut areas = MemoryAreas::NONE;
    let mut mode = StartupMode::App;

    for raw in args {
        let cleaned = raw.trim().trim_start_matches(['/', '-']);
        if cleaned.is_empty() {
            continue;
        }
        if let Some(area) = MemoryAreas::from_name(cleaned) {
            areas.set(area, true);
            mode = StartupMode::Silent(areas);
            continue;
        }
        match cleaned.to_ascii_lowercase().as_str() {
            "install" => mode = StartupMode::Install,
            "uninstall" => mode = StartupMode::Uninstall,
            "reset" => mode = StartupMode::Reset,
            "service" => mode = StartupMode::Service,
            _ => {}
        }
    }

    if let StartupMode::Silent(_) = mode {
        StartupMode::Silent(areas)
    } else {
        mode
    }
}

fn acquire_single_instance_mutex() -> Option<HANDLE> {
    let name = win32::to_wide(constants::APP_ID);
    let handle = unsafe { CreateMutexW(null(), 1, name.as_ptr()) };
    if handle.is_null() {
        return None;
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe { CloseHandle(handle) };
        None
    } else {
        Some(handle)
    }
}

fn focus_existing_window() {
    let title = win32::to_wide(constants::APP_TITLE);
    let hwnd = unsafe { FindWindowW(null(), title.as_ptr()) };
    if !hwnd.is_null() && unsafe { IsWindowVisible(hwnd) } != 0 {
        unsafe {
            ShowWindowAsync(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = parse_startup_mode(&args);
    let mut settings = Settings::load();

    win32::set_process_priority(settings.run_on_priority);

    match mode {
        StartupMode::Service => {
            service::run();
        }
        StartupMode::Install => {
            logger::enable_console();
            if let Err(err) = service::install() {
                logger::error(&format!("Install failed: {err}"));
                std::process::exit(1);
            }
        }
        StartupMode::Uninstall => {
            logger::enable_console();
            if let Err(err) = service::uninstall() {
                logger::error(&format!("Uninstall failed: {err}"));
                std::process::exit(1);
            }
        }
        StartupMode::Reset => {
            logger::enable_console();
            settings.reset(true);
            settings.auto_update = false;
            settings.save();
            logger::info("Reset successful.");
        }
        StartupMode::Silent(areas) => {
            logger::enable_console();
            memory::optimize(
                OptimizationReason::Manual,
                areas,
                &settings.process_exclusion_list,
                |_, _| {},
            );
        }
        StartupMode::App => {
            let mutex = match acquire_single_instance_mutex() {
                Some(m) => m,
                None => {
                    focus_existing_window();
                    return;
                }
            };

            startup::set_start_menu_shortcut(settings.create_start_menu_shortcut);
            startup::set_run_on_startup(settings.run_on_startup);
            win32::empty_self_working_set();

            let (w, h) = if settings.compact_mode {
                (
                    420.0,
                    if settings.show_virtual_memory {
                        250.0
                    } else {
                        180.0
                    },
                )
            } else {
                (
                    560.0,
                    if settings.show_virtual_memory {
                        620.0
                    } else {
                        555.0
                    },
                )
            };

            let app_icon = std::sync::Arc::new(eframe::egui::IconData {
                rgba: icon::render_logo_rgba(32),
                width: 32,
                height: 32,
            });

            let mut viewport = eframe::egui::ViewportBuilder::default()
                .with_decorations(false)
                .with_transparent(true)
                .with_resizable(false)
                .with_icon(app_icon)
                .with_inner_size([w, h]);
            if settings.always_on_top {
                viewport = viewport.with_always_on_top();
            }

            let options = eframe::NativeOptions {
                viewport,
                ..Default::default()
            };

            let app_settings = settings.clone();
            let _ = eframe::run_native(
                constants::APP_TITLE,
                options,
                Box::new(move |cc| Ok(Box::new(ui::WinMemApp::new(cc, app_settings)))),
            );

            unsafe {
                CloseHandle(mutex);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_modes_and_areas() {
        assert_eq!(parse_startup_mode(&[]), StartupMode::App);
        assert_eq!(
            parse_startup_mode(&["/Install".into()]),
            StartupMode::Install
        );
        assert_eq!(
            parse_startup_mode(&["-Uninstall".into()]),
            StartupMode::Uninstall
        );
        assert_eq!(parse_startup_mode(&["/Reset".into()]), StartupMode::Reset);
        assert_eq!(
            parse_startup_mode(&["/Service".into()]),
            StartupMode::Service
        );
        assert_eq!(
            parse_startup_mode(&["/WorkingSet".into(), "/StandbyList".into()]),
            StartupMode::Silent(MemoryAreas(
                MemoryAreas::WORKING_SET.0 | MemoryAreas::STANDBY_LIST.0
            ))
        );
    }
}
