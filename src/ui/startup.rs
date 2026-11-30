//! Startup apps page.

use super::widgets::{cell_text, status_label};
use super::{Action, Env, ci_cmp, header_cell, matches, toggle_sort};
use crate::i18n::{tr, trf};
use crate::model::StartupItem;
use eframe::egui::{self, Sense, Ui};
use egui_extras::{Column, TableBuilder};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Col {
    Name,
    Publisher,
    Status,
    Kind,
    Command,
}

pub struct State {
    sort: (Col, bool),
    /// (key, source label) of the selected item.
    selected: Option<(String, &'static str)>,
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
            order: Vec::new(),
            built_for: 0,
            dirty: true,
            last_search: String::new(),
        }
    }
}

impl State {
    fn selected_item<'a>(&self, env: &'a Env) -> Option<&'a StartupItem> {
        let (key, src) = self.selected.as_ref()?;
        env.snap
            .startup
            .items
            .iter()
            .find(|i| &i.key == key && i.source.label() == *src)
    }

    pub fn toolbar(&mut self, ui: &mut Ui, env: &mut Env) {
        let sel = self.selected_item(env).cloned();
        if ui.button(tr("Refresh")).clicked() {
            env.actions.push(Action::StartupSet(placeholder(), true));
        }
        let enabled = sel.as_ref().map(|i| i.enabled);
        if ui
            .add_enabled(enabled == Some(true), egui::Button::new(tr("Disable")))
            .clicked()
            && let Some(i) = sel.clone()
        {
            env.actions.push(Action::StartupSet(i, false));
        }
        if ui
            .add_enabled(enabled == Some(false), egui::Button::new(tr("Enable")))
            .clicked()
            && let Some(i) = sel
        {
            env.actions.push(Action::StartupSet(i, true));
        }
    }

    pub fn show(&mut self, ui: &mut Ui, env: &mut Env) {
        let pal = env.pal;
        let info = &env.snap.startup;
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            if let Some(ms) = info.bios_time_ms {
                ui.label(
                    egui::RichText::new(trf(
                        "Last BIOS time: {0} seconds",
                        &[&format!("{:.1}", ms as f64 / 1000.0)],
                    ))
                    .color(pal.text_dim),
                );
            }
            if !info.loaded {
                ui.label(
                    egui::RichText::new(tr("Reading startup entries\u{2026}")).color(pal.text_dim),
                );
            }
        });

        let stamp = std::sync::Arc::as_ptr(info) as usize;
        if self.dirty || self.built_for != stamp || self.last_search != env.search {
            self.last_search = env.search.to_string();
            let needle = env.search;
            let mut order: Vec<usize> = (0..info.items.len())
                .filter(|&i| {
                    let it = &info.items[i];
                    needle.is_empty()
                        || matches(&it.name, needle)
                        || matches(&it.publisher, needle)
                        || matches(&it.command, needle)
                })
                .collect();
            let (col, desc) = self.sort;
            order.sort_by(|&a, &b| {
                let (x, y) = (&info.items[a], &info.items[b]);
                let ord = match col {
                    Col::Name => ci_cmp(&x.name, &y.name),
                    Col::Publisher => ci_cmp(&x.publisher, &y.publisher),
                    Col::Status => x.enabled.cmp(&y.enabled),
                    Col::Kind => x.source.label().cmp(y.source.label()),
                    Col::Command => ci_cmp(&x.command, &y.command),
                };
                if desc { ord.reverse() } else { ord }
            });
            self.order = order;
            self.built_for = stamp;
            self.dirty = false;
        }
        let order = &self.order;

        if info.loaded && info.items.is_empty() {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(tr("No programs are set to start with Windows."))
                        .color(pal.text_dim),
                );
            });
            return;
        }

        let sort = self.sort;
        let sorted = |c: Col| if sort.0 == c { Some(sort.1) } else { None };
        let selected = self.selected.clone();
        let mut sort_click = None;
        let mut clicked = None;

        TableBuilder::new(ui)
            .id_salt("startup")
            .striped(true)
            .resizable(true)
            .sense(Sense::click())
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::initial(220.0).at_least(120.0).clip(true))
            .column(Column::initial(160.0).at_least(80.0).clip(true))
            .column(Column::initial(92.0).at_least(70.0).clip(true))
            .column(Column::initial(190.0).at_least(80.0).clip(true))
            .column(Column::remainder().at_least(110.0).clip(true))
            .min_scrolled_height(0.0)
            .header(28.0, |mut h| {
                for (label, col) in [
                    (tr("Name"), Col::Name),
                    (tr("Publisher"), Col::Publisher),
                    (tr("Status"), Col::Status),
                    (tr("Startup type"), Col::Kind),
                    (tr("Command line"), Col::Command),
                ] {
                    h.col(|ui| {
                        if header_cell(ui, &pal, label, None, false, sorted(col)) {
                            sort_click = Some(col);
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(26.0, order.len(), |mut row| {
                    let it = &info.items[order[row.index()]];
                    let is_sel = selected
                        .as_ref()
                        .map(|(k, s)| k == &it.key && *s == it.source.label())
                        .unwrap_or(false);
                    row.set_selected(is_sel);
                    row.col(|ui| {
                        ui.add_space(6.0);
                        env.icons.show(ui, &it.target, &pal);
                        cell_text(ui, &it.name, pal.text);
                    });
                    row.col(|ui| cell_text(ui, &it.publisher, pal.text));
                    row.col(|ui| {
                        if it.enabled {
                            status_label(ui, pal.good, tr("Enabled"), pal.text);
                        } else {
                            status_label(ui, pal.axis, tr("Disabled"), pal.text_dim);
                        }
                    });
                    row.col(|ui| cell_text(ui, tr(it.source.label()), pal.text));
                    row.col(|ui| {
                        ui.add(
                            egui::Label::new(egui::RichText::new(&it.command).color(pal.text_dim))
                                .truncate(),
                        )
                        .on_hover_text(&it.command);
                    });
                    let resp = row.response();
                    if resp.clicked() || resp.secondary_clicked() {
                        clicked = Some((it.key.clone(), it.source.label()));
                    }
                    resp.context_menu(|ui| {
                        if ui
                            .button(if it.enabled {
                                tr("Disable")
                            } else {
                                tr("Enable")
                            })
                            .clicked()
                        {
                            env.actions
                                .push(Action::StartupSet(it.clone(), !it.enabled));
                            ui.close();
                        }
                        ui.separator();
                        if ui
                            .add_enabled(
                                !it.target.is_empty(),
                                egui::Button::new(tr("Open file location")),
                            )
                            .clicked()
                        {
                            env.actions.push(Action::OpenLocation(it.target.clone()));
                            ui.close();
                        }
                        if ui.button(tr("Search online")).clicked() {
                            env.actions.push(Action::SearchOnline(format!(
                                "{} {}",
                                it.name, it.publisher
                            )));
                            ui.close();
                        }
                        if ui
                            .add_enabled(!it.target.is_empty(), egui::Button::new(tr("Properties")))
                            .clicked()
                        {
                            env.actions.push(Action::Properties(it.target.clone()));
                            ui.close();
                        }
                        if ui.button(tr("Copy command line")).clicked() {
                            env.actions.push(Action::Copy(it.command.clone()));
                            ui.close();
                        }
                    });
                });
            });

        if let Some(col) = sort_click {
            toggle_sort(&mut self.sort, col, false);
            self.dirty = true;
        }
        if let Some(sel) = clicked {
            self.selected = Some(sel);
        }
    }
}

/// An item with an empty key means "just reload the list".
fn placeholder() -> StartupItem {
    StartupItem {
        key: String::new(),
        name: String::new(),
        publisher: String::new(),
        command: String::new(),
        target: String::new(),
        source: crate::model::StartupSource::RegistryUser,
        enabled: true,
    }
}
