//! Settings page, including the efficiency read-out.

use super::widgets::strong;
use super::{Action, Env};
use crate::settings::{Tab, ThemePref, TrayStyle, UpdateSpeed};
use eframe::egui::{self, RichText, Ui};
use std::time::Instant;

/// UI frames drawn per second (x10), averaged over five seconds.
pub static FRAMES_PER_SEC: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

#[derive(Default)]
pub struct State {
    /// Program registered for taskmgr.exe, if any (re-read at most every few seconds).
    pub replacement: Option<String>,
    pub replacing: bool,
    pub autostart: bool,
    pub installed: bool,
    pub installed_copy: bool,
    checked: Option<Instant>,
}

impl State {
    pub fn invalidate(&mut self) {
        self.checked = None;
    }

    /// Re-read what Windows has registered (cheap, and at most every few seconds).
    pub fn refresh(&mut self) {
        if self
            .checked
            .map(|t| t.elapsed().as_secs() < 4)
            .unwrap_or(false)
        {
            return;
        }
        self.replacement = crate::sys::shell::task_manager_replacement();
        self.replacing = crate::sys::shell::is_replacing_task_manager();
        self.autostart = crate::sys::shell::autostart_enabled();
        self.installed = crate::install::is_installed();
        self.installed_copy = crate::install::running_installed_copy();
        self.checked = Some(Instant::now());
    }

