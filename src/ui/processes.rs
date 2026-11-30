//! Processes page: apps, background processes and Windows processes, grouped and heat-shaded.
//!
//! The grouped view is rebuilt only when a new sample arrives or the sort / filter / expansion
//! changes - not on every frame - and only the rows inside the viewport are laid out.

use super::theme::Resource;
use super::widgets::{
    cell_label, cell_text, chevron, fmt_bits, fmt_mem, fmt_pct, fmt_rate, fmt_time, heat_cell,
    leaf_icon, strong,
};
use super::{Action, Env, header_cell, matches, toggle_sort};
use crate::i18n::{tr, trf};
use crate::model::{Proc, ProcKey, ProcKind, ProcStatus};
use eframe::egui::{self, Sense, Ui, vec2};
use egui_extras::{Column, TableBuilder};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const ROW_H: f32 = 26.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Col {
    Name,
    Status,
    Cpu,
    Memory,
    Disk,
    Network,
    Gpu,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Sel {
    Group(String),
    Proc(ProcKey),
}

struct Group {
    key: String,
    name: String,
    sort_name: String,
    kind: ProcKind,
    procs: Vec<usize>,
    icon: Arc<str>,
    cpu: f32,
    mem: u64,
    disk: f64,
    net: Option<f64>,
    gpu: f32,
    status: ProcStatus,
    efficiency: bool,
    expandable: bool,
}

enum Row {
    Section(ProcKind, usize),
    Group(usize),
    Proc(usize),
    Window(usize, usize),
    Service(usize, usize),
}

pub struct State {
    sort: (Col, bool),
    expanded: HashSet<String>,
    pub selected: Option<Sel>,
    built_seq: u64,
    dirty: bool,
    last_search: String,
    last_group_by: bool,
    groups: Vec<Group>,
    rows: Vec<Row>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            sort: (Col::Name, false),
            expanded: HashSet::new(),
            selected: None,
            built_seq: 0,
            dirty: true,
            last_search: String::new(),
            last_group_by: true,
            groups: Vec::new(),
            rows: Vec::new(),
        }
    }
}

fn kind_label(kind: ProcKind) -> &'static str {
    match kind {
        ProcKind::App => tr("Apps"),
        ProcKind::Background => tr("Background processes"),
        ProcKind::Windows => tr("Windows processes"),
    }
}

fn status_rank(s: ProcStatus) -> u8 {
    match s {
        ProcStatus::NotResponding => 2,
        ProcStatus::Suspended => 1,
        ProcStatus::Running => 0,
    }
}

