//! Interface languages.
//!
//! The English text is the key: `tr("End task")` returns the text in the current language, or
//! the English text itself when there is no translation. `trf("End {0}?", &[&name])` does the
//! same for sentences with values in them; translations may reorder `{0}`, `{1}`, ...
//!
//! All translations live in one table, `i18n_table.rs`: one line per string, one column per
//! language. Adding a language means adding a column there and a variant to [`Language`].

use crate::i18n_table::TABLE;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt::{Display, Write};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

/// The language chosen in Settings.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Language {
    /// Follow the Windows display language.
    #[default]
    System,
    English,
    ChineseSimplified,
    Japanese,
}

impl Language {
    pub const ALL: [Language; 4] = [
        Language::System,
        Language::English,
        Language::ChineseSimplified,
        Language::Japanese,
    ];

    /// Name in the language list. Each language is written in its own script so that it can be
    /// found even when the interface is currently in a language the reader does not know.
    pub fn label(self) -> &'static str {
        match self {
            Language::System => "Use system setting",
            Language::English => "English",
            Language::ChineseSimplified => "\u{7b80}\u{4f53}\u{4e2d}\u{6587}",
            Language::Japanese => "\u{65e5}\u{672c}\u{8a9e}",
        }
    }

    pub fn resolve(self) -> Lang {
        match self {
            Language::System => system_language(),
            Language::English => Lang::En,
            Language::ChineseSimplified => Lang::ZhCn,
            Language::Japanese => Lang::Ja,
        }
    }
}

/// A language the interface can actually be shown in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    En = 0,
    ZhCn = 1,
    Ja = 2,
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

pub fn set_language(language: Language) {
    CURRENT.store(language.resolve() as u8, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Lang::ZhCn,
        2 => Lang::Ja,
        _ => Lang::En,
    }
}

/// The Windows display language of the current user, mapped to what we have.
fn system_language() -> Lang {
    let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    match id & 0x3ff {
        // Chinese: Simplified for China and Singapore. Traditional-script regions get English
        // until there is a Traditional Chinese translation.
        0x04 if matches!(id, 0x0804 | 0x1004) => Lang::ZhCn,
        0x11 => Lang::Ja,
        _ => Lang::En,
    }
}

fn map() -> &'static HashMap<&'static str, (&'static str, &'static str)> {
    static MAP: OnceLock<HashMap<&'static str, (&'static str, &'static str)>> = OnceLock::new();
    MAP.get_or_init(|| TABLE.iter().map(|(en, zh, ja)| (*en, (*zh, *ja))).collect())
}

/// Translate a piece of interface text.
pub fn tr(text: &str) -> &str {
    let lang = lang();
    if lang == Lang::En || text.is_empty() {
        return text;
    }
    match map().get(text) {
        Some((zh, ja)) => {
            let found = if lang == Lang::ZhCn { zh } else { ja };
            if found.is_empty() { text } else { found }
        }
        None => {
            note_missing(text);
            text
        }
    }
}

/// Translate a sentence and fill in `{0}`, `{1}`, ... from `args`.
pub fn trf(template: &str, args: &[&dyn Display]) -> String {
    fill(tr(template), args)
}

fn fill(template: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        // "{3}": a digit between braces. Anything else is ordinary text.
        if c == '{'
            && let Some(d) = chars.peek().copied().filter(char::is_ascii_digit)
        {
            let mut look = chars.clone();
            look.next();
            if look.peek() == Some(&'}') {
                chars.next();
                chars.next();
                if let Some(arg) = args.get(d as usize - '0' as usize) {
                    let _ = write!(out, "{arg}");
                }
                continue;
            }
        }
        out.push(c);
    }
    out
}