    pub fn show(&mut self, ui: &mut Ui, env: &mut Env) {
        self.refresh();
        let pal = env.pal;
        let mut changed = false;
        let section = |ui: &mut Ui, text: &str| {
            ui.add_space(14.0);
            ui.label(strong(text, 15.0).color(pal.text));
            ui.add_space(2.0);
        };
        let hint = |ui: &mut Ui, text: &str| {
            ui.label(RichText::new(text).color(pal.text_dim).size(12.5));
        };

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(680.0);

            section(ui, "General");
            egui::Grid::new("general").num_columns(2).spacing([24.0, 8.0]).show(ui, |ui| {
                ui.label("Default start page");
                egui::ComboBox::from_id_salt("start-page").selected_text(env.settings.default_tab.title()).show_ui(ui, |ui| {
                    for t in Tab::PAGES {
                        changed |= ui.selectable_value(&mut env.settings.default_tab, t, t.title()).changed();
                    }
                });
                ui.end_row();

                ui.label("Real-time update speed");
                egui::ComboBox::from_id_salt("speed").selected_text(env.settings.update_speed.label()).show_ui(ui, |ui| {
                    for s in UpdateSpeed::ALL {
                        changed |= ui.selectable_value(&mut env.settings.update_speed, s, s.label()).changed();
                    }
                });
                ui.end_row();

                ui.label("App theme");
                egui::ComboBox::from_id_salt("theme").selected_text(env.settings.theme.label()).show_ui(ui, |ui| {
                    for t in ThemePref::ALL {
                        changed |= ui.selectable_value(&mut env.settings.theme, t, t.label()).changed();
                    }
                });
                ui.end_row();
            });
            ui.add_space(4.0);
            changed |= ui.checkbox(&mut env.settings.always_on_top, "Always on top").changed();
            changed |= ui
                .checkbox(&mut env.settings.confirm_end_process, "Ask before ending a process on the Details page")
                .changed();

            section(ui, "Efficiency");
            hint(
                ui,
                "The process list is read with one system call per refresh and stays warm in the background. \
                 Details of new processes are looked up once, in small slices. When the window is hidden only \
                 the cheap sources are sampled.",
            );
            ui.add_space(4.0);
            changed |= ui
                .checkbox(&mut env.settings.monitor_gpu, "Monitor GPU usage")
                .on_hover_text("GPU counters are the most expensive source. They run on their own thread; turn them off to save a little more.")
                .changed();
            ui.add_space(6.0);
            let t = &env.snap.timings;
            ui.label(format!("Last refresh took {:.2} ms (average {:.2} ms).", t.total_ms, t.avg_ms));
            egui::Grid::new("timings").num_columns(2).spacing([24.0, 3.0]).show(ui, |ui| {
                for (name, ms) in &t.parts {
                    ui.label(RichText::new(*name).color(pal.text_dim).size(12.5));
                    ui.label(RichText::new(format!("{ms:.3} ms")).size(12.5));
                    ui.end_row();
                }
            });
            ui.add_space(4.0);
            ui.label(format!(
                "The window is redrawn {:.1} times per second (only when data or input arrives).",
                FRAMES_PER_SEC.load(std::sync::atomic::Ordering::Relaxed) as f32 / 10.0
            ));
            if let Some(me) = env.snap.procs.iter().find(|p| p.pid == std::process::id()) {
                ui.label(format!(
                    "Rust Task Manager itself: {:.1}% CPU, {:.1} MB memory, {} threads.",
                    me.cpu,
                    me.mem as f64 / 1048576.0,
                    me.threads
                ));
            }
            if t.pending_details > 0 {
                hint(ui, &format!("{} processes are still waiting for their details.", t.pending_details));
            }

            section(ui, "Taskbar meter");
            egui::Grid::new("tray").num_columns(2).spacing([24.0, 8.0]).show(ui, |ui| {
                ui.label("Show by the clock");
                egui::ComboBox::from_id_salt("tray-style").selected_text(env.settings.tray.label()).show_ui(ui, |ui| {
                    for t in TrayStyle::ALL {
                        changed |= ui.selectable_value(&mut env.settings.tray, t, t.label()).changed();
                    }
                });
                ui.end_row();
            });
            ui.add_space(4.0);
            let tray_on = env.settings.tray != TrayStyle::Off;
            changed |= ui
                .add_enabled(tray_on, egui::Checkbox::new(&mut env.settings.close_to_tray, "Keep running when the window is closed"))
                .on_hover_text("The meter stays, and the window reopens instantly. Use Exit in the meter's menu, or Ctrl+Q, to quit completely.")
                .changed();
            let mut autostart = self.autostart;
            if ui.checkbox(&mut autostart, "Start with Windows").changed() {
                self.autostart = autostart;
                env.actions.push(Action::SetAutostart(autostart));
            }
            hint(
                ui,
                "Windows 11 tucks new icons away: open the ^ overflow at the end of the taskbar and drag the meter \
                 onto the taskbar, or switch it on under Settings > Personalization > Taskbar > Other system tray icons.",
            );

            section(ui, "Installation and Ctrl+Shift+Esc");
            hint(
                ui,
                "Installing copies the program to Program Files, adds it to the Start menu and to Windows' list of \
                 installed apps, and makes Ctrl+Shift+Esc and the taskbar menu open it instead of Windows Task Manager. \
                 Windows Task Manager itself is not changed; uninstalling restores everything.",
            );
            ui.add_space(4.0);
            let status = match (&self.replacement, self.replacing) {
                (_, true) => "Ctrl+Shift+Esc opens Rust Task Manager.".to_string(),
                (Some(other), false) => format!("Ctrl+Shift+Esc opens another program: {other}"),
                (None, _) => "Ctrl+Shift+Esc opens Windows Task Manager.".to_string(),
            };
            ui.label(if self.installed { format!("Installed. {status}") } else { format!("Not installed (running as a portable program). {status}") });
            ui.horizontal(|ui| {
                if !self.installed {
                    if ui.button("Install and use as my Task Manager").clicked() {
                        env.actions.push(Action::Install);
                    }
                } else if ui.button("Uninstall").clicked() {
                    env.actions.push(Action::Uninstall);
                }
                if self.replacing {
                    if ui.add_enabled(env.elevated, egui::Button::new("Give Ctrl+Shift+Esc back to Windows Task Manager")).clicked() {
                        env.actions.push(Action::ReplaceTaskManager(false));
                    }
                } else if (self.installed_copy || !self.installed)
                    && ui
                        .add_enabled(env.elevated, egui::Button::new("Only take over Ctrl+Shift+Esc"))
                        .on_hover_text("Without installing. Keep rtm.exe where it is afterwards.")
                        .clicked()
                {
                    env.actions.push(Action::ReplaceTaskManager(true));
                }
                if !env.elevated && ui.button("Restart as administrator").clicked() {
                    env.actions.push(Action::RestartElevated);
                }
            });
            if !env.elevated {
                hint(ui, "Installing asks Windows for permission. The other buttons need a restart as administrator.");
            } else if self.replacing && !self.installed_copy {
                hint(ui, "Give Ctrl+Shift+Esc back before moving or deleting this rtm.exe.");
            }

            section(ui, "About");
            ui.label(format!("Rust Task Manager {}", env!("CARGO_PKG_VERSION")));
            ui.horizontal(|ui| {
                if ui.button("Keyboard shortcuts (F1)").clicked() {
                    env.actions.push(Action::ShowShortcuts);
                }
                if ui.button("Show the welcome tips again").clicked() {
                    env.settings.welcome_seen = false;
                    env.settings.save();
                }
                if ui.button("Quit").on_hover_text("Close the window and the taskbar meter (Ctrl+Q)").clicked() {
                    env.actions.push(Action::Quit);
                }
            });
            hint(
                ui,
                if env.elevated {
                    "Running as administrator."
                } else {
                    "Running without administrator rights: per-process network use, memory composition and some \
                     system processes are not available."
                },
            );
            ui.add_space(12.0);
        });

        if changed {
            env.actions.push(Action::SettingsChanged);
        }
    }
}