impl State {
    /// Rebuild the view on the next frame (the language changed, for example).
    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    fn rebuild(&mut self, env: &Env) {
        let snap = env.snap;
        let mut index: HashMap<String, usize> = HashMap::new();
        let mut groups: Vec<Group> = Vec::new();

        for (i, p) in snap.procs.iter().enumerate() {
            if p.pid == 0 {
                continue; // the idle "process" only appears on the Details page
            }
            let is_service_host =
                !p.services.is_empty() && p.name.eq_ignore_ascii_case("svchost.exe");
            let key = match p.kind {
                _ if is_service_host => format!("s|{}", p.pid),
                ProcKind::App => {
                    format!(
                        "a|{}|{}",
                        p.session,
                        if p.exe.is_empty() { &p.name } else { &p.exe }.to_ascii_lowercase()
                    )
                }
                ProcKind::Background => format!("b|{}", p.display_name()),
                ProcKind::Windows => format!("w|{}", p.display_name()),
            };
            let gi = *index.entry(key.clone()).or_insert_with(|| {
                let name = if is_service_host {
                    let first = &p.services[0];
                    let display = snap
                        .services
                        .iter()
                        .find(|s| s.name == *first)
                        .map(|s| s.display.to_string())
                        .unwrap_or_else(|| first.to_string());
                    if p.services.len() == 1 {
                        trf("Service Host: {0}", &[&display])
                    } else {
                        trf(
                            "Service Host: {0} (+{1})",
                            &[&display, &(p.services.len() - 1)],
                        )
                    }
                } else {
                    p.display_name().to_string()
                };
                groups.push(Group {
                    key,
                    sort_name: name.to_lowercase(),
                    name,
                    kind: p.kind,
                    procs: Vec::new(),
                    icon: p.exe.clone(),
                    cpu: 0.0,
                    mem: 0,
                    disk: 0.0,
                    net: None,
                    gpu: 0.0,
                    status: ProcStatus::Running,
                    efficiency: false,
                    expandable: false,
                });
                groups.len() - 1
            });
            let g = &mut groups[gi];
            g.procs.push(i);
            g.cpu += p.cpu;
            g.mem += p.mem;
            g.disk += p.disk_bps();
            if let Some(n) = p.net_bps() {
                g.net = Some(g.net.unwrap_or(0.0) + n);
            }
            g.gpu = g.gpu.max(p.gpu);
            if status_rank(p.status) > status_rank(g.status) {
                g.status = p.status;
            }
            g.efficiency |= p.efficiency;
            // An app is named and iconed after the process that owns its window.
            if p.kind == ProcKind::App && !p.windows.is_empty() && g.procs.len() > 1 {
                g.icon = p.exe.clone();
            }
        }

        for g in &mut groups {
            let first = &snap.procs[g.procs[0]];
            g.expandable = g.procs.len() > 1
                || (g.kind == ProcKind::App && !first.windows.is_empty())
                || (g.key.starts_with("s|") && !first.services.is_empty());
        }

        // Filter
        let needle = env.search;
        if !needle.is_empty() {
            groups.retain(|g| {
                matches(&g.name, needle)
                    || g.procs.iter().any(|&i| {
                        let p = &snap.procs[i];
                        matches(&p.name, needle)
                            || matches(&p.company, needle)
                            || p.pid.to_string().contains(needle)
                            || p.services.iter().any(|s| matches(s, needle))
                    })
            });
        }

        // Sort
        let (col, desc) = self.sort;
        groups.sort_by(|a, b| {
            use std::cmp::Ordering;
            let ord = match col {
                Col::Name => a.sort_name.cmp(&b.sort_name),
                Col::Status => status_rank(a.status).cmp(&status_rank(b.status)),
                Col::Cpu => a.cpu.partial_cmp(&b.cpu).unwrap_or(Ordering::Equal),
                Col::Memory => a.mem.cmp(&b.mem),
                Col::Disk => a.disk.partial_cmp(&b.disk).unwrap_or(Ordering::Equal),
                Col::Network => a
                    .net
                    .unwrap_or(0.0)
                    .partial_cmp(&b.net.unwrap_or(0.0))
                    .unwrap_or(Ordering::Equal),
                Col::Gpu => a.gpu.partial_cmp(&b.gpu).unwrap_or(Ordering::Equal),
            };
            let ord = if desc { ord.reverse() } else { ord };
            ord.then_with(|| a.sort_name.cmp(&b.sort_name))
        });

        // Flatten into rows
        let mut rows: Vec<Row> = Vec::with_capacity(groups.len() + 8);
        let push_group = |rows: &mut Vec<Row>, gi: usize, g: &Group| {
            rows.push(Row::Group(gi));
            if g.expandable && self.expanded.contains(&g.key) {
                if g.procs.len() > 1 {
                    for &pi in &g.procs {
                        rows.push(Row::Proc(pi));
                    }
                } else {
                    let pi = g.procs[0];
                    let p = &snap.procs[pi];
                    if g.key.starts_with("s|") {
                        for si in 0..p.services.len() {
                            rows.push(Row::Service(pi, si));
                        }
                    } else {
                        for wi in 0..p.windows.len() {
                            rows.push(Row::Window(pi, wi));
                        }
                    }
                }
            }
        };
        if env.settings.group_by_type {
            for kind in [ProcKind::App, ProcKind::Background, ProcKind::Windows] {
                let count = groups.iter().filter(|g| g.kind == kind).count();
                if count == 0 {
                    continue;
                }
                rows.push(Row::Section(kind, count));
                for (gi, g) in groups.iter().enumerate().filter(|(_, g)| g.kind == kind) {
                    push_group(&mut rows, gi, g);
                }
            }
        } else {
            for (gi, g) in groups.iter().enumerate() {
                push_group(&mut rows, gi, g);
            }
        }

        self.groups = groups;
        self.rows = rows;
        self.built_seq = snap.seq;
        self.dirty = false;
    }

