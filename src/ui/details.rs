//! Details page: one row per process, selectable columns, every per-process action.

use super::theme::Resource;
use super::widgets::{cell_text, fmt_bytes, fmt_cpu_time, fmt_time, heat_cell, right_text};
use super::{Action, Env, header_cell, matches, toggle_sort};
use crate::i18n::tr;
use crate::model::{Priority, Proc, ProcKey, ProcStatus};
use eframe::egui::{self, Sense, Ui};
use egui_extras::{Column, TableBuilder};

const ROW_H: f32 = 24.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Col {
    Name,
    Pid,
    Status,
    User,
    Cpu,
    CpuTime,
    Memory,
    WorkingSet,
    PeakWorkingSet,
    Commit,
    Threads,
    Handles,
    Priority,
    Arch,
    Session,
    ParentPid,
    Elevated,
    Gpu,
    GpuMemory,
    IoRead,
    IoWrite,
    PageFaults,
    Started,
    Description,
    Company,
    ImagePath,
    CommandLine,
}

impl Col {
    pub const ALL: [Col; 27] = [
        Col::Name,
        Col::Pid,
        Col::Status,
        Col::User,
        Col::Cpu,
        Col::CpuTime,
        Col::Memory,
        Col::WorkingSet,
        Col::PeakWorkingSet,
        Col::Commit,
        Col::Threads,
        Col::Handles,
        Col::Priority,
        Col::Arch,
        Col::Session,
        Col::ParentPid,
        Col::Elevated,
        Col::Gpu,
        Col::GpuMemory,
        Col::IoRead,
        Col::IoWrite,
        Col::PageFaults,
        Col::Started,
        Col::Description,
        Col::Company,
        Col::ImagePath,
        Col::CommandLine,
    ];
    const DEFAULT: [Col; 8] = [
        Col::Name,
        Col::Pid,
        Col::Status,
        Col::User,
        Col::Cpu,
        Col::Memory,
        Col::Arch,
        Col::Description,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Col::Name => "Name",
            Col::Pid => "PID",
            Col::Status => "Status",
            Col::User => "User name",
            Col::Cpu => "CPU",
            Col::CpuTime => "CPU time",
            Col::Memory => "Memory (private working set)",
            Col::WorkingSet => "Working set",
            Col::PeakWorkingSet => "Peak working set",
            Col::Commit => "Commit size",
            Col::Threads => "Threads",
            Col::Handles => "Handles",
            Col::Priority => "Base priority",
            Col::Arch => "Architecture",
            Col::Session => "Session ID",
            Col::ParentPid => "Parent PID",
            Col::Elevated => "Elevated",
            Col::Gpu => "GPU",
            Col::GpuMemory => "Dedicated GPU memory",
            Col::IoRead => "I/O read bytes",
            Col::IoWrite => "I/O write bytes",
            Col::PageFaults => "Page faults",
            Col::Started => "Start time",
            Col::Description => "Description",
            Col::Company => "Publisher",
            Col::ImagePath => "Image path name",
            Col::CommandLine => "Command line",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Col::Memory => "Memory",
            Col::GpuMemory => "GPU memory",
            Col::Priority => "Priority",
            Col::Arch => "Arch.",
            other => other.title(),
        }
    }

    fn numeric(self) -> bool {
        matches!(
            self,
            Col::Pid
                | Col::Cpu
                | Col::CpuTime
                | Col::Memory
                | Col::WorkingSet
                | Col::PeakWorkingSet
                | Col::Commit
                | Col::Threads
                | Col::Handles
                | Col::Session
                | Col::ParentPid
                | Col::Gpu
                | Col::GpuMemory
                | Col::IoRead
                | Col::IoWrite
                | Col::PageFaults
        )
    }

    fn width(self) -> f32 {
        match self {
            Col::Name => 190.0,
            Col::Description | Col::Company => 230.0,
            Col::ImagePath | Col::CommandLine => 340.0,
            Col::User => 104.0,
            Col::Status => 100.0,
            Col::Started => 150.0,
            Col::Pid | Col::Cpu | Col::Gpu | Col::Arch | Col::Session => 62.0,
            Col::Threads | Col::Handles => 72.0,
            _ => 104.0,
        }
    }

    fn from_title(t: &str) -> Option<Col> {
        Col::ALL.iter().copied().find(|c| c.title() == t)
    }
}

