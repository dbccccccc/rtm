//! User interface. Pages draw from an immutable snapshot and queue [`Action`]s; nothing in here
//! talks to the operating system while a frame is being laid out.

pub mod csv;
pub mod details;
pub mod history;
pub mod icons;
pub mod performance;
pub mod processes;
pub mod services;
pub mod settings_page;
pub mod startup;
pub mod theme;
pub mod users;
pub mod widgets;

pub use csv::build_csv;

use crate::model::{Priority, ProcKey, Snapshot, StartupItem};
use crate::settings::Settings;

/// Something the user asked for. Collected while drawing, executed after the frame is built.
#[derive(Clone, Debug)]
pub enum Action {
    EndProcesses {
        pids: Vec<(u32, String)>,
        tree: bool,
        confirm: bool,
    },
    /// Force-end processes immediately without confirmation (e.g. `Shift+Delete`).
    EndTaskForce(Vec<(u32, String)>),
    SetPriority(u32, Priority),
    AffinityDialog(u32, String),
    Efficiency {
        pids: Vec<(u32, String)>,
        on: bool,
    },
    Suspend(u32),
    Resume(u32),
    Dump(u32, String),
    SwitchTo(isize),
    OpenLocation(String),
    Properties(String),
    SearchOnline(String),
    Copy(String),
    GoToDetails(ProcKey),
    GoToServices(u32),
    ServiceStart(String),
    ServiceStop(String),
    ServiceRestart(String),
    OpenServicesConsole,
    StartupSet(StartupItem, bool),
    Disconnect(u32),
    SignOff(u32, String),
    SendMessageDialog(u32, String),
    RunTaskDialog,
    ShowPerformance(performance::PerfSel),
    ClearHistory,
    SettingsChanged,
    ReplaceTaskManager(bool),
    RestartElevated,
    /// Restart the current session's Windows desktop shell (`explorer.exe`).
    RestartExplorer,
    /// Save CSV content via a native Save File dialog.
    ExportCsv {
        default_name: String,
        content: String,
    },
    RefreshNow,
    ClearFilter,
    ShowShortcuts,
    DismissWelcome,
    /// Show the first-run card again (and go to the page it lives on).
    ShowWelcome,
    /// "Not now" on the reminder to use this as the Task Manager.
    DismissTakeoverPrompt,
    SetAutostart(bool),
    Install,
    Uninstall,
    Quit,
}

/// What every page gets to draw with.
pub struct Env<'a> {
    pub snap: &'a Snapshot,
    pub pal: theme::Palette,
    pub icons: &'a mut icons::IconCache,
    pub settings: &'a mut Settings,
    pub actions: &'a mut Vec<Action>,
    /// Lower-cased search text ("" = no filter).
    pub search: &'a str,
    pub elevated: bool,
}

/// Sort direction toggle used by all tables: click the active column to flip it.
pub fn toggle_sort<C: PartialEq + Copy>(sort: &mut (C, bool), col: C, default_desc: bool) {
    if sort.0 == col {
        sort.1 = !sort.1;
    } else {
        *sort = (col, default_desc);
    }
}

/// Clickable column header with a sort arrow, returning the underlying [`eframe::egui::Response`]
/// so callers can attach right-click context menus or hover tooltips. `top` is an optional summary
/// line (e.g. "12%").
pub fn header_cell_resp(
    ui: &mut eframe::egui::Ui,
    pal: &theme::Palette,
    label: &str,
    top: Option<&str>,
    right_align: bool,
    sorted: Option<bool>,
) -> eframe::egui::Response {
    use eframe::egui::{Align2, FontId, Sense, pos2};
    let rect = ui.max_rect();
    let resp = ui.interact(rect, ui.scope_id().with(label), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, 3.0, pal.hover);
    }
    let (x, align_top, align_bottom) = if right_align {
        (rect.right() - 8.0, Align2::RIGHT_TOP, Align2::RIGHT_BOTTOM)
    } else {
        (rect.left() + 6.0, Align2::LEFT_TOP, Align2::LEFT_BOTTOM)
    };
    if let Some(top) = top {
        ui.painter().text(
            pos2(x, rect.top() + 3.0),
            align_top,
            top,
            FontId::new(15.0, theme::semibold()),
            pal.text,
        );
    }
    let text_rect = ui.painter().text(
        pos2(x, rect.bottom() - 5.0),
        align_bottom,
        label,
        FontId::proportional(12.5),
        if sorted.is_some() {
            pal.text
        } else {
            pal.text_dim
        },
    );
    // Sort direction, drawn rather than typed so it does not depend on the font.
    if let Some(desc) = sorted {
        let cx = if right_align {
            text_rect.left() - 9.0
        } else {
            text_rect.right() + 9.0
        };
        let cy = text_rect.center().y + 0.5;
        let (tip, base) = if desc {
            (cy + 3.5, cy - 3.5)
        } else {
            (cy - 3.5, cy + 3.5)
        };
        let stroke = eframe::egui::Stroke::new(1.3, pal.text);
        ui.painter()
            .line_segment([pos2(cx, base), pos2(cx, tip)], stroke);
        let wing = if desc { -3.0 } else { 3.0 };
        ui.painter()
            .line_segment([pos2(cx - 3.0, tip + wing), pos2(cx, tip)], stroke);
        ui.painter()
            .line_segment([pos2(cx + 3.0, tip + wing), pos2(cx, tip)], stroke);
    }
    resp
}

