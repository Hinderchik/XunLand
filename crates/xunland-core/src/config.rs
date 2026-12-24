//! Live configuration for the Tauri UI shell: `~/.config/xunland/config.toml`.
//!
//! Only UI-shell settings live here. The legacy GTK4 shell keeps its own
//! sections; unknown keys are ignored on both sides, so one file serves both
//! binaries while the migration is in flight.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::dock::DockMode;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DockConfig {
    /// One of the six docking modes.
    pub mode: DockMode,
    /// Canvas size of the transparent window (logical pixels). Must stay big
    /// enough for the expanded card in every mode plus shadow/ear padding.
    pub canvas_width: f64,
    pub canvas_height: f64,
    /// Idle pill (top modes: 200x34, side modes: 42x136).
    pub idle_width: f64,
    pub idle_height: f64,
    /// Compact activity pill (top modes only: 310x38).
    pub compact_width: f64,
    pub compact_height: f64,
    /// Expanded card (top modes: 420x165, side modes: 380x165).
    pub expanded_width: f64,
    pub expanded_height: f64,
    /// Side-mode compact capsule (42x136).
    pub side_compact_width: f64,
    pub side_compact_height: f64,
    /// Side-mode expanded card (380x165).
    pub side_expanded_width: f64,
    pub side_expanded_height: f64,
    /// Hover delay before expanding, milliseconds.
    pub hover_expand_ms: u64,
    /// Collapse delay after the pointer leaves, milliseconds.
    pub hover_collapse_ms: u64,
}

impl Default for DockConfig {
    fn default() -> Self {
        Self {
            mode: DockMode::FloatingTop,
            canvas_width: 460.0,
            canvas_height: 240.0,
            idle_width: 200.0,
            idle_height: 34.0,
            compact_width: 310.0,
            compact_height: 38.0,
            expanded_width: 420.0,
            expanded_height: 165.0,
            side_compact_width: 42.0,
            side_compact_height: 136.0,
            side_expanded_width: 380.0,
            side_expanded_height: 165.0,
            hover_expand_ms: 160,
            hover_collapse_ms: 220,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MediaConfig {
    /// Preferred MPRIS player bus-name suffix (e.g. "spotify", "firefox"); empty = active player.
    pub preferred_player: String,
    /// Side length of the resized cover passed to the UI as a data URL.
    pub artwork_size: u32,
    /// Fallback accent colour as `#RRGGBB` when there is no artwork.
    pub accent_fallback: String,
    /// Poll interval for playback position, milliseconds.
    pub position_poll_ms: u64,
}

impl Default for MediaConfig {
    fn default() -> Self {
        Self {
            preferred_player: String::new(),
            artwork_size: 160,
            accent_fallback: "#788CFF".to_string(),
            position_poll_ms: 1000,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SystemConfig {
    /// Poll interval for volume / toggles, milliseconds.
    pub poll_ms: u64,
    /// Enable the volume toggle group in the expanded card.
    pub quick_toggles: bool,
    /// Apply a compositor hint: keep the island out of window lists.
    pub compositor_hints: bool,
}

impl Default for SystemConfig {
    fn default() -> Self {
        Self {
            poll_ms: 1500,
            quick_toggles: true,
            compositor_hints: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Config {
    pub dock: DockConfig,
    pub media: MediaConfig,
    pub system: SystemConfig,
}

impl Config {
    /// Clamp values into safe ranges; never panics on hand-edited files.
    pub fn sanitized(mut self) -> Self {
        self.dock.canvas_width = self.dock.canvas_width.clamp(320.0, 1600.0);
        self.dock.canvas_height = self.dock.canvas_height.clamp(180.0, 1200.0);
        self.dock.idle_width = self.dock.idle_width.clamp(140.0, 420.0);
        self.dock.idle_height = self.dock.idle_height.clamp(28.0, 64.0);
        self.dock.compact_width = self.dock.compact_width.clamp(240.0, 460.0);
        self.dock.compact_height = self.dock.compact_height.clamp(28.0, 64.0);
        self.dock.expanded_width = self.dock.expanded_width.clamp(340.0, 460.0);
        self.dock.expanded_height = self.dock.expanded_height.clamp(140.0, 220.0);
        self.dock.side_compact_width = self.dock.side_compact_width.clamp(34.0, 72.0);
        self.dock.side_compact_height = self.dock.side_compact_height.clamp(96.0, 200.0);
        self.dock.side_expanded_width = self.dock.side_expanded_width.clamp(320.0, 420.0);
        self.dock.side_expanded_height = self.dock.side_expanded_height.clamp(140.0, 220.0);
        self.dock.hover_expand_ms = self.dock.hover_expand_ms.clamp(0, 1000);
        self.dock.hover_collapse_ms = self.dock.hover_collapse_ms.clamp(0, 2000);
        self.media.artwork_size = self.media.artwork_size.clamp(64, 512);
        self.media.position_poll_ms = self.media.position_poll_ms.clamp(250, 5000);
        self.system.poll_ms = self.system.poll_ms.clamp(500, 10000);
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

/// Parse config text. Missing keys take defaults so old files keep loading.
pub fn parse(text: &str) -> anyhow::Result<Config> {
    let config: Config = toml::from_str(text)?;
    Ok(config.sanitized())
}

/// Load config from disk; creates the default file on first start.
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

/// Persist config atomically.
pub fn save(path: &Path, config: &Config) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = toml::to_string_pretty(config)?;
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_config_without_dock_section_loads() {
        let legacy = r#"
[general]
side = "left"
margin = 14

[modules]
media = true
"#;
        let cfg = parse(legacy).expect("legacy file must parse");
        assert_eq!(cfg.dock.mode, DockMode::FloatingTop);
        assert!((cfg.dock.canvas_width - 460.0).abs() < 0.01);
        assert!((cfg.dock.canvas_height - 240.0).abs() < 0.01);
    }

    #[test]
    fn dock_mode_roundtrips_kebab_case() {
        let json = serde_json::to_string(&DockMode::DockedLeft).unwrap();
        assert_eq!(json, "\"docked-left\"");
        let back: DockMode = serde_json::from_str("\"floating-right\"").unwrap();
        assert_eq!(back, DockMode::FloatingRight);
    }

    #[test]
    fn sanitized_clamps_geometry() {
        let mut cfg = Config::default();
        cfg.dock.canvas_width = 10.0;
        cfg.dock.hover_expand_ms = 99_999;
        let cfg = cfg.sanitized();
        assert_eq!(cfg.dock.canvas_width, 320.0);
        assert_eq!(cfg.dock.hover_expand_ms, 1000);
    }
}
