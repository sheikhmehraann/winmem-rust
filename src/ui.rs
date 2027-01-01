use crate::constants;
use crate::hotkey::{self, HotkeyHandle};
use crate::icon;
use crate::memory::{self, MemorySnapshot, MemoryStats};
use crate::settings::{self, Settings};
use crate::startup;
use crate::theme::ThemePalette;
use crate::tray::{TrayController, TrayEvent};
use crate::types::{MemoryAreas, OptimizationReason, Priority, ThemeKind};
use crate::win32::{self, OsVersion};
use eframe::egui::{
    self, Align, Color32, Frame, Layout, Margin, RichText, Rounding, Sense, Stroke, Vec2,
    ViewportCommand,
};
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
    should_close_after_opt: bool,
    notification_pending: Option<String>,
}

pub struct WinMemApp {
    shared: Arc<Mutex<SharedState>>,
    os: OsVersion,
    theme: ThemeKind,
    exclusion_input: String,
    running_processes: Vec<String>,
    show_about: bool,
    show_reset_confirm: bool,
    tray: Option<TrayController>,
    hotkey: Option<HotkeyHandle>,
    logo_texture: Option<egui::TextureHandle>,
    window_hidden: bool,
    last_tray_pct: u8,
    last_tray_opt: bool,
    last_tray_show_usage: bool,
    last_applied_size: (f32, f32),
}

