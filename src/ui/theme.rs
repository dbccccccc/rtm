//! Colours, fonts and egui style for both themes.
//!
//! Resource colours are a fixed assignment (CPU, memory, disk, network, GPU always wear the same
//! hue, in graphs and in the heat-shaded table columns). The five hues and their order were
//! checked for colour-vision-deficiency separation on both surfaces.

use crate::settings::{DEFAULT_FONT_FAMILY, FontWeight, ThemePref};
use eframe::egui::{self, Color32, FontFamily, FontId, Stroke, TextStyle};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Resource {
    Cpu,
    Memory,
    Disk,
    Network,
    Gpu,
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    /// Navigation rail / window background.
    pub window: Color32,
    /// Content surface (tables, graphs).
    pub surface: Color32,
    pub surface_alt: Color32,
    pub hover: Color32,
    pub selected: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub grid: Color32,
    pub axis: Color32,
    pub border: Color32,
    pub accent: Color32,
    pub cpu: Color32,
    pub memory: Color32,
    pub disk: Color32,
    pub network: Color32,
    pub gpu: Color32,
    pub good: Color32,
    pub warning: Color32,
    pub serious: Color32,
    pub critical: Color32,
}

impl Palette {
    pub const fn light() -> Self {
        Self {
            dark: false,
            window: Color32::from_rgb(0xf1, 0xf3, 0xf5),
            surface: Color32::from_rgb(0xff, 0xff, 0xff),
            surface_alt: Color32::from_rgb(0xf7, 0xf8, 0xfa),
            hover: Color32::from_rgb(0xe9, 0xed, 0xf2),
            selected: Color32::from_rgb(0xd6, 0xe6, 0xfa),
            text: Color32::from_rgb(0x19, 0x19, 0x19),
            text_dim: Color32::from_rgb(0x62, 0x66, 0x6b),
            grid: Color32::from_rgb(0xe7, 0xe9, 0xec),
            axis: Color32::from_rgb(0xc2, 0xc6, 0xcb),
            border: Color32::from_rgb(0xdc, 0xdf, 0xe3),
            accent: Color32::from_rgb(0x1b, 0x64, 0xbe),
            cpu: Color32::from_rgb(0x25, 0x7d, 0xe0),
            memory: Color32::from_rgb(0xf4, 0x72, 0x30),
            disk: Color32::from_rgb(0x00, 0xb8, 0x94),
            network: Color32::from_rgb(0xf2, 0xa6, 0x00),
            gpu: Color32::from_rgb(0xee, 0x7f, 0xac),
            good: Color32::from_rgb(0x0a, 0xac, 0x23),
            warning: Color32::from_rgb(0xfb, 0xb3, 0x15),
            serious: Color32::from_rgb(0xf1, 0x8a, 0x59),
            critical: Color32::from_rgb(0xdc, 0x3c, 0x3d),
        }
    }

    pub const fn dark() -> Self {
        Self {
            dark: true,
            window: Color32::from_rgb(0x1a, 0x1d, 0x21),
            surface: Color32::from_rgb(0x20, 0x23, 0x28),
            surface_alt: Color32::from_rgb(0x25, 0x29, 0x2e),
            hover: Color32::from_rgb(0x2d, 0x32, 0x39),
            selected: Color32::from_rgb(0x1f, 0x3d, 0x63),
            text: Color32::from_rgb(0xef, 0xef, 0xef),
            text_dim: Color32::from_rgb(0xa1, 0xa6, 0xad),
            grid: Color32::from_rgb(0x30, 0x34, 0x3a),
            axis: Color32::from_rgb(0x4a, 0x50, 0x58),
            border: Color32::from_rgb(0x35, 0x3a, 0x41),
            accent: Color32::from_rgb(0x6a, 0xab, 0xf1),
            cpu: Color32::from_rgb(0x33, 0x8c, 0xed),
            memory: Color32::from_rgb(0xe7, 0x66, 0x24),
            disk: Color32::from_rgb(0x00, 0xa8, 0x88),
            network: Color32::from_rgb(0xd2, 0x8e, 0x05),
            gpu: Color32::from_rgb(0xe2, 0x4d, 0x8b),
            good: Color32::from_rgb(0x0a, 0xac, 0x23),
            warning: Color32::from_rgb(0xfb, 0xb3, 0x15),
            serious: Color32::from_rgb(0xf1, 0x8a, 0x59),
            critical: Color32::from_rgb(0xdc, 0x3c, 0x3d),
        }
    }

