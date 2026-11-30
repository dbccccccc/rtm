//! Shared drawing helpers: number formatting, graphs, heat cells, hand-drawn navigation glyphs.

use super::theme::{Palette, Resource, semibold};
use crate::model::HISTORY_LEN;
use crate::settings::Tab;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Mesh, Painter, Pos2, Rect, Response, RichText,
    Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

// ---------------------------------------------------------------------------------------------
// Formatting
// ---------------------------------------------------------------------------------------------

pub fn fmt_bytes(b: u64) -> String {
    const KB: f64 = 1024.0;
    let v = b as f64;
    if v < KB * KB {
        format!("{:.0} KB", v / KB)
    } else if v < KB * KB * KB {
        format!("{:.1} MB", v / (KB * KB))
    } else if v < KB * KB * KB * KB {
        format!("{:.1} GB", v / (KB * KB * KB))
    } else {
        format!("{:.2} TB", v / (KB * KB * KB * KB))
    }
}

/// Memory column: Task Manager style, always in MB below 1 GB.
pub fn fmt_mem(b: u64) -> String {
    let mb = b as f64 / 1_048_576.0;
    if mb >= 10_240.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{mb:.1} MB")
    }
}

pub fn fmt_rate(bytes_per_sec: f64) -> String {
    let mb = bytes_per_sec / 1_048_576.0;
    if mb >= 0.05 {
        format!("{mb:.1} MB/s")
    } else if bytes_per_sec >= 51.2 {
        format!("{:.1} KB/s", bytes_per_sec / 1024.0)
    } else {
        "0 MB/s".to_string()
    }
}

/// Network throughput in bits per second.
pub fn fmt_bits(bits_per_sec: f64) -> String {
    if bits_per_sec >= 1e9 {
        format!("{:.1} Gbps", bits_per_sec / 1e9)
    } else if bits_per_sec >= 1e6 {
        format!("{:.1} Mbps", bits_per_sec / 1e6)
    } else if bits_per_sec >= 50.0 {
        format!("{:.1} Kbps", bits_per_sec / 1e3)
    } else {
        "0 Kbps".to_string()
    }
}

pub fn fmt_pct(v: f32) -> String {
    if v > 0.0 && v < 0.05 {
        "0%".to_string()
    } else if v < 10.0 {
        format!("{v:.1}%")
    } else {
        format!("{v:.0}%")
    }
}

/// `d:hh:mm:ss` (up time).
pub fn fmt_uptime(secs: u64) -> String {
    format!(
        "{}:{:02}:{:02}:{:02}",
        secs / 86_400,
        (secs / 3600) % 24,
        (secs / 60) % 60,
        secs % 60
    )
}

/// `h:mm:ss` (CPU time).
pub fn fmt_cpu_time(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

/// Local date and time from Unix seconds (no chrono dependency: convert via the Win32 API).
pub fn fmt_time(unix: i64) -> String {
    crate::sys::util::local_time_string(unix)
}

// ---------------------------------------------------------------------------------------------
// Graphs
// ---------------------------------------------------------------------------------------------

/// Sampling interval in milliseconds; set once per frame so graphs can label their time axis.
pub static SAMPLE_INTERVAL_MS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(1000);

fn fmt_span(secs: f64) -> String {
    if secs >= 120.0 {
        crate::i18n::trf("{0} minutes", &[&format!("{:.0}", secs / 60.0)])
    } else if secs.fract().abs() < 0.05 {
        crate::i18n::trf("{0} seconds", &[&format!("{secs:.0}")])
    } else {
        crate::i18n::trf("{0} seconds", &[&format!("{secs:.1}")])
    }
}

/// Time covered by a full graph, e.g. "60 seconds".
pub fn span_label() -> String {
    let ms = SAMPLE_INTERVAL_MS.load(std::sync::atomic::Ordering::Relaxed) as f64;
    fmt_span(ms * HISTORY_LEN as f64 / 1000.0)
}

pub struct Series<'a> {
    pub data: &'a [f32],
    pub color: Color32,
    pub fill: bool,
    pub dashed: bool,
    pub label: &'a str,
}

pub struct Graph<'a> {
    pub series: Vec<Series<'a>>,
    /// Top of the y axis. `None` = scale to the data (rounded up to a "nice" value).
    pub max: Option<f32>,
    pub format: &'a dyn Fn(f32) -> String,
    pub grid: bool,
}