impl WinMemApp {
    pub fn new(cc: &eframe::CreationContext<'_>, settings: Settings) -> Self {
        let os = OsVersion::current();
        let snapshot = MemorySnapshot::capture();
        let initial_pct = snapshot.physical.used.percentage;
        let tray = TrayController::spawn(settings.clone());

        let shared = Arc::new(Mutex::new(SharedState {
            is_optimizing: false,
            progress_step: "Optimize".to_string(),
            progress_ratio: 0.0,
            snapshot,
            settings: settings.clone(),
            last_interval_opt: Instant::now(),
            last_low_mem_opt: Instant::now(),
            should_close_after_opt: false,
            notification_pending: None,
        }));

        let hotkey = if settings.use_hotkey {
            let shared_hk = Arc::clone(&shared);
            HotkeyHandle::spawn(
                settings.optimization_modifiers,
                settings.optimization_key,
                move || {
                    trigger_optimization(Arc::clone(&shared_hk), OptimizationReason::Manual);
                },
            )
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
                st.snapshot = snap;

                if !st.is_optimizing && !st.settings.memory_areas.is_empty() {
                    if st.settings.auto_optimization_interval >= 10
                        && st.last_interval_opt.elapsed()
                            >= Duration::from_secs(
                                st.settings.auto_optimization_interval.clamp(10, 600) as u64,
                            )
                    {
                        st.last_interval_opt = Instant::now();
                        should_opt = Some(OptimizationReason::Schedule);
                    } else if st.settings.auto_optimization_memory_usage > 0
                        && (st.snapshot.physical.free.percentage as u32)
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

        let initial_size = target_window_size(&settings);
        let logo_rgba = icon::render_logo_rgba(32);
        let logo_image = egui::ColorImage::from_rgba_unmultiplied([32, 32], &logo_rgba);
        let logo_texture = Some(cc.egui_ctx.load_texture(
            "winmem_logo",
            logo_image,
            egui::TextureOptions::LINEAR,
        ));

        Self {
            shared,
            os,
            theme: ThemeKind::Dark,
            exclusion_input: String::new(),
            running_processes: win32::list_running_process_names(),
            show_about: false,
            show_reset_confirm: false,
            tray,
            hotkey,
            logo_texture,
            window_hidden,
            last_tray_pct: initial_pct,
            last_tray_opt: false,
            last_tray_show_usage: settings.tray_icon_show_memory_usage,
            last_applied_size: initial_size,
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
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let (
            snapshot,
            mut settings,
            is_optimizing,
            progress_step,
            progress_ratio,
            should_close,
            pending_note,
        ) = {
            let mut st = self.shared.lock().unwrap();
            let close = st.should_close_after_opt;
            st.should_close_after_opt = false;
            let note = st.notification_pending.take();
            (
                st.snapshot.clone(),
                st.settings.clone(),
                st.is_optimizing,
                st.progress_step.clone(),
                st.progress_ratio,
                close,
                note,
            )
        };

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

            if let Some(msg) = pending_note {
                tray.notify(constants::APP_TITLE, &msg);
            }

            if snapshot.physical.used.percentage != self.last_tray_pct
                || is_optimizing != self.last_tray_opt
                || settings.tray_icon_show_memory_usage != self.last_tray_show_usage
            {
                tray.update(snapshot.clone(), settings.clone(), is_optimizing);
                self.last_tray_pct = snapshot.physical.used.percentage;
                self.last_tray_opt = is_optimizing;
                self.last_tray_show_usage = settings.tray_icon_show_memory_usage;
            }
        }

        if should_close {
            if settings.close_to_the_notification_area {
                self.window_hidden = true;
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            } else {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }

        if ctx.input(|i| i.viewport().close_requested()) && settings.close_to_the_notification_area
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.window_hidden = true;
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }

        let desired_size = self.last_applied_size;
        let _ = desired_size;

        let palette = ThemePalette::for_kind(self.theme);
        apply_theme(ctx, &palette, self.theme, settings.font_size);

        let mut settings_changed = false;
        let mut hotkey_changed = false;
        let mut tray_color_changed = false;

        let window_frame = Frame::none()
            .fill(palette.primary_bg)
            .stroke(Stroke::new(1.0, palette.primary_border))
            .rounding(Rounding::same(8.0))
            .inner_margin(Margin::same(10.0));

        let max_h = ctx
            .input(|i| i.viewport().monitor_size.map(|s| (s.y - 64.0).max(240.0)))
            .unwrap_or(800.0);
        let footer_reserve = if settings.show_virtual_memory {
            180.0
        } else {
            115.0
        };
        let body_max_h = (max_h - 50.0 - footer_reserve).max(160.0);

        let panel_resp = egui::CentralPanel::default()
            .frame(window_frame)
            .show(ctx, |ui| {
                ui.vertical(|ui| {
                // Header (draggable custom title bar)
                let title_resp = ui
                    .horizontal(|ui| {
                        if let Some(tex) = &self.logo_texture {
                            ui.image((tex.id(), Vec2::new(18.0, 18.0)));
                        }
                        ui.label(
                            RichText::new(constants::APP_TITLE)
                                .size(settings.font_size)
                                .color(palette.secondary_fg),
                        );

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if title_btn(ui, "X", &palette).clicked() {
                                if settings.close_to_the_notification_area {
                                    self.window_hidden = true;
                                    ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                                } else {
                                    ctx.send_viewport_cmd(ViewportCommand::Close);
                                }
                            }

                            if title_btn(ui, "_", &palette).clicked() {
                                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                            }

                            let compact_lbl = if settings.compact_mode { "v" } else { "^" };
                            if title_btn(ui, compact_lbl, &palette).clicked() {
                                settings.compact_mode = !settings.compact_mode;
                                settings_changed = true;
                            }

                            if !settings.compact_mode {
                                let help_resp = title_btn(ui, "?", &palette);
                                help_resp.context_menu(|ui| {
                                    if ui.button("About").clicked() {
                                        self.show_about = true;
                                        ui.close_menu();
                                    }
                                    if ui.button("Reset").clicked() {
                                        self.show_reset_confirm = true;
                                        ui.close_menu();
                                    }
                                    ui.separator();
                                    let theme_lbl = match self.theme {
                                        ThemeKind::Dark => "Light Theme",
                                        ThemeKind::Light => "Dark Theme",
                                    };
                                    if ui.button(theme_lbl).clicked() {
                                        self.theme = match self.theme {
                                            ThemeKind::Dark => ThemeKind::Light,
                                            ThemeKind::Light => ThemeKind::Dark,
                                        };
                                        ui.close_menu();
                                    }
                                });
                                if help_resp.clicked() {
                                    self.show_about = !self.show_about;
                                }
                            }
                        });
                    })
                    .response;

                if title_resp.interact(Sense::drag()).dragged() {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }

                ui.add_space(4.0);

                // Two-Column Body (hidden in compact mode, scrollable if screen is small)
                if !settings.compact_mode {
                    egui::ScrollArea::vertical()
                        .id_salt("body_scroll")
                        .max_height(body_max_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                    ui.columns(2, |cols| {
                        // Left Column: Settings, Memory Areas, Optimization Hotkey
                        let left = &mut cols[0];
                        group_box(left, "Settings", &palette, |ui| {
                            ui.horizontal(|ui| {
                                ui.label("Font size");
                                if ui
                                    .add(
                                        egui::Slider::new(&mut settings.font_size, 12.0..=18.0)
                                            .step_by(1.0)
                                            .show_value(false),
                                    )
                                    .changed()
                                {
                                    settings_changed = true;
                                }
                            });

                            if ui
                                .checkbox(&mut settings.always_on_top, "Always on top")
                                .changed()
                            {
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
                                .checkbox(&mut settings.auto_update, "Auto update")
                                .changed()
                            {
                                settings_changed = true;
                            }
                            if ui
                                .checkbox(
                                    &mut settings.close_after_optimization,
                                    "Close after optimization",
                                )
                                .changed()
                            {
                                settings_changed = true;
                            }
                            if ui
                                .checkbox(
                                    &mut settings.close_to_the_notification_area,
                                    "Close to the notification area",
                                )
                                .changed()
                            {
                                settings_changed = true;
                            }
                            if ui
                                .checkbox(
                                    &mut settings.create_start_menu_shortcut,
                                    "Create start menu shortcut",
                                )
                                .changed()
                            {
                                startup::set_start_menu_shortcut(
                                    settings.create_start_menu_shortcut,
                                );
                                settings_changed = true;
                            }
                            let mut low_prio = settings.run_on_priority == Priority::Low;
                            if ui.checkbox(&mut low_prio, "Run on low priority").changed() {
                                settings.run_on_priority = if low_prio {
                                    Priority::Low
                                } else {
                                    Priority::Normal
                                };
                                win32::set_process_priority(settings.run_on_priority);
                                settings_changed = true;
                            }
                            if ui
                                .checkbox(&mut settings.run_on_startup, "Run on startup")
                                .changed()
                            {
                                startup::set_run_on_startup(settings.run_on_startup);
                                settings_changed = true;
                            }
                            if ui
                                .checkbox(
                                    &mut settings.show_optimization_notifications,
                                    "Show optimization notifications",
                                )
                                .changed()
                            {
                                settings_changed = true;
                            }
                            if ui
                                .checkbox(
                                    &mut settings.show_virtual_memory,
                                    "Show virtual memory",
                                )
                                .changed()
                            {
                                settings_changed = true;
                            }
                            if ui
                                .checkbox(&mut settings.start_minimized, "Start minimized")
                                .changed()
                            {
                                settings_changed = true;
                            }
                        });

                        left.add_space(6.0);

                        group_box(left, "Memory Areas", &palette, |ui| {
                            let areas_list = [
                                (
                                    MemoryAreas::COMBINED_PAGE_LIST,
                                    "Combined page list",
                                    self.os.is_win8_or_greater(),
                                ),
                                (
                                    MemoryAreas::MODIFIED_FILE_CACHE,
                                    "Modified file cache",
                                    self.os.is_xp_or_greater(),
                                ),
                                (
                                    MemoryAreas::MODIFIED_PAGE_LIST,
                                    "Modified page list",
                                    self.os.is_vista_or_greater(),
                                ),
                                (
                                    MemoryAreas::REGISTRY_CACHE,
                                    "Registry cache",
                                    self.os.is_win81_or_greater(),
                                ),
                                (
                                    MemoryAreas::STANDBY_LIST,
                                    "Standby list",
                                    self.os.is_vista_or_greater(),
                                ),
                                (
                                    MemoryAreas::STANDBY_LIST_LOW_PRIORITY,
                                    "Standby list (low priority)",
                                    self.os.is_vista_or_greater(),
                                ),
                                (
                                    MemoryAreas::SYSTEM_FILE_CACHE,
                                    "System file cache",
                                    self.os.is_xp_or_greater(),
                                ),
                                (
                                    MemoryAreas::WORKING_SET,
                                    "Working set",
                                    self.os.is_xp_or_greater(),
                                ),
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
                                    } else if flag == MemoryAreas::STANDBY_LIST_LOW_PRIORITY
                                        && checked
                                    {
                                        settings.memory_areas.set(MemoryAreas::STANDBY_LIST, false);
                                    }
                                    settings_changed = true;
                                }
                            }
                        });

                        left.add_space(6.0);

                        if self.os.is_vista_or_greater() {
                            group_box(left, "Optimization Hotkey", &palette, |ui| {
                                ui.horizontal(|ui| {
                                    if ui.checkbox(&mut settings.use_hotkey, "").changed() {
                                        settings_changed = true;
                                        hotkey_changed = true;
                                    }
                                    ui.add_enabled_ui(settings.use_hotkey, |ui| {
                                        egui::ComboBox::from_id_salt("hk_mod")
                                            .width(92.0)
                                            .selected_text(
                                                hotkey::available_modifiers()
                                                    .iter()
                                                    .find(|(m, _)| {
                                                        *m == settings.optimization_modifiers
                                                    })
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
                                        ui.label("+");
                                        let keys = hotkey::available_keys();
                                        let current_key = keys
                                            .iter()
                                            .find(|(k, _)| *k == settings.optimization_key)
                                            .map(|(_, s)| s.clone())
                                            .unwrap_or_else(|| "M".to_string());
                                        egui::ComboBox::from_id_salt("hk_key")
                                            .width(46.0)
                                            .selected_text(current_key)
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
                                });
                            });
                        }

                        // Right Column: Tray Icon, Process Exclusion List, Auto Optimization
                        let right = &mut cols[1];
                        group_box(right, "Tray Icon", &palette, |ui| {
                            if ui
                                .checkbox(
                                    &mut settings.tray_icon_optimize_on_middle_mouse_click,
                                    "Optimize on middle mouse click",
                                )
                                .changed()
                            {
                                settings_changed = true;
                            }
                            if ui
                                .checkbox(
                                    &mut settings.tray_icon_show_memory_usage,
                                    "Show memory usage",
                                )
                                .changed()
                            {
                                settings_changed = true;
                                tray_color_changed = true;
                            }
                            if ui
                                .checkbox(
                                    &mut settings.tray_icon_use_transparent_background,
                                    "Use transparent background",
                                )
                                .changed()
                            {
                                settings_changed = true;
                                tray_color_changed = true;
                            }

                            ui.add_enabled_ui(settings.tray_icon_show_memory_usage, |ui| {
                                ui.add_enabled_ui(
                                    !settings.tray_icon_use_transparent_background,
                                    |ui| {
                                        if color_row(
                                            ui,
                                            "Background",
                                            &mut settings.tray_icon_background_color,
                                            [0x00, 0x64, 0x00],
                                        ) {
                                            settings_changed = true;
                                            tray_color_changed = true;
                                        }
                                    },
                                );
                                if color_row(
                                    ui,
                                    "Text",
                                    &mut settings.tray_icon_text_color,
                                    [0xFF, 0xFF, 0xFF],
                                ) {
                                    settings_changed = true;
                                    tray_color_changed = true;
                                }
                                if color_row(
                                    ui,
                                    "Optimizing",
                                    &mut settings.tray_icon_optimizing_color,
                                    [0x69, 0x69, 0x69],
                                ) {
                                    settings_changed = true;
                                    tray_color_changed = true;
                                }
                                ui.horizontal(|ui| {
                                    ui.label("Warning level");
                                    let mut lvl = settings.tray_icon_warning_level as u32;
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut lvl)
                                                .range(1..=99)
                                                .suffix("%"),
                                        )
                                        .changed()
                                    {
                                        settings.tray_icon_warning_level = lvl as u8;
                                        settings_changed = true;
                                        tray_color_changed = true;
                                    }
                                    if color_swatch(
                                        ui,
                                        &mut settings.tray_icon_warning_color,
                                        [0xB8, 0x86, 0x0B],
                                    ) {
                                        settings_changed = true;
                                        tray_color_changed = true;
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Danger level");
                                    let mut lvl = settings.tray_icon_danger_level as u32;
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut lvl)
                                                .range(1..=99)
                                                .suffix("%"),
                                        )
                                        .changed()
                                    {
                                        settings.tray_icon_danger_level = lvl as u8;
                                        settings_changed = true;
                                        tray_color_changed = true;
                                    }
                                    if color_swatch(
                                        ui,
                                        &mut settings.tray_icon_danger_color,
                                        [0x8B, 0x00, 0x00],
                                    ) {
                                        settings_changed = true;
                                        tray_color_changed = true;
                                    }
                                });
                            });
                        });

                        right.add_space(6.0);

                        group_box(right, "Processes Excluded from Optimization", &palette, |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(56.0)
                                .min_scrolled_height(56.0)
                                .show(ui, |ui| {
                                    let mut to_remove = None;
                                    for name in &settings.process_exclusion_list {
                                        ui.horizontal(|ui| {
                                            if ui.small_button("-").clicked() {
                                                to_remove = Some(name.clone());
                                            }
                                            ui.label(name);
                                        });
                                    }
                                    if let Some(rem) = to_remove {
                                        settings.process_exclusion_list.remove(&rem);
                                        settings_changed = true;
                                    }
                                });

                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                let combo = egui::ComboBox::from_id_salt("proc_excl_combo")
                                    .width(175.0)
                                    .selected_text(if self.exclusion_input.is_empty() {
                                        "Select process..."
                                    } else {
                                        self.exclusion_input.as_str()
                                    })
                                    .show_ui(ui, |ui| {
                                        for p in &self.running_processes {
                                            ui.selectable_value(
                                                &mut self.exclusion_input,
                                                p.clone(),
                                                p,
                                            );
                                        }
                                    });
                                if combo.response.clicked() {
                                    self.running_processes = win32::list_running_process_names();
                                }
                                if ui.button("+").clicked() && !self.exclusion_input.is_empty() {
                                    let norm = win32::normalize_process_name(&self.exclusion_input);
                                    if !norm.is_empty() {
                                        settings.process_exclusion_list.insert(norm);
                                        self.exclusion_input.clear();
                                        settings_changed = true;
                                    }
                                }
                            });
                        });

                        right.add_space(6.0);

                        group_box(right, "Auto Optimization", &palette, |ui| {
                            let interval_lbl = if settings.auto_optimization_interval == 0 {
                                "Every 0s (Off)".to_string()
                            } else {
                                let secs = settings.auto_optimization_interval.clamp(10, 600);
                                if secs >= 60 {
                                    let m = secs / 60;
                                    let s = secs % 60;
                                    if s == 0 {
                                        format!("Every {m}m")
                                    } else {
                                        format!("Every {m}m {s}s")
                                    }
                                } else {
                                    format!("Every {secs}s")
                                }
                            };
                            ui.label(interval_lbl);
                            if ui
                                .add(
                                    egui::Slider::new(
                                        &mut settings.auto_optimization_interval,
                                        0..=600,
                                    )
                                    .show_value(false),
                                )
                                .changed()
                            {
                                if settings.auto_optimization_interval > 0
                                    && settings.auto_optimization_interval < 10
                                {
                                    settings.auto_optimization_interval = 10;
                                }
                                settings_changed = true;
                            }

                            ui.label(format!(
                                "When free physical memory is below {}%",
                                settings.auto_optimization_memory_usage
                            ));
                            if ui
                                .add(
                                    egui::Slider::new(
                                        &mut settings.auto_optimization_memory_usage,
                                        0..=100,
                                    )
                                    .show_value(false),
                                )
                                .changed()
                            {
                                settings_changed = true;
                            }
                        });
                    });
                    });

                    ui.add_space(4.0);
                }

