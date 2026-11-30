//! Application shell: window, navigation rail with live vitals, header, dialogs, and the
//! execution of everything the pages ask for.

use crate::collector::{self, Shared};
use crate::model::{ProcKind, Snapshot};
use crate::settings::{Settings, Tab, TrayStyle, UpdateSpeed};
use crate::sys::{self, process, services, shell, startup, users};
use crate::tray::{self, TrayCommand};
use crate::ui::performance::{self, Vital};
use crate::ui::theme::{self, Palette};
use crate::ui::widgets::{self, menu_icon, nav_icon, paint_sparkline, strong};
use crate::ui::{
    Action, Env, details, history, icons::IconCache, processes, settings_page,
    startup as startup_page, users as users_page,
};
use eframe::egui::{
    self, Align2, CornerRadius, FontId, Key, Rect, RichText, Sense, Stroke, Ui, pos2, vec2,
};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

const RAIL_WIDE: f32 = 208.0;
const RAIL_NARROW: f32 = 52.0;

struct Toast {
    text: String,
    error: bool,
    until: Instant,
}

enum Dialog {
    RunTask {
        command: String,
        admin: bool,
        error: Option<String>,
        focus: bool,
    },
    ConfirmEnd {
        pids: Vec<(u32, String)>,
        tree: bool,
        /// A Windows system process is involved: warn in the strongest terms.
        critical: bool,
    },
    Shortcuts,
    Affinity {
        pid: u32,
        name: String,
        mask: u64,
        system: u64,
    },
    SendMessage {
        session: u32,
        user: String,
        title: String,
        text: String,
    },
    ConfirmSignOff {
        session: u32,
        user: String,
    },
}

/// Work a dialog button asks for, run once the dialog has been closed.
type AfterDialog = Box<dyn FnOnce(&mut App)>;

pub struct App {
    shared: Arc<Shared>,
    sampler_thread: Option<std::thread::JoinHandle<()>>,
    settings: Settings,
    tab: Tab,
    search: String,
    focus_search: bool,
    icons: IconCache,
    elevated: bool,
    toasts: Vec<Toast>,
    dialog: Option<Dialog>,
    jobs_tx: Sender<Result<String, String>>,
    jobs_rx: Receiver<Result<String, String>>,
    vitals: (u64, Vec<Vital>),
    frames: u64,
    frames_at: (Instant, u64, f32),

    procs: processes::State,
    perf: performance::State,
    history: history::State,
    startup: startup_page::State,
    users: users_page::State,
    details: details::State,
    services: crate::ui::services::State,
    settings_page: settings_page::State,

    tray_rx: Receiver<TrayCommand>,
    /// Started with `--tray`: hide the window as soon as it exists.
    start_hidden: bool,
    /// A real exit was requested (as opposed to closing the window to the tray).
    quitting: bool,
    /// Fonts for Chinese / Japanese / Korean text are loaded the first time such text shows up.
    cjk_loaded: u8,
    cjk_checked: u64,
}

/// Start-up overrides from the command line.
#[derive(Default)]
pub struct Options {
    /// `--page=<name>`: open on this page instead of the default start page.
    pub page: Option<Tab>,
    /// `--theme=light|dark`
    pub theme: Option<crate::settings::ThemePref>,
    /// `--tray`: start hidden behind the tray icon (used by "Start with Windows").
    pub start_hidden: bool,
}

pub fn run(opts: Options) {
    unsafe {
        use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetErrorMode};
        // Never let "no disk in drive" style system dialogs pop up from our queries.
        SetErrorMode(SEM_FAILCRITICALERRORS);
    }
    let settings = Settings::load();
    let start_tab = opts.page.unwrap_or(settings.default_tab);
    let theme_override = opts.theme;
    let icon = egui::IconData {
        rgba: include_bytes!("../assets/icon64.rgba").to_vec(),
        width: 64,
        height: 64,
    };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(shell::WINDOW_TITLE)
        .with_inner_size([1080.0, 720.0])
        .with_min_inner_size([700.0, 440.0])
        .with_icon(icon);
    // A hidden start: the windowing library always shows the window after its first frame, so
    // it is created far off-screen and hidden (and moved back) on the second frame.
    let start_hidden = opts.start_hidden && settings.tray != TrayStyle::Off;
    if start_hidden {
        viewport = viewport.with_position([-32000.0, -32000.0]);
    }
    if settings.always_on_top {
        viewport = viewport.with_always_on_top();
    }
    let options = eframe::NativeOptions {
        viewport,
        centered: !start_hidden,
        ..Default::default()
    };
    let result = eframe::run_native(
        shell::WINDOW_TITLE,
        options,
        Box::new(move |cc| {
            Ok(Box::new(App::new(
                cc,
                settings,
                start_tab,
                theme_override,
                start_hidden,
            )))
        }),
    );
    if let Err(e) = result {
        use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        let text = sys::util::wide(&format!(
            "Rust Task Manager could not start its window.\n\n{e}"
        ));
        let title = sys::util::wide(shell::WINDOW_TITLE);
        unsafe {
            MessageBoxW(
                None,
                sys::util::pcwstr(&text),
                sys::util::pcwstr(&title),
                MB_OK | MB_ICONERROR,
            );
        }
    }
}