pub struct State {
    sort: (Col, bool),
    pub selected: Option<ProcKey>,
    /// Scroll to the selection once (after "Go to details").
    pub reveal: bool,
    columns: Vec<Col>,
    order: Vec<usize>,
    built_seq: u64,
    dirty: bool,
    last_search: String,
    pub choosing_columns: bool,
}

impl State {
    pub fn new(saved_columns: &[String]) -> Self {
        let mut columns: Vec<Col> = saved_columns
            .iter()
            .filter_map(|t| Col::from_title(t))
            .collect();
        if columns.is_empty() {
            columns = Col::DEFAULT.to_vec();
        }
        Self {
            sort: (Col::Name, false),
            selected: None,
            reveal: false,
            columns,
            order: Vec::new(),
            built_seq: 0,
            dirty: true,
            last_search: String::new(),
            choosing_columns: false,
        }
    }

    fn rebuild(&mut self, env: &Env) {
        let procs = &env.snap.procs;
        let needle = env.search;
        let mut order: Vec<usize> = (0..procs.len())
            .filter(|&i| {
                let p = &procs[i];
                needle.is_empty()
                    || matches(&p.name, needle)
                    || matches(&p.description, needle)
                    || matches(&p.user, needle)
                    || p.pid.to_string().contains(needle)
            })
            .collect();
        let (col, desc) = self.sort;
        order.sort_by(|&a, &b| {
            use std::cmp::Ordering::Equal;
            let (x, y) = (&procs[a], &procs[b]);
            let ci = super::ci_cmp;
            let ord = match col {
                Col::Name => ci(&x.name, &y.name),
                Col::Pid => x.pid.cmp(&y.pid),
                Col::Status => (x.status as u8).cmp(&(y.status as u8)),
                Col::User => ci(&x.user, &y.user),
                Col::Cpu => x.cpu.partial_cmp(&y.cpu).unwrap_or(Equal),
                Col::CpuTime => x.cpu_time_ms.cmp(&y.cpu_time_ms),
                Col::Memory => x.mem.cmp(&y.mem),
                Col::WorkingSet => x.working_set.cmp(&y.working_set),
                Col::PeakWorkingSet => x.peak_working_set.cmp(&y.peak_working_set),
                Col::Commit => x.commit.cmp(&y.commit),
                Col::Threads => x.threads.cmp(&y.threads),
                Col::Handles => x.handles.cmp(&y.handles),
                Col::Priority => x.priority.cmp(&y.priority),
                Col::Arch => x.arch.label().cmp(y.arch.label()),
                Col::Session => x.session.cmp(&y.session),
                Col::ParentPid => x.ppid.cmp(&y.ppid),
                Col::Elevated => x.elevated.cmp(&y.elevated),
                Col::Gpu => x.gpu.partial_cmp(&y.gpu).unwrap_or(Equal),
                Col::GpuMemory => x.gpu_mem.cmp(&y.gpu_mem),
                Col::IoRead => x.io_read_total.cmp(&y.io_read_total),
                Col::IoWrite => x.io_write_total.cmp(&y.io_write_total),
                Col::PageFaults => x.page_faults.cmp(&y.page_faults),
                Col::Started => x.start_unix.cmp(&y.start_unix),
                Col::Description => ci(&x.description, &y.description),
                Col::Company => ci(&x.company, &y.company),
                Col::ImagePath => ci(&x.exe, &y.exe),
                Col::CommandLine => ci(&x.cmdline, &y.cmdline),
            };
            let ord = if desc { ord.reverse() } else { ord };
            ord.then_with(|| x.pid.cmp(&y.pid))
        });
        self.order = order;
        self.built_seq = env.snap.seq;
        self.dirty = false;
    }