/// Round up to 1, 2, 5 x 10^n so the axis top does not jitter with every sample.
pub fn nice_max(v: f32, floor: f32) -> f32 {
    let v = v.max(floor);
    let exp = v.log10().floor();
    let base = 10f32.powf(exp);
    let m = v / base;
    let nice = if m <= 1.0 {
        1.0
    } else if m <= 2.0 {
        2.0
    } else if m <= 5.0 {
        5.0
    } else {
        10.0
    };
    nice * base
}

impl Graph<'_> {
    pub fn scale_max(&self, floor: f32) -> f32 {
        match self.max {
            Some(m) => m,
            None => {
                let peak = self
                    .series
                    .iter()
                    .flat_map(|s| s.data.iter().copied())
                    .fold(0.0f32, f32::max);
                nice_max(peak, floor)
            }
        }
    }

    /// Draw the graph into `size` and return its response (hovering shows the value under the pointer).
    pub fn show(&self, ui: &mut Ui, size: Vec2, pal: &Palette) -> Response {
        let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
        if !ui.is_rect_visible(rect) {
            return resp;
        }
        let painter = ui.painter_at(rect);
        let max = self.scale_max(1.0).max(f32::MIN_POSITIVE);
        painter.rect_filled(rect, CornerRadius::same(4), pal.surface);

        if self.grid {
            let stroke = Stroke::new(1.0, pal.grid);
            for i in 1..4 {
                let y = rect.top() + rect.height() * i as f32 / 4.0;
                painter.hline(rect.x_range(), y.round() + 0.5, stroke);
            }
            for i in 1..6 {
                let x = rect.left() + rect.width() * i as f32 / 6.0;
                painter.vline(x.round() + 0.5, rect.y_range(), stroke);
            }
        }

        let step = rect.width() / (HISTORY_LEN - 1) as f32;
        let point = |i_from_right: usize, v: f32| -> Pos2 {
            let x = rect.right() - i_from_right as f32 * step;
            let y = rect.bottom() - (v / max).clamp(0.0, 1.0) * (rect.height() - 2.0) - 1.0;
            pos2(x, y)
        };

        for s in &self.series {
            let n = s.data.len().min(HISTORY_LEN);
            if n < 2 {
                continue;
            }
            let data = &s.data[s.data.len() - n..];
            let pts: Vec<Pos2> = data
                .iter()
                .enumerate()
                .map(|(i, v)| point(n - 1 - i, *v))
                .collect();
            if s.fill {
                // The area under a curve is not convex, so it is built as a triangle strip.
                let fill = s.color.gamma_multiply(if pal.dark { 0.22 } else { 0.16 });
                let mut mesh = Mesh::default();
                for p in &pts {
                    mesh.colored_vertex(*p, fill);
                    mesh.colored_vertex(pos2(p.x, rect.bottom()), fill);
                }
                for i in 0..(pts.len() as u32 - 1) {
                    let a = i * 2;
                    mesh.add_triangle(a, a + 1, a + 2);
                    mesh.add_triangle(a + 1, a + 3, a + 2);
                }
                painter.add(Shape::mesh(mesh));
            }
            let stroke = Stroke::new(if self.grid { 2.0 } else { 1.5 }, s.color);
            if s.dashed {
                painter.extend(Shape::dashed_line(&pts, stroke, 5.0, 4.0));
            } else {
                painter.add(Shape::line(pts, stroke));
            }
        }
        painter.rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(1.0, pal.axis),
            StrokeKind::Inside,
        );

        // Hover layer: crosshair plus the values at that moment.
        if let Some(pos) = resp.hover_pos() {
            let from_right = ((rect.right() - pos.x) / step)
                .round()
                .clamp(0.0, (HISTORY_LEN - 1) as f32) as usize;
            let x = rect.right() - from_right as f32 * step;
            painter.vline(x, rect.y_range(), Stroke::new(1.0, pal.text_dim));
            let mut lines: Vec<(Color32, String)> = Vec::new();
            for s in &self.series {
                if let Some(idx) = s.data.len().checked_sub(from_right + 1) {
                    let v = s.data[idx];
                    painter.circle(
                        point(from_right, v),
                        3.5,
                        s.color,
                        Stroke::new(2.0, pal.surface),
                    );
                    let text = if s.label.is_empty() {
                        (self.format)(v)
                    } else {
                        format!("{}  {}", s.label, (self.format)(v))
                    };
                    lines.push((s.color, text));
                }
            }
            let ms = SAMPLE_INTERVAL_MS.load(std::sync::atomic::Ordering::Relaxed) as f64;
            let when = if from_right == 0 {
                crate::i18n::tr("now").to_string()
            } else {
                crate::i18n::trf("{0} ago", &[&fmt_span(from_right as f64 * ms / 1000.0)])
            };
            if lines.is_empty() {
                return resp; // nothing was recorded that far back yet
            }
            resp.clone().on_hover_ui_at_pointer(|ui| {
                ui.label(RichText::new(when).color(pal.text_dim).size(11.5));
                for (color, text) in &lines {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                        ui.painter()
                            .rect_filled(r.shrink(1.0), CornerRadius::same(2), *color);
                        ui.label(text);
                    });
                }
            });
        }
        resp
    }
}