                // Footer: Physical Memory, Virtual Memory (optional), Optimize Button / Progress Bar
                let phys_header = format!(
                    "Physical Memory ({:.1} {})",
                    snapshot.physical.total.value, snapshot.physical.total.unit
                );
                group_box(ui, &phys_header, &palette, |ui| {
                    render_memory_bar(ui, &snapshot.physical, &palette);
                });

                if settings.show_virtual_memory {
                    ui.add_space(6.0);
                    let virt_header = format!(
                        "Virtual Memory ({:.1} {})",
                        snapshot.virtual_mem.total.value, snapshot.virtual_mem.total.unit
                    );
                    group_box(ui, &virt_header, &palette, |ui| {
                        render_memory_bar(ui, &snapshot.virtual_mem, &palette);
                    });
                }

                ui.add_space(8.0);

                if is_optimizing {
                    render_optimization_progress(ui, &progress_step, progress_ratio, &palette);
                } else {
                    let can_opt = !settings.memory_areas.is_empty();
                    let btn = egui::Button::new(RichText::new("Optimize").strong())
                        .min_size(Vec2::new(ui.available_width(), 28.0));
                    if ui.add_enabled(can_opt, btn).clicked() {
                        trigger_optimization(Arc::clone(&self.shared), OptimizationReason::Manual);
                    }
                }
                })
                .response
            });

        // Auto-size viewport height to exact content height + frame margins so nothing clips on any DPI
        let content_h = (panel_resp.inner.rect.height() + 18.0).ceil();
        let target_w = if settings.compact_mode { 420.0 } else { 560.0 };
        let target_h = content_h.clamp(150.0, max_h);
        if (target_w - self.last_applied_size.0).abs() > 1.0
            || (target_h - self.last_applied_size.1).abs() > 1.5
        {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(target_w, target_h)));
            self.last_applied_size = (target_w, target_h);
        }

        if self.show_about {
            egui::Window::new("About")
                .collapsible(false)
                .resizable(false)
                .open(&mut self.show_about)
                .show(ctx, |ui| {
                    ui.label(constants::APP_TITLE);
                    ui.label("Pure Rust implementation of WinMemoryCleaner");
                    ui.label(format!("License: GPL-3.0 | {}", constants::REPO_URL));
                });
        }

        if self.show_reset_confirm {
            egui::Window::new("Reset")
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label("Are you sure you want to reset to the default configuration?");
                    ui.horizontal(|ui| {
                        if ui.button("Yes").clicked() {
                            settings.reset(true);
                            settings_changed = true;
                            hotkey_changed = true;
                            tray_color_changed = true;
                            self.show_reset_confirm = false;
                        }
                        if ui.button("No").clicked() {
                            self.show_reset_confirm = false;
                        }
                    });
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
            if tray_color_changed {
                if let Some(tray) = &self.tray {
                    tray.update(snapshot, settings, is_optimizing);
                }
            }
        }
    }
}

