//! App history page: resource use per application, accumulated while this program runs.

use super::widgets::{cell_text, fmt_bytes, fmt_cpu_time, fmt_time, right_text};
use super::{Action, Env, ci_cmp, header_cell, matches, toggle_sort};
use crate::i18n::{tr, trf};
use eframe::egui::{self, Sense, Ui};
use egui_extras::{Column, TableBuilder};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Col {
    Name,
    Cpu,
    Network,
    Read,
    Write,
}

pub struct State {
    sort: (Col, bool),
    order: Vec<String>,
    built_for: usize,
    dirty: bool,
    last_search: String,
}

impl Default for State {
    fn default() -> Self {
        Self {
            sort: (Col::Cpu, true),
            order: Vec::new(),
            built_for: 0,
            dirty: true,
            last_search: String::new(),
        }
    }
}

impl State {
    pub fn toolbar(&mut self, ui: &mut Ui, env: &mut Env) {
        if ui.button(tr("Delete usage history")).clicked() {
            env.actions.push(Action::ClearHistory);
        }
    }

    pub fn show(&mut self, ui: &mut Ui, env: &mut Env) {
        let pal = env.pal;
        let hist = &env.snap.history;
        let stamp = Arc::as_ptr(hist) as usize;
        if self.dirty || self.built_for != stamp || self.last_search != env.search {
            self.last_search = env.search.to_string();
            let mut names: Vec<&String> = hist
                .apps
                .keys()
                .filter(|n| matches(n, env.search))
                .collect();
            let (col, desc) = self.sort;
            names.sort_by(|a, b| {
                let (x, y) = (&hist.apps[*a], &hist.apps[*b]);
                let ord = match col {
                    Col::Name => ci_cmp(a, b),
                    Col::Cpu => x.cpu_ms.cmp(&y.cpu_ms),
                    Col::Network => x.net_bytes.cmp(&y.net_bytes),
                    Col::Read => x.disk_read.cmp(&y.disk_read),
                    Col::Write => x.disk_write.cmp(&y.disk_write),
                };
                let ord = if desc { ord.reverse() } else { ord };
                ord.then_with(|| ci_cmp(a, b))
            });
            self.order = names.into_iter().cloned().collect();
            self.built_for = stamp;
            self.dirty = false;
        }

        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(trf(
                    "Resource use recorded since {0} while Rust Task Manager was running.",
                    &[&(fmt_time(hist.since_unix))],
                ))
                .color(pal.text_dim),
            );
        });

        let order = &self.order;
        let sort = self.sort;
        let sorted = |c: Col| if sort.0 == c { Some(sort.1) } else { None };
        let mut sort_click = None;
        let tracing = env.snap.net_tracing;

        TableBuilder::new(ui)
            .id_salt("history")
            .striped(true)
            .resizable(true)
            .sense(Sense::hover())
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::remainder().at_least(240.0).clip(true))
            .column(Column::initial(110.0).at_least(70.0))
            .column(Column::initial(110.0).at_least(70.0))
            .column(Column::initial(110.0).at_least(70.0))
            .column(Column::initial(110.0).at_least(70.0))
            .min_scrolled_height(0.0)
            .header(28.0, |mut h| {
                for (label, col, right) in [
                    (tr("Name"), Col::Name, false),
                    (tr("CPU time"), Col::Cpu, true),
                    (tr("Network"), Col::Network, true),
                    (tr("Disk read"), Col::Read, true),
                    (tr("Disk written"), Col::Write, true),
                ] {
                    h.col(|ui| {
                        if header_cell(ui, &pal, label, None, right, sorted(col)) {
                            sort_click = Some(col);
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(24.0, order.len(), |mut row| {
                    let name = &order[row.index()];
                    let Some(u) = hist.apps.get(name) else {
                        for _ in 0..5 {
                            row.col(|_| {});
                        }
                        return;
                    };
                    row.col(|ui| {
                        ui.add_space(6.0);
                        env.icons.show(ui, &u.exe, &pal);
                        cell_text(ui, name, pal.text);
                    });
                    row.col(|ui| right_text(ui, &fmt_cpu_time(u.cpu_ms), pal.text));
                    row.col(|ui| {
                        if tracing || u.net_bytes > 0 {
                            right_text(ui, &fmt_bytes(u.net_bytes), pal.text)
                        }
                    });
                    row.col(|ui| right_text(ui, &fmt_bytes(u.disk_read), pal.text));
                    row.col(|ui| right_text(ui, &fmt_bytes(u.disk_write), pal.text));
                });
            });

        if let Some(col) = sort_click {
            toggle_sort(&mut self.sort, col, col != Col::Name);
            self.dirty = true;
        }
    }
}
