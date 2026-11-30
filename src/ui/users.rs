//! Users page: signed-in sessions with the resources their processes use.

use super::theme::Resource;
use super::widgets::{cell_text, chevron, fmt_bits, fmt_mem, fmt_pct, fmt_rate, heat_cell, strong};
use super::{Action, Env, header_cell};
use crate::i18n::tr;
use crate::model::{Proc, UserSession};
use eframe::egui::{self, Sense, Ui};
use egui_extras::{Column, TableBuilder};
use std::collections::HashSet;

enum Row {
    Session(usize),
    Proc(usize),
}

#[derive(Default, Clone, Copy)]
struct Totals {
    count: usize,
    cpu: f32,
    mem: u64,
    disk: f64,
    net: Option<f64>,
    gpu: f32,
}

#[derive(Default)]
pub struct State {
    expanded: HashSet<u32>,
    selected: Option<u32>,
    initialised: bool,
    // View cache: rebuilt when a new sample arrives or a session is expanded / collapsed.
    rows: Vec<Row>,
    totals: Vec<Totals>,
    built_seq: u64,
    dirty: bool,
}

impl State {
    fn selected_session<'a>(&self, env: &'a Env) -> Option<&'a UserSession> {
        let id = self.selected?;
        env.snap.users.iter().find(|u| u.session_id == id)
    }

    pub fn toolbar(&mut self, ui: &mut Ui, env: &mut Env) {
        let sel = self
            .selected_session(env)
            .map(|u| (u.session_id, u.user.clone(), u.is_current));
        let has = sel.is_some();
        if ui
            .add_enabled(has, egui::Button::new(tr("Send message")))
            .clicked()
            && let Some((id, user, _)) = sel.clone()
        {
            env.actions.push(Action::SendMessageDialog(id, user));
        }
        if ui
            .add_enabled(has, egui::Button::new(tr("Sign off")))
            .clicked()
            && let Some((id, user, _)) = sel.clone()
        {
            env.actions.push(Action::SignOff(id, user));
        }
        if ui
            .add_enabled(has, egui::Button::new(tr("Disconnect")))
            .clicked()
            && let Some((id, _, _)) = sel
        {
            env.actions.push(Action::Disconnect(id));
        }
    }

    pub fn show(&mut self, ui: &mut Ui, env: &mut Env) {
        let pal = env.pal;
        let snap = env.snap;
        let users = &snap.users;
        if !self.initialised && !users.is_empty() {
            // Start with the current user's session selected.
            self.selected = users.iter().find(|u| u.is_current).map(|u| u.session_id);
            self.initialised = true;
        }
        if users.is_empty() {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(tr("No signed-in users were reported."))
                        .color(pal.text_dim),
                )
            });
            return;
        }

        if self.dirty || self.built_seq != snap.seq || self.rows.is_empty() {
            let mut rows: Vec<Row> = Vec::new();
            let mut totals: Vec<Totals> = Vec::with_capacity(users.len());
            let user_procs = |u: &UserSession| -> Vec<usize> {
                let mut v: Vec<usize> = snap
                    .procs
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| {
                        p.session == u.session_id
                            && p.pid > 4
                            && (p.user.is_empty() || p.user.eq_ignore_ascii_case(&u.user))
                    })
                    .map(|(i, _)| i)
                    .collect();
                v.sort_by(|&a, &b| {
                    super::ci_cmp(snap.procs[a].display_name(), snap.procs[b].display_name())
                });
                v
            };

            for (ui_idx, u) in users.iter().enumerate() {
                let procs = user_procs(u);
                let mut t = Totals {
                    count: procs.len(),
                    ..Default::default()
                };
                for &i in &procs {
                    let p: &Proc = &snap.procs[i];
                    t.cpu += p.cpu;
                    t.mem += p.mem;
                    t.disk += p.disk_bps();
                    if let Some(n) = p.net_bps() {
                        t.net = Some(t.net.unwrap_or(0.0) + n);
                    }
                    t.gpu = t.gpu.max(p.gpu);
                }
                totals.push(t);
                rows.push(Row::Session(ui_idx));
                if self.expanded.contains(&u.session_id) {
                    rows.extend(procs.into_iter().map(Row::Proc));
                }
            }

            self.rows = rows;
            self.totals = totals;
            self.built_seq = snap.seq;
            self.dirty = false;
        }
        let rows = &self.rows;
        let totals = &self.totals;

        let total_mem = snap.perf.mem.total.max(1) as f32;
        let has_gpu = snap.perf.gpus.iter().any(|g| g.has_counters);
        let expanded = &self.expanded;
        let selected = self.selected;
        let mut toggle = None;
        let mut clicked = None;

        TableBuilder::new(ui)
            .id_salt("users")
            .striped(false)
            .resizable(true)
            .sense(Sense::click())
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::remainder().at_least(220.0).clip(true))
            .column(Column::initial(120.0).at_least(60.0).clip(true))
            .column(Column::initial(78.0).at_least(56.0))
            .column(Column::initial(96.0).at_least(64.0))
            .column(Column::initial(92.0).at_least(64.0))
            .column(Column::initial(96.0).at_least(64.0))
            .column(Column::initial(68.0).at_least(48.0))
            .min_scrolled_height(0.0)
            .header(28.0, |mut h| {
                for (label, right) in [
                    (tr("User"), false),
                    (tr("Status"), false),
                    ("CPU", true),
                    (tr("Memory"), true),
                    (tr("Disk"), true),
                    (tr("Network"), true),
                    ("GPU", true),
                ] {
                    h.col(|ui| {
                        header_cell(ui, &pal, label, None, right, None);
                    });
                }
            })
            .body(|body| {
                body.rows(26.0, rows.len(), |mut row| match &rows[row.index()] {
                    Row::Session(idx) => {
                        let u = &users[*idx];
                        let t = totals[*idx];
                        let open = expanded.contains(&u.session_id);
                        row.set_selected(selected == Some(u.session_id));
                        row.col(|ui| {
                            ui.add_space(6.0);
                            if chevron(ui, open, &pal) {
                                toggle = Some(u.session_id);
                            }
                            let name = if u.domain.is_empty() {
                                u.user.clone()
                            } else {
                                format!("{}\\{}", u.domain, u.user)
                            };
                            ui.label(strong(format!("{name} ({})", t.count), 13.5).color(pal.text));
                        });
                        row.col(|ui| cell_text(ui, tr(&u.state), pal.text_dim));
                        row.col(|ui| {
                            heat_cell(ui, &fmt_pct(t.cpu), t.cpu / 40.0, Resource::Cpu, &pal)
                        });
                        row.col(|ui| {
                            heat_cell(
                                ui,
                                &fmt_mem(t.mem),
                                t.mem as f32 / (total_mem * 0.5),
                                Resource::Memory,
                                &pal,
                            )
                        });
                        row.col(|ui| {
                            heat_cell(
                                ui,
                                &fmt_rate(t.disk),
                                (t.disk / 20e6) as f32,
                                Resource::Disk,
                                &pal,
                            )
                        });
                        row.col(|ui| {
                            if let Some(n) = t.net {
                                heat_cell(
                                    ui,
                                    &fmt_bits(n * 8.0),
                                    (n * 8.0 / 20e6) as f32,
                                    Resource::Network,
                                    &pal,
                                )
                            }
                        });
                        row.col(|ui| {
                            if has_gpu {
                                heat_cell(ui, &fmt_pct(t.gpu), t.gpu / 40.0, Resource::Gpu, &pal)
                            }
                        });
                        let resp = row.response();
                        if resp.clicked() || resp.secondary_clicked() {
                            clicked = Some(u.session_id);
                        }
                        if resp.double_clicked() {
                            toggle = Some(u.session_id);
                        }
                        resp.context_menu(|ui| {
                            if ui
                                .button(if open { tr("Collapse") } else { tr("Expand") })
                                .clicked()
                            {
                                toggle = Some(u.session_id);
                                ui.close();
                            }
                            ui.separator();
                            if ui.button(tr("Disconnect")).clicked() {
                                env.actions.push(Action::Disconnect(u.session_id));
                                ui.close();
                            }
                            if ui.button(tr("Sign off")).clicked() {
                                env.actions
                                    .push(Action::SignOff(u.session_id, u.user.clone()));
                                ui.close();
                            }
                            if ui.button(tr("Send message\u{2026}")).clicked() {
                                env.actions
                                    .push(Action::SendMessageDialog(u.session_id, u.user.clone()));
                                ui.close();
                            }
                        });
                    }
                    Row::Proc(pi) => {
                        let p = &snap.procs[*pi];
                        row.col(|ui| {
                            ui.add_space(6.0 + 24.0);
                            env.icons.show(ui, &p.exe, &pal);
                            cell_text(ui, p.display_name(), pal.text);
                        });
                        row.col(|ui| {
                            if p.status != crate::model::ProcStatus::Running {
                                cell_text(ui, tr(p.status.label()), pal.text_dim);
                            }
                        });
                        row.col(|ui| {
                            heat_cell(ui, &fmt_pct(p.cpu), p.cpu / 40.0, Resource::Cpu, &pal)
                        });
                        row.col(|ui| {
                            heat_cell(
                                ui,
                                &fmt_mem(p.mem),
                                p.mem as f32 / (total_mem * 0.12),
                                Resource::Memory,
                                &pal,
                            )
                        });
                        row.col(|ui| {
                            heat_cell(
                                ui,
                                &fmt_rate(p.disk_bps()),
                                (p.disk_bps() / 20e6) as f32,
                                Resource::Disk,
                                &pal,
                            )
                        });
                        row.col(|ui| {
                            if let Some(n) = p.net_bps() {
                                heat_cell(
                                    ui,
                                    &fmt_bits(n * 8.0),
                                    (n * 8.0 / 20e6) as f32,
                                    Resource::Network,
                                    &pal,
                                )
                            }
                        });
                        row.col(|ui| {
                            if has_gpu {
                                heat_cell(ui, &fmt_pct(p.gpu), p.gpu / 40.0, Resource::Gpu, &pal)
                            }
                        });
                        let resp = row.response();
                        resp.context_menu(|ui| {
                            if ui.button(tr("End task")).clicked() {
                                env.actions.push(Action::EndProcesses {
                                    pids: vec![(p.pid, p.name.to_string())],
                                    tree: false,
                                    confirm: false,
                                });
                                ui.close();
                            }
                            if ui.button(tr("Go to details")).clicked() {
                                env.actions.push(Action::GoToDetails(p.key()));
                                ui.close();
                            }
                            if ui
                                .add_enabled(
                                    !p.exe.is_empty(),
                                    egui::Button::new(tr("Open file location")),
                                )
                                .clicked()
                            {
                                env.actions.push(Action::OpenLocation(p.exe.to_string()));
                                ui.close();
                            }
                        });
                    }
                });
            });

        if let Some(id) = toggle {
            if !self.expanded.remove(&id) {
                self.expanded.insert(id);
            }
            self.dirty = true;
        }
        if let Some(id) = clicked {
            self.selected = Some(id);
        }
    }
}