fn target_window_size(settings: &Settings) -> (f32, f32) {
    if settings.compact_mode {
        (
            420.0,
            if settings.show_virtual_memory {
                260.0
            } else {
                190.0
            },
        )
    } else {
        (
            560.0,
            if settings.show_virtual_memory {
                680.0
            } else {
                605.0
            },
        )
    }
}

fn apply_theme(ctx: &egui::Context, palette: &ThemePalette, kind: ThemeKind, font_size: f32) {
    let mut visuals = match kind {
        ThemeKind::Dark => egui::Visuals::dark(),
        ThemeKind::Light => egui::Visuals::light(),
    };
    visuals.panel_fill = palette.primary_bg;
    visuals.window_fill = palette.primary_bg;
    visuals.extreme_bg_color = palette.primary_bg;
    visuals.selection.bg_fill = palette.accent;
    visuals.widgets.noninteractive.bg_fill = palette.secondary_bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, palette.primary_border);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(0x3A, 0x3A, 0x3A);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, palette.secondary_border);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(0x45, 0x45, 0x45);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, palette.accent);
    visuals.widgets.active.bg_fill = palette.accent;
    visuals.override_text_color = Some(palette.secondary_fg);
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(6.0, 3.0);
    style.spacing.window_margin = Margin::same(0.0);
    style.text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::proportional((font_size - 1.5).max(11.0)),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::proportional((font_size - 1.5).max(11.0)),
    );
    ctx.set_style(style);
}