    fn ensure_built(&mut self, env: &Env) {
        if self.dirty
            || self.built_seq != env.snap.seq
            || self.last_search != env.search
            || self.last_group_by != env.settings.group_by_type
        {
            self.last_search = env.search.to_string();
            self.last_group_by = env.settings.group_by_type;
            self.rebuild(env);
        }
    }

    /// Processes covered by the current selection (for the End task / Efficiency mode buttons).
    pub fn selected_pids(&mut self, env: &Env) -> Vec<(u32, String)> {
        self.ensure_built(env);
        match &self.selected {
            Some(Sel::Group(key)) => self
                .groups
                .iter()
                .find(|g| &g.key == key)
                .map(|g| {
                    g.procs
                        .iter()
                        .map(|&i| (env.snap.procs[i].pid, env.snap.procs[i].name.to_string()))
                        .collect()
                })
                .unwrap_or_default(),
            Some(Sel::Proc(k)) => env
                .snap
                .procs
                .iter()
                .find(|p| p.key() == *k)
                .map(|p| vec![(p.pid, p.name.to_string())])
                .unwrap_or_default(),
            None => Vec::new(),
        }
    }

    fn selection_is_efficient(&self, env: &Env) -> bool {
        match &self.selected {
            Some(Sel::Group(key)) => self
                .groups
                .iter()
                .find(|g| &g.key == key)
                .map(|g| g.efficiency)
                .unwrap_or(false),
            Some(Sel::Proc(k)) => env
                .snap
                .procs
                .iter()
                .find(|p| p.key() == *k)
                .map(|p| p.efficiency)
                .unwrap_or(false),
            None => false,
        }
    }

    fn selection_kind(&self, env: &Env) -> Option<ProcKind> {
        match &self.selected {
            Some(Sel::Group(key)) => self.groups.iter().find(|g| &g.key == key).map(|g| g.kind),
            Some(Sel::Proc(k)) => env
                .snap
                .procs
                .iter()
                .find(|p| p.key() == *k)
                .map(|p| p.kind),
            None => None,
        }
    }

    pub fn toolbar(&mut self, ui: &mut Ui, env: &mut Env) {
        self.ensure_built(env);
        let pids = self.selected_pids(env);
        let has_sel = !pids.is_empty();
        // Right-to-left layout: the last command comes first.
        ui.menu_button(tr("View"), |ui| {
            if ui
                .checkbox(&mut env.settings.group_by_type, tr("Group by type"))
                .changed()
            {
                self.dirty = true;
            }
            ui.separator();
            if ui.button(tr("Expand all")).clicked() {
                self.expanded = self
                    .groups
                    .iter()
                    .filter(|g| g.expandable)
                    .map(|g| g.key.clone())
                    .collect();
                self.dirty = true;
                ui.close();
            }
            if ui.button(tr("Collapse all")).clicked() {
                self.expanded.clear();
                self.dirty = true;
                ui.close();
            }
        });
        let efficient = self.selection_is_efficient(env);
        let can_throttle = has_sel && self.selection_kind(env) != Some(ProcKind::Windows);
        if ui
            .add_enabled(
                can_throttle,
                egui::Button::new(if efficient {
                    tr("Leave efficiency mode")
                } else {
                    tr("Efficiency mode")
                }),
            )
            .on_hover_text(tr(
                "Lower the priority and power use of the selected process",
            ))
            .clicked()
        {
            env.actions.push(Action::Efficiency {
                pids: pids.clone(),
                on: !efficient,
            });
        }
        if ui
            .add_enabled(has_sel, egui::Button::new(tr("End task")))
            .clicked()
        {
            env.actions.push(Action::EndProcesses {
                pids,
                tree: false,
                confirm: false,
            });
        }
        if ui.button(tr("Run new task")).clicked() {
            env.actions.push(Action::RunTaskDialog);
        }
    }