    fn selected_proc<'a>(&self, env: &'a Env) -> Option<&'a Proc> {
        let key = self.selected?;
        env.snap.procs.iter().find(|p| p.key() == key)
    }

    pub fn toolbar(&mut self, ui: &mut Ui, env: &mut Env) {
        let sel = self.selected_proc(env).map(|p| (p.pid, p.name.to_string()));
        if ui
            .button(tr("Columns"))
            .on_hover_text(tr("Choose which columns are shown"))
            .clicked()
        {
            self.choosing_columns = true;
        }
        if ui
            .add_enabled(sel.is_some(), egui::Button::new(tr("End task")))
            .clicked()
            && let Some(s) = sel
        {
            env.actions.push(Action::EndProcesses {
                pids: vec![s],
                tree: false,
                confirm: env.settings.confirm_end_process,
            });
        }
        if ui.button(tr("Run new task")).clicked() {
            env.actions.push(Action::RunTaskDialog);
        }
    }

    pub fn end_selected(&self, env: &mut Env) {
        if let Some(p) = self.selected_proc(env) {
            let confirm = env.settings.confirm_end_process;
            env.actions.push(Action::EndProcesses {
                pids: vec![(p.pid, p.name.to_string())],
                tree: false,
                confirm,
            });
        }
    }

    /// The "Select columns" window.
    pub fn columns_window(&mut self, ctx: &egui::Context, env: &mut Env) {
        if !self.choosing_columns {
            return;
        }
        let mut open = true;
        let mut changed = false;
        egui::Window::new(tr("Select columns"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(tr("Columns shown on the Details page:"));
                egui::ScrollArea::vertical()
                    .max_height(380.0)
                    .show(ui, |ui| {
                        ui.set_min_width(280.0);
                        for col in Col::ALL {
                            let mut on = self.columns.contains(&col);
                            let enabled = col != Col::Name;
                            if ui
                                .add_enabled(enabled, egui::Checkbox::new(&mut on, tr(col.title())))
                                .changed()
                            {
                                if on {
                                    // Keep the canonical order.
                                    self.columns.push(col);
                                    self.columns
                                        .sort_by_key(|c| Col::ALL.iter().position(|x| x == c));
                                } else {
                                    self.columns.retain(|c| *c != col);
                                }
                                changed = true;
                            }
                        }
                    });
                ui.add_space(4.0);
                if ui.button(tr("Reset to defaults")).clicked() {
                    self.columns = Col::DEFAULT.to_vec();
                    changed = true;
                }
            });
        if changed {
            if !self.columns.contains(&self.sort.0) {
                self.sort = (Col::Name, false);
                self.dirty = true;
            }
            env.settings.details_columns =
                self.columns.iter().map(|c| c.title().to_string()).collect();
            env.settings.save();
        }
        if !open {
            self.choosing_columns = false;
        }
    }

    pub fn show(&mut self, ui: &mut Ui, env: &mut Env) {
        if self.dirty || self.built_seq != env.snap.seq || self.last_search != env.search {
            self.last_search = env.search.to_string();
            self.rebuild(env);
        }
        if self.order.is_empty() && !env.search.is_empty() {
            super::nothing_matches(ui, env);
            return;
        }
        let pal = env.pal;
        let snap = env.snap;
        let total_mem = snap.perf.mem.total.max(1) as f32;
        let columns = self.columns.clone();
        let order = &self.order;
        let selected = self.selected;
        let sort = self.sort;
        let mut sort_click: Option<Col> = None;
        let mut clicked: Option<ProcKey> = None;

        // Many columns can be switched on, so this table also scrolls sideways.
        let scroll = egui::ScrollArea::horizontal()
            .id_salt("details-x")
            .auto_shrink([false, false]);
        scroll.show(ui, |ui| {
            let mut table = TableBuilder::new(ui)
                .id_salt(("details", columns.len()))
                .striped(true)
                .resizable(true)
                .sense(Sense::click())
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .min_scrolled_height(0.0);
            for c in &columns {
                table = table.column(Column::initial(c.width()).at_least(44.0).clip(true));
            }
            if self.reveal {
                if let Some(key) = selected
                    && let Some(pos) = order.iter().position(|&i| snap.procs[i].key() == key)
                {
                    table = table.scroll_to_row(pos, Some(egui::Align::Center));
                }
                self.reveal = false;
            }

            table
                .header(28.0, |mut h| {
                    for c in &columns {
                        h.col(|ui| {
                            let s = if sort.0 == *c { Some(sort.1) } else { None };
                            if header_cell(ui, &pal, tr(c.short()), None, c.numeric(), s) {
                                sort_click = Some(*c);
                            }
                        });
                    }
                })
                .body(|body| {
                    body.rows(ROW_H, order.len(), |mut row| {
                        let p = &snap.procs[order[row.index()]];
                        row.set_selected(selected == Some(p.key()));
                        for c in &columns {
                            row.col(|ui| match c {
                                Col::Name => {
                                    ui.add_space(4.0);
                                    env.icons.show(ui, &p.exe, &pal);
                                    super::widgets::cell_label(ui, &p.name, pal.text)
                                        .on_hover_ui(|ui| super::processes::proc_card(ui, p, &pal));
                                }
                                Col::Pid => right_text(ui, &p.pid.to_string(), pal.text),
                                Col::Status => {
                                    let (text, color) = match p.status {
                                        ProcStatus::Running if p.efficiency => {
                                            (tr("Efficiency mode"), pal.text_dim)
                                        }
                                        ProcStatus::Running => (tr("Running"), pal.text),
                                        ProcStatus::Suspended => (tr("Suspended"), pal.text_dim),
                                        ProcStatus::NotResponding => {
                                            (tr("Not responding"), pal.critical)
                                        }
                                    };
                                    cell_text(ui, text, color);
                                }
                                Col::User => cell_text(ui, &p.user, pal.text),
                                Col::Cpu => heat_cell(
                                    ui,
                                    &format!("{:.1}", p.cpu),
                                    p.cpu / 40.0,
                                    Resource::Cpu,
                                    &pal,
                                ),
                                Col::CpuTime => {
                                    right_text(ui, &fmt_cpu_time(p.cpu_time_ms), pal.text)
                                }
                                Col::Memory => heat_cell(
                                    ui,
                                    &format!("{} K", group_thousands(p.mem / 1024)),
                                    p.mem as f32 / (total_mem * 0.12),
                                    Resource::Memory,
                                    &pal,
                                ),
                                Col::WorkingSet => right_text(
                                    ui,
                                    &format!("{} K", group_thousands(p.working_set / 1024)),
                                    pal.text,
                                ),
                                Col::PeakWorkingSet => right_text(
                                    ui,
                                    &format!("{} K", group_thousands(p.peak_working_set / 1024)),
                                    pal.text,
                                ),
                                Col::Commit => right_text(
                                    ui,
                                    &format!("{} K", group_thousands(p.commit / 1024)),
                                    pal.text,
                                ),
                                Col::Threads => right_text(ui, &p.threads.to_string(), pal.text),
                                Col::Handles => right_text(ui, &p.handles.to_string(), pal.text),
                                Col::Priority => cell_text(ui, tr(p.priority.label()), pal.text),
                                Col::Arch => cell_text(ui, p.arch.label(), pal.text),
                                Col::Session => right_text(ui, &p.session.to_string(), pal.text),
                                Col::ParentPid => right_text(ui, &p.ppid.to_string(), pal.text),
                                Col::Elevated => cell_text(
                                    ui,
                                    match p.elevated {
                                        Some(true) => tr("Yes"),
                                        Some(false) => "No",
                                        None => "",
                                    },
                                    pal.text,
                                ),
                                Col::Gpu => heat_cell(
                                    ui,
                                    &format!("{:.1}", p.gpu),
                                    p.gpu / 40.0,
                                    Resource::Gpu,
                                    &pal,
                                ),
                                Col::GpuMemory => right_text(
                                    ui,
                                    &format!("{} K", group_thousands(p.gpu_mem / 1024)),
                                    pal.text,
                                ),
                                Col::IoRead => {
                                    right_text(ui, &fmt_bytes(p.io_read_total), pal.text)
                                }
                                Col::IoWrite => {
                                    right_text(ui, &fmt_bytes(p.io_write_total), pal.text)
                                }
                                Col::PageFaults => {
                                    right_text(ui, &group_thousands(p.page_faults as u64), pal.text)
                                }
                                Col::Started => cell_text(ui, &fmt_time(p.start_unix), pal.text),
                                Col::Description => cell_text(ui, &p.description, pal.text),
                                Col::Company => cell_text(ui, &p.company, pal.text),
                                Col::ImagePath => cell_text(ui, &p.exe, pal.text),
                                Col::CommandLine => cell_text(ui, &p.cmdline, pal.text),
                            });
                        }
                        let resp = row.response();
                        if resp.clicked() || resp.secondary_clicked() {
                            clicked = Some(p.key());
                        }
                        resp.context_menu(|ui| {
                            context_menu(ui, p, env.actions, env.settings.confirm_end_process)
                        });
                    });
                });
        });

        if let Some(col) = sort_click {
            toggle_sort(&mut self.sort, col, col.numeric() && col != Col::Pid);
            self.dirty = true;
        }
        if let Some(k) = clicked {
            self.selected = Some(k);
        }
    }
}