/// Development aid: with `RTM_I18N_LOG=<file>` every text that had no translation is appended
/// to that file once.
fn note_missing(text: &str) {
    use std::collections::HashSet;
    use std::sync::Mutex;
    static LOG: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    static SEEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    let Some(path) = LOG.get_or_init(|| std::env::var_os("RTM_I18N_LOG").map(Into::into)) else {
        return;
    };
    let Ok(mut seen) = SEEN.lock() else { return };
    if seen
        .get_or_insert_with(HashSet::new)
        .insert(text.to_string())
    {
        use std::io::Write as _;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(f, "{text:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn placeholders(s: &str) -> Vec<char> {
        let mut found: Vec<char> = Vec::new();
        let b: Vec<char> = s.chars().collect();
        for i in 0..b.len().saturating_sub(2) {
            if b[i] == '{' && b[i + 1].is_ascii_digit() && b[i + 2] == '}' {
                found.push(b[i + 1]);
            }
        }
        found.sort();
        found
    }

    #[test]
    fn fills_and_reorders() {
        assert_eq!(fill("End {0}?", &[&"notepad.exe"]), "End notepad.exe?");
        assert_eq!(fill("{1} of {0}", &[&"a", &2]), "2 of a");
        assert_eq!(fill("no values {here}", &[]), "no values {here}");
        assert_eq!(fill("\u{4e2d}{0}\u{6587}", &[&7]), "\u{4e2d}7\u{6587}");
    }

    #[test]
    fn table_is_complete_and_consistent() {
        let mut keys = HashSet::new();
        for (en, zh, ja) in TABLE {
            assert!(keys.insert(*en), "duplicate entry: {en:?}");
            assert!(!zh.is_empty(), "no Chinese text for {en:?}");
            assert!(!ja.is_empty(), "no Japanese text for {en:?}");
            assert_eq!(
                placeholders(en),
                placeholders(zh),
                "placeholders differ (zh): {en:?}"
            );
            assert_eq!(
                placeholders(en),
                placeholders(ja),
                "placeholders differ (ja): {en:?}"
            );
            assert_eq!(
                en.ends_with('\u{2026}'),
                zh.ends_with('\u{2026}'),
                "ellipsis (zh): {en:?}"
            );
        }
    }

    /// Every `tr("...")` / `trf("...")` in the sources must have an entry in the table.
    #[test]
    fn every_string_in_the_code_is_translated() {
        let sources = [
            include_str!("app.rs"),
            include_str!("taskbar.rs"),
            include_str!("tray.rs"),
            include_str!("install.rs"),
            include_str!("main.rs"),
            include_str!("model.rs"),
            include_str!("sys/shell.rs"),
            include_str!("sys/process.rs"),
            include_str!("sys/services.rs"),
            include_str!("ui/mod.rs"),
            include_str!("ui/details.rs"),
            include_str!("ui/history.rs"),
            include_str!("ui/performance.rs"),
            include_str!("ui/processes.rs"),
            include_str!("ui/services.rs"),
            include_str!("ui/settings_page.rs"),
            include_str!("ui/startup.rs"),
            include_str!("ui/users.rs"),
            include_str!("ui/widgets.rs"),
        ];
        let keys: HashSet<&str> = TABLE.iter().map(|e| e.0).collect();
        let mut missing: Vec<String> = Vec::new();
        for src in sources {
            for marker in ["tr(", "trf("] {
                let mut rest = src;
                while let Some(pos) = rest.find(marker) {
                    let before_ok = pos == 0
                        || !rest[..pos].ends_with(|c: char| c.is_alphanumeric() || c == '_');
                    rest = &rest[pos + marker.len()..];
                    let trimmed = rest.trim_start();
                    if !before_ok || !trimmed.starts_with('"') {
                        continue;
                    }
                    // Read the Rust string literal and turn its escapes into the real text.
                    let mut text = String::new();
                    let mut chars = trimmed[1..].chars();
                    while let Some(c) = chars.next() {
                        match c {
                            '"' => break,
                            '\\' => match chars.next() {
                                Some('n') => text.push('\n'),
                                Some('"') => text.push('"'),
                                Some('\\') => text.push('\\'),
                                Some('u') => {
                                    let hex: String =
                                        chars.by_ref().skip(1).take_while(|c| *c != '}').collect();
                                    text.push(
                                        char::from_u32(u32::from_str_radix(&hex, 16).unwrap())
                                            .unwrap(),
                                    );
                                }
                                Some('\n') => {
                                    // line continuation: skip the indentation of the next line
                                    let remaining = chars.as_str().trim_start();
                                    chars = remaining.chars();
                                }
                                Some('\r') if chars.as_str().starts_with('\n') => {
                                    // CRLF line continuation (e.g. Windows git checkout with autocrlf)
                                    let remaining = chars.as_str()[1..].trim_start();
                                    chars = remaining.chars();
                                }
                                Some(other) => text.push(other),
                                None => {}
                            },
                            other => text.push(other),
                        }
                    }
                    if !keys.contains(text.as_str()) {
                        missing.push(text);
                    }
                }
            }
        }
        // Text that reaches `tr` through a value rather than a literal.
        use crate::model::{Priority, ProcStatus, ServiceState, StartupSource};
        use crate::settings::{Tab, TaskbarStyle, ThemePref, UpdateSpeed};
        let mut indirect: Vec<&str> = vec![Language::System.label(), Tab::Settings.title()];
        indirect.extend(Tab::PAGES.iter().map(|t| t.title()));
        indirect.extend(UpdateSpeed::ALL.iter().map(|s| s.label()));
        indirect.extend(ThemePref::ALL.iter().map(|s| s.label()));
        indirect.extend(TaskbarStyle::ALL.iter().map(|s| s.label()));
        indirect.extend(Priority::ALL.iter().map(|s| s.label()));
        indirect.extend(
            crate::ui::details::Col::ALL
                .iter()
                .flat_map(|c| [c.title(), c.short()]),
        );
        indirect.extend(crate::ui::processes::Col::ALL.iter().map(|c| c.label()));
        indirect.extend(
            [
                ProcStatus::Running,
                ProcStatus::Suspended,
                ProcStatus::NotResponding,
            ]
            .iter()
            .map(|s| s.label()),
        );
        indirect.extend(
            [
                ServiceState::Stopped,
                ServiceState::Running,
                ServiceState::Paused,
                ServiceState::StartPending,
                ServiceState::StopPending,
                ServiceState::ContinuePending,
                ServiceState::PausePending,
            ]
            .iter()
            .map(|s| s.label()),
        );
        indirect.extend(
            [
                StartupSource::RegistryUser,
                StartupSource::RegistryMachine,
                StartupSource::RegistryMachine32,
                StartupSource::FolderUser,
                StartupSource::FolderCommon,
            ]
            .iter()
            .map(|s| s.label()),
        );
        indirect.extend([
            "Automatic",
            "Manual",
            "Disabled",
            "Boot",
            "System",
            "Connected",
            "Connecting",
            "Disconnected",
            "Idle",
            "Shadowing",
            "Ethernet",
            "Wi-Fi",
            "Cellular",
            "Network",
            "Removable",
            "Unknown",
            "Volume",
        ]);
        for text in indirect {
            if !text.is_empty() && !keys.contains(text) {
                missing.push(text.to_string());
            }
        }
        missing.sort();
        missing.dedup();
        assert!(
            missing.is_empty(),
            "no translation for:\n{}",
            missing.join("\n")
        );
    }
}