    pub fn end_selected(&mut self, env: &mut Env) {
        let pids = self.selected_pids(env);
        if !pids.is_empty() {
            env.actions.push(Action::EndProcesses {
                pids,
                tree: false,
                confirm: false,
            });
        }
    }

    pub fn show(&mut self, ui: &mut Ui, env: &mut Env) {
        self.ensure_built(env);

        if self.rows.is_empty() && !env.search.is_empty() {
            super::nothing_matches(ui, env);
            return;
        }
        let pal = env.pal;
        let snap = env.snap;
        let perf = &snap.perf;
        let total_mem = perf.mem.total.max(1) as f32;
        let disk_total = perf
            .disks
            .iter()
            .map(|d| d.active_pct)
            .fold(0.0f32, f32::max);
        let net_total: f64 = perf.nets.iter().map(|n| n.send_bps + n.recv_bps).sum();
        let gpu_total = perf.gpus.iter().map(|g| g.usage).fold(0.0f32, f32::max);
        let has_disk_perf = perf.disks.iter().any(|d| d.has_perf);
        let has_gpu = perf.gpus.iter().any(|g| g.has_counters);

        let mut clicked: Option<Sel> = None;
        let mut toggle: Option<String> = None;
        let mut sort_click: Option<Col> = None;
        let sort = self.sort;
        let sorted = |c: Col| if sort.0 == c { Some(sort.1) } else { None };

        let groups = &self.groups;
        let rows = &self.rows;
        let expanded = &self.expanded;
        let selected = &self.selected;

        let table = TableBuilder::new(ui)
            .id_salt("processes")
            .striped(false)
            .resizable(true)
            .sense(Sense::click())
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::remainder().at_least(220.0).clip(true))
            .column(Column::initial(128.0).at_least(60.0).clip(true))
            .column(Column::initial(78.0).at_least(56.0))
            .column(Column::initial(96.0).at_least(64.0))
            .column(Column::initial(92.0).at_least(64.0))
            .column(Column::initial(96.0).at_least(64.0))
            .column(Column::initial(68.0).at_least(48.0))
            .min_scrolled_height(0.0);