/// `1234567` -> `1,234,567`
pub fn group_thousands(v: u64) -> String {
    let s = v.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn context_menu(ui: &mut Ui, p: &Proc, actions: &mut Vec<Action>, confirm: bool) {
    let me = vec![(p.pid, p.name.to_string())];
    let system = p.pid <= 4;
    if ui
        .add_enabled(!system, egui::Button::new(tr("End task")))
        .clicked()
    {
        actions.push(Action::EndProcesses {
            pids: me.clone(),
            tree: false,
            confirm,
        });
        ui.close();
    }
    if ui
        .add_enabled(!system, egui::Button::new(tr("End process tree")))
        .clicked()
    {
        actions.push(Action::EndProcesses {
            pids: me.clone(),
            tree: true,
            confirm: true,
        });
        ui.close();
    }
    ui.separator();
    if ui
        .add_enabled(
            !system,
            egui::Button::new(if p.efficiency {
                tr("Leave efficiency mode")
            } else {
                tr("Efficiency mode")
            }),
        )
        .clicked()
    {
        actions.push(Action::Efficiency {
            pids: me.clone(),
            on: !p.efficiency,
        });
        ui.close();
    }
    ui.add_enabled_ui(!system, |ui| {
        ui.menu_button(tr("Set priority"), |ui| {
            for pr in Priority::ALL {
                if ui.radio(p.priority == pr, tr(pr.label())).clicked() {
                    actions.push(Action::SetPriority(p.pid, pr));
                    ui.close();
                }
            }
        });
    });
    if ui
        .add_enabled(!system, egui::Button::new(tr("Set affinity\u{2026}")))
        .clicked()
    {
        actions.push(Action::AffinityDialog(p.pid, p.name.to_string()));
        ui.close();
    }
    if p.status == ProcStatus::Suspended {
        if ui.button(tr("Resume")).clicked() {
            actions.push(Action::Resume(p.pid));
            ui.close();
        }
    } else if ui
        .add_enabled(!system, egui::Button::new(tr("Suspend")))
        .clicked()
    {
        actions.push(Action::Suspend(p.pid));
        ui.close();
    }
    ui.separator();
    if ui
        .add_enabled(!system, egui::Button::new(tr("Create memory dump file")))
        .clicked()
    {
        actions.push(Action::Dump(p.pid, p.name.to_string()));
        ui.close();
    }
    ui.separator();
    if ui
        .add_enabled(
            !p.exe.is_empty(),
            egui::Button::new(tr("Open file location")),
        )
        .clicked()
    {
        actions.push(Action::OpenLocation(p.exe.to_string()));
        ui.close();
    }
    if ui.button(tr("Search online")).clicked() {
        actions.push(Action::SearchOnline(format!(
            "{} {}",
            p.name, p.description
        )));
        ui.close();
    }
    if ui
        .add_enabled(!p.exe.is_empty(), egui::Button::new(tr("Properties")))
        .clicked()
    {
        actions.push(Action::Properties(p.exe.to_string()));
        ui.close();
    }
    if ui
        .add_enabled(
            !p.services.is_empty(),
            egui::Button::new(tr("Go to service(s)")),
        )
        .clicked()
    {
        actions.push(Action::GoToServices(p.pid));
        ui.close();
    }
    ui.menu_button(tr("Copy"), |ui| {
        if ui.button(tr("Name")).clicked() {
            actions.push(Action::Copy(p.name.to_string()));
            ui.close();
        }
        if ui.button("PID").clicked() {
            actions.push(Action::Copy(p.pid.to_string()));
            ui.close();
        }
        if ui
            .add_enabled(!p.exe.is_empty(), egui::Button::new(tr("Image path")))
            .clicked()
        {
            actions.push(Action::Copy(p.exe.to_string()));
            ui.close();
        }
        if ui
            .add_enabled(!p.cmdline.is_empty(), egui::Button::new(tr("Command line")))
            .clicked()
        {
            actions.push(Action::Copy(p.cmdline.to_string()));
            ui.close();
        }
    });
}
