//! Services page.

use super::widgets::{cell_text, right_text, status_label};
use super::{Action, Env, ci_cmp, header_cell, matches, toggle_sort};
use crate::i18n::{tr, trf};
use crate::model::{Service, ServiceState};
use eframe::egui::{self, Sense, Ui};
use egui_extras::{Column, TableBuilder};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Col {
    Name,
    Pid,
    Description,
    Status,
    Group,
    Startup,
}

pub struct State {
    sort: (Col, bool),
    pub selected: Option<Arc<str>>,
    pub reveal: bool,
    order: Vec<usize>,
    built_for: usize,
    dirty: bool,
    last_search: String,
}

impl Default for State {
    fn default() -> Self {
        Self {
            sort: (Col::Name, false),
            selected: None,
            reveal: false,
            order: Vec::new(),
            built_for: 0,
            dirty: true,
            last_search: String::new(),
        }
    }
}

impl State {
    fn selected_service<'a>(&self, env: &'a Env) -> Option<&'a Service> {
        let name = self.selected.as_ref()?;
        env.snap.services.iter().find(|s| s.name == *name)
    }

    pub fn toolbar(&mut self, ui: &mut Ui, env: &mut Env) {
        let sel = self.selected_service(env);
        let running = sel
            .map(|s| s.state == ServiceState::Running && s.can_stop)
            .unwrap_or(false);
        let stopped = sel
            .map(|s| s.state == ServiceState::Stopped)
            .unwrap_or(false);
        let name = sel.map(|s| s.name.to_string());
        if ui
            .button(tr("Open Services"))
            .on_hover_text(tr("Open the Windows Services console"))
            .clicked()
        {
            env.actions.push(Action::OpenServicesConsole);
        }
        if ui
            .add_enabled(running, egui::Button::new(tr("Restart")))
            .clicked()
        {
            env.actions
                .push(Action::ServiceRestart(name.clone().unwrap_or_default()));
        }
        if ui
            .add_enabled(running, egui::Button::new(tr("Stop")))
            .clicked()
        {
            env.actions
                .push(Action::ServiceStop(name.clone().unwrap_or_default()));
        }
        if ui
            .add_enabled(stopped, egui::Button::new(tr("Start")))
            .clicked()
        {
            env.actions
                .push(Action::ServiceStart(name.unwrap_or_default()));
        }
    }

    pub fn show(&mut self, ui: &mut Ui, env: &mut Env) {
        let services = &env.snap.services;
        // The list is shared between samples; its address changes only when it was re-read.
        let stamp = Arc::as_ptr(services) as usize;
        if self.dirty || self.built_for != stamp || self.last_search != env.search {
            self.last_search = env.search.to_string();
            let needle = env.search;
            let mut order: Vec<usize> = (0..services.len())
                .filter(|&i| {
                    let s = &services[i];
                    needle.is_empty()
                        || matches(&s.name, needle)
                        || matches(&s.display, needle)
                        || matches(&s.group, needle)
                        || (s.pid != 0 && s.pid.to_string().contains(needle))
                })
                .collect();
            let (col, desc) = self.sort;
            order.sort_by(|&a, &b| {
                let (x, y) = (&services[a], &services[b]);
                let ord = match col {
                    Col::Name => ci_cmp(&x.name, &y.name),
                    Col::Pid => x.pid.cmp(&y.pid),
                    Col::Description => ci_cmp(&x.display, &y.display),
                    Col::Status => x.state.label().cmp(y.state.label()),
                    Col::Group => ci_cmp(&x.group, &y.group),
                    Col::Startup => x.start_type.cmp(&y.start_type),
                };
                let ord = if desc { ord.reverse() } else { ord };
                ord.then_with(|| ci_cmp(&x.name, &y.name))
            });
            self.order = order;
            self.built_for = stamp;
            self.dirty = false;
        }

        if self.order.is_empty() && !env.search.is_empty() {
            super::nothing_matches(ui, env);
            return;
        }
        let pal = env.pal;
        let order = &self.order;
        let selected = self.selected.clone();
        let sort = self.sort;
        let sorted = |c: Col| if sort.0 == c { Some(sort.1) } else { None };
        let mut sort_click = None;
        let mut clicked: Option<Arc<str>> = None;

        let mut table = TableBuilder::new(ui)
            .id_salt("services")
            .striped(true)
            .resizable(true)
            .sense(Sense::click())
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::initial(210.0).at_least(80.0).clip(true))
            .column(Column::initial(70.0).at_least(48.0))
            .column(Column::remainder().at_least(180.0).clip(true))
            .column(Column::initial(100.0).at_least(60.0).clip(true))
            .column(Column::initial(170.0).at_least(60.0).clip(true))
            .column(Column::initial(100.0).at_least(60.0).clip(true))
            .min_scrolled_height(0.0);
        if self.reveal {
            if let Some(sel) = &selected
                && let Some(pos) = order.iter().position(|&i| services[i].name == *sel)
            {
                table = table.scroll_to_row(pos, Some(egui::Align::Center));
            }
            self.reveal = false;
        }

        table
            .header(28.0, |mut h| {
                for (label, col, right) in [
                    (tr("Name"), Col::Name, false),
                    ("PID", Col::Pid, true),
                    (tr("Description"), Col::Description, false),
                    (tr("Status"), Col::Status, false),
                    (tr("Group"), Col::Group, false),
                    (tr("Startup type"), Col::Startup, false),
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
                    let s = &services[order[row.index()]];
                    row.set_selected(selected.as_ref() == Some(&s.name));
                    row.col(|ui| {
                        ui.add_space(6.0);
                        cell_text(ui, &s.name, pal.text);
                    });
                    row.col(|ui| {
                        if s.pid != 0 {
                            right_text(ui, &s.pid.to_string(), pal.text);
                        }
                    });
                    row.col(|ui| {
                        let r = ui.add(
                            egui::Label::new(egui::RichText::new(&*s.display).color(pal.text))
                                .truncate(),
                        );
                        if !s.description.is_empty() {
                            r.on_hover_text(&*s.description);
                        }
                    });
                    row.col(|ui| {
                        let color = match s.state {
                            ServiceState::Running => pal.good,
                            ServiceState::Stopped => pal.axis,
                            _ => pal.warning,
                        };
                        status_label(ui, color, tr(s.state.label()), pal.text);
                    });
                    row.col(|ui| cell_text(ui, &s.group, pal.text));
                    row.col(|ui| cell_text(ui, tr(&s.start_type), pal.text));

                    let resp = row.response();
                    if resp.clicked() || resp.secondary_clicked() {
                        clicked = Some(s.name.clone());
                    }
                    resp.context_menu(|ui| {
                        let name = s.name.to_string();
                        if ui
                            .add_enabled(
                                s.state == ServiceState::Stopped,
                                egui::Button::new(tr("Start")),
                            )
                            .clicked()
                        {
                            env.actions.push(Action::ServiceStart(name.clone()));
                            ui.close();
                        }
                        if ui
                            .add_enabled(
                                s.state == ServiceState::Running && s.can_stop,
                                egui::Button::new(tr("Stop")),
                            )
                            .clicked()
                        {
                            env.actions.push(Action::ServiceStop(name.clone()));
                            ui.close();
                        }
                        if ui
                            .add_enabled(
                                s.state == ServiceState::Running && s.can_stop,
                                egui::Button::new(tr("Restart")),
                            )
                            .clicked()
                        {
                            env.actions.push(Action::ServiceRestart(name.clone()));
                            ui.close();
                        }
                        ui.separator();
                        if ui.button(tr("Open Services")).clicked() {
                            env.actions.push(Action::OpenServicesConsole);
                            ui.close();
                        }
                        if ui.button(tr("Search online")).clicked() {
                            env.actions.push(Action::SearchOnline(trf(
                                "{0} {1} service",
                                &[&s.name, &s.display],
                            )));
                            ui.close();
                        }
                        if ui
                            .add_enabled(s.pid != 0, egui::Button::new(tr("Go to details")))
                            .clicked()
                        {
                            if let Some(p) = env.snap.procs.iter().find(|p| p.pid == s.pid) {
                                env.actions.push(Action::GoToDetails(p.key()));
                            }
                            ui.close();
                        }
                    });
                });
            });

        if let Some(col) = sort_click {
            toggle_sort(&mut self.sort, col, false);
            self.dirty = true;
        }
        if let Some(name) = clicked {
            self.selected = Some(name);
        }
    }
}