    pub fn of(ctx: &egui::Context) -> Self {
        if ctx.theme() == egui::Theme::Dark {
            Self::dark()
        } else {
            Self::light()
        }
    }

    pub fn resource(&self, r: Resource) -> Color32 {
        match r {
            Resource::Cpu => self.cpu,
            Resource::Memory => self.memory,
            Resource::Disk => self.disk,
            Resource::Network => self.network,
            Resource::Gpu => self.gpu,
        }
    }

    /// Background tint of a heat-shaded cell: one hue, stronger with load.
    pub fn heat(&self, r: Resource, intensity: f32) -> Color32 {
        let t = intensity.clamp(0.0, 1.0);
        if t <= 0.001 {
            return Color32::TRANSPARENT;
        }
        // Perceptually front-loaded so that small but non-zero loads are visible.
        let a = 0.07 + 0.43 * t.sqrt();
        self.resource(r).gamma_multiply(a)
    }
}

pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

/// Scripts that the Latin UI font cannot draw.
pub const SCRIPT_HAN_KANA: u8 = 1;
pub const SCRIPT_HANGUL: u8 = 2;

fn scripts_in(text: &str) -> u8 {
    if text.is_ascii() {
        return 0;
    }
    let mut mask = 0;
    for c in text.chars() {
        match c as u32 {
            0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => mask |= SCRIPT_HANGUL,
            0x2E80..=0x312F | 0x3190..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF => {
                mask |= SCRIPT_HAN_KANA
            }
            _ => {}
        }
    }
    mask
}

/// Which East Asian scripts appear in the names currently on screen.
pub fn scripts_needed(snap: &crate::model::Snapshot) -> u8 {
    let mut mask = 0;
    for p in &snap.procs {
        mask |= scripts_in(&p.description) | scripts_in(&p.name) | scripts_in(&p.user);
        for w in &p.windows {
            mask |= scripts_in(&w.title);
        }
    }
    for s in snap.services.iter() {
        mask |= scripts_in(&s.display);
    }
    for i in &snap.startup.items {
        mask |= scripts_in(&i.name);
    }
    for u in snap.users.iter() {
        mask |= scripts_in(&u.user);
    }
    mask
}

/// A system font, mapped rather than read.
///
/// East Asian fonts are 15-30 MB each. Mapped, only the pages holding glyphs that are actually
/// drawn get loaded, and they are shared with the file cache rather than added to our own memory.
fn font_file(path: &std::path::Path) -> Option<&'static [u8]> {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static MAPPED: Mutex<Option<HashMap<std::path::PathBuf, &'static [u8]>>> = Mutex::new(None);
    let mut mapped = MAPPED.lock().ok()?;
    let mapped = mapped.get_or_insert_with(HashMap::new);
    if let Some(bytes) = mapped.get(path) {
        return Some(bytes);
    }
    // Reading is the fallback if the file cannot be mapped; the copy is kept for good, like the
    // mapping, and made only once per file.
    let bytes = crate::sys::util::map_file(path)
        .or_else(|| std::fs::read(path).ok().map(|data| &*data.leak()))?;
    mapped.insert(path.to_path_buf(), bytes);
    Some(bytes)
}

/// Regular and bold font files for Chinese / Japanese text, best choice first.
fn han_kana_fonts() -> (&'static [&'static str], &'static [&'static str]) {
    use crate::i18n::Lang;
    const SIMPLIFIED: &[&str] = &[
        "msyh.ttc",
        "simsun.ttc",
        "msjh.ttc",
        "YuGothM.ttc",
        "meiryo.ttc",
        "msgothic.ttc",
    ];
    const SIMPLIFIED_BOLD: &[&str] = &["msyhbd.ttc", "msjhbd.ttc", "YuGothB.ttc", "meiryob.ttc"];
    const TRADITIONAL: &[&str] = &[
        "msjh.ttc",
        "mingliu.ttc",
        "msyh.ttc",
        "YuGothM.ttc",
        "meiryo.ttc",
        "simsun.ttc",
    ];
    const TRADITIONAL_BOLD: &[&str] = &["msjhbd.ttc", "msyhbd.ttc", "YuGothB.ttc", "meiryob.ttc"];
    const JAPANESE: &[&str] = &[
        "YuGothM.ttc",
        "meiryo.ttc",
        "msgothic.ttc",
        "msyh.ttc",
        "msjh.ttc",
        "simsun.ttc",
    ];
    const JAPANESE_BOLD: &[&str] = &["YuGothB.ttc", "meiryob.ttc", "msyhbd.ttc", "msjhbd.ttc"];

    // Chinese and Japanese share code points but not glyph shapes, so the font decides which
    // regional form a character is drawn in. The interface language wins; an English interface
    // follows the system's own language so that file and window names look native.
    let acp = unsafe { windows::Win32::Globalization::GetACP() };
    match (crate::i18n::lang(), acp) {
        (Lang::Ja, _) | (Lang::En, 932) => (JAPANESE, JAPANESE_BOLD),
        (Lang::ZhCn, _) => (SIMPLIFIED, SIMPLIFIED_BOLD),
        (Lang::En, 950) => (TRADITIONAL, TRADITIONAL_BOLD),
        (Lang::En, _) => (SIMPLIFIED, SIMPLIFIED_BOLD),
    }
}