fn title_btn(ui: &mut egui::Ui, label: &str, palette: &ThemePalette) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).color(palette.secondary_fg))
            .frame(false)
            .min_size(Vec2::new(22.0, 20.0)),
    )
}

fn group_box<F>(ui: &mut egui::Ui, title: &str, palette: &ThemePalette, add_contents: F)
where
    F: FnOnce(&mut egui::Ui),
{
    Frame::none()
        .fill(palette.secondary_bg)
        .stroke(Stroke::new(1.0, palette.primary_border))
        .rounding(Rounding::same(4.0))
        .inner_margin(Margin::same(7.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).strong().color(palette.secondary_fg));
            ui.add_space(4.0);
            add_contents(ui);
        });
}

fn color_row(ui: &mut egui::Ui, label: &str, hex: &mut String, fallback: [u8; 3]) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        if color_swatch(ui, hex, fallback) {
            changed = true;
        }
    });
    changed
}

fn color_swatch(ui: &mut egui::Ui, hex: &mut String, fallback: [u8; 3]) -> bool {
    let rgb = settings::parse_hex_color(hex, fallback);
    let mut c = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
    let changed = ui.color_edit_button_srgba(&mut c).changed();
    if changed {
        *hex = format!("#FF{:02X}{:02X}{:02X}", c.r(), c.g(), c.b());
    }
    changed
}