/// Tiny graph without grid or hover, for the navigation rail and list entries.
pub fn paint_sparkline(
    painter: &Painter,
    rect: Rect,
    data: &[f32],
    max: f32,
    color: Color32,
    pal: &Palette,
) {
    let n = data.len().min(HISTORY_LEN);
    painter.rect_filled(rect, CornerRadius::same(3), pal.surface);
    if n >= 2 {
        let max = max.max(f32::MIN_POSITIVE);
        let step = rect.width() / (HISTORY_LEN - 1) as f32;
        let data = &data[data.len() - n..];
        let pts: Vec<Pos2> = data
            .iter()
            .enumerate()
            .map(|(i, v)| {
                pos2(
                    rect.right() - (n - 1 - i) as f32 * step,
                    rect.bottom() - (v / max).clamp(0.0, 1.0) * (rect.height() - 2.0) - 1.0,
                )
            })
            .collect();
        let fill = color.gamma_multiply(if pal.dark { 0.25 } else { 0.18 });
        let mut mesh = Mesh::default();
        for p in &pts {
            mesh.colored_vertex(*p, fill);
            mesh.colored_vertex(pos2(p.x, rect.bottom()), fill);
        }
        for i in 0..(pts.len() as u32 - 1) {
            let a = i * 2;
            mesh.add_triangle(a, a + 1, a + 2);
            mesh.add_triangle(a + 1, a + 3, a + 2);
        }
        painter.add(Shape::mesh(mesh));
        painter.add(Shape::line(pts, Stroke::new(1.5, color)));
    }
    painter.rect_stroke(
        rect,
        CornerRadius::same(3),
        Stroke::new(1.0, pal.border),
        StrokeKind::Inside,
    );
}

// ---------------------------------------------------------------------------------------------
// Table cells
// ---------------------------------------------------------------------------------------------

/// Right-aligned number on a tint that grows with `intensity` (0..=1).
pub fn heat_cell(ui: &mut Ui, text: &str, intensity: f32, res: Resource, pal: &Palette) {
    let rect = ui.max_rect();
    let tint = pal.heat(res, intensity);
    if tint != Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(rect.shrink2(vec2(1.0, 1.0)), CornerRadius::same(2), tint);
    }
    right_text(ui, text, pal.text);
}

pub fn right_text(ui: &mut Ui, text: &str, color: Color32) {
    let rect = ui.max_rect();
    ui.painter().text(
        pos2(rect.right() - 8.0, rect.center().y),
        Align2::RIGHT_CENTER,
        text,
        FontId::proportional(13.5),
        color,
    );
}

/// Left-aligned, clipped single-line text that never wraps.
pub fn cell_text(ui: &mut Ui, text: &str, color: Color32) {
    cell_label(ui, text, color);
}

/// Like [`cell_text`], but returns the response so a hover card can be attached.
pub fn cell_label(ui: &mut Ui, text: &str, color: Color32) -> Response {
    ui.add(egui::Label::new(RichText::new(text).color(color)).truncate())
}

/// A small status dot followed by its label (status is never shown by colour alone).
pub fn status_label(ui: &mut Ui, color: Color32, text: &str, text_color: Color32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (r, _) = ui.allocate_exact_size(vec2(8.0, 16.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 3.5, color);
        ui.add(egui::Label::new(RichText::new(text).color(text_color)).truncate());
    });
}

pub fn strong(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(FontId::new(size, semibold()))
}

// ---------------------------------------------------------------------------------------------
// Controls
// ---------------------------------------------------------------------------------------------

/// Text colour that reads on top of the accent colour.
fn on_accent(pal: &Palette) -> Color32 {
    if pal.dark { pal.window } else { Color32::WHITE }
}