/// Cached `(lower_title, full_path)` index from Windows' Fonts registry keys.
fn registry_fonts(dir: &Path) -> &'static [(String, PathBuf)] {
    static INDEX: OnceLock<Vec<(String, PathBuf)>> = OnceLock::new();
    INDEX.get_or_init(|| {
        use crate::sys::reg::Key;
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

        const SUBKEY: &str = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Fonts";
        let mut out = Vec::new();
        for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            if let Some(key) = Key::open_read(root, SUBKEY) {
                for (name, val) in key.string_values() {
                    let clean = name
                        .split('(')
                        .next()
                        .unwrap_or(&name)
                        .trim()
                        .to_ascii_lowercase();
                    if clean.is_empty() || val.trim().is_empty() {
                        continue;
                    }
                    let path = PathBuf::from(val.trim());
                    let full = if path.is_absolute() {
                        path
                    } else {
                        dir.join(path)
                    };
                    let ext = full
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_ascii_lowercase());
                    if matches!(ext.as_deref(), Some("ttf" | "otf" | "ttc")) {
                        out.push((clean, full));
                    }
                }
            }
        }
        out
    })
}

/// Resolve regular & strong font file paths for a Windows font family + weight.
fn resolve_custom_font(
    dir: &Path,
    family: &str,
    weight: FontWeight,
) -> (Option<PathBuf>, Option<PathBuf>) {
    let f = family.trim();
    let lower = if f.is_empty() {
        DEFAULT_FONT_FAMILY.to_ascii_lowercase()
    } else {
        f.to_ascii_lowercase()
    };

    let existing = |names: &[&str]| -> Option<PathBuf> {
        names.iter().map(|n| dir.join(n)).find(|p| p.is_file())
    };

    // Fast paths for the most common Windows UI families.
    if lower == "microsoft yahei ui" || lower == "microsoft yahei" || lower == "微软雅黑" {
        return match weight {
            FontWeight::Light => (
                existing(&["msyhl.ttc", "msyh.ttc"]),
                existing(&["msyh.ttc", "msyhbd.ttc"]),
            ),
            FontWeight::Regular | FontWeight::Medium => (
                existing(&["msyh.ttc"]),
                existing(&["msyhbd.ttc", "msyh.ttc"]),
            ),
            FontWeight::Semibold | FontWeight::Bold => (
                existing(&["msyhbd.ttc", "msyh.ttc"]),
                existing(&["msyhbd.ttc"]),
            ),
        };
    }
    if lower == "segoe ui" {
        return match weight {
            FontWeight::Light => (
                existing(&["segoeuil.ttf", "segoeui.ttf"]),
                existing(&["segoeui.ttf", "seguisb.ttf"]),
            ),
            FontWeight::Regular => (
                existing(&["segoeui.ttf"]),
                existing(&["seguisb.ttf", "segoeuib.ttf"]),
            ),
            FontWeight::Medium => (
                existing(&["segoeui.ttf"]),
                existing(&["seguisb.ttf", "segoeuib.ttf"]),
            ),
            FontWeight::Semibold => (
                existing(&["seguisb.ttf", "segoeui.ttf"]),
                existing(&["segoeuib.ttf", "seguisb.ttf"]),
            ),
            FontWeight::Bold => (
                existing(&["segoeuib.ttf", "seguisb.ttf"]),
                existing(&["segoeuib.ttf"]),
            ),
        };
    }

    // General registry lookup for any installed Windows TrueType / OpenType font.
    let entries = registry_fonts(dir);
    let mut reg_path: Option<PathBuf> = None;
    let mut light_path: Option<PathBuf> = None;
    let mut semi_path: Option<PathBuf> = None;
    let mut bold_path: Option<PathBuf> = None;

    for (title, path) in entries {
        for part in title.split('&').map(str::trim) {
            if part == lower {
                if reg_path.is_none() {
                    reg_path = Some(path.clone());
                }
            } else if let Some(rest) = part.strip_prefix(&lower)
                && rest.starts_with(' ')
            {
                let suffix = rest.trim();
                if suffix.contains("italic") || suffix.contains("oblique") {
                    continue;
                }
                if suffix == "regular" && reg_path.is_none() {
                    reg_path = Some(path.clone());
                } else if (suffix.contains("light") || suffix.contains("thin"))
                    && light_path.is_none()
                {
                    light_path = Some(path.clone());
                } else if (suffix.contains("semibold") || suffix.contains("medium"))
                    && semi_path.is_none()
                {
                    semi_path = Some(path.clone());
                } else if suffix.contains("bold") && bold_path.is_none() {
                    bold_path = Some(path.clone());
                }
            }
        }
    }

    let primary = match weight {
        FontWeight::Light => light_path.clone().or_else(|| reg_path.clone()),
        FontWeight::Regular => reg_path.clone(),
        FontWeight::Medium => semi_path.clone().or_else(|| reg_path.clone()),
        FontWeight::Semibold => semi_path
            .clone()
            .or_else(|| bold_path.clone())
            .or_else(|| reg_path.clone()),
        FontWeight::Bold => bold_path
            .clone()
            .or_else(|| semi_path.clone())
            .or_else(|| reg_path.clone()),
    };
    let strong = match weight {
        FontWeight::Light => reg_path.or(semi_path).or(bold_path),
        FontWeight::Regular | FontWeight::Medium => semi_path.or(bold_path).or(reg_path),
        FontWeight::Semibold | FontWeight::Bold => bold_path.or(semi_path).or(reg_path),
    };
    (primary, strong)
}

