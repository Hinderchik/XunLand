//! Tauri commands invoked from the frontend.
//!
//! These are thin adapters: they validate input, forward to background
//! services over channels or reapply layer-shell / input-shape state on the
//! GTK main thread, and return the new state to the caller.

use std::sync::Mutex;

use serde::Serialize;
use tauri::{Manager, State, WebviewWindow};
use xunland_core::DockMode;
use xunland_core::config::Config;
use xunland_core::media::UiEvent;

use crate::audio::AudioCommand;
use crate::bridge::Bridge;
use crate::linux;
use crate::media::MediaCommand;
use crate::state::AppState;

static MEDIA_TX: Mutex<Option<std::sync::mpsc::Sender<MediaCommand>>> = Mutex::new(None);
static AUDIO_TX: Mutex<Option<std::sync::mpsc::Sender<AudioCommand>>> = Mutex::new(None);

pub fn register_channels(
    media: std::sync::mpsc::Sender<MediaCommand>,
    audio: std::sync::mpsc::Sender<AudioCommand>,
) {
    *MEDIA_TX.lock().unwrap() = Some(media);
    *AUDIO_TX.lock().unwrap() = Some(audio);
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    pub config: Config,
    pub mode: String,
    pub interactive: bool,
}

/// Initial snapshot for the frontend: config, dock mode and interaction state.
#[tauri::command]
pub fn get_bootstrap(state: State<'_, AppState>) -> Bootstrap {
    let cfg = state.config();
    Bootstrap {
        mode: cfg.dock.mode.as_str().to_string(),
        config: cfg,
        interactive: true,
    }
}

/// Switches the island between the six docking modes. Applies layer-shell
/// anchors (Wayland) or window position (X11) on the GTK main thread, persists
/// the choice and emits `UiEvent::Dock` so the frontend updates `data-dock`.
#[tauri::command]
pub fn set_dock_mode(
    app: tauri::AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    mode: String,
) -> Result<String, String> {
    let mode: DockMode = serde_json::from_value(serde_json::Value::String(mode.clone()))
        .map_err(|_| format!("неизвестный режим крепления: {mode}"))?;

    // Persist into the live config (best effort; the watcher will also fire).
    let mut cfg = state.config();
    cfg.dock.mode = mode;
    state.set_config(cfg.clone());
    if let Err(e) = xunland_core::config::save(state.config_path(), &cfg) {
        tracing::warn!("не удалось сохранить config.toml: {e}");
    }

    let app_for_main = app.clone();
    let _ = app.run_on_main_thread(move || {
        linux::set_dock_mode_on_main(&window, mode);
        let _ = app_for_main;
    });

    let bridge = app.state::<Bridge>().inner().clone();
    bridge.emit_dock(mode);
    Ok(mode.as_str().to_string())
}

/// Toggles click-through. `enabled = true` means the island receives clicks
/// (its own DOM handles `mouseenter`/`mouseleave`), `false` makes the whole
/// canvas transparent to pointer events.
#[tauri::command]
pub fn set_interactive(window: WebviewWindow, enabled: bool) {
    let w = window.clone();
    let _ = window.app_handle().run_on_main_thread(move || {
        linux::set_input_region(&w, enabled);
    });
}

/// Latest config snapshot (used after a config-file reload event).
#[tauri::command]
pub fn get_state(state: State<'_, AppState>) -> Config {
    state.config()
}

/// Sends a media control command to the MPRIS thread.
#[tauri::command]
pub fn media_command(command: String, value: Option<i64>) -> Result<(), String> {
    let cmd = match command.as_str() {
        "playPause" | "play_pause" | "toggle" => MediaCommand::PlayPause,
        "next" => MediaCommand::Next,
        "previous" | "prev" => MediaCommand::Previous,
        "cyclePlayer" => MediaCommand::CyclePlayer,
        "seekTo" => MediaCommand::SeekTo(value.unwrap_or(0)),
        other => return Err(format!("неизвестная команда плеера: {other}")),
    };
    let tx = MEDIA_TX.lock().map_err(|e| e.to_string())?;
    tx.as_ref()
        .ok_or_else(|| "медиа-сервис не запущен".to_string())?
        .send(cmd)
        .map_err(|e| e.to_string())
}

/// Sets the output volume (linear 0..=1).
#[tauri::command]
pub fn set_volume(volume: f32) -> Result<(), String> {
    let tx = AUDIO_TX.lock().map_err(|e| e.to_string())?;
    tx.as_ref()
        .ok_or_else(|| "аудио-сервис не запущен".to_string())?
        .send(AudioCommand::SetVolume(volume.clamp(0.0, 1.5)))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn toggle_mute() -> Result<(), String> {
    let tx = AUDIO_TX.lock().map_err(|e| e.to_string())?;
    tx.as_ref()
        .ok_or_else(|| "аудио-сервис не запущен".to_string())?
        .send(AudioCommand::ToggleMute)
        .map_err(|e| e.to_string())
}

/// Quick system toggles (Wi-Fi / Bluetooth / Do-not-disturb).
/// They are applied through desktop tools when present; the UI state is
/// optimistic and later polls reconcile it.
#[tauri::command]
pub fn set_toggle(kind: String, on: bool) -> Result<(), String> {
    let (program, args): (&str, Vec<&str>) = match (kind.as_str(), on) {
        ("wifi", true) => ("nmcli", vec!["radio", "wifi", "on"]),
        ("wifi", false) => ("nmcli", vec!["radio", "wifi", "off"]),
        ("bluetooth", true) => ("rfkill", vec!["unblock", "bluetooth"]),
        ("bluetooth", false) => ("rfkill", vec!["block", "bluetooth"]),
        // DND is UI-only in this build.
        ("dnd", _) => return Ok(()),
        (other, _) => return Err(format!("неизвестный переключатель: {other}")),
    };
    let _ = std::process::Command::new(program)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    Ok(())
}

/// Remembers whether the idle state should prefer the compact activity pill
/// (e.g. while a timer is running) so Rust can keep geometry decisions in sync.
#[tauri::command]
pub fn set_prefer_compact(state: State<'_, AppState>, compact: bool) {
    state.set_prefer_compact(compact);
}

#[allow(dead_code)]
pub fn _ui_event_marker(_: Option<UiEvent>) {}