/// On / off switch for a setting that takes effect immediately.
pub fn switch(ui: &mut Ui, on: &mut bool, pal: &Palette) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(38.0, 20.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let enabled = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, enabled, *on, ""));
    if ui.is_rect_visible(rect) {
        let fade = |c: Color32| if enabled { c } else { c.gamma_multiply(0.45) };
        let radius = rect.height() / 2.0;
        let p = ui.painter();
        if *on {
            let fill = if resp.hovered() {
                pal.accent.gamma_multiply(0.88)
            } else {
                pal.accent
            };
            p.rect_filled(rect, radius, fade(fill));
        } else {
            if resp.hovered() {
                p.rect_filled(rect, radius, fade(pal.hover));
            }
            p.rect_stroke(
                rect.shrink(0.5),
                radius,
                Stroke::new(1.2, fade(pal.text_dim)),
                StrokeKind::Inside,
            );
        }
        let x = if *on {
            rect.right() - radius
        } else {
            rect.left() + radius
        };
        let knob = if *on { on_accent(pal) } else { pal.text_dim };
        p.circle_filled(pos2(x, rect.center().y), radius - 4.5, fade(knob));
        if resp.has_focus() {
            p.rect_stroke(
                rect.expand(2.0),
                radius + 2.0,
                Stroke::new(1.0, pal.accent),
                StrokeKind::Outside,
            );
        }
    }
    resp
}

/// The one button on a card that carries its main action.
pub fn primary_button(ui: &mut Ui, pal: &Palette, text: &str) -> Response {
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = vec2(14.0, 7.0);
        let w = &mut ui.visuals_mut().widgets;
        w.hovered.bg_stroke = Stroke::new(1.0, pal.text);
        w.active.bg_stroke = Stroke::new(1.0, pal.text);
        w.inactive.bg_stroke = Stroke::NONE;
        ui.add(egui::Button::new(strong(text, 13.5).color(on_accent(pal))).fill(pal.accent))
    })
    .inner
}

/// A small "?" that explains a setting when the pointer rests on it.
pub fn help_mark(ui: &mut Ui, pal: &Palette, text: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
    let color = if resp.hovered() {
        pal.text
    } else {
        pal.text_dim
    };
    let p = ui.painter();
    p.circle_stroke(rect.center(), 7.0, Stroke::new(1.0, color));
    p.text(
        rect.center() + vec2(0.0, 0.5),
        Align2::CENTER_CENTER,
        "?",
        FontId::proportional(11.0),
        color,
    );
    resp.on_hover_text(text)
}

/// A step that is done (filled, with a tick) or still open (a ring).
pub fn step_mark(ui: &mut Ui, pal: &Palette, done: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
    let c = rect.center();
    let p = ui.painter();
    if done {
        p.circle_filled(c, 7.5, pal.good);
        p.add(Shape::line(
            vec![
                pos2(c.x - 3.4, c.y + 0.2),
                pos2(c.x - 1.0, c.y + 2.6),
                pos2(c.x + 3.6, c.y - 2.4),
            ],
            Stroke::new(1.6, Color32::WHITE),
        ));
    } else {
        p.circle_stroke(c, 6.5, Stroke::new(1.3, pal.text_dim));
    }
}

/// Expand / collapse chevron. Returns true when clicked.
pub fn chevron(ui: &mut Ui, open: bool, pal: &Palette) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::click());
    let c = rect.center();
    let color = if resp.hovered() {
        pal.text
    } else {
        pal.text_dim
    };
    let s = 3.5;
    let pts = if open {
        vec![
            pos2(c.x - s, c.y - s * 0.5),
            pos2(c.x, c.y + s * 0.6),
            pos2(c.x + s, c.y - s * 0.5),
        ]
    } else {
        vec![
            pos2(c.x - s * 0.5, c.y - s),
            pos2(c.x + s * 0.6, c.y),
            pos2(c.x - s * 0.5, c.y + s),
        ]
    };
    ui.painter().add(Shape::line(pts, Stroke::new(1.5, color)));
    resp.clicked()
}

/// Placeholder icon (a rounded square) for processes without an extractable icon.
pub fn generic_icon(painter: &Painter, rect: Rect, pal: &Palette) {
    let r = Rect::from_center_size(rect.center(), vec2(12.0, 12.0));
    painter.rect_stroke(
        r,
        CornerRadius::same(3),
        Stroke::new(1.2, pal.text_dim),
        StrokeKind::Inside,
    );
    painter.hline(
        r.shrink(3.0).x_range(),
        r.top() + 4.0,
        Stroke::new(1.2, pal.text_dim),
    );
}