        table
            .header(44.0, |mut h| {
                h.col(|ui| {
                    if header_cell(ui, &pal, tr("Name"), None, false, sorted(Col::Name)) {
                        sort_click = Some(Col::Name);
                    }
                });
                h.col(|ui| {
                    if header_cell(ui, &pal, tr("Status"), None, false, sorted(Col::Status)) {
                        sort_click = Some(Col::Status);
                    }
                });
                h.col(|ui| {
                    if header_cell(ui, &pal, "CPU", Some(&format!("{:.0}%", perf.cpu.usage)), true, sorted(Col::Cpu)) {
                        sort_click = Some(Col::Cpu);
                    }
                });
                h.col(|ui| {
                    let top = format!("{:.0}%", perf.mem.used_pct());
                    if header_cell(ui, &pal, tr("Memory"), Some(&top), true, sorted(Col::Memory)) {
                        sort_click = Some(Col::Memory);
                    }
                });
                h.col(|ui| {
                    let top = if has_disk_perf { format!("{disk_total:.0}%") } else { "\u{2013}".to_string() };
                    if header_cell(ui, &pal, tr("Disk"), Some(&top), true, sorted(Col::Disk)) {
                        sort_click = Some(Col::Disk);
                    }
                });
                h.col(|ui| {
                    let rect = ui.max_rect();
                    if header_cell(ui, &pal, tr("Network"), Some(&fmt_bits(net_total)), true, sorted(Col::Network)) {
                        sort_click = Some(Col::Network);
                    }
                    if !snap.net_tracing {
                        ui.interact(rect, ui.scope_id().with("net-tip"), Sense::hover()).on_hover_text(
                            tr("The total is always shown. Per-process network use needs administrator rights:\nuse \"Restart as administrator\" at the bottom of the window."),
                        );
                    }
                });
                h.col(|ui| {
                    let top = if has_gpu { format!("{gpu_total:.0}%") } else { "\u{2013}".to_string() };
                    if header_cell(ui, &pal, "GPU", Some(&top), true, sorted(Col::Gpu)) {
                        sort_click = Some(Col::Gpu);
                    }
                });
            })
            .body(|body| {
                body.rows(ROW_H, rows.len(), |mut row| {
                    match &rows[row.index()] {
                        Row::Section(kind, count) => {
                            row.col(|ui| {
                                ui.add_space(6.0);
                                ui.label(strong(format!("{} ({count})", kind_label(*kind)), 13.5).color(pal.text));
                            });
                            for _ in 0..6 {
                                row.col(|_| {});
                            }
                        }
                        Row::Group(gi) => {
                            let g = &groups[*gi];
                            let open = expanded.contains(&g.key);
                            row.set_selected(matches!(selected, Some(Sel::Group(k)) if *k == g.key));
                            row.col(|ui| {
                                ui.add_space(6.0);
                                if g.expandable {
                                    if chevron(ui, open, &pal) {
                                        toggle = Some(g.key.clone());
                                    }
                                } else {
                                    ui.add_space(16.0 + ui.spacing().item_spacing.x);
                                }
                                env.icons.show(ui, &g.icon, &pal);
                                let label = if g.procs.len() > 1 { format!("{} ({})", g.name, g.procs.len()) } else { g.name.clone() };
                                let r = cell_label(ui, &label, pal.text);
                                if g.procs.len() == 1 {
                                    r.on_hover_ui(|ui| proc_card(ui, &snap.procs[g.procs[0]], &pal));
                                }
                            });
                            row.col(|ui| status_cell(ui, g.status, g.efficiency, &pal));
                            row.col(|ui| heat_cell(ui, &fmt_pct(g.cpu), g.cpu / 40.0, Resource::Cpu, &pal));
                            row.col(|ui| heat_cell(ui, &fmt_mem(g.mem), g.mem as f32 / (total_mem * 0.12), Resource::Memory, &pal));
                            row.col(|ui| heat_cell(ui, &fmt_rate(g.disk), (g.disk / 20e6) as f32, Resource::Disk, &pal));
                            row.col(|ui| if let Some(n) = g.net { heat_cell(ui, &fmt_bits(n * 8.0), (n * 8.0 / 20e6) as f32, Resource::Network, &pal) });
                            row.col(|ui| {
                                if has_gpu {
                                    heat_cell(ui, &fmt_pct(g.gpu), g.gpu / 40.0, Resource::Gpu, &pal)
                                }
                            });

                            let resp = row.response();
                            if resp.clicked() || resp.secondary_clicked() {
                                clicked = Some(Sel::Group(g.key.clone()));
                            }
                            if resp.double_clicked() && g.expandable {
                                toggle = Some(g.key.clone());
                            }
                            let first = &snap.procs[g.procs[0]];
                            let pids: Vec<(u32, String)> =
                                g.procs.iter().map(|&i| (snap.procs[i].pid, snap.procs[i].name.to_string())).collect();
                            resp.context_menu(|ui| {
                                if g.expandable && ui.button(if open { tr("Collapse") } else { tr("Expand") }).clicked() {
                                    toggle = Some(g.key.clone());
                                    ui.close();
                                }
                                let window = g.procs.iter().find_map(|&i| snap.procs[i].windows.first());
                                if let Some(w) = window
                                    && ui.button(tr("Switch to")).clicked() {
                                        env.actions.push(Action::SwitchTo(w.hwnd));
                                        ui.close();
                                    }
                                if ui.button(tr("End task")).clicked() {
                                    env.actions.push(Action::EndProcesses { pids: pids.clone(), tree: false, confirm: false });
                                    ui.close();
                                }
                                if g.kind != ProcKind::Windows {
                                    let label = if g.efficiency { tr("Leave efficiency mode") } else { tr("Efficiency mode") };
                                    if ui.button(label).clicked() {
                                        env.actions.push(Action::Efficiency { pids: pids.clone(), on: !g.efficiency });
                                        ui.close();
                                    }
                                }
                                ui.separator();
                                proc_menu_tail(ui, first, env.actions, g.procs.len() == 1);
                            });
                        }
                        Row::Proc(pi) => {
                            let p = &snap.procs[*pi];
                            row.set_selected(matches!(selected, Some(Sel::Proc(k)) if *k == p.key()));
                            row.col(|ui| {
                                ui.add_space(6.0 + 24.0 + 16.0 + ui.spacing().item_spacing.x);
                                env.icons.show(ui, &p.exe, &pal);
                                let label = match p.windows.first() {
                                    Some(w) => w.title.to_string(),
                                    None => p.name.to_string(),
                                };
                                cell_label(ui, &label, pal.text).on_hover_ui(|ui| proc_card(ui, p, &pal));
                            });
                            row.col(|ui| status_cell(ui, p.status, p.efficiency, &pal));
                            row.col(|ui| heat_cell(ui, &fmt_pct(p.cpu), p.cpu / 40.0, Resource::Cpu, &pal));
                            row.col(|ui| heat_cell(ui, &fmt_mem(p.mem), p.mem as f32 / (total_mem * 0.12), Resource::Memory, &pal));
                            row.col(|ui| heat_cell(ui, &fmt_rate(p.disk_bps()), (p.disk_bps() / 20e6) as f32, Resource::Disk, &pal));
                            row.col(|ui| {
                                if let Some(n) = p.net_bps() {
                                    heat_cell(ui, &fmt_bits(n * 8.0), (n * 8.0 / 20e6) as f32, Resource::Network, &pal)
                                }
                            });
                            row.col(|ui| {
                                if has_gpu {
                                    heat_cell(ui, &fmt_pct(p.gpu), p.gpu / 40.0, Resource::Gpu, &pal)
                                }
                            });
                            let resp = row.response();
                            if resp.clicked() || resp.secondary_clicked() {
                                clicked = Some(Sel::Proc(p.key()));
                            }
                            resp.context_menu(|ui| {
                                if let Some(w) = p.windows.first()
                                    && ui.button(tr("Switch to")).clicked() {
                                        env.actions.push(Action::SwitchTo(w.hwnd));
                                        ui.close();
                                    }
                                if ui.button(tr("End task")).clicked() {
                                    env.actions.push(Action::EndProcesses {
                                        pids: vec![(p.pid, p.name.to_string())],
                                        tree: false,
                                        confirm: false,
                                    });
                                    ui.close();
                                }
                                if p.kind != ProcKind::Windows {
                                    let label = if p.efficiency { tr("Leave efficiency mode") } else { tr("Efficiency mode") };
                                    if ui.button(label).clicked() {
                                        env.actions.push(Action::Efficiency { pids: vec![(p.pid, p.name.to_string())], on: !p.efficiency });
                                        ui.close();
                                    }
                                }
                                ui.separator();
                                proc_menu_tail(ui, p, env.actions, true);
                            });
                        }
                        Row::Window(pi, wi) => {
                            let p = &snap.procs[*pi];
                            let w = &p.windows[*wi];
                            row.col(|ui| {
                                ui.add_space(6.0 + 24.0 + 16.0 + ui.spacing().item_spacing.x);
                                env.icons.show(ui, &p.exe, &pal);
                                cell_text(ui, &w.title, pal.text);
                            });
                            row.col(|ui| {
                                if w.hung {
                                    cell_text(ui, tr("Not responding"), pal.critical);
                                }
                            });
                            for _ in 0..5 {
                                row.col(|_| {});
                            }
                            let resp = row.response();
                            if resp.double_clicked() {
                                env.actions.push(Action::SwitchTo(w.hwnd));
                            }
                            resp.context_menu(|ui| {
                                if ui.button(tr("Switch to")).clicked() {
                                    env.actions.push(Action::SwitchTo(w.hwnd));
                                    ui.close();
                                }
                            });
                        }
                        Row::Service(pi, si) => {
                            let p = &snap.procs[*pi];
                            let name = &p.services[*si];
                            let display = snap.services.iter().find(|s| s.name == *name).map(|s| s.display.clone());
                            row.col(|ui| {
                                ui.add_space(6.0 + 24.0 + 16.0 + 16.0 + 2.0 * ui.spacing().item_spacing.x);
                                cell_text(ui, display.as_deref().unwrap_or(name), pal.text);
                            });
                            row.col(|ui| cell_text(ui, name, pal.text_dim));
                            for _ in 0..5 {
                                row.col(|_| {});
                            }
                            let resp = row.response();
                            resp.context_menu(|ui| {
                                if ui.button(tr("Stop")).clicked() {
                                    env.actions.push(Action::ServiceStop(name.to_string()));
                                    ui.close();
                                }
                                if ui.button(tr("Restart")).clicked() {
                                    env.actions.push(Action::ServiceRestart(name.to_string()));
                                    ui.close();
                                }
                                if ui.button(tr("Open Services")).clicked() {
                                    env.actions.push(Action::GoToServices(p.pid));
                                    ui.close();
                                }
                            });
                        }
                    }
                });
            });