fn render_memory_bar(ui: &mut egui::Ui, stats: &MemoryStats, palette: &ThemePalette) {
    let avail = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(avail, 6.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, Rounding::same(3.0), palette.memory_bar_track);

    let frac = (stats.used.percentage as f32 / 100.0).clamp(0.0, 1.0);
    if frac > 0.0 {
        let mut fill_rect = rect;
        fill_rect.set_width(rect.width() * frac);
        painter.rect_filled(fill_rect, Rounding::same(3.0), palette.memory_bar_indicator);
    }

    ui.add_space(4.0);

    ui.horizontal(|ui| {
        let (ind_rect, _) = ui.allocate_exact_size(Vec2::new(12.0, 12.0), Sense::hover());
        ui.painter()
            .rect_filled(ind_rect, Rounding::same(3.0), palette.memory_bar_indicator);
        ui.label(format!("Used | {}", stats.used));

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(format!("Free | {}", stats.free));
            let (trk_rect, _) = ui.allocate_exact_size(Vec2::new(12.0, 12.0), Sense::hover());
            ui.painter()
                .rect_filled(trk_rect, Rounding::same(3.0), palette.memory_bar_track);
        });
    });
}

fn render_optimization_progress(
    ui: &mut egui::Ui,
    step: &str,
    ratio: f32,
    palette: &ThemePalette,
) {
    let avail = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(avail, 28.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, Rounding::same(3.0), palette.secondary_bg);
    painter.rect_stroke(rect, Rounding::same(3.0), Stroke::new(1.0, palette.accent));

    let clamped = ratio.clamp(0.0, 1.0);
    if clamped > 0.0 {
        let mut fill_rect = rect;
        fill_rect.set_width(rect.width() * clamped);
        painter.rect_filled(fill_rect, Rounding::same(3.0), palette.accent);
    }

    let pct_text = format!("{}%", (clamped * 100.0).round() as u32);
    painter.text(
        rect.left_center() + Vec2::new(10.0, 0.0),
        egui::Align2::LEFT_CENTER,
        step,
        egui::FontId::proportional(13.0),
        palette.secondary_fg,
    );
    painter.text(
        rect.right_center() - Vec2::new(10.0, 0.0),
        egui::Align2::RIGHT_CENTER,
        pct_text,
        egui::FontId::proportional(13.0),
        palette.secondary_fg,
    );
}

