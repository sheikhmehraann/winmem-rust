use crate::constants;
use crate::hotkey::{self, HotkeyHandle};
use crate::memory::{self, MemorySnapshot};
use crate::settings::Settings;
use crate::startup;
use crate::theme::ThemePalette;
use crate::tray::{TrayController, TrayEvent};
use crate::types::{MemoryAreas, OptimizationReason, Priority, ThemeKind};
use crate::win32::{self, OsVersion};
use eframe::egui::{self, Color32, ProgressBar, RichText, ViewportCommand};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct SharedState {
    is_optimizing: bool,
    progress_step: String,
    progress_ratio: f32,
    snapshot: MemorySnapshot,
    settings: Settings,
    last_interval_opt: Instant,
    last_low_mem_opt: Instant,
}

pub struct WinMemApp {
    shared: Arc<Mutex<SharedState>>,
    os: OsVersion,
    theme: ThemeKind,
    exclusion_input: String,
    show_about: bool,
    tray: Option<TrayController>,
    hotkey: Option<HotkeyHandle>,
    window_hidden: bool,
    last_tray_refresh: Instant,
}

impl WinMemApp {
    pub fn new(cc: &eframe::CreationContext<'_>, settings: Settings) -> Self {
        let os = OsVersion::current();
        let snapshot = MemorySnapshot::capture();
        let tray = TrayController::spawn(settings.clone());

        let shared = Arc::new(Mutex::new(SharedState {
            is_optimizing: false,
            progress_step: "Optimize".to_string(),
            progress_ratio: 0.0,
            snapshot,
            settings: settings.clone(),
            last_interval_opt: Instant::now(),
            last_low_mem_opt: Instant::now(),
        }));

        let hotkey = if settings.use_hotkey {
            let shared_hk = Arc::clone(&shared);
            HotkeyHandle::spawn(settings.optimization_modifiers, settings.optimization_key, move || {
                trigger_optimization(Arc::clone(&shared_hk), OptimizationReason::Manual);
            })
        } else {
            None
        };

        let ctx_bg = cc.egui_ctx.clone();
        let shared_bg = Arc::clone(&shared);
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            let snap = MemorySnapshot::capture();
            let mut should_opt = None;

            if let Ok(mut st) = shared_bg.lock() {
                st.snapshot = snap.clone();

                if !st.is_optimizing && !st.settings.memory_areas.is_empty() {
                    if st.settings.auto_optimization_interval > 0
                        && st.last_interval_opt.elapsed()
                            >= Duration::from_secs(
                                st.settings.auto_optimization_interval as u64 * 3600,
                            )
                    {
                        st.last_interval_opt = Instant::now();
                        should_opt = Some(OptimizationReason::Schedule);
                    } else if st.settings.auto_optimization_memory_usage > 0
                        && (snap.physical.free.percentage as u32)
                            < st.settings.auto_optimization_memory_usage
                        && st.last_low_mem_opt.elapsed()
                            >= Duration::from_secs(
                                constants::AUTO_OPTIMIZATION_LOW_MEMORY_COOLDOWN_MINS * 60,
                            )
                    {
                        st.last_low_mem_opt = Instant::now();
                        should_opt = Some(OptimizationReason::LowMemory);
                    }
                }
            }

            if let Some(reason) = should_opt {
                trigger_optimization(Arc::clone(&shared_bg), reason);
            }

            ctx_bg.request_repaint();
        });

        let window_hidden = settings.start_minimized;
        if window_hidden {
            cc.egui_ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }

        Self {
            shared,
            os,
            theme: ThemeKind::Dark,
            exclusion_input: String::new(),
            show_about: false,
            tray,
            hotkey,
            window_hidden,
            last_tray_refresh: Instant::now(),
        }
    }

    fn rebind_hotkey(&mut self, settings: &Settings) {
        self.hotkey = None;
        if settings.use_hotkey {
            let shared_hk = Arc::clone(&self.shared);
            self.hotkey = HotkeyHandle::spawn(
                settings.optimization_modifiers,
                settings.optimization_key,
                move || {
                    trigger_optimization(Arc::clone(&shared_hk), OptimizationReason::Manual);
                },
            );
        }
    }
}

