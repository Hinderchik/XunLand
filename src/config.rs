//! Live configuration: `~/.config/xunland/config.toml` with hot reload via `notify`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use notify::{RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};

use crate::model::AppEvent;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Left, Side::Right, Side::Top, Side::Bottom];

    pub fn is_vertical(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }

    pub fn label_ru(self) -> &'static str {
        match self {
            Side::Left => "Слева",
            Side::Right => "Справа",
            Side::Top => "Сверху",
            Side::Bottom => "Снизу",
        }
    }

    pub fn next(self) -> Side {
        match self {
            Side::Left => Side::Right,
            Side::Right => Side::Top,
            Side::Top => Side::Bottom,
            Side::Bottom => Side::Left,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Oled,
    Glass,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotificationMode {
    /// Listen to `Notify` calls on the bus using `BecomeMonitor` (never conflicts with the system daemon).
    Monitor,
    /// Become the `org.freedesktop.Notifications` daemon ourselves.
    Daemon,
    /// Disable notification integration.
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WmBackendKind {
    Auto,
    Kwin,
    Hyprland,
    Sway,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct GeneralConfig {
    /// Screen edge: left / right / top / bottom.
    pub side: Side,
    /// Forced content rotation in degrees: 0, 90, 180 or 270.
    pub rotation: u16,
    /// Gap between the island and the screen edge (logical pixels).
    pub margin: i32,
    /// Monitor connector name (e.g. "DP-1", "eDP-1"); empty = primary monitor.
    pub monitor: String,
    /// "oled" = deep opaque black, "glass" = translucent tinted glass for compositor blur.
    pub theme: ThemeMode,
    /// Background opacity (0.35..=1.0).
    pub opacity: f64,
    /// Ask the compositor for a translucent surface by lowering alpha (use Hyprland layerrule blur).
    pub blur: bool,
    /// Magnetic hover expansion of the collapsed capsule.
    pub hover_expand: bool,
    /// Hide while a fullscreen window is focused.
    pub hide_fullscreen: bool,
    /// Font family used for Cairo text rendering.
    pub font_family: String,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            side: Side::Left,
            rotation: 0,
            margin: 14,
            monitor: String::new(),
            theme: ThemeMode::Oled,
            opacity: 0.96,
            blur: true,
            hover_expand: true,
            hide_fullscreen: true,
            font_family: "Noto Sans".to_string(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PhysicsConfig {
    /// Spring stiffness (N/m analogue). Higher = snappier.
    pub stiffness: f64,
    /// Damping coefficient. Lower relative to 2*sqrt(k*m) = bouncier overshoot.
    pub damping: f64,
    /// Mass of the animated island.
    pub mass: f64,
    /// Extra stiffness multiplier for the detached bubble.
    pub bubble_stiffness: f64,
    /// Hover spring stiffness.
    pub hover_stiffness: f64,
}

impl Default for PhysicsConfig {
    fn default() -> Self {
        Self {
            stiffness: 420.0,
            damping: 26.0,
            mass: 1.0,
            bubble_stiffness: 360.0,
            hover_stiffness: 520.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct GeometryConfig {
    /// Thickness of the collapsed capsule (height for top/bottom, width for left/right).
    pub collapsed_thickness: f64,
    /// Length of the collapsed capsule.
    pub collapsed_length: f64,
    /// Thickness of the expanded card (height for top/bottom, width for left/right).
    pub expanded_thickness: f64,
    /// Corner radius of expanded cards.
    pub radius: f64,
    /// Gap between the main capsule and the detached mini bubble.
    pub bubble_gap: f64,
    /// Size of the square mini bubble.
    pub bubble_size: f64,
}

impl Default for GeometryConfig {
    fn default() -> Self {
        Self {
            collapsed_thickness: 46.0,
            collapsed_length: 208.0,
            expanded_thickness: 336.0,
            radius: 30.0,
            bubble_gap: 10.0,
            bubble_size: 62.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ModulesConfig {
    pub media: bool,
    pub workspaces: bool,
    pub system: bool,
    pub audio: bool,
    pub notifications: bool,
    pub timer: bool,
    pub shelf: bool,
    pub battery: bool,
    pub bluetooth: bool,
    pub gpu: bool,
}

impl Default for ModulesConfig {
    fn default() -> Self {
        Self {
            media: true,
            workspaces: true,
            system: true,
            audio: true,
            notifications: true,
            timer: true,
            shelf: true,
            battery: true,
            bluetooth: true,
            gpu: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TimingConfig {
    pub audio_timeout_ms: u64,
    pub notification_timeout_ms: u64,
    pub osd_timeout_ms: u64,
    pub hover_collapse_ms: u64,
    pub system_poll_ms: u64,
    pub media_position_poll_ms: u64,
}

impl Default for TimingConfig {
    fn default() -> Self {
        Self {
            audio_timeout_ms: 2200,
            notification_timeout_ms: 5500,
            osd_timeout_ms: 2400,
            hover_collapse_ms: 700,
            system_poll_ms: 1000,
            media_position_poll_ms: 1000,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MediaConfig {
    /// Preferred MPRIS player bus name suffix (e.g. "spotify", "firefox", "chromium").
    /// Empty = automatically pick the active player.
    pub preferred_player: String,
    /// Notification sound? (visual only for now, kept for forward compatibility)
    pub artwork_size: u32,
    /// Accent color used when there is no artwork or the artwork is monochrome.
    pub accent_fallback: String,
}

impl Default for MediaConfig {
    fn default() -> Self {
        Self {
            preferred_player: String::new(),
            artwork_size: 144,
            accent_fallback: "#4C8DFF".to_string(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WmConfig {
    pub backend: WmBackendKind,
    pub show_active_window: bool,
}

impl Default for WmConfig {
    fn default() -> Self {
        Self {
            backend: WmBackendKind::Auto,
            show_active_window: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NotificationsConfig {
    pub mode: NotificationMode,
    /// Maximum notifications kept in the island queue.
    pub max_visible: usize,
    /// Keep monitor/daemon notifications on screen even when `expire_timeout = 0` (never expire).
    pub respect_timeout: bool,
}

impl Default for NotificationsConfig {
    fn default() -> Self {
        Self {
            mode: NotificationMode::Monitor,
            max_visible: 4,
            respect_timeout: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Config {
    pub general: GeneralConfig,
    pub physics: PhysicsConfig,
    pub geometry: GeometryConfig,
    pub modules: ModulesConfig,
    pub timing: TimingConfig,
    pub media: MediaConfig,
    pub wm: WmConfig,
    pub notifications: NotificationsConfig,
    /// Optional per-module enable flags added by hand are ignored (serde ignores unknown keys).
    #[serde(skip)]
    pub extra: HashMap<String, String>,
}

impl Config {
    /// Clamp values into safe ranges. Never panics on a hand-edited config.
    pub fn sanitized(mut self) -> Self {
        self.general.rotation = match self.general.rotation {
            0 | 90 | 180 | 270 => self.general.rotation,
            r => ((r as i32 % 360 + 360) % 360 / 90 * 90) as u16,
        };
        self.general.margin = self.general.margin.clamp(0, 200);
        self.general.opacity = self.general.opacity.clamp(0.25, 1.0);
        if self.general.font_family.trim().is_empty() {
            self.general.font_family = "Noto Sans".into();
        }
        self.physics.stiffness = self.physics.stiffness.clamp(40.0, 2000.0);
        self.physics.damping = self.physics.damping.clamp(4.0, 160.0);
        self.physics.mass = self.physics.mass.clamp(0.2, 8.0);
        self.physics.bubble_stiffness = self.physics.bubble_stiffness.clamp(40.0, 2000.0);
        self.physics.hover_stiffness = self.physics.hover_stiffness.clamp(80.0, 2000.0);
        self.geometry.collapsed_thickness = self.geometry.collapsed_thickness.clamp(34.0, 90.0);
        self.geometry.collapsed_length = self.geometry.collapsed_length.clamp(120.0, 360.0);
        self.geometry.expanded_thickness = self.geometry.expanded_thickness.clamp(260.0, 420.0);
        self.geometry.radius = self.geometry.radius.clamp(12.0, 60.0);
        self.geometry.bubble_gap = self.geometry.bubble_gap.clamp(4.0, 40.0);
        self.geometry.bubble_size = self.geometry.bubble_size.clamp(44.0, 96.0);
        self.timing.audio_timeout_ms = self.timing.audio_timeout_ms.clamp(600, 15000);
        self.timing.notification_timeout_ms = self.timing.notification_timeout_ms.clamp(1500, 30000);
        self.timing.osd_timeout_ms = self.timing.osd_timeout_ms.clamp(800, 15000);
        self.timing.hover_collapse_ms = self.timing.hover_collapse_ms.clamp(100, 5000);
        self.timing.system_poll_ms = self.timing.system_poll_ms.clamp(250, 10000);
        self.timing.media_position_poll_ms = self.timing.media_position_poll_ms.clamp(250, 5000);
        self.media.artwork_size = self.media.artwork_size.clamp(64, 512);
        self.notifications.max_visible = self.notifications.max_visible.clamp(1, 10);
        self
    }
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"))
}

pub fn config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home_dir().join(".config"))
        .join("xunland")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.toml")
}

pub fn cache_dir() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home_dir().join(".cache"))
        .join("xunland")
}

pub const DEFAULT_CONFIG_TOML: &str = include_str!("../config/config.toml");

/// Load config from disk; on first start creates the default config file.
pub fn load_or_create(path: &Path) -> anyhow::Result<Config> {
    if !path.exists() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, DEFAULT_CONFIG_TOML)?;
    }
    let text = std::fs::read_to_string(path)?;
    parse(&text)
}

pub fn parse(text: &str) -> anyhow::Result<Config> {
    let config: Config = toml::from_str(text)?;
    Ok(config.sanitized())
}

/// Persist a config back to disk (used by the context menu). Triggers the hot-reload watcher too.
pub fn save(path: &Path, config: &Config) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = toml::to_string_pretty(config)?;
    // Write atomically through a temp file in the same directory.
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Watch the config directory with `notify`, debounce editor write bursts and emit `AppEvent::Config`.
pub fn spawn_watcher(path: PathBuf, event_tx: mpsc::Sender<AppEvent>) {
    std::thread::Builder::new()
        .name("xunland-config-watch".into())
        .spawn(move || {
            let dir = path.parent().map(Path::to_path_buf).unwrap_or_else(config_dir);
            let _ = std::fs::create_dir_all(&dir);
            let (tx, rx) = mpsc::channel::<notify::Result<notify::Event>>();
            let mut watcher = match notify::recommended_watcher(move |res| {
                let _ = tx.send(res);
            }) {
                Ok(w) => w,
                Err(e) => {
                    tracing::warn!("config watcher init failed: {e}");
                    return;
                }
            };
            if let Err(e) = watcher.watch(&dir, RecursiveMode::NonRecursive) {
                tracing::warn!("config watcher watch failed: {e}");
                return;
            }
            let file_name = path.file_name().map(|s| s.to_os_string());
            loop {
                match rx.recv() {
                    Ok(Ok(ev)) => {
                        let relevant = ev.paths.is_empty()
                            || ev.paths.iter().any(|p| p.file_name().map(|n| n.to_os_string()) == file_name);
                        if !relevant {
                            continue;
                        }
                        // Debounce: wait until editors finish writing.
                        while rx.recv_timeout(Duration::from_millis(160)).is_ok() {}
                        match load_or_create(&path) {
                            Ok(cfg) => {
                                let _ = event_tx.send(AppEvent::Config(cfg));
                            }
                            Err(e) => {
                                let _ = event_tx.send(AppEvent::ConfigError(format!(
                                    "Ошибка в config.toml: {e}"
                                )));
                            }
                        }
                    }
                    Ok(Err(e)) => tracing::warn!("config watcher error: {e}"),
                    Err(_) => break,
                }
            }
        })
        .ok();
}
