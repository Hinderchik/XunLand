//! Shared data model exchanged between background services and the GTK/Cairo UI.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use crate::config::Config;

/// Decoded, resized album art with a small extracted palette.
#[derive(Clone, Debug)]
pub struct Artwork {
    /// Stable hash of the artwork URL (used as cache key in the renderer).
    pub id: u64,
    pub width: u32,
    pub height: u32,
    /// Premultiplied BGRA, 4 bytes per pixel (Cairo ARGB32 on little endian).
    pub pixels: Arc<Vec<u8>>,
    /// Four accent colours sorted by prominence, RGB 0..1.
    pub palette: [[f32; 3]; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackStatus {
    Playing,
    Paused,
    Stopped,
}

impl PlaybackStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            PlaybackStatus::Playing => "Playing",
            PlaybackStatus::Paused => "Paused",
            PlaybackStatus::Stopped => "Stopped",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "Playing" => PlaybackStatus::Playing,
            "Paused" => PlaybackStatus::Paused,
            _ => PlaybackStatus::Stopped,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PlayerSnapshot {
    pub id: String,
    pub identity: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub status: PlaybackStatus,
    /// Position in microseconds at the moment `position_at` was recorded.
    pub position_us: i64,
    pub position_at: Instant,
    pub length_us: i64,
    pub track_id: String,
    pub art_url: String,
    pub art: Option<Artwork>,
    pub can_go_next: bool,
    pub can_go_previous: bool,
    pub can_seek: bool,
}

impl Default for PlayerSnapshot {
    fn default() -> Self {
        Self {
            id: String::new(),
            identity: String::new(),
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            status: PlaybackStatus::Stopped,
            position_us: 0,
            position_at: Instant::now(),
            length_us: 0,
            track_id: String::new(),
            art_url: String::new(),
            art: None,
            can_go_next: false,
            can_go_previous: false,
            can_seek: false,
        }
    }
}

impl PlayerSnapshot {
    /// Interpolated playback position in microseconds, clamped to track length.
    pub fn live_position_us(&self) -> i64 {
        let mut pos = self.position_us;
        if self.status == PlaybackStatus::Playing {
            pos += self.position_at.elapsed().as_micros() as i64;
        }
        if self.length_us > 0 {
            pos.clamp(0, self.length_us)
        } else {
            pos.max(0)
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct MediaState {
    pub players: Vec<PlayerSnapshot>,
    pub active: usize,
}

impl MediaState {
    pub fn active(&self) -> Option<&PlayerSnapshot> {
        self.players.get(self.active)
    }
}

#[derive(Clone, Debug)]
pub struct WorkspaceInfo {
    /// Numeric or stable identifier used for switching.
    pub id: u32,
    pub name: String,
    pub active: bool,
    pub urgent: bool,
}

#[derive(Clone, Debug)]
pub struct ActiveWindowInfo {
    pub title: String,
    pub app: String,
    pub icon_path: Option<PathBuf>,
    pub fullscreen: bool,
}

#[derive(Clone, Debug, Default)]
pub struct WmSnapshot {
    pub backend: String,
    pub workspaces: Vec<WorkspaceInfo>,
    pub active: Option<u32>,
    pub active_window: Option<ActiveWindowInfo>,
}

impl WmSnapshot {
    pub fn fullscreen(&self) -> bool {
        self.active_window.as_ref().is_some_and(|w| w.fullscreen)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioKind {
    Output,
    Microphone,
}

#[derive(Clone, Debug)]
pub struct AudioState {
    pub volume: f32,
    pub muted: bool,
    pub sink_name: String,
    pub sink_desc: String,
    pub mic_volume: f32,
    pub mic_muted: bool,
    pub source_desc: String,
}

impl Default for AudioState {
    fn default() -> Self {
        Self {
            volume: 0.0,
            muted: false,
            sink_name: String::new(),
            sink_desc: "Аудиовыход".into(),
            mic_volume: 0.0,
            mic_muted: false,
            source_desc: "Микрофон".into(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SystemSnapshot {
    pub cpu_percent: f32,
    pub mem_percent: f32,
    pub mem_used_gb: f32,
    pub mem_total_gb: f32,
    pub temp_c: Option<f32>,
    pub net_rx_bps: f64,
    pub net_tx_bps: f64,
    pub load_avg: f32,
    pub uptime_secs: u64,
}

#[derive(Clone, Debug, Default)]
pub struct GpuSnapshot {
    pub name: String,
    pub util: u32,
    pub mem_util: u32,
    pub temp: u32,
    pub pstate: String,
    pub mem_used_mb: u64,
    pub mem_total_mb: u64,
}

#[derive(Clone, Debug, Default)]
pub struct BatteryInfo {
    pub present: bool,
    pub percent: f32,
    pub state: String,
    pub time_to_empty_s: Option<i64>,
    pub time_to_full_s: Option<i64>,
}

#[derive(Clone, Debug, Default)]
pub struct BtDevice {
    pub name: String,
    pub connected: bool,
    pub battery: Option<u8>,
}

#[derive(Clone, Debug)]
pub struct NotificationItem {
    pub id: u32,
    pub app_name: String,
    pub app_icon: String,
    pub summary: String,
    pub body: String,
    /// Pairs of (action id, label).
    pub actions: Vec<(String, String)>,
    pub urgency: u8,
    pub timeout_ms: i64,
    pub progress: Option<i32>,
    pub received_at: Instant,
    /// Set by the UI when the notification should disappear.
    pub expires_at: Option<Instant>,
}

impl NotificationItem {
    pub fn from_raw(
        id: u32,
        app_name: String,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        urgency: u8,
        timeout_ms: i64,
        progress: Option<i32>,
    ) -> Self {
        let mut pairs = Vec::new();
        let mut it = actions.into_iter();
        while let (Some(k), Some(v)) = (it.next(), it.next()) {
            pairs.push((k, v));
        }
        Self {
            id,
            app_name,
            app_icon,
            summary,
            body,
            actions: pairs,
            urgency,
            timeout_ms,
            progress,
            received_at: Instant::now(),
            expires_at: None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum AppEvent {
    Config(Config),
    ConfigError(String),
    Toggle,
    Media(MediaState),
    Wm(WmSnapshot),
    Audio(AudioState),
    System(SystemSnapshot),
    Gpu(Option<GpuSnapshot>),
    Battery(Option<BatteryInfo>),
    Bluetooth(Vec<BtDevice>),
    Notification(NotificationItem),
    DismissNotification(u32),
}

#[derive(Clone, Debug)]
pub enum MediaCommand {
    PlayPause,
    Next,
    Previous,
    /// Absolute target position in microseconds.
    SeekTo(i64),
    SelectPlayer(String),
}

#[derive(Clone, Debug)]
pub enum AudioCommand {
    /// Linear volume 0.0..=1.0 (1.0 = 100 %).
    SetVolume(f32),
    ToggleMute,
    SetMicVolume(f32),
    ToggleMicMute,
}

#[derive(Clone, Debug)]
pub enum WmCommand {
    SwitchWorkspace(u32),
}