/// Install the user's preferred Windows UI typeface (default: Microsoft YaHei) with CJK and
/// egui fallback fonts.
///
/// `scripts` adds system fonts for Chinese / Japanese (and / or Korean) text when needed.
pub fn install_fonts(ctx: &egui::Context, scripts: u8, font_family: &str, weight: FontWeight) {
    let mut fonts = egui::FontDefinitions::default();
    let dir = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()))
        .join("Fonts");
    let fallback: Vec<String> = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    let add_path = |fonts: &mut egui::FontDefinitions, key: &str, path: &Path| -> bool {
        if let Some(bytes) = font_file(path) {
            fonts.font_data.insert(
                key.to_string(),
                Arc::new(egui::FontData::from_static(bytes)),
            );
            true
        } else {
            false
        }
    };

    // Registers the first of `files` that exists under `key`; true when one was found.
    let add = |fonts: &mut egui::FontDefinitions, key: &str, files: &[&str]| -> bool {
        for file in files {
            if add_path(fonts, key, &dir.join(file)) {
                return true;
            }
        }
        false
    };

    let mut regular: Vec<String> = Vec::new();
    let mut strong: Vec<String> = Vec::new();

    let (primary_path, strong_path) = resolve_custom_font(&dir, font_family, weight);
    if let Some(path) = strong_path.as_deref()
        && add_path(&mut fonts, "primary-strong", path)
    {
        strong.push("primary-strong".into());
    }
    if let Some(path) = primary_path.as_deref()
        && add_path(&mut fonts, "primary-regular", path)
    {
        regular.push("primary-regular".into());
        strong.push("primary-regular".into());
    }

    // Default Windows fallback: Microsoft YaHei first, then Segoe UI.
    if add(&mut fonts, "yahei-bold", &["msyhbd.ttc"]) {
        strong.push("yahei-bold".into());
    }
    if add(&mut fonts, "yahei", &["msyh.ttc"]) {
        regular.push("yahei".into());
        strong.push("yahei".into());
    }
    if add(&mut fonts, "segoe-ui-semibold", &["seguisb.ttf"]) {
        strong.push("segoe-ui-semibold".into());
    }
    if add(&mut fonts, "segoe-ui", &["segoeui.ttf"]) {
        regular.push("segoe-ui".into());
        strong.push("segoe-ui".into());
    }
    if scripts & SCRIPT_HAN_KANA != 0 {
        let (files, bold_files) = han_kana_fonts();
        if add(&mut fonts, "cjk-bold", bold_files) {
            strong.push("cjk-bold".into());
        }
        if add(&mut fonts, "cjk", files) {
            regular.push("cjk".into());
            strong.push("cjk".into());
        }
    }
    if scripts & SCRIPT_HANGUL != 0 {
        if add(&mut fonts, "hangul-bold", &["malgunbd.ttf"]) {
            strong.push("hangul-bold".into());
        }
        if add(&mut fonts, "hangul", &["malgun.ttf", "gulim.ttc"]) {
            regular.push("hangul".into());
            strong.push("hangul".into());
        }
    }
    for list in [&mut regular, &mut strong] {
        list.extend(fallback.iter().cloned());
    }
    fonts.families.insert(FontFamily::Proportional, regular);
    fonts.families.insert(semibold(), strong);
    ctx.set_fonts(fonts);
}