/// Leaf marker for efficiency mode.
pub fn leaf_icon(painter: &Painter, center: Pos2, color: Color32) {
    let pts = vec![
        pos2(center.x - 4.5, center.y + 4.5),
        pos2(center.x - 4.0, center.y - 1.5),
        pos2(center.x + 0.5, center.y - 4.5),
        pos2(center.x + 4.5, center.y - 4.5),
        pos2(center.x + 4.5, center.y - 0.5),
        pos2(center.x + 1.5, center.y + 4.0),
        pos2(center.x - 4.5, center.y + 4.5),
    ];
    painter.add(Shape::line(pts, Stroke::new(1.3, color)));
    painter.line_segment(
        [
            pos2(center.x - 4.5, center.y + 4.5),
            pos2(center.x + 2.0, center.y - 2.0),
        ],
        Stroke::new(1.3, color),
    );
}

// ---------------------------------------------------------------------------------------------
// Navigation glyphs (drawn, so they look the same on every Windows version)
// ---------------------------------------------------------------------------------------------

pub fn nav_icon(painter: &Painter, rect: Rect, tab: Tab, color: Color32) {
    let c = rect.center();
    let s = Stroke::new(1.5, color);
    match tab {
        Tab::Processes => {
            for (dx, dy) in [(-4.5, -4.5), (4.5, -4.5), (-4.5, 4.5), (4.5, 4.5)] {
                let r = Rect::from_center_size(pos2(c.x + dx, c.y + dy), vec2(6.0, 6.0));
                painter.rect_stroke(r, CornerRadius::same(1), s, StrokeKind::Inside);
            }
        }
        Tab::Performance => {
            let pts = vec![
                pos2(c.x - 8.0, c.y + 2.0),
                pos2(c.x - 4.0, c.y + 2.0),
                pos2(c.x - 1.5, c.y - 6.0),
                pos2(c.x + 1.5, c.y + 6.0),
                pos2(c.x + 4.0, c.y - 1.0),
                pos2(c.x + 8.0, c.y - 1.0),
            ];
            painter.add(Shape::line(pts, s));
        }
        Tab::AppHistory => {
            painter.circle_stroke(c, 7.5, s);
            painter.line_segment([c, pos2(c.x, c.y - 4.5)], s);
            painter.line_segment([c, pos2(c.x + 3.5, c.y + 1.5)], s);
        }
        Tab::Startup => {
            // power symbol
            let mut pts = Vec::new();
            for i in 0..=20 {
                let a =
                    (-60.0 + 300.0 * i as f32 / 20.0).to_radians() - std::f32::consts::FRAC_PI_2;
                pts.push(pos2(c.x + 7.0 * a.cos(), c.y + 0.5 + 7.0 * a.sin()));
            }
            // open at the top
            let gap: Vec<Pos2> = pts.iter().copied().skip(2).take(17).collect();
            painter.add(Shape::line(gap, s));
            painter.line_segment([pos2(c.x, c.y - 8.0), pos2(c.x, c.y - 1.0)], s);
        }
        Tab::Users => {
            painter.circle_stroke(pos2(c.x, c.y - 3.5), 3.5, s);
            let mut pts = Vec::new();
            for i in 0..=12 {
                let a = std::f32::consts::PI + std::f32::consts::PI * i as f32 / 12.0;
                pts.push(pos2(c.x + 7.0 * a.cos(), c.y + 8.0 + 6.0 * a.sin()));
            }
            painter.add(Shape::line(pts, s));
        }
        Tab::Details => {
            for dy in [-5.0, 0.0, 5.0] {
                painter.circle_filled(pos2(c.x - 7.0, c.y + dy), 1.2, color);
                painter.line_segment([pos2(c.x - 3.5, c.y + dy), pos2(c.x + 8.0, c.y + dy)], s);
            }
        }
        Tab::Services => {
            // cog
            painter.circle_stroke(c, 3.0, s);
            painter.circle_stroke(c, 6.0, s);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                painter.line_segment(
                    [
                        pos2(c.x + 6.0 * a.cos(), c.y + 6.0 * a.sin()),
                        pos2(c.x + 8.5 * a.cos(), c.y + 8.5 * a.sin()),
                    ],
                    Stroke::new(2.2, color),
                );
            }
        }
        Tab::Settings => {
            for (dy, knob) in [(-4.5, 3.0), (4.5, -3.0)] {
                painter.line_segment([pos2(c.x - 8.0, c.y + dy), pos2(c.x + 8.0, c.y + dy)], s);
                painter.circle(pos2(c.x + knob, c.y + dy), 2.6, Color32::TRANSPARENT, s);
            }
        }
    }
}

/// Three-line "menu" glyph for collapsing the rail.
pub fn menu_icon(painter: &Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    for dy in [-5.0, 0.0, 5.0] {
        painter.line_segment(
            [pos2(c.x - 7.0, c.y + dy), pos2(c.x + 7.0, c.y + dy)],
            Stroke::new(1.5, color),
        );
    }
}