impl App {
    fn new(
        cc: &eframe::CreationContext<'_>,
        settings: Settings,
        start_tab: Tab,
        theme_override: Option<crate::settings::ThemePref>,
        start_hidden: bool,
    ) -> Self {
        let ctx = &cc.egui_ctx;
        theme::install_fonts(ctx, 0);
        theme::apply(ctx, theme_override.unwrap_or(settings.theme));

        // The tray and a second instance need our window handle to show / hide the window.
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = cc.window_handle()
                && let RawWindowHandle::Win32(w) = handle.as_raw()
            {
                shell::set_main_hwnd(w.hwnd.get());
            }
        }

        let repaint = ctx.clone();
        let (shared, handle) = collector::spawn(
            settings.update_speed.interval_ms(),
            settings.update_speed == UpdateSpeed::Paused,
            settings.monitor_gpu,
            move || {
                // No frames while the window is hidden or minimized: the tray meter is all
                // that needs the new sample then.
                if tray::window_wants_frames() {
                    repaint.request_repaint();
                }
                tray::notify_update();
            },
        );
        let (tray_tx, tray_rx) = channel();
        shared.set_tray_active(settings.tray != TrayStyle::Off);
        let repaint = ctx.clone();
        tray::spawn(shared.clone(), settings.tray, tray_tx, move || {
            repaint.request_repaint()
        });
        let (jobs_tx, jobs_rx) = channel();
        Self {
            shared,
            sampler_thread: Some(handle),
            tab: start_tab,
            search: String::new(),
            focus_search: false,
            icons: IconCache::new(ctx),
            elevated: process::is_elevated(),
            toasts: Vec::new(),
            dialog: None,
            jobs_tx,
            jobs_rx,
            vitals: (0, Vec::new()),
            frames: 0,
            frames_at: (Instant::now(), 0, 0.0),
            procs: Default::default(),
            perf: Default::default(),
            history: Default::default(),
            startup: Default::default(),
            users: Default::default(),
            details: details::State::new(&settings.details_columns),
            services: Default::default(),
            settings_page: Default::default(),
            tray_rx,
            start_hidden,
            quitting: false,
            cjk_loaded: 0,
            cjk_checked: 0,
            settings,
        }
    }

    fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toasts.push(Toast {
            text: text.into(),
            error,
            until: Instant::now() + Duration::from_secs(if error { 8 } else { 4 }),
        });
        if self.toasts.len() > 5 {
            self.toasts.remove(0);
        }
    }

    fn report(&mut self, what: &str, result: Result<(), String>) {
        if let Err(e) = result {
            let hint = if !self.elevated && (e.contains("denied") || e.contains("Access")) {
                " Restarting as administrator may help."
            } else {
                ""
            };
            self.toast(format!("{what}: {e}{hint}"), true);
        }
    }

    /// Run something slow (service control, memory dumps) off the UI thread.
    fn job(
        &self,
        ctx: &egui::Context,
        f: impl FnOnce() -> Result<String, String> + Send + 'static,
    ) {
        let tx = self.jobs_tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(f());
            ctx.request_repaint();
        });
    }

    fn apply_settings(&mut self, ctx: &egui::Context) {
        theme::apply(ctx, self.settings.theme);
        self.shared.set_speed(
            self.settings.update_speed.interval_ms(),
            self.settings.update_speed == UpdateSpeed::Paused,
        );
        self.shared.set_gpu_enabled(self.settings.monitor_gpu);
        self.shared
            .set_tray_active(self.settings.tray != TrayStyle::Off);
        tray::set_style(self.settings.tray);
        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
            if self.settings.always_on_top {
                egui::WindowLevel::AlwaysOnTop
            } else {
                egui::WindowLevel::Normal
            },
        ));
        self.settings.save();
    }

    // -----------------------------------------------------------------------------------------
    // Actions
    // -----------------------------------------------------------------------------------------

    fn end_processes(&mut self, snap: &Snapshot, pids: &[(u32, String)], tree: bool) {
        let mut failed: Vec<String> = Vec::new();
        for (pid, name) in pids {
            let r = if tree {
                process::terminate_tree(*pid, &snap.procs)
            } else {
                process::terminate(*pid)
            };
            if let Err(e) = r {
                failed.push(format!("{name} ({pid}): {e}"));
            }
        }
        if !failed.is_empty() {
            let hint = if self.elevated {
                ""
            } else {
                " Restarting as administrator may help."
            };
            self.toast(format!("Could not end {}.{hint}", failed.join("; ")), true);
        }
        self.shared.refresh_now();
    }

    fn perform(&mut self, ctx: &egui::Context, snap: &Snapshot, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::EndProcesses {
                    pids,
                    tree,
                    confirm,
                } => {
                    // Ending a Windows system process can take the whole session down: always ask.
                    let critical = pids.iter().any(|(pid, _)| {
                        *pid <= 4
                            || snap
                                .procs
                                .iter()
                                .any(|p| p.pid == *pid && p.kind == ProcKind::Windows)
                    });
                    if confirm || critical {
                        self.dialog = Some(Dialog::ConfirmEnd {
                            pids,
                            tree,
                            critical,
                        });
                    } else {
                        self.end_processes(snap, &pids, tree);
                    }
                }
                Action::SetPriority(pid, pr) => {
                    let r = process::set_priority(pid, pr);
                    self.report("Could not change the priority", r);
                    self.shared.refresh_now();
                }
                Action::AffinityDialog(pid, name) => match process::get_affinity(pid) {
                    Ok(a) => {
                        self.dialog = Some(Dialog::Affinity {
                            pid,
                            name,
                            mask: a.process,
                            system: a.system,
                        })
                    }
                    Err(e) => self.report("Could not read the processor affinity", Err(e)),
                },
                Action::Efficiency { pids, on } => {
                    for (pid, name) in pids {
                        let r = process::set_efficiency(pid, on);
                        self.report(&format!("Could not change efficiency mode for {name}"), r);
                    }
                    self.shared.refresh_now();
                }
                Action::Suspend(pid) => {
                    let r = process::suspend(pid);
                    self.report("Could not suspend the process", r);
                    self.shared.refresh_now();
                }
                Action::Resume(pid) => {
                    let r = process::resume(pid);
                    self.report("Could not resume the process", r);
                    self.shared.refresh_now();
                }
                Action::Dump(pid, name) => {
                    self.toast(format!("Writing a memory dump of {name}\u{2026}"), false);
                    self.job(ctx, move || {
                        process::create_dump(pid, &name)
                            .map(|path| format!("Memory dump written to {path}"))
                            .map_err(|e| format!("Could not write the memory dump of {name}: {e}"))
                    });
                }
                Action::SwitchTo(hwnd) => sys::windows::switch_to(hwnd),
                Action::OpenLocation(path) => {
                    let r = shell::open_file_location(&path);
                    self.report("Could not open the file location", r);
                }
                Action::Properties(path) => {
                    let r = shell::show_properties(&path);
                    self.report("Could not show the properties", r);
                }
                Action::SearchOnline(q) => {
                    let r = shell::search_online(&q);
                    self.report("Could not open the browser", r);
                }
                Action::Copy(text) => ctx.copy_text(text),
                Action::GoToDetails(key) => {
                    self.tab = Tab::Details;
                    self.search.clear();
                    self.details.selected = Some(key);
                    self.details.reveal = true;
                }
                Action::GoToServices(pid) => {
                    self.tab = Tab::Services;
                    self.search.clear();
                    self.services.selected = snap
                        .services
                        .iter()
                        .find(|s| s.pid == pid)
                        .map(|s| s.name.clone());
                    self.services.reveal = true;
                }
                Action::ServiceStart(name) => self.job(ctx, move || {
                    services::start(&name)
                        .map(|_| format!("Started {name}"))
                        .map_err(|e| format!("Could not start {name}: {e}"))
                }),
                Action::ServiceStop(name) => self.job(ctx, move || {
                    services::stop(&name)
                        .map(|_| format!("Stopped {name}"))
                        .map_err(|e| format!("Could not stop {name}: {e}"))
                }),
                Action::ServiceRestart(name) => self.job(ctx, move || {
                    services::restart(&name)
                        .map(|_| format!("Restarted {name}"))
                        .map_err(|e| format!("Could not restart {name}: {e}"))
                }),
                Action::OpenServicesConsole => {
                    let r = shell::run_task("services.msc", false);
                    self.report("Could not open Services", r);
                }
                Action::StartupSet(item, enabled) => {
                    if !item.key.is_empty() {
                        match startup::set_enabled(&item, enabled) {
                            Ok(()) => {}
                            Err(e) if item.source.needs_admin() && !self.elevated => self.toast(
                                format!("{} starts for all users, so changing it needs administrator rights ({e}).", item.name),
                                true,
                            ),
                            Err(e) => self.toast(format!("Could not change {}: {e}", item.name), true),
                        }
                    }
                    self.shared.reload_startup();
                }
                Action::Disconnect(session) => {
                    let r = users::disconnect(session);
                    self.report("Could not disconnect the session", r);
                    self.shared.refresh_lists();
                }
                Action::SignOff(session, user) => {
                    self.dialog = Some(Dialog::ConfirmSignOff { session, user })
                }
                Action::SendMessageDialog(session, user) => {
                    self.dialog = Some(Dialog::SendMessage {
                        session,
                        user,
                        title: String::new(),
                        text: String::new(),
                    })
                }
                Action::RunTaskDialog => {
                    self.dialog = Some(Dialog::RunTask {
                        command: String::new(),
                        admin: false,
                        error: None,
                        focus: true,
                    })
                }
                Action::ShowPerformance(sel) => {
                    self.tab = Tab::Performance;
                    self.perf.sel = sel;
                }
                Action::ClearHistory => self.shared.clear_history(),
                Action::SettingsChanged => self.apply_settings(ctx),
                Action::ReplaceTaskManager(on) => {
                    match shell::set_replace_task_manager(on) {
                        Ok(()) => self.toast(
                            if on {
                                "Ctrl+Shift+Esc now opens Rust Task Manager."
                            } else {
                                "Windows Task Manager has been restored."
                            },
                            false,
                        ),
                        Err(e) => self.toast(
                            format!("Could not change the Task Manager registration: {e}"),
                            true,
                        ),
                    }
                    self.settings_page.invalidate();
                }
                Action::RestartElevated => match shell::restart_elevated() {
                    Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                    Err(e) => self.toast(format!("Could not restart as administrator: {e}"), true),
                },
                Action::RefreshNow => self.shared.refresh_now(),
                Action::ClearFilter => self.search.clear(),
                Action::ShowShortcuts => self.dialog = Some(Dialog::Shortcuts),
                Action::DismissWelcome => {
                    self.settings.welcome_seen = true;
                    self.settings.save();
                }
                Action::SetAutostart(on) => {
                    let r = shell::set_autostart(on);
                    self.report("Could not change \"Start with Windows\"", r);
                    self.settings_page.invalidate();
                }
                Action::Install => {
                    // Setup runs as its own elevated process and starts the installed copy.
                    match std::env::current_exe()
                        .map_err(|e| e.to_string())
                        .and_then(|exe| {
                            shell::execute(&exe.to_string_lossy(), "--install", Some("runas"), 0)
                        }) {
                        Ok(()) => {
                            self.quitting = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        Err(e) => self.toast(format!("Setup was not started: {e}"), true),
                    }
                }
                Action::Uninstall => {
                    let exe = crate::install::installed_exe();
                    match shell::execute(&exe.to_string_lossy(), "--uninstall", Some("runas"), 0) {
                        Ok(()) => {
                            self.quitting = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        Err(e) => self.toast(format!("Uninstall was not started: {e}"), true),
                    }
                }
                Action::Quit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // Chrome
    // -----------------------------------------------------------------------------------------

    fn nav_rail(&mut self, ui: &mut Ui, pal: &Palette, snap: &Snapshot, actions: &mut Vec<Action>) {
        let wide = !self.settings.nav_collapsed;
        let width = ui.available_width();
        ui.spacing_mut().item_spacing.y = 2.0;

        // Collapse toggle
        let (rect, resp) = ui.allocate_exact_size(vec2(width, 36.0), Sense::click());
        if resp.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(6), pal.hover);
        }
        menu_icon(
            ui.painter(),
            Rect::from_min_size(rect.min, vec2(36.0, 36.0)),
            pal.text_dim,
        );
        if resp
            .on_hover_text(if wide {
                "Collapse navigation"
            } else {
                "Expand navigation"
            })
            .clicked()
        {
            self.settings.nav_collapsed = wide;
            self.settings.save();
        }
        ui.add_space(4.0);

        let item = |ui: &mut Ui, tab: Tab, current: &mut Tab| {
            let (rect, resp) = ui.allocate_exact_size(vec2(width, 36.0), Sense::click());
            let selected = *current == tab;
            if selected {
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(6), pal.selected);
                let bar = Rect::from_min_size(pos2(rect.left(), rect.top() + 9.0), vec2(3.0, 18.0));
                ui.painter()
                    .rect_filled(bar, CornerRadius::same(2), pal.accent);
            } else if resp.hovered() {
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(6), pal.hover);
            }
            let color = if selected { pal.text } else { pal.text_dim };
            nav_icon(
                ui.painter(),
                Rect::from_min_size(rect.min, vec2(36.0, 36.0)),
                tab,
                if selected { pal.accent } else { color },
            );
            if wide {
                ui.painter().text(
                    pos2(rect.left() + 44.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    tab.title(),
                    FontId::proportional(13.5),
                    if selected { pal.text } else { color },
                );
            }
            let resp = if wide {
                resp
            } else {
                resp.on_hover_text(tab.title())
            };
            if resp.clicked() {
                *current = tab;
            }
        };
        for tab in Tab::PAGES {
            item(ui, tab, &mut self.tab);
        }

        // Bottom-up: settings, then the vitals strip above it.
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            item(ui, Tab::Settings, &mut self.tab);
            ui.add_space(4.0);

            if self.vitals.0 != snap.seq {
                self.vitals = (snap.seq, performance::vitals(snap));
            }
            for v in self.vitals.1.iter().rev() {
                let color = pal.resource(v.resource);
                if wide {
                    let (rect, resp) = ui.allocate_exact_size(vec2(width, 44.0), Sense::click());
                    if resp.hovered() {
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(6), pal.hover);
                    }
                    let p = ui.painter();
                    p.text(
                        pos2(rect.left() + 10.0, rect.top() + 4.0),
                        Align2::LEFT_TOP,
                        v.label,
                        FontId::proportional(12.0),
                        pal.text_dim,
                    );
                    p.text(
                        pos2(rect.right() - 10.0, rect.top() + 3.0),
                        Align2::RIGHT_TOP,
                        &v.value,
                        FontId::new(12.5, theme::semibold()),
                        pal.text,
                    );
                    let spark = Rect::from_min_max(
                        pos2(rect.left() + 10.0, rect.top() + 21.0),
                        pos2(rect.right() - 10.0, rect.bottom() - 4.0),
                    );
                    paint_sparkline(p, spark, &v.hist, v.max, color, pal);
                    if resp
                        .on_hover_text(format!("{}: {} (open in Performance)", v.label, v.value))
                        .clicked()
                    {
                        actions.push(Action::ShowPerformance(v.sel));
                    }
                } else {
                    let (rect, resp) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
                    paint_sparkline(
                        ui.painter(),
                        rect.shrink2(vec2(6.0, 3.0)),
                        &v.hist,
                        v.max,
                        color,
                        pal,
                    );
                    if resp
                        .on_hover_text(format!("{}: {}", v.label, v.value))
                        .clicked()
                    {
                        actions.push(Action::ShowPerformance(v.sel));
                    }
                }
            }
        });
    }

    fn status_bar(
        &mut self,
        ui: &mut Ui,
        pal: &Palette,
        snap: &Snapshot,
        actions: &mut Vec<Action>,
    ) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            let dim = |t: String| RichText::new(t).color(pal.text_dim).size(12.0);
            ui.label(dim(format!("{} processes", snap.perf.cpu.processes.max(snap.procs.len() as u32))));
            ui.label(dim(format!("CPU {:.0}%", snap.perf.cpu.usage)));
            ui.label(dim(format!("Memory {:.0}%", snap.perf.mem.used_pct())));
            ui.label(dim(format!("Refresh cost {:.1} ms", snap.timings.avg_ms)))
                .on_hover_text("Average time one refresh of all data takes. Details are on the Settings page.");
            if self.settings.update_speed == UpdateSpeed::Paused {
                ui.label(RichText::new("Updates paused").color(pal.serious).size(12.0));
                if ui.small_button("Refresh now").clicked() {
                    actions.push(Action::RefreshNow);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.elevated {
                    ui.label(dim("Administrator".to_string()));
                } else if ui
                    .add(egui::Button::new(RichText::new("Restart as administrator").size(12.0)).frame(false))
                    .on_hover_text("Needed for per-process network use, ending protected processes and changing services.")
                    .clicked()
                {
                    actions.push(Action::RestartElevated);
                }
            });
        });
    }

    fn dialogs(&mut self, ctx: &egui::Context, pal: &Palette, snap: &Snapshot) {
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        let mut close = false;
        let mut after: Option<AfterDialog> = None;
        let logical = snap.perf.cpu.logical;

        let modal = egui::Modal::new(egui::Id::unique("rtm-dialog")).show(ctx, |ui| {
            ui.set_width(430.0);
            match dialog {
                Dialog::RunTask { command, admin, error, focus } => {
                    ui.label(strong("Run new task", 17.0));
                    ui.add_space(4.0);
                    ui.label("Type the name of a program, folder, document or Internet resource to open.");
                    ui.add_space(4.0);
                    let mut run = false;
                    ui.horizontal(|ui| {
                        ui.label("Open:");
                        let edit = ui.add(egui::TextEdit::singleline(command).desired_width(290.0));
                        if *focus {
                            edit.request_focus();
                            *focus = false;
                        }
                        if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            run = true;
                        }
                        if ui.button("Browse\u{2026}").clicked()
                            && let Some(path) = shell::browse_for_program() {
                                *command = if path.contains(' ') { format!("\"{path}\"") } else { path };
                            }
                    });
                    ui.checkbox(admin, "Create this task with administrative privileges");
                    if let Some(e) = error {
                        ui.colored_label(pal.critical, e.as_str());
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!command.trim().is_empty(), egui::Button::new("Run")).clicked() {
                            run = true;
                        }
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                    });
                    if run && !command.trim().is_empty() {
                        match shell::run_task(command, *admin) {
                            Ok(()) => close = true,
                            Err(e) => *error = Some(e),
                        }
                    }
                }
                Dialog::ConfirmEnd { pids, tree, critical } => {
                    let what = if pids.len() == 1 { pids[0].1.clone() } else { format!("{} processes", pids.len()) };
                    if *critical {
                        ui.label(strong(format!("End {what}? It is part of Windows."), 17.0));
                        ui.add_space(4.0);
                        ui.label(
                            "Ending a Windows system process can freeze or restart this PC straight away. \
                             Unsaved work in every open app would be lost.",
                        );
                    } else {
                        ui.label(strong(if *tree { format!("End the process tree of {what}?") } else { format!("End {what}?") }, 17.0));
                        ui.add_space(4.0);
                        ui.label(if *tree {
                            "This process and every process it started will be closed. Unsaved data will be lost."
                        } else {
                            "Unsaved data in this program will be lost."
                        });
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        // The safe choice comes first.
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                        let label = if *critical { "End it anyway" } else if *tree { "End process tree" } else { "End process" };
                        if ui.button(label).clicked() {
                            let (pids, tree) = (pids.clone(), *tree);
                            let snap = snap.clone();
                            after = Some(Box::new(move |app: &mut App| app.end_processes(&snap, &pids, tree)));
                            close = true;
                        }
                    });
                }
                Dialog::Shortcuts => {
                    ui.label(strong("Keyboard shortcuts", 17.0));
                    ui.add_space(6.0);
                    egui::Grid::new("shortcuts").num_columns(2).spacing([28.0, 6.0]).show(ui, |ui| {
                        for (keys, what) in [
                            ("Ctrl+1 \u{2026} Ctrl+7", "Open a page (Processes \u{2026} Services)"),
                            ("Ctrl+F", "Filter the list"),
                            ("Esc", "Clear the filter"),
                            ("Delete", "End the selected task"),
                            ("Ctrl+N", "Run new task"),
                            ("F5", "Refresh now"),
                            ("F1", "Show this list"),
                            ("Ctrl+Q", "Quit completely (also leaves the tray)"),
                            ("Right-click a row", "Everything you can do with it"),
                            ("Hover a name", "What the program is and where it lives"),
                        ] {
                            ui.label(strong(keys, 13.0));
                            ui.label(what);
                            ui.end_row();
                        }
                    });
                    ui.add_space(8.0);
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                }
                Dialog::Affinity { pid, name, mask, system } => {
                    ui.label(strong("Processor affinity", 17.0));
                    ui.label(format!("Which processors may {name} ({pid}) run on?"));
                    ui.add_space(4.0);
                    let all = *mask & *system == *system;
                    let mut all_box = all;
                    if ui.checkbox(&mut all_box, "All processors").changed() {
                        *mask = if all_box { *system } else { *system & system.wrapping_neg() };
                    }
                    egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                        egui::Grid::new("affinity").num_columns(4).spacing([18.0, 4.0]).show(ui, |ui| {
                            let mut shown = 0;
                            for cpu in 0..logical.min(64) {
                                let bit = 1u64 << cpu;
                                if *system & bit == 0 {
                                    continue;
                                }
                                let mut on = *mask & bit != 0;
                                if ui.checkbox(&mut on, format!("CPU {cpu}")).changed() {
                                    if on {
                                        *mask |= bit;
                                    } else {
                                        *mask &= !bit;
                                    }
                                }
                                shown += 1;
                                if shown % 4 == 0 {
                                    ui.end_row();
                                }
                            }
                        });
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.add_enabled(*mask != 0, egui::Button::new("OK")).clicked() {
                            let (pid, mask) = (*pid, *mask);
                            after = Some(Box::new(move |app: &mut App| {
                                let r = process::set_affinity(pid, mask);
                                app.report("Could not set the processor affinity", r);
                            }));
                            close = true;
                        }
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                    });
                }
                Dialog::SendMessage { session, user, title, text } => {
                    ui.label(strong(format!("Send a message to {user}"), 17.0));
                    ui.add_space(4.0);
                    ui.label("Message title");
                    ui.add(egui::TextEdit::singleline(title).desired_width(f32::INFINITY));
                    ui.label("Message");
                    ui.add(egui::TextEdit::multiline(text).desired_rows(4).desired_width(f32::INFINITY));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!text.trim().is_empty(), egui::Button::new("Send")).clicked() {
                            let (session, title, text) = (*session, title.clone(), text.clone());
                            after = Some(Box::new(move |app: &mut App| {
                                let r = users::send_message(session, if title.is_empty() { "Message" } else { &title }, &text);
                                app.report("Could not send the message", r);
                            }));
                            close = true;
                        }
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                    });
                }
                Dialog::ConfirmSignOff { session, user } => {
                    ui.label(strong(format!("Sign off {user}?"), 17.0));
                    ui.add_space(4.0);
                    ui.label("All of this user's programs will be closed. Unsaved data will be lost.");
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Sign off").clicked() {
                            let session = *session;
                            after = Some(Box::new(move |app: &mut App| {
                                let r = users::sign_off(session);
                                app.report("Could not sign off the user", r);
                                app.shared.refresh_lists();
                            }));
                            close = true;
                        }
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                    });
                }
            }
        });
        if modal.should_close() {
            close = true;
        }
        if close {
            self.dialog = None;
        }
        if let Some(f) = after {
            f(self);
        }
    }

    fn show_toasts(&mut self, ctx: &egui::Context, pal: &Palette) {
        let now = Instant::now();
        self.toasts.retain(|t| t.until > now);
        if self.toasts.is_empty() {
            return;
        }
        let mut dismiss = None;
        egui::Area::new(egui::Id::unique("toasts"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-16.0, -40.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                for (i, t) in self.toasts.iter().enumerate() {
                    let frame = egui::Frame::new()
                        .fill(pal.surface_alt)
                        .stroke(Stroke::new(
                            1.0,
                            if t.error { pal.critical } else { pal.border },
                        ))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(12, 8));
                    let resp = frame
                        .show(ui, |ui| {
                            ui.set_max_width(420.0);
                            ui.horizontal_wrapped(|ui| {
                                if t.error {
                                    ui.label(strong("Error", 13.0).color(pal.critical));
                                }
                                ui.label(&t.text);
                            });
                        })
                        .response;
                    if resp
                        .interact(Sense::click())
                        .on_hover_text("Click to dismiss")
                        .clicked()
                    {
                        dismiss = Some(i);
                    }
                    ui.add_space(6.0);
                }
            });
        if let Some(i) = dismiss {
            self.toasts.remove(i);
        }
        if let Some(next) = self.toasts.iter().map(|t| t.until).min() {
            ctx.request_repaint_after(
                next.saturating_duration_since(now) + Duration::from_millis(30),
            );
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let pal = Palette::of(&ctx);

        // Frame rate read-out for the Settings page: the UI should only draw when data or input arrives.
        self.frames += 1;
        let since = self.frames_at.0.elapsed().as_secs_f32();
        if since >= 5.0 {
            self.frames_at = (
                Instant::now(),
                self.frames,
                (self.frames - self.frames_at.1) as f32 / since,
            );
        }
        crate::ui::settings_page::FRAMES_PER_SEC.store(
            (self.frames_at.2 * 10.0) as u32,
            std::sync::atomic::Ordering::Relaxed,
        );

        // Tell the sampler we are visible and which page is showing, then take the latest data.
        self.shared.ui_frame(self.tab);
        let snap = self.shared.snapshot();
        widgets::SAMPLE_INTERVAL_MS.store(
            self.settings.update_speed.interval_ms(),
            std::sync::atomic::Ordering::Relaxed,
        );
        self.icons.poll(&ctx);
        while let Ok(result) = self.jobs_rx.try_recv() {
            match result {
                Ok(msg) => self.toast(msg, false),
                Err(msg) => self.toast(msg, true),
            }
            self.shared.refresh_lists();
        }

        let mut actions: Vec<Action> = Vec::new();

        if self.start_hidden {
            if self.frames >= 2 {
                self.start_hidden = false;
                tray::park_hidden();
            } else {
                ctx.request_repaint();
            }
        }

        // Closing the window keeps the program running behind its tray icon.
        if ctx.input(|i| i.viewport().close_requested())
            && !self.quitting
            && self.settings.close_to_tray
            && tray::is_active()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            tray::hide_main_window();
            if !self.settings.tray_hint_shown {
                self.settings.tray_hint_shown = true;
                self.settings.save();
                tray::balloon(
                    "Still running here",
                    "Rust Task Manager keeps its meter in the taskbar corner. Click it to reopen, right-click to exit.",
                );
            }
        }
        while let Ok(cmd) = self.tray_rx.try_recv() {
            match cmd {
                TrayCommand::Open(Some(tab)) => self.tab = tab,
                TrayCommand::Open(None) => {}
                TrayCommand::RunTask => actions.push(Action::RunTaskDialog),
            }
        }
        // Chinese, Japanese or Korean text on screen for the first time: load a font for it.
        if self.cjk_checked != snap.seq
            && self.cjk_loaded != (theme::SCRIPT_HAN_KANA | theme::SCRIPT_HANGUL)
        {
            self.cjk_checked = snap.seq;
            let needed = theme::scripts_needed(&snap);
            if needed & !self.cjk_loaded != 0 {
                self.cjk_loaded |= needed;
                theme::install_fonts(&ctx, self.cjk_loaded);
            }
        }

        let typing = ctx.egui_wants_keyboard_input();
        let (page_key, ctrl_n, ctrl_q, f1) = ctx.input(|i| {
            let page = [
                Key::Num1,
                Key::Num2,
                Key::Num3,
                Key::Num4,
                Key::Num5,
                Key::Num6,
                Key::Num7,
            ]
            .iter()
            .position(|k| i.modifiers.command && i.key_pressed(*k));
            (
                page,
                i.modifiers.command && i.key_pressed(Key::N),
                i.modifiers.command && i.key_pressed(Key::Q),
                i.key_pressed(Key::F1),
            )
        });
        if self.dialog.is_none() {
            if let Some(i) = page_key {
                self.tab = Tab::PAGES[i];
            }
            if ctrl_n {
                actions.push(Action::RunTaskDialog);
            }
            if f1 {
                actions.push(Action::ShowShortcuts);
            }
        }
        if ctrl_q {
            actions.push(Action::Quit);
        }
        let (ctrl_f, f5, del, esc) = ctx.input(|i| {
            (
                i.modifiers.command && i.key_pressed(Key::F),
                i.key_pressed(Key::F5),
                i.key_pressed(Key::Delete),
                i.key_pressed(Key::Escape),
            )
        });
        if ctrl_f {
            self.focus_search = true;
        }
        if f5 {
            actions.push(Action::RefreshNow);
        }
        if esc && self.dialog.is_none() && !self.search.is_empty() {
            self.search.clear();
        }

        // Navigation rail ---------------------------------------------------------------------
        let rail = if self.settings.nav_collapsed {
            RAIL_NARROW
        } else {
            RAIL_WIDE
        };
        egui::Panel::left("nav")
            .resizable(false)
            .exact_size(rail)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(pal.window)
                    .inner_margin(egui::Margin::same(8)),
            )
            .show(ui, |ui| self.nav_rail(ui, &pal, &snap, &mut actions));

        egui::Panel::bottom("status")
            .resizable(false)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(pal.window)
                    .inner_margin(egui::Margin {
                        left: 12,
                        right: 12,
                        top: 4,
                        bottom: 5,
                    }),
            )
            .show(ui, |ui| self.status_bar(ui, &pal, &snap, &mut actions));

        // Header: page title, filter box, page commands ----------------------------------------
        let search_lower = self.search.trim().to_lowercase();
        let filterable = matches!(
            self.tab,
            Tab::Processes | Tab::AppHistory | Tab::Startup | Tab::Details | Tab::Services
        );
        egui::Panel::top("header")
            .resizable(false)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(pal.surface)
                    .inner_margin(egui::Margin {
                        left: 16,
                        right: 12,
                        top: 10,
                        bottom: 8,
                    }),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(strong(self.tab.title(), 20.0).color(pal.text));
                    ui.add_space(14.0);
                    if filterable {
                        let edit = ui.add(
                            egui::TextEdit::singleline(&mut self.search)
                                .hint_text("Filter by name, publisher or PID")
                                .desired_width(250.0),
                        );
                        if self.focus_search {
                            edit.request_focus();
                        }
                    }
                    self.focus_search = false;
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut env = Env {
                            snap: &snap,
                            pal,
                            icons: &mut self.icons,
                            settings: &mut self.settings,
                            actions: &mut actions,
                            search: &search_lower,
                            elevated: self.elevated,
                        };
                        match self.tab {
                            Tab::Processes => self.procs.toolbar(ui, &mut env),
                            Tab::Performance => {
                                if ui.button("Run new task").clicked() {
                                    env.actions.push(Action::RunTaskDialog);
                                }
                            }
                            Tab::AppHistory => self.history.toolbar(ui, &mut env),
                            Tab::Startup => self.startup.toolbar(ui, &mut env),
                            Tab::Users => self.users.toolbar(ui, &mut env),
                            Tab::Details => self.details.toolbar(ui, &mut env),
                            Tab::Services => self.services.toolbar(ui, &mut env),
                            Tab::Settings => {}
                        }
                    });
                });
            });

        // Page ---------------------------------------------------------------------------------
        let margin = if self.tab == Tab::Performance {
            egui::Margin::ZERO
        } else {
            egui::Margin {
                left: 10,
                right: 6,
                top: 0,
                bottom: 4,
            }
        };
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(pal.surface).inner_margin(margin))
            .show(ui, |ui| {
                let mut env = Env {
                    snap: &snap,
                    pal,
                    icons: &mut self.icons,
                    settings: &mut self.settings,
                    actions: &mut actions,
                    search: if filterable { &search_lower } else { "" },
                    elevated: self.elevated,
                };
                if snap.seq == 0 {
                    ui.add_space(30.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("Reading system information\u{2026}").color(pal.text_dim),
                        )
                    });
                    return;
                }
                if !env.settings.welcome_seen && self.tab == Tab::Processes {
                    self.settings_page.refresh();
                    welcome_card(ui, &pal, &self.settings_page, self.elevated, env.actions);
                }
                match self.tab {
                    Tab::Processes => {
                        if del && !typing && self.dialog.is_none() {
                            self.procs.end_selected(&mut env);
                        }
                        self.procs.show(ui, &mut env)
                    }
                    Tab::Performance => self.perf.show(ui, &mut env),
                    Tab::AppHistory => self.history.show(ui, &mut env),
                    Tab::Startup => self.startup.show(ui, &mut env),
                    Tab::Users => self.users.show(ui, &mut env),
                    Tab::Details => {
                        if del && !typing && self.dialog.is_none() {
                            self.details.end_selected(&mut env);
                        }
                        self.details.show(ui, &mut env)
                    }
                    Tab::Services => self.services.show(ui, &mut env),
                    Tab::Settings => {
                        ui.add_space(0.0);
                        egui::Frame::new()
                            .inner_margin(egui::Margin {
                                left: 8,
                                right: 8,
                                top: 0,
                                bottom: 0,
                            })
                            .show(ui, |ui| {
                                self.settings_page.show(ui, &mut env);
                            });
                    }
                }
            });

        {
            let mut env = Env {
                snap: &snap,
                pal,
                icons: &mut self.icons,
                settings: &mut self.settings,
                actions: &mut actions,
                search: "",
                elevated: self.elevated,
            };
            self.details.columns_window(&ctx, &mut env);
        }
        self.dialogs(&ctx, &pal, &snap);
        self.show_toasts(&ctx, &pal);
        self.perform(&ctx, &snap, actions);
    }

    fn on_exit(&mut self) {
        tray::shutdown();
        self.settings.save();
        self.shared.quit();
        if let Some(h) = self.sampler_thread.take() {
            let _ = h.join();
        }
    }
}