fn style_for(p: &Palette) -> impl Fn(&mut egui::Style) + '_ {
    move |style: &mut egui::Style| {
        style.text_styles = [
            (
                TextStyle::Small,
                FontId::new(11.5, FontFamily::Proportional),
            ),
            (TextStyle::Body, FontId::new(13.5, FontFamily::Proportional)),
            (
                TextStyle::Button,
                FontId::new(13.5, FontFamily::Proportional),
            ),
            (
                TextStyle::Monospace,
                FontId::new(13.0, FontFamily::Monospace),
            ),
            (TextStyle::Heading, FontId::new(20.0, semibold())),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.interact_size.y = 26.0;
        style.spacing.menu_margin = egui::Margin::same(6);
        style.interaction.selectable_labels = false;
        style.animation_time = 0.0; // data moves, the chrome does not

        let v = &mut style.visuals;
        v.dark_mode = p.dark;
        v.override_text_color = Some(p.text);
        v.panel_fill = p.surface;
        v.window_fill = p.surface;
        v.extreme_bg_color = if p.dark { p.window } else { p.surface };
        v.faint_bg_color = p.surface_alt;
        v.window_stroke = Stroke::new(1.0, p.border);
        v.window_corner_radius = 8.into();
        v.menu_corner_radius = 6.into();
        v.selection.bg_fill = p.selected;
        v.selection.stroke = Stroke::new(1.0, p.text);
        v.hyperlink_color = p.accent;
        v.warn_fg_color = p.serious;
        v.error_fg_color = p.critical;

        let w = &mut v.widgets;
        w.noninteractive.bg_fill = p.surface;
        w.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
        w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
        w.inactive.bg_fill = p.surface_alt;
        w.inactive.weak_bg_fill = p.surface_alt;
        w.inactive.bg_stroke = Stroke::new(1.0, p.border);
        w.inactive.fg_stroke = Stroke::new(1.0, p.text);
        w.hovered.bg_fill = p.hover;
        w.hovered.weak_bg_fill = p.hover;
        w.hovered.bg_stroke = Stroke::new(1.0, p.axis);
        w.hovered.fg_stroke = Stroke::new(1.0, p.text);
        w.active.bg_fill = p.selected;
        w.active.weak_bg_fill = p.selected;
        w.active.bg_stroke = Stroke::new(1.0, p.accent);
        w.active.fg_stroke = Stroke::new(1.0, p.text);
        w.open.bg_fill = p.hover;
        w.open.weak_bg_fill = p.hover;
        w.open.bg_stroke = Stroke::new(1.0, p.axis);
        for ws in [
            &mut w.noninteractive,
            &mut w.inactive,
            &mut w.hovered,
            &mut w.active,
            &mut w.open,
        ] {
            ws.corner_radius = 5.into();
            ws.expansion = 0.0;
        }
    }
}

pub fn apply(ctx: &egui::Context, pref: ThemePref) {
    ctx.style_mut_of(egui::Theme::Light, style_for(&Palette::light()));
    ctx.style_mut_of(egui::Theme::Dark, style_for(&Palette::dark()));
    ctx.set_theme(match pref {
        ThemePref::System => egui::ThemePreference::System,
        ThemePref::Light => egui::ThemePreference::Light,
        ThemePref::Dark => egui::ThemePreference::Dark,
    });
}