        if let Some(col) = sort_click {
            toggle_sort(&mut self.sort, col, !matches!(col, Col::Name));
            self.dirty = true;
        }
        if let Some(key) = toggle {
            if !self.expanded.remove(&key) {
                self.expanded.insert(key);
            }
            self.dirty = true;
        }
        if let Some(sel) = clicked {
            self.selected = Some(sel);
        }
    }
}

fn status_cell(ui: &mut Ui, status: ProcStatus, efficiency: bool, pal: &super::theme::Palette) {
    match status {
        ProcStatus::NotResponding => cell_text(ui, tr("Not responding"), pal.critical),
        ProcStatus::Suspended => cell_text(ui, tr("Suspended"), pal.text_dim),
        ProcStatus::Running => {
            if efficiency {
                let (r, resp) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
                leaf_icon(ui.painter(), r.center(), pal.good);
                resp.on_hover_text(tr("Efficiency mode"));
                cell_text(ui, tr("Efficiency mode"), pal.text_dim);
            }
        }
    }
}

/// Menu entries shared by group and process rows.
fn proc_menu_tail(ui: &mut Ui, p: &Proc, actions: &mut Vec<Action>, single: bool) {
    if single && ui.button(tr("Create memory dump file")).clicked() {
        actions.push(Action::Dump(p.pid, p.name.to_string()));
        ui.close();
    }
    if ui.button(tr("Go to details")).clicked() {
        actions.push(Action::GoToDetails(p.key()));
        ui.close();
    }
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
}

