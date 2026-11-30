//! User settings, stored as JSON in `%APPDATA%\RustTaskManager\settings.json`.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;

static SETTINGS_LOCK: Mutex<()> = Mutex::new(());

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub enum Tab {
    #[default]
    Processes,
    Performance,
    AppHistory,
    Startup,
    Users,
    Details,
    Services,
    Settings,
}

impl Tab {
    pub const PAGES: [Tab; 7] = [
        Tab::Processes,
        Tab::Performance,
        Tab::AppHistory,
        Tab::Startup,
        Tab::Users,
        Tab::Details,
        Tab::Services,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Processes => "Processes",
            Tab::Performance => "Performance",
            Tab::AppHistory => "App history",
            Tab::Startup => "Startup apps",
            Tab::Users => "Users",
            Tab::Details => "Details",
            Tab::Services => "Services",
            Tab::Settings => "Settings",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum UpdateSpeed {
    High,
    #[default]
    Normal,
    Low,
    Paused,
}

impl UpdateSpeed {
    pub const ALL: [UpdateSpeed; 4] = [
        UpdateSpeed::High,
        UpdateSpeed::Normal,
        UpdateSpeed::Low,
        UpdateSpeed::Paused,
    ];

    pub fn label(self) -> &'static str {
        match self {
            UpdateSpeed::High => "High (0.5 s)",
            UpdateSpeed::Normal => "Normal (1 s)",
            UpdateSpeed::Low => "Low (4 s)",
            UpdateSpeed::Paused => "Paused",
        }
    }

    pub fn interval_ms(self) -> u64 {
        match self {
            UpdateSpeed::High => 500,
            UpdateSpeed::Normal | UpdateSpeed::Paused => 1000,
            UpdateSpeed::Low => 4000,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ThemePref {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemePref {
    pub const ALL: [ThemePref; 3] = [ThemePref::System, ThemePref::Light, ThemePref::Dark];
    pub fn label(self) -> &'static str {
        match self {
            ThemePref::System => "Use system setting",
            ThemePref::Light => "Light",
            ThemePref::Dark => "Dark",
        }
    }
}

/// What is shown in the notification area.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TrayStyle {
    Off,
    /// One icon with a bar each for CPU, memory, GPU and disk.
    #[default]
    Meter,
    /// One small history graph per resource.
    Graphs,
}

impl TrayStyle {
    pub const ALL: [TrayStyle; 3] = [TrayStyle::Meter, TrayStyle::Graphs, TrayStyle::Off];
    pub fn label(self) -> &'static str {
        match self {
            TrayStyle::Off => "Off",
            TrayStyle::Meter => "One icon",
            TrayStyle::Graphs => "One icon per resource",
        }
    }
}

/// What is shown directly on the Windows taskbar.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TaskbarStyle {
    Off,
    /// Mini animated sparklines with live readings.
    #[default]
    Graph,
    /// Animated level bars with live readings.
    Bars,
}

impl TaskbarStyle {
    pub const ALL: [TaskbarStyle; 3] = [TaskbarStyle::Graph, TaskbarStyle::Bars, TaskbarStyle::Off];
    pub fn label(self) -> &'static str {
        match self {
            TaskbarStyle::Off => "Off",
            TaskbarStyle::Graph => "Sparkline graphs",
            TaskbarStyle::Bars => "Level bars",
        }
    }
}

/// Which system resources are shown on the taskbar widget and tray meter.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(default)]
pub struct MeterMetrics {
    pub network: bool,
    pub cpu: bool,
    pub gpu: bool,
    pub memory: bool,
    pub disk: bool,
}

impl Default for MeterMetrics {
    fn default() -> Self {
        Self {
            network: true,
            cpu: true,
            gpu: true,
            memory: true,
            disk: true,
        }
    }
}

impl MeterMetrics {
    pub const BIT_NETWORK: u8 = 1 << 0;
    pub const BIT_CPU: u8 = 1 << 1;
    pub const BIT_GPU: u8 = 1 << 2;
    pub const BIT_MEMORY: u8 = 1 << 3;
    pub const BIT_DISK: u8 = 1 << 4;