impl eframe::App for WinMemApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(tray) = &self.tray {
            while let Ok(ev) = tray.events.try_recv() {
                match ev {
                    TrayEvent::ToggleWindow => {
                        self.window_hidden = !self.window_hidden;
                        ctx.send_viewport_cmd(ViewportCommand::Visible(!self.window_hidden));
                        if !self.window_hidden {
                            ctx.send_viewport_cmd(ViewportCommand::Focus);
                        }
                    }
                    TrayEvent::Optimize => {
                        trigger_optimization(Arc::clone(&self.shared), OptimizationReason::Manual);
                    }
                    TrayEvent::Exit => {
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                }
            }

            if self.last_tray_refresh.elapsed() >= Duration::from_secs(1) {
                if let Ok(st) = self.shared.lock() {
                    tray.update(st.snapshot.clone(), st.settings.clone(), st.is_optimizing);
                }
                self.last_tray_refresh = Instant::now();
            }
        }

        if ctx.input(|i| i.viewport().close_requested()) {
            let close_to_tray = self
                .shared
                .lock()
                .map(|s| s.settings.close_to_the_notification_area)
                .unwrap_or(false);
            if close_to_tray {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.window_hidden = true;
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            }
        }

        let palette = ThemePalette::for_kind(self.theme);
        let mut visuals = match self.theme {
            ThemeKind::Dark => egui::Visuals::dark(),
            ThemeKind::Light => egui::Visuals::light(),
        };
        visuals.panel_fill = palette.primary_bg;
        visuals.window_fill = palette.primary_bg;
        visuals.override_text_color = Some(palette.secondary_fg);
        ctx.set_visuals(visuals);

        let (snapshot, mut settings, is_optimizing, progress_step, progress_ratio) = {
            let st = self.shared.lock().unwrap();
            (
                st.snapshot.clone(),
                st.settings.clone(),
                st.is_optimizing,
                st.progress_step.clone(),
                st.progress_ratio,
            )
        };