fn trigger_optimization(shared: Arc<Mutex<SharedState>>, reason: OptimizationReason) {
    let (areas, exclusions, before_free, show_notify, close_after) = {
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
            st.snapshot.physical.free.bytes,
            st.settings.show_optimization_notifications,
            st.settings.close_after_optimization,
        )
    };

    let total_steps = count_selected_areas(areas).saturating_add(1).max(1) as f32;

    std::thread::spawn(move || {
        win32::set_worker_thread_low_priority();

        memory::optimize(reason, areas, &exclusions, |step, label| {
            if let Ok(mut st) = shared.lock() {
                st.progress_step = label.to_string();
                st.progress_ratio = (step as f32 / total_steps).clamp(0.0, 1.0);
            }
        });

        let snap = MemorySnapshot::capture();
        let freed_bytes = snap.physical.free.bytes.saturating_sub(before_free);
        let freed_size = memory::MemorySize::from_bytes(freed_bytes, 0);

        if let Ok(mut st) = shared.lock() {
            st.snapshot = snap;
            st.is_optimizing = false;
            st.progress_ratio = 1.0;
            st.progress_step = "Optimize".to_string();
            if show_notify {
                st.notification_pending = Some(format!(
                    "Memory optimized ({:.1} {} freed)",
                    freed_size.value, freed_size.unit
                ));
            }
            if close_after {
                st.should_close_after_opt = true;
            }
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