/// First-run card: the three things worth knowing, each with its one action.
fn welcome_card(
    ui: &mut Ui,
    pal: &Palette,
    state: &settings_page::State,
    elevated: bool,
    actions: &mut Vec<Action>,
) {
    let width = ui.available_width() - 16.0;
    egui::Frame::new()
        .fill(pal.surface_alt)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(16, 12))
        .outer_margin(egui::Margin { left: 6, right: 10, top: 2, bottom: 8 })
        .show(ui, |ui| {
            // Never wider than the page: long sentences wrap instead of pushing the table aside.
            ui.set_width((width - 32.0).max(200.0));
            ui.horizontal(|ui| {
                ui.label(strong("Welcome to Rust Task Manager", 16.0).color(pal.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Got it").clicked() {
                        actions.push(Action::DismissWelcome);
                    }
                });
            });
            ui.add_space(2.0);
            let dim = |t: &str| egui::Label::new(RichText::new(t).color(pal.text_dim)).wrap();
            let row = |ui: &mut Ui, title: &str, body: &mut dyn FnMut(&mut Ui)| {
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(egui::vec2(132.0, 18.0), egui::Layout::left_to_right(egui::Align::Min), |ui| {
                        ui.set_min_width(132.0);
                        ui.label(strong(title, 13.5).color(pal.text));
                    });
                    ui.vertical(|ui| {
                        ui.set_max_width(ui.available_width());
                        body(ui);
                    });
                });
                ui.add_space(2.0);
            };

            row(ui, "Meter by the clock", &mut |ui| {
                ui.add(dim(
                    "CPU, memory, GPU and disk are shown as a small icon at the end of the taskbar. If it is \
                     tucked away, open the ^ overflow there and drag the icon onto the taskbar.",
                ));
            });
            row(ui, "Always ready", &mut |ui| {
                let mut on = state.autostart;
                if ui.checkbox(&mut on, "Start with Windows").changed() {
                    actions.push(Action::SetAutostart(on));
                }
                ui.add(dim("Closing the window keeps it running by the clock, so it reopens instantly."));
            });
            row(ui, "Ctrl+Shift+Esc", &mut |ui| {
                if state.replacing {
                    ui.add(dim("Already opens Rust Task Manager."));
                } else if !state.installed {
                    if ui.button("Install and use as my Task Manager").clicked() {
                        actions.push(Action::Install);
                    }
                    ui.add(dim("Optional. Windows asks for permission first, and uninstalling restores everything."));
                } else if elevated {
                    if ui.button("Use Rust Task Manager").clicked() {
                        actions.push(Action::ReplaceTaskManager(true));
                    }
                } else {
                    ui.add(dim("Can be switched on in Settings."));
                }
            });
            ui.add(dim("Press F1 at any time for keyboard shortcuts. These tips can be shown again from Settings."));
        });
}