        let mut settings_changed = false;
        let mut hotkey_changed = false;

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading(RichText::new(constants::APP_TITLE).color(palette.accent));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("?").clicked() {
                        self.show_about = !self.show_about;
                    }
                    let theme_lbl = match self.theme {
                        ThemeKind::Dark => "Light",
                        ThemeKind::Light => "Dark",
                    };
                    if ui.button(theme_lbl).clicked() {
                        self.theme = match self.theme {
                            ThemeKind::Dark => ThemeKind::Light,
                            ThemeKind::Light => ThemeKind::Dark,
                        };
                    }
                    let compact_lbl = if settings.compact_mode {
                        "Expand"
                    } else {
                        "Collapse"
                    };
                    if ui.button(compact_lbl).clicked() {
                        settings.compact_mode = !settings.compact_mode;
                        settings_changed = true;
                    }
                });
            });

            ui.separator();

            // Memory Usage
            ui.label(RichText::new("Memory Usage").strong());
            render_memory_bar(
                ui,
                "Physical Memory",
                &snapshot.physical,
                &palette,
            );
            if settings.show_virtual_memory {
                render_memory_bar(
                    ui,
                    "Virtual Memory",
                    &snapshot.virtual_mem,
                    &palette,
                );
            }

            ui.add_space(6.0);

            // Optimize button + progress
            ui.horizontal(|ui| {
                let btn_text = if is_optimizing {
                    progress_step.as_str()
                } else {
                    "Optimize"
                };
                let can_opt = !is_optimizing && !settings.memory_areas.is_empty();
                if ui
                    .add_enabled(can_opt, egui::Button::new(btn_text).min_size([110.0, 28.0].into()))
                    .clicked()
                {
                    trigger_optimization(Arc::clone(&self.shared), OptimizationReason::Manual);
                }

                if is_optimizing {
                    ui.add(ProgressBar::new(progress_ratio).show_percentage());
                }
            });

            if settings.compact_mode {
                return;
            }

            ui.separator();

            egui::ScrollArea::vertical().show(ui, |ui| {
                // Memory Areas
                ui.collapsing("Memory Areas", |ui| {
                    let areas_list = [
                        (MemoryAreas::COMBINED_PAGE_LIST, "Combined Page List", self.os.is_win8_or_greater()),
                        (MemoryAreas::MODIFIED_FILE_CACHE, "Modified File Cache", self.os.is_xp_or_greater()),
                        (MemoryAreas::MODIFIED_PAGE_LIST, "Modified Page List", self.os.is_vista_or_greater()),
                        (MemoryAreas::REGISTRY_CACHE, "Registry Cache", self.os.is_win81_or_greater()),
                        (MemoryAreas::STANDBY_LIST, "Standby List", self.os.is_vista_or_greater()),
                        (MemoryAreas::STANDBY_LIST_LOW_PRIORITY, "Standby List (Low Priority)", self.os.is_vista_or_greater()),
                        (MemoryAreas::SYSTEM_FILE_CACHE, "System File Cache", self.os.is_xp_or_greater()),
                        (MemoryAreas::WORKING_SET, "Working Set", self.os.is_xp_or_greater()),
                    ];

                    for (flag, label, supported) in areas_list {
                        let mut checked = settings.memory_areas.contains(flag);
                        if ui
                            .add_enabled(supported, egui::Checkbox::new(&mut checked, label))
                            .changed()
                        {
                            settings.memory_areas.set(flag, checked);
                            if flag == MemoryAreas::STANDBY_LIST && checked {
                                settings
                                    .memory_areas
                                    .set(MemoryAreas::STANDBY_LIST_LOW_PRIORITY, false);
                            } else if flag == MemoryAreas::STANDBY_LIST_LOW_PRIORITY && checked {
                                settings.memory_areas.set(MemoryAreas::STANDBY_LIST, false);
                            }
                            settings_changed = true;
                        }
                    }
                });

                // Process Exclusion List
                ui.collapsing("Processes Excluded from Optimization", |ui| {
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(&mut self.exclusion_input);
                        if ui.button("Add").clicked() && !self.exclusion_input.trim().is_empty() {
                            let norm = win32::normalize_process_name(&self.exclusion_input);
                            if !norm.is_empty() {
                                settings.process_exclusion_list.insert(norm);
                                self.exclusion_input.clear();
                                settings_changed = true;
                            }
                        }
                    });

                    let mut to_remove = None;
                    for proc_name in &settings.process_exclusion_list {
                        ui.horizontal(|ui| {
                            ui.label(proc_name);
                            if ui.small_button("Remove").clicked() {
                                to_remove = Some(proc_name.clone());
                            }
                        });
                    }
                    if let Some(name) = to_remove {
                        settings.process_exclusion_list.remove(&name);
                        settings_changed = true;
                    }
                });

                // Auto Optimization
                ui.collapsing("Auto Optimization", |ui| {
                    ui.horizontal(|ui| {
                        ui.label(format!("Every {}h (0 = off):", settings.auto_optimization_interval));
                        if ui
                            .add(egui::Slider::new(
                                &mut settings.auto_optimization_interval,
                                0..=168,
                            ))
                            .changed()
                        {
                            settings_changed = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "When free physical memory < {}% (0 = off):",
                            settings.auto_optimization_memory_usage
                        ));
                        if ui
                            .add(egui::Slider::new(
                                &mut settings.auto_optimization_memory_usage,
                                0..=99,
                            ))
                            .changed()
                        {
                            settings_changed = true;
                        }
                    });
                });

                // Hotkey
                ui.collapsing("Optimization Hotkey", |ui| {
                    if ui.checkbox(&mut settings.use_hotkey, "Enable Hotkey").changed() {
                        settings_changed = true;
                        hotkey_changed = true;
                    }
                    if settings.use_hotkey {
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_label("Modifiers")
                                .selected_text(
                                    hotkey::available_modifiers()
                                        .iter()
                                        .find(|(m, _)| *m == settings.optimization_modifiers)
                                        .map(|(_, s)| *s)
                                        .unwrap_or("CTRL + SHIFT"),
                                )
                                .show_ui(ui, |ui| {
                                    for (val, lbl) in hotkey::available_modifiers() {
                                        if ui
                                            .selectable_value(
                                                &mut settings.optimization_modifiers,
                                                *val,
                                                *lbl,
                                            )
                                            .changed()
                                        {
                                            settings_changed = true;
                                            hotkey_changed = true;
                                        }
                                    }
                                });

                            let keys = hotkey::available_keys();
                            let current_key_label = keys
                                .iter()
                                .find(|(k, _)| *k == settings.optimization_key)
                                .map(|(_, s)| s.clone())
                                .unwrap_or_else(|| "M".to_string());
                            egui::ComboBox::from_label("Key")
                                .selected_text(current_key_label)
                                .show_ui(ui, |ui| {
                                    for (val, lbl) in &keys {
                                        if ui
                                            .selectable_value(
                                                &mut settings.optimization_key,
                                                *val,
                                                lbl,
                                            )
                                            .changed()
                                        {
                                            settings_changed = true;
                                            hotkey_changed = true;
                                        }
                                    }
                                });
                        });
                    }
                });

                // Tray Icon
                ui.collapsing("Tray Icon", |ui| {
                    if ui
                        .checkbox(&mut settings.tray_icon_show_memory_usage, "Show Memory Usage")
                        .changed()
                    {
                        settings_changed = true;
                    }
                    if ui
                        .checkbox(
                            &mut settings.tray_icon_use_transparent_background,
                            "Use Transparent Background",
                        )
                        .changed()
                    {
                        settings_changed = true;
                    }
                    if ui
                        .checkbox(
                            &mut settings.tray_icon_optimize_on_middle_mouse_click,
                            "Optimize on Middle Mouse Click",
                        )
                        .changed()
                    {
                        settings_changed = true;
                    }
                    if ui
                        .checkbox(
                            &mut settings.show_optimization_notifications,
                            "Show Optimization Notifications",
                        )
                        .changed()
                    {
                        settings_changed = true;
                    }
                });

                // Settings
                ui.collapsing("Settings", |ui| {
                    if ui.checkbox(&mut settings.always_on_top, "Always on Top").changed() {
                        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(
                            if settings.always_on_top {
                                egui::WindowLevel::AlwaysOnTop
                            } else {
                                egui::WindowLevel::Normal
                            },
                        ));
                        settings_changed = true;
                    }
                    if ui
                        .checkbox(&mut settings.show_virtual_memory, "Show Virtual Memory")
                        .changed()
                    {
                        settings_changed = true;
                    }
                    if ui
                        .checkbox(&mut settings.start_minimized, "Start Minimized")
                        .changed()
                    {
                        settings_changed = true;
                    }
                    if ui
                        .checkbox(
                            &mut settings.close_after_optimization,
                            "Close After Optimization",
                        )
                        .changed()
                    {
                        settings_changed = true;
                    }
                    if ui
                        .checkbox(
                            &mut settings.close_to_the_notification_area,
                            "Close to the Notification Area",
                        )
                        .changed()
                    {
                        settings_changed = true;
                    }
                    if ui.checkbox(&mut settings.run_on_startup, "Run on Startup").changed() {
                        startup::set_run_on_startup(settings.run_on_startup);
                        settings_changed = true;
                    }
                    if ui
                        .checkbox(
                            &mut settings.create_start_menu_shortcut,
                            "Create Start Menu Shortcut",
                        )
                        .changed()
                    {
                        startup::set_start_menu_shortcut(settings.create_start_menu_shortcut);
                        settings_changed = true;
                    }

                    let mut low_prio = settings.run_on_priority == Priority::Low;
                    if ui.checkbox(&mut low_prio, "Run on Low Priority").changed() {
                        settings.run_on_priority = if low_prio {
                            Priority::Low
                        } else {
                            Priority::Normal
                        };
                        win32::set_process_priority(settings.run_on_priority);
                        settings_changed = true;
                    }

                    ui.add_space(4.0);
                    if ui.button("Reset to Default Configuration").clicked() {
                        settings.reset(true);
                        settings_changed = true;
                        hotkey_changed = true;
                    }
                });
            });
        });

        if self.show_about {
            egui::Window::new("About")
                .collapsible(false)
                .resizable(false)
                .open(&mut self.show_about)
                .show(ctx, |ui| {
                    ui.label(constants::APP_TITLE);
                    ui.label("Pure Rust implementation of WinMemoryCleaner");
                    ui.label(format!("License: GPL-3.0 | Upstream: {}", constants::REPO_URL));
                });
        }

        if settings_changed {
            settings.save();
            if let Ok(mut st) = self.shared.lock() {
                st.settings = settings.clone();
            }
            if hotkey_changed {
                self.rebind_hotkey(&settings);
            }
        }
    }
}