/// Clickable column header with a sort arrow. `top` is an optional summary line (e.g. "12%").
pub fn header_cell(
    ui: &mut eframe::egui::Ui,
    pal: &theme::Palette,
    label: &str,
    top: Option<&str>,
    right_align: bool,
    sorted: Option<bool>,
) -> bool {
    header_cell_resp(ui, pal, label, top, right_align, sorted).clicked()
}

/// Case-insensitive "contains" against an already lower-cased needle, without allocating for
/// ASCII haystacks.
pub fn matches(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_ascii() {
        let h = haystack.as_bytes();
        let n = needle_lower.as_bytes();
        if n.len() > h.len() {
            return false;
        }
        h.windows(n.len())
            .any(|w| w.iter().zip(n).all(|(a, b)| a.to_ascii_lowercase() == *b))
    } else {
        haystack.to_lowercase().contains(needle_lower)
    }
}

/// Case-insensitive ordering without allocating (used by table sorts).
pub fn ci_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering::{Equal, Greater, Less};
    let mut x = a.chars().flat_map(char::to_lowercase);
    let mut y = b.chars().flat_map(char::to_lowercase);
    loop {
        match (x.next(), y.next()) {
            (None, None) => return Equal,
            (None, _) => return Less,
            (_, None) => return Greater,
            (Some(p), Some(q)) => {
                let o = p.cmp(&q);
                if o != Equal {
                    return o;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Ordering;

    #[test]
    fn filter_matching_ignores_case() {
        assert!(matches("Chrome.exe", "chrome"));
        assert!(matches("anything", ""));
        assert!(!matches("svchost.exe", "chrome"));
        assert!(matches("Über App", "über"));
    }

    #[test]
    fn case_insensitive_order() {
        assert_eq!(ci_cmp("alpha", "Beta"), Ordering::Less);
        assert_eq!(ci_cmp("Zed", "apple"), Ordering::Greater);
        assert_eq!(ci_cmp("same", "SAME"), Ordering::Equal);
        assert_eq!(ci_cmp("ab", "abc"), Ordering::Less);
    }

    #[test]
    fn sort_toggle() {
        let mut sort = (1, false);
        toggle_sort(&mut sort, 1, true);
        assert_eq!(sort, (1, true));
        toggle_sort(&mut sort, 2, true);
        assert_eq!(sort, (2, true));
    }

    #[test]
    fn formatting() {
        use widgets::*;
        assert_eq!(fmt_mem(512 * 1024 * 1024), "512.0 MB");
        assert_eq!(fmt_bytes(1536 * 1024 * 1024), "1.5 GB");
        assert_eq!(fmt_bits(2_500_000.0), "2.5 Mbps");
        assert_eq!(fmt_rate(0.0), "0 MB/s");
        assert_eq!(fmt_cpu_time(3_725_000), "1:02:05");
        assert_eq!(fmt_uptime(90_061), "1:01:01:01");
        assert_eq!(nice_max(37.0, 1.0), 50.0);
        assert_eq!(nice_max(0.0, 100.0), 100.0);
        assert_eq!(details::group_thousands(1_234_567), "1,234,567");
        assert_eq!(details::group_thousands(999), "999");
    }
}

/// Shown instead of an empty table when the filter hides everything.
pub fn nothing_matches(ui: &mut eframe::egui::Ui, env: &mut Env) {
    ui.add_space(28.0);
    ui.vertical_centered(|ui| {
        ui.label(
            eframe::egui::RichText::new(crate::i18n::trf(
                "Nothing matches \u{201c}{0}\u{201d}.",
                &[&env.search],
            ))
            .color(env.pal.text_dim),
        );
        ui.add_space(4.0);
        if ui.button(crate::i18n::tr("Clear filter")).clicked() {
            env.actions.push(Action::ClearFilter);
        }
    });
}