/// What a program is and where it lives - shown when the pointer rests on its name.
pub fn proc_card(ui: &mut Ui, p: &Proc, pal: &super::theme::Palette) {
    ui.set_max_width(460.0);
    ui.label(strong(p.display_name(), 14.0).color(pal.text));
    let mut line = |label: &str, value: &str| {
        if value.is_empty() {
            return;
        }
        ui.horizontal_top(|ui| {
            ui.add_sized(
                [74.0, 16.0],
                egui::Label::new(egui::RichText::new(label).color(pal.text_dim).size(12.5))
                    .halign(egui::Align::LEFT),
            );
            ui.add(egui::Label::new(egui::RichText::new(value).size(12.5)).wrap());
        });
    };
    line(tr("Program"), &format!("{} (PID {})", p.name, p.pid));
    line(tr("Publisher"), &p.company);
    line(tr("Location"), &p.exe);
    line(tr("Run by"), &p.user);
    line(tr("Started"), &fmt_time(p.start_unix));
    let cmd: String = if p.cmdline.chars().count() > 260 {
        format!(
            "{}\u{2026}",
            p.cmdline.chars().take(260).collect::<String>()
        )
    } else {
        p.cmdline.to_string()
    };
    line(tr("Command"), &cmd);
    if !p.resolved {
        ui.label(
            egui::RichText::new(tr("Details are still being read\u{2026}"))
                .color(pal.text_dim)
                .size(12.5),
        );
    } else if p.exe.is_empty() && p.pid > 4 {
        ui.label(
            egui::RichText::new(tr(
                "Windows only shares this program's details with administrators.",
            ))
            .color(pal.text_dim)
            .size(12.5),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Snapshot;
    use crate::settings::Settings;
    use crate::ui::icons::IconCache;
    use crate::ui::theme::Palette;

    fn make_proc(pid: u32, name: &str) -> Proc {
        Proc {
            pid,
            name: Arc::from(name),
            kind: ProcKind::Background,
            ..Default::default()
        }
    }

    fn make_env<'a>(
        snap: &'a Snapshot,
        icons: &'a mut IconCache,
        settings: &'a mut Settings,
        actions: &'a mut Vec<Action>,
    ) -> Env<'a> {
        Env {
            snap,
            pal: Palette::dark(),
            icons,
            settings,
            actions,
            search: "",
            elevated: false,
        }
    }

    #[test]
    fn selected_pids_rebuilds_when_snapshot_shrinks() {
        let ctx = egui::Context::default();
        let mut icons = IconCache::new(&ctx);
        let mut settings = Settings::default();
        let mut actions = Vec::new();
        let mut state = State::default();

        let snap1 = Snapshot {
            seq: 1,
            procs: vec![
                make_proc(10, "alpha.exe"),
                make_proc(20, "beta.exe"),
                make_proc(30, "gamma.exe"),
            ],
            ..Default::default()
        };
        {
            let env1 = make_env(&snap1, &mut icons, &mut settings, &mut actions);
            state.rebuild(&env1);
        }
        state.selected = Some(Sel::Group("b|gamma.exe".into()));

        // Process count shrank so cached index 2 is now out of bounds (len == 2).
        let snap2 = Snapshot {
            seq: 2,
            procs: vec![make_proc(10, "alpha.exe"), make_proc(30, "gamma.exe")],
            ..Default::default()
        };
        {
            let env2 = make_env(&snap2, &mut icons, &mut settings, &mut actions);
            assert_eq!(state.selected_pids(&env2), vec![(30, "gamma.exe".into())]);
        }

        // Selected group exited completely in the next snapshot.
        let snap3 = Snapshot {
            seq: 3,
            procs: vec![make_proc(10, "alpha.exe")],
            ..Default::default()
        };
        {
            let env3 = make_env(&snap3, &mut icons, &mut settings, &mut actions);
            assert!(state.selected_pids(&env3).is_empty());
        }
    }

    #[test]
    fn end_selected_tracks_reordered_snapshot() {
        let ctx = egui::Context::default();
        let mut icons = IconCache::new(&ctx);
        let mut settings = Settings::default();
        let mut actions = Vec::new();
        let mut state = State::default();

        let snap1 = Snapshot {
            seq: 1,
            procs: vec![make_proc(10, "alpha.exe"), make_proc(20, "beta.exe")],
            ..Default::default()
        };
        {
            let env1 = make_env(&snap1, &mut icons, &mut settings, &mut actions);
            state.rebuild(&env1);
        }
        state.selected = Some(Sel::Group("b|alpha.exe".into()));

        // New snapshot swaps process order before show() runs.
        let snap2 = Snapshot {
            seq: 2,
            procs: vec![make_proc(20, "beta.exe"), make_proc(10, "alpha.exe")],
            ..Default::default()
        };
        {
            let mut env2 = make_env(&snap2, &mut icons, &mut settings, &mut actions);
            state.end_selected(&mut env2);
        }
        assert_eq!(actions.len(), 1);
        match &actions[0] {
            Action::EndProcesses { pids, .. } => {
                assert_eq!(pids, &vec![(10, "alpha.exe".into())]);
            }
            other => panic!("unexpected action: {other:?}"),
        }
    }
}