fn render_memory_bar(
    ui: &mut egui::Ui,
    title: &str,
    stats: &memory::MemoryStats,
    palette: &ThemePalette,
) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(format!(
                "{:.1} {} | Used: {} | Free: {}",
                stats.total.value, stats.total.unit, stats.used, stats.free
            ));
        });
    });

    let fraction = (stats.used.percentage as f32 / 100.0).clamp(0.0, 1.0);
    let bar = ProgressBar::new(fraction)
        .fill(palette.memory_bar_indicator)
        .desired_height(10.0);
    ui.add(bar);
}

fn trigger_optimization(shared: Arc<Mutex<SharedState>>, reason: OptimizationReason) {
    let (areas, exclusions) = {
        let mut st = match shared.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        if st.is_optimizing || st.settings.memory_areas.is_empty() {
            return;
        }
        st.is_optimizing = true;
        st.progress_ratio = 0.0;
        st.progress_step = "Optimizing".to_string();
        (
            st.settings.memory_areas,
            st.settings.process_exclusion_list.clone(),
        )
    };

    let total_steps = count_selected_areas(areas).saturating_add(1).max(1) as f32;

    std::thread::spawn(move || {
        memory::optimize(reason, areas, &exclusions, |step, label| {
            if let Ok(mut st) = shared.lock() {
                st.progress_step = label.to_string();
                st.progress_ratio = (step as f32 / total_steps).clamp(0.0, 1.0);
            }
        });

        let snap = MemorySnapshot::capture();
        if let Ok(mut st) = shared.lock() {
            st.snapshot = snap;
            st.is_optimizing = false;
            st.progress_ratio = 1.0;
            st.progress_step = "Optimize".to_string();
        }
    });
}

fn count_selected_areas(areas: MemoryAreas) -> u8 {
    let mut count = 0u8;
    for flag in [
        MemoryAreas::WORKING_SET,
        MemoryAreas::SYSTEM_FILE_CACHE,
        MemoryAreas::MODIFIED_PAGE_LIST,
        MemoryAreas::COMBINED_PAGE_LIST,
        MemoryAreas::REGISTRY_CACHE,
        MemoryAreas::MODIFIED_FILE_CACHE,
    ] {
        if areas.contains(flag) {
            count += 1;
        }
    }
    if areas.contains(MemoryAreas::STANDBY_LIST)
        || areas.contains(MemoryAreas::STANDBY_LIST_LOW_PRIORITY)
    {
        count += 1;
    }
    count
}
