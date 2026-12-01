//! Colours, fonts and egui style for both themes.
//!
//! Resource colours are a fixed assignment (CPU, memory, disk, network, GPU always wear the same
//! hue, in graphs and in the heat-shaded table columns). The five hues and their order were
//! checked for colour-vision-deficiency separation on both surfaces.

use crate::settings::{
    DEFAULT_FONT_FAMILY, FontWeight, Settings, ThemePref, strip_font_weight_suffix,
};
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

/// Effective visual weight tier used to keep CJK fallback faces aligned with the primary font.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum WeightTier {
    Light,
    Regular,
    Bold,
}

impl WeightTier {
    fn default_pair(weight: FontWeight) -> (Self, Self) {
        match weight {
            FontWeight::Light => (Self::Light, Self::Regular),
            FontWeight::Regular | FontWeight::Medium => (Self::Regular, Self::Bold),
            FontWeight::Semibold | FontWeight::Bold => (Self::Bold, Self::Bold),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct FontFile {
    path: PathBuf,
    /// Face index inside a `.ttc` font collection (`0` for standalone `.ttf`/`.otf`).
    index: u32,
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct ResolvedFont {
    regular: Option<FontFile>,
    strong: Option<FontFile>,
    regular_tier: WeightTier,
    strong_tier: WeightTier,
}

/// Validate a requested `.ttc` face index against the font collection header; returns `0` if the
/// file is not a TTC or the index is out of range.
fn ttc_face_index(bytes: &[u8], requested: u32) -> u32 {
    if requested == 0 {
        return 0;
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"ttcf" {
        let count = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        if requested < count {
            return requested;
        }
    }
    0
}

/// Font files for Chinese / Japanese text matching a target visual weight tier.
fn han_kana_fonts(tier: WeightTier) -> &'static [&'static str] {
    use crate::i18n::Lang;
    const SIMPLIFIED_LIGHT: &[&str] = &["msyhl.ttc", "msyh.ttc", "YuGothL.ttc", "simsun.ttc"];
    const SIMPLIFIED: &[&str] = &[
        "msyh.ttc",
        "simsun.ttc",
        "msjh.ttc",
        "YuGothM.ttc",
        "meiryo.ttc",
        "msgothic.ttc",
    ];
    const SIMPLIFIED_BOLD: &[&str] = &["msyhbd.ttc", "msjhbd.ttc", "YuGothB.ttc", "meiryob.ttc"];
    const TRADITIONAL_LIGHT: &[&str] = &["msjhl.ttc", "msjh.ttc", "msyhl.ttc", "msyh.ttc"];
    const TRADITIONAL: &[&str] = &[
        "msjh.ttc",
        "mingliu.ttc",
        "msyh.ttc",
        "YuGothM.ttc",
        "meiryo.ttc",
        "simsun.ttc",
    ];
    const TRADITIONAL_BOLD: &[&str] = &["msjhbd.ttc", "msyhbd.ttc", "YuGothB.ttc", "meiryob.ttc"];
    const JAPANESE_LIGHT: &[&str] = &["YuGothL.ttc", "YuGothR.ttc", "YuGothM.ttc", "meiryo.ttc"];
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
    let (light, reg, bold) = match (crate::i18n::lang(), acp) {
        (Lang::Ja, _) | (Lang::En, 932) => (JAPANESE_LIGHT, JAPANESE, JAPANESE_BOLD),
        (Lang::ZhCn, _) => (SIMPLIFIED_LIGHT, SIMPLIFIED, SIMPLIFIED_BOLD),
        (Lang::En, 950) => (TRADITIONAL_LIGHT, TRADITIONAL, TRADITIONAL_BOLD),
        (Lang::En, _) => (SIMPLIFIED_LIGHT, SIMPLIFIED, SIMPLIFIED_BOLD),
    };
    match tier {
        WeightTier::Light => light,
        WeightTier::Regular => reg,
        WeightTier::Bold => bold,
    }
}

fn yahei_fallback_files(tier: WeightTier) -> &'static [&'static str] {
    match tier {
        WeightTier::Light => &["msyhl.ttc", "msyh.ttc"],
        WeightTier::Regular => &["msyh.ttc"],
        WeightTier::Bold => &["msyhbd.ttc", "msyh.ttc"],
    }
}

fn segoe_fallback_files(tier: WeightTier) -> &'static [&'static str] {
    match tier {
        WeightTier::Light => &["segoeuil.ttf", "segoeui.ttf"],
        WeightTier::Regular => &["segoeui.ttf"],
        WeightTier::Bold => &["seguisb.ttf", "segoeuib.ttf", "segoeui.ttf"],
    }
}

fn hangul_fallback_files(tier: WeightTier) -> &'static [&'static str] {
    match tier {
        WeightTier::Light => &["malgunsl.ttf", "malgun.ttf", "gulim.ttc"],
        WeightTier::Regular => &["malgun.ttf", "gulim.ttc"],
        WeightTier::Bold => &["malgunbd.ttf", "malgun.ttf", "gulim.ttc"],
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

#[derive(Default)]
struct FamilyFiles {
    light: Option<FontFile>,
    regular: Option<FontFile>,
    medium: Option<FontFile>,
    semibold: Option<FontFile>,
    bold: Option<FontFile>,
}

impl FamilyFiles {
    fn is_empty(&self) -> bool {
        self.light.is_none()
            && self.regular.is_none()
            && self.medium.is_none()
            && self.semibold.is_none()
            && self.bold.is_none()
    }
}

fn lookup_registry_family(entries: &[(String, PathBuf)], target: &str) -> FamilyFiles {
    let mut out = FamilyFiles::default();
    let mut thin_fallback: Option<FontFile> = None;
    let mut black_fallback: Option<FontFile> = None;
    for (title, path) in entries {
        let is_ttc = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ttc"));
        for (part_idx, part) in title.split('&').map(str::trim).enumerate() {
            let file = || FontFile {
                path: path.clone(),
                index: if is_ttc { part_idx as u32 } else { 0 },
            };
            if part == target {
                if out.regular.is_none() {
                    out.regular = Some(file());
                }
            } else if let Some(rest) = part.strip_prefix(target)
                && matches!(rest.as_bytes().first(), Some(b' ' | b'-'))
            {
                let suffix = rest[1..].trim();
                if suffix.contains("italic") || suffix.contains("oblique") {
                    continue;
                }
                if (suffix == "regular" || suffix == "normal" || suffix == "book")
                    && out.regular.is_none()
                {
                    out.regular = Some(file());
                } else if suffix.contains("light") && out.light.is_none() {
                    out.light = Some(file());
                } else if suffix.contains("thin") && thin_fallback.is_none() {
                    thin_fallback = Some(file());
                } else if (suffix.contains("semibold")
                    || suffix.contains("semi bold")
                    || suffix.contains("demibold")
                    || suffix.contains("demi bold"))
                    && out.semibold.is_none()
                {
                    out.semibold = Some(file());
                } else if suffix.contains("medium") && out.medium.is_none() {
                    out.medium = Some(file());
                } else if suffix.contains("bold") && out.bold.is_none() {
                    out.bold = Some(file());
                } else if (suffix.contains("black") || suffix.contains("heavy"))
                    && black_fallback.is_none()
                {
                    black_fallback = Some(file());
                }
            }
        }
    }
    if out.light.is_none() {
        out.light = thin_fallback;
    }
    if out.bold.is_none() {
        out.bold = black_fallback;
    }
    out
}

fn pick_first(candidates: &[(&Option<FontFile>, WeightTier)]) -> Option<(FontFile, WeightTier)> {
    for &(slot, tier) in candidates {
        if let Some(f) = slot {
            return Some((f.clone(), tier));
        }
    }
    None
}

fn resolve_from_entries(
    entries: &[(String, PathBuf)],
    family: &str,
    weight: FontWeight,
) -> ResolvedFont {
    let f = family.trim();
    let lower = f.to_ascii_lowercase();
    let base_lower = strip_font_weight_suffix(f).to_ascii_lowercase();

    let mut fam = lookup_registry_family(entries, &base_lower);
    if fam.is_empty() && base_lower != lower {
        fam = lookup_registry_family(entries, &lower);
    }

    let (default_reg_tier, default_strong_tier) = WeightTier::default_pair(weight);
    let reg = match weight {
        FontWeight::Light => pick_first(&[
            (&fam.light, WeightTier::Light),
            (&fam.regular, WeightTier::Regular),
            (&fam.medium, WeightTier::Regular),
            (&fam.semibold, WeightTier::Bold),
            (&fam.bold, WeightTier::Bold),
        ]),
        FontWeight::Regular => pick_first(&[
            (&fam.regular, WeightTier::Regular),
            (&fam.medium, WeightTier::Regular),
            (&fam.light, WeightTier::Light),
            (&fam.semibold, WeightTier::Bold),
            (&fam.bold, WeightTier::Bold),
        ]),
        FontWeight::Medium => pick_first(&[
            (&fam.medium, WeightTier::Regular),
            (&fam.regular, WeightTier::Regular),
            (&fam.semibold, WeightTier::Bold),
            (&fam.bold, WeightTier::Bold),
            (&fam.light, WeightTier::Light),
        ]),
        FontWeight::Semibold => pick_first(&[
            (&fam.semibold, WeightTier::Bold),
            (&fam.bold, WeightTier::Bold),
            (&fam.medium, WeightTier::Regular),
            (&fam.regular, WeightTier::Regular),
            (&fam.light, WeightTier::Light),
        ]),
        FontWeight::Bold => pick_first(&[
            (&fam.bold, WeightTier::Bold),
            (&fam.semibold, WeightTier::Bold),
            (&fam.medium, WeightTier::Regular),
            (&fam.regular, WeightTier::Regular),
            (&fam.light, WeightTier::Light),
        ]),
    };
    let strong = match weight {
        FontWeight::Light => pick_first(&[
            (&fam.regular, WeightTier::Regular),
            (&fam.medium, WeightTier::Regular),
            (&fam.semibold, WeightTier::Bold),
            (&fam.bold, WeightTier::Bold),
            (&fam.light, WeightTier::Light),
        ]),
        FontWeight::Regular | FontWeight::Medium => pick_first(&[
            (&fam.semibold, WeightTier::Bold),
            (&fam.bold, WeightTier::Bold),
            (&fam.medium, WeightTier::Regular),
            (&fam.regular, WeightTier::Regular),
            (&fam.light, WeightTier::Light),
        ]),
        FontWeight::Semibold | FontWeight::Bold => pick_first(&[
            (&fam.bold, WeightTier::Bold),
            (&fam.semibold, WeightTier::Bold),
            (&fam.medium, WeightTier::Regular),
            (&fam.regular, WeightTier::Regular),
            (&fam.light, WeightTier::Light),
        ]),
    };

    ResolvedFont {
        regular_tier: reg.as_ref().map_or(default_reg_tier, |(_, t)| *t),
        strong_tier: strong.as_ref().map_or(default_strong_tier, |(_, t)| *t),
        regular: reg.map(|(f, _)| f),
        strong: strong.map(|(f, _)| f),
    }
}

/// Resolve regular & strong font files (and their effective visual weight tiers) for a Windows
/// font family + weight.
fn resolve_custom_font(dir: &Path, family: &str, weight: FontWeight) -> ResolvedFont {
    let f = family.trim();
    let effective = if f.is_empty() { DEFAULT_FONT_FAMILY } else { f };
    let base_lower = strip_font_weight_suffix(effective).to_ascii_lowercase();

    let existing = |names: &[(&str, WeightTier)], index: u32| -> Option<(FontFile, WeightTier)> {
        names.iter().find_map(|&(name, tier)| {
            let p = dir.join(name);
            p.is_file().then_some((FontFile { path: p, index }, tier))
        })
    };

    // Fast paths for the most common Windows UI families (also catches weight-suffixed names like
    // "Microsoft YaHei UI Light" or "Segoe UI Semibold").
    if base_lower == "microsoft yahei ui"
        || base_lower == "microsoft yahei"
        || base_lower == "微软雅黑"
    {
        // In msyh*.ttc, face 0 is "Microsoft YaHei" and face 1 is "Microsoft YaHei UI".
        let idx = u32::from(base_lower == "microsoft yahei ui");
        let (default_reg_tier, default_strong_tier) = WeightTier::default_pair(weight);
        let (reg, strong) = match weight {
            FontWeight::Light => (
                existing(
                    &[
                        ("msyhl.ttc", WeightTier::Light),
                        ("msyh.ttc", WeightTier::Regular),
                    ],
                    idx,
                ),
                existing(
                    &[
                        ("msyh.ttc", WeightTier::Regular),
                        ("msyhbd.ttc", WeightTier::Bold),
                    ],
                    idx,
                ),
            ),
            FontWeight::Regular | FontWeight::Medium => (
                existing(&[("msyh.ttc", WeightTier::Regular)], idx),
                existing(
                    &[
                        ("msyhbd.ttc", WeightTier::Bold),
                        ("msyh.ttc", WeightTier::Regular),
                    ],
                    idx,
                ),
            ),
            FontWeight::Semibold | FontWeight::Bold => (
                existing(
                    &[
                        ("msyhbd.ttc", WeightTier::Bold),
                        ("msyh.ttc", WeightTier::Regular),
                    ],
                    idx,
                ),
                existing(
                    &[
                        ("msyhbd.ttc", WeightTier::Bold),
                        ("msyh.ttc", WeightTier::Regular),
                    ],
                    idx,
                ),
            ),
        };
        return ResolvedFont {
            regular_tier: reg.as_ref().map_or(default_reg_tier, |(_, t)| *t),
            strong_tier: strong.as_ref().map_or(default_strong_tier, |(_, t)| *t),
            regular: reg.map(|(f, _)| f),
            strong: strong.map(|(f, _)| f),
        };
    }
    if base_lower == "segoe ui" {
        let (default_reg_tier, default_strong_tier) = WeightTier::default_pair(weight);
        let (reg, strong) = match weight {
            FontWeight::Light => (
                existing(
                    &[
                        ("segoeuil.ttf", WeightTier::Light),
                        ("segoeui.ttf", WeightTier::Regular),
                    ],
                    0,
                ),
                existing(
                    &[
                        ("segoeui.ttf", WeightTier::Regular),
                        ("seguisb.ttf", WeightTier::Bold),
                    ],
                    0,
                ),
            ),
            FontWeight::Regular | FontWeight::Medium => (
                existing(&[("segoeui.ttf", WeightTier::Regular)], 0),
                existing(
                    &[
                        ("seguisb.ttf", WeightTier::Bold),
                        ("segoeuib.ttf", WeightTier::Bold),
                        ("segoeui.ttf", WeightTier::Regular),
                    ],
                    0,
                ),
            ),
            FontWeight::Semibold => (
                existing(
                    &[
                        ("seguisb.ttf", WeightTier::Bold),
                        ("segoeui.ttf", WeightTier::Regular),
                    ],
                    0,
                ),
                existing(
                    &[
                        ("segoeuib.ttf", WeightTier::Bold),
                        ("seguisb.ttf", WeightTier::Bold),
                    ],
                    0,
                ),
            ),
            FontWeight::Bold => (
                existing(
                    &[
                        ("segoeuib.ttf", WeightTier::Bold),
                        ("seguisb.ttf", WeightTier::Bold),
                    ],
                    0,
                ),
                existing(
                    &[
                        ("segoeuib.ttf", WeightTier::Bold),
                        ("seguisb.ttf", WeightTier::Bold),
                    ],
                    0,
                ),
            ),
        };
        return ResolvedFont {
            regular_tier: reg.as_ref().map_or(default_reg_tier, |(_, t)| *t),
            strong_tier: strong.as_ref().map_or(default_strong_tier, |(_, t)| *t),
            regular: reg.map(|(f, _)| f),
            strong: strong.map(|(f, _)| f),
        };
    }

    // General registry lookup for any installed Windows TrueType / OpenType font.
    resolve_from_entries(registry_fonts(dir), effective, weight)
}

fn resolve_font_pair(
    dir: &Path,
    regular_family: &str,
    regular_weight: FontWeight,
    bold_family: &str,
    bold_weight: Option<FontWeight>,
) -> ResolvedFont {
    let reg = resolve_custom_font(dir, regular_family, regular_weight);
    let custom_bold_family = bold_family.trim();
    if custom_bold_family.is_empty() && bold_weight.is_none() {
        return reg;
    }
    let target_bold_family = if custom_bold_family.is_empty() {
        regular_family
    } else {
        custom_bold_family
    };
    let (strong, strong_tier) = if let Some(bw) = bold_weight {
        let explicit = resolve_custom_font(dir, target_bold_family, bw);
        (explicit.regular, explicit.regular_tier)
    } else {
        let derived = resolve_custom_font(dir, target_bold_family, regular_weight);
        (derived.strong, derived.strong_tier)
    };
    ResolvedFont {
        regular: reg.regular,
        strong,
        regular_tier: reg.regular_tier,
        strong_tier,
    }
}

/// Install the user's preferred Windows UI regular & bold typefaces (default: Microsoft YaHei UI)
/// with weight-aligned CJK and egui fallback fonts.
///
/// `scripts` adds system fonts for Chinese / Japanese (and / or Korean) text when needed.
pub fn install_fonts(ctx: &egui::Context, scripts: u8, settings: &Settings) {
    let mut fonts = egui::FontDefinitions::default();
    let dir = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()))
        .join("Fonts");
    let fallback: Vec<String> = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    let add_font =
        |fonts: &mut egui::FontDefinitions, key: &str, path: &Path, index: u32| -> bool {
            if let Some(bytes) = font_file(path) {
                let mut data = egui::FontData::from_static(bytes);
                data.index = ttc_face_index(bytes, index);
                fonts.font_data.insert(key.to_string(), Arc::new(data));
                true
            } else {
                false
            }
        };

    // Registers the first of `files` that exists under `key`; true when one was found.
    let add = |fonts: &mut egui::FontDefinitions, key: &str, files: &[&str], index: u32| -> bool {
        for file in files {
            if add_font(fonts, key, &dir.join(file), index) {
                return true;
            }
        }
        false
    };

    let mut regular: Vec<String> = Vec::new();
    let mut strong: Vec<String> = Vec::new();

    let resolved = resolve_font_pair(
        &dir,
        &settings.font_family,
        settings.font_weight,
        &settings.bold_font_family,
        settings.bold_font_weight,
    );
    let same_primary = resolved.regular.is_some() && resolved.regular == resolved.strong;
    if let Some(f) = resolved.regular.as_ref()
        && add_font(&mut fonts, "primary-regular", &f.path, f.index)
    {
        regular.push("primary-regular".into());
        if same_primary {
            strong.push("primary-regular".into());
        }
    }
    if !same_primary
        && let Some(f) = resolved.strong.as_ref()
        && add_font(&mut fonts, "primary-strong", &f.path, f.index)
    {
        strong.push("primary-strong".into());
    }
    if !same_primary && regular.iter().any(|k| k == "primary-regular") {
        // Keep primary-regular behind primary-strong in case strong lacks a rare glyph.
        strong.push("primary-regular".into());
    }

    // Weight-aligned Windows fallback chain: CJK and Latin fallbacks match the actual visual
    // weight tier of `regular` and `strong` so mixed Latin+CJK strings never split into thin
    // Latin + heavy Bold CJK (or vice versa).
    if add(
        &mut fonts,
        "yahei-regular",
        yahei_fallback_files(resolved.regular_tier),
        1,
    ) {
        regular.push("yahei-regular".into());
    }
    if resolved.strong_tier == resolved.regular_tier {
        if fonts.font_data.contains_key("yahei-regular") {
            strong.push("yahei-regular".into());
        }
    } else if add(
        &mut fonts,
        "yahei-strong",
        yahei_fallback_files(resolved.strong_tier),
        1,
    ) {
        strong.push("yahei-strong".into());
    }

    if add(
        &mut fonts,
        "segoe-regular",
        segoe_fallback_files(resolved.regular_tier),
        0,
    ) {
        regular.push("segoe-regular".into());
    }
    if resolved.strong_tier == resolved.regular_tier {
        if fonts.font_data.contains_key("segoe-regular") {
            strong.push("segoe-regular".into());
        }
    } else if add(
        &mut fonts,
        "segoe-strong",
        segoe_fallback_files(resolved.strong_tier),
        0,
    ) {
        strong.push("segoe-strong".into());
    }

    if scripts & SCRIPT_HAN_KANA != 0 {
        if add(
            &mut fonts,
            "cjk-regular",
            han_kana_fonts(resolved.regular_tier),
            0,
        ) {
            regular.push("cjk-regular".into());
        }
        if resolved.strong_tier == resolved.regular_tier {
            if fonts.font_data.contains_key("cjk-regular") {
                strong.push("cjk-regular".into());
            }
        } else if add(
            &mut fonts,
            "cjk-strong",
            han_kana_fonts(resolved.strong_tier),
            0,
        ) {
            strong.push("cjk-strong".into());
        }
    }
    if scripts & SCRIPT_HANGUL != 0 {
        if add(
            &mut fonts,
            "hangul-regular",
            hangul_fallback_files(resolved.regular_tier),
            0,
        ) {
            regular.push("hangul-regular".into());
        }
        if resolved.strong_tier == resolved.regular_tier {
            if fonts.font_data.contains_key("hangul-regular") {
                strong.push("hangul-regular".into());
            }
        } else if add(
            &mut fonts,
            "hangul-strong",
            hangul_fallback_files(resolved.strong_tier),
            0,
        ) {
            strong.push("hangul-strong".into());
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entries() -> Vec<(String, PathBuf)> {
        vec![
            (
                "harmonyos sans black".into(),
                PathBuf::from("HarmonyOS_Sans_Black.ttf"),
            ),
            (
                "harmonyos sans thin".into(),
                PathBuf::from("HarmonyOS_Sans_Thin.ttf"),
            ),
            (
                "harmonyos sans light".into(),
                PathBuf::from("HarmonyOS_Sans_Light.ttf"),
            ),
            (
                "harmonyos sans".into(),
                PathBuf::from("HarmonyOS_Sans_Regular.ttf"),
            ),
            (
                "harmonyos sans medium".into(),
                PathBuf::from("HarmonyOS_Sans_Medium.ttf"),
            ),
            (
                "harmonyos sans bold".into(),
                PathBuf::from("HarmonyOS_Sans_Bold.ttf"),
            ),
            ("misans-regular".into(), PathBuf::from("MiSans-Regular.otf")),
            (
                "microsoft yahei & microsoft yahei ui".into(),
                PathBuf::from("msyh.ttc"),
            ),
        ]
    }

    #[test]
    fn weight_suffixed_family_resolves_sibling_medium_and_bold() {
        let entries = sample_entries();
        let res = resolve_from_entries(&entries, "HarmonyOS Sans Light", FontWeight::Medium);
        assert_eq!(
            res.regular.as_ref().map(|f| f.path.as_path()),
            Some(Path::new("HarmonyOS_Sans_Medium.ttf"))
        );
        assert_eq!(
            res.strong.as_ref().map(|f| f.path.as_path()),
            Some(Path::new("HarmonyOS_Sans_Bold.ttf"))
        );
        assert_eq!(res.regular_tier, WeightTier::Regular);
        assert_eq!(res.strong_tier, WeightTier::Bold);
    }

    #[test]
    fn light_weight_aligns_cjk_fallback_to_light_and_regular() {
        let entries = sample_entries();
        let res = resolve_from_entries(&entries, "HarmonyOS Sans", FontWeight::Light);
        assert_eq!(
            res.regular.as_ref().map(|f| f.path.as_path()),
            Some(Path::new("HarmonyOS_Sans_Light.ttf"))
        );
        assert_eq!(
            res.strong.as_ref().map(|f| f.path.as_path()),
            Some(Path::new("HarmonyOS_Sans_Regular.ttf"))
        );
        assert_eq!(res.regular_tier, WeightTier::Light);
        assert_eq!(res.strong_tier, WeightTier::Regular);
        assert_eq!(yahei_fallback_files(res.regular_tier)[0], "msyhl.ttc");
        assert_eq!(yahei_fallback_files(res.strong_tier)[0], "msyh.ttc");
    }

    #[test]
    fn single_weight_hyphenated_font_keeps_strong_tier_regular() {
        let entries = sample_entries();
        let res = resolve_from_entries(&entries, "MiSans", FontWeight::Medium);
        assert_eq!(
            res.regular.as_ref().map(|f| f.path.as_path()),
            Some(Path::new("MiSans-Regular.otf"))
        );
        assert_eq!(res.regular, res.strong);
        assert_eq!(res.regular_tier, WeightTier::Regular);
        // No bold face exists -> CJK fallback must stay Regular, never jump to Bold.
        assert_eq!(res.strong_tier, WeightTier::Regular);
    }

    #[test]
    fn ttc_face_index_is_selected_and_bounds_checked() {
        let entries = sample_entries();
        let ui = resolve_from_entries(&entries, "Microsoft YaHei UI", FontWeight::Regular);
        let std = resolve_from_entries(&entries, "Microsoft YaHei", FontWeight::Regular);
        assert_eq!(ui.regular.as_ref().map(|f| f.index), Some(1));
        assert_eq!(std.regular.as_ref().map(|f| f.index), Some(0));

        // Synthetic TTC header with 2 faces.
        let hdr = [b't', b't', b'c', b'f', 0, 1, 0, 0, 0, 0, 0, 2];
        assert_eq!(ttc_face_index(&hdr, 0), 0);
        assert_eq!(ttc_face_index(&hdr, 1), 1);
        assert_eq!(ttc_face_index(&hdr, 2), 0);
        assert_eq!(ttc_face_index(b"not-a-ttc", 1), 0);
    }

    #[test]
    fn custom_bold_family_and_weight_override_strong_face_independently() {
        let dir = Path::new("C:\\Windows\\Fonts");
        let res = resolve_font_pair(
            dir,
            "Segoe UI",
            FontWeight::Light,
            "Microsoft YaHei UI",
            Some(FontWeight::Bold),
        );
        assert_eq!(res.regular_tier, WeightTier::Light);
        assert_eq!(res.strong_tier, WeightTier::Bold);
        assert_eq!(res.strong.as_ref().map(|f| f.index), Some(1));
    }
}
