//! Media and UI DTOs exchanged with the frontend over Tauri events.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum PlaybackStatus {
    Playing,
    Paused,
    #[default]
    Stopped,
}

impl PlaybackStatus {
    pub fn parse(s: &str) -> Self {
        match s {
            "Playing" | "playing" => PlaybackStatus::Playing,
            "Paused" | "paused" => PlaybackStatus::Paused,
            _ => PlaybackStatus::Stopped,
        }
    }
}

/// A snapshot of the active MPRIS player. Positions are in microseconds so
/// the frontend can interpolate smoothly between events.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrackInfo {
    /// D-Bus bus name of the player (e.g. `org.mpris.MediaPlayer2.spotify`).
    pub player: String,
    /// Human readable player identity.
    pub identity: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub status: PlaybackStatus,
    pub position_us: i64,
    pub length_us: i64,
    pub can_next: bool,
    pub can_prev: bool,
    pub can_seek: bool,
    /// `data:` URL of the resized album cover, or empty.
    pub art_data_url: String,
    /// Dominant colour of the cover as `[r, g, b]` in 0..=255.
    pub accent_rgb: [u8; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MediaState {
    pub track: Option<TrackInfo>,
    /// True when at least one MPRIS player is running.
    pub has_player: bool,
}

/// Events pushed to the frontend.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum UiEvent {
    Media(MediaState),
    /// Dominant colour of the current artwork; applied to `--accent-rgb`.
    Accent { rgb: [u8; 3] },
    /// Dock mode changed from Rust (startup, config hot reload, CLI).
    Dock { mode: String },
    /// Volume state: 0..1, muted, and a short human-readable sink name.
    Volume { volume: f32, muted: bool, sink: String },
    /// Wi-Fi / Bluetooth / Do-not-disturb quick toggles.
    Toggles {
        wifi: bool,
        bluetooth: bool,
        dnd: bool,
        volume: f32,
        muted: bool,
    },
    /// Frontend asked to become click-through (or interactive again).
    Interactive { enabled: bool },
}