    pub fn any(self) -> bool {
        self.network || self.cpu || self.gpu || self.memory || self.disk
    }

    pub fn to_bits(self) -> u8 {
        (if self.network { Self::BIT_NETWORK } else { 0 })
            | (if self.cpu { Self::BIT_CPU } else { 0 })
            | (if self.gpu { Self::BIT_GPU } else { 0 })
            | (if self.memory { Self::BIT_MEMORY } else { 0 })
            | (if self.disk { Self::BIT_DISK } else { 0 })
    }

    pub fn from_bits(bits: u8) -> Self {
        Self {
            network: bits & Self::BIT_NETWORK != 0,
            cpu: bits & Self::BIT_CPU != 0,
            gpu: bits & Self::BIT_GPU != 0,
            memory: bits & Self::BIT_MEMORY != 0,
            disk: bits & Self::BIT_DISK != 0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CpuGraphMode {
    #[default]
    Overall,
    Logical,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub language: crate::i18n::Language,
    pub default_tab: Tab,
    pub update_speed: UpdateSpeed,
    pub theme: ThemePref,
    pub always_on_top: bool,
    pub nav_collapsed: bool,
    /// Processes tab: group into Apps / Background processes / Windows processes.
    pub group_by_type: bool,
    pub cpu_graph: CpuGraphMode,
    pub show_kernel_times: bool,
    pub confirm_end_process: bool,
    /// Sample GPU counters (the most expensive data source).
    pub monitor_gpu: bool,
    /// Names of the visible columns on the Details tab (empty = defaults).
    pub details_columns: Vec<String>,
    /// Live meter in the notification area.
    pub tray: TrayStyle,
    /// Embedded live status bar on the Windows taskbar.
    pub taskbar: TaskbarStyle,
    /// Which metrics are displayed in the taskbar status bar and tray meter.
    pub meter_metrics: MeterMetrics,
    /// User horizontal drag offset (in physical pixels) relative to default taskbar dock position.
    pub taskbar_offset_x: i32,
    /// Closing the window keeps the program (and the meter) running.
    pub close_to_tray: bool,
    pub welcome_seen: bool,
    /// The "still running here" notification is shown only once.
    pub tray_hint_shown: bool,
    /// "Not now" on the reminder to use this as the Task Manager: never ask again.
    pub takeover_prompt_dismissed: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: crate::i18n::Language::System,
            default_tab: Tab::Processes,
            update_speed: UpdateSpeed::Normal,
            theme: ThemePref::System,
            always_on_top: false,
            nav_collapsed: false,
            group_by_type: true,
            cpu_graph: CpuGraphMode::Overall,
            show_kernel_times: false,
            confirm_end_process: true,
            monitor_gpu: true,
            details_columns: Vec::new(),
            tray: TrayStyle::Meter,
            taskbar: TaskbarStyle::Graph,
            meter_metrics: MeterMetrics::default(),
            taskbar_offset_x: 0,
            close_to_tray: true,
            welcome_seen: false,
            tray_hint_shown: false,
            takeover_prompt_dismissed: false,
        }
    }
}

/// `%APPDATA%\RustTaskManager` (created on demand).
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("RustTaskManager");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

impl Settings {
    fn path() -> PathBuf {
        data_dir().join("settings.json")
    }

    pub fn load() -> Settings {
        let _g = SETTINGS_LOCK.lock().ok();
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let _g = SETTINGS_LOCK.lock().ok();
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::path(), json);
        }
    }

    /// Atomically load, mutate, and save settings on disk (used when the taskbar/tray menu
    /// changes an option while the main window may be hidden).
    pub fn update_on_disk(f: impl FnOnce(&mut Settings)) -> Settings {
        let _g = SETTINGS_LOCK.lock().ok();
        let mut s: Settings = std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|txt| serde_json::from_str(&txt).ok())
            .unwrap_or_default();
        f(&mut s);
        if let Ok(json) = serde_json::to_string_pretty(&s) {
            let _ = std::fs::write(Self::path(), json);
        }
        s
    }
}
