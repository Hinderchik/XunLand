//! Single bridge between background services and the webview.
//!
//! Everything the frontend sees is emitted from here, so event names,
//! payload shapes and payload compression stay in one place. A future Windows
//! backend only has to call the same methods.

use std::sync::Arc;

use tauri::{AppHandle, Emitter, Manager};
use xunland_core::config::Config;
use xunland_core::media::{MediaState, UiEvent};
use xunland_core::DockMode;

use crate::state::AppState;

pub const EVENT_UI: &str = "island://ui";
pub const EVENT_CONFIG: &str = "island://config";

#[derive(Clone)]
pub struct Bridge {
    app: AppHandle,
    state: Arc<AppState>,
}

impl Bridge {
    pub fn new(app: AppHandle) -> Self {
        let state = std::sync::Arc::new(app.state::<AppState>().inner().clone());
        Self { app, state }
    }

    pub fn app(&self) -> &AppHandle {
        &self.app
    }

    pub fn state(&self) -> Arc<AppState> {
        self.state.clone()
    }

    fn emit_ui(&self, event: UiEvent) {
        if let Err(e) = self.app.emit(EVENT_UI, &event) {
            tracing::trace!("emit {EVENT_UI} failed: {e}");
        }
    }

    pub fn emit_bootstrap(&self, cfg: &Config) {
        self.emit_config(cfg);
        self.emit_ui(UiEvent::Dock { mode: cfg.dock.mode.as_str().to_string() });
    }

    pub fn emit_config(&self, cfg: &Config) {
        let _ = self.app.emit(EVENT_CONFIG, cfg);
    }

    pub fn emit_dock(&self, mode: DockMode) {
        self.emit_ui(UiEvent::Dock { mode: mode.as_str().to_string() });
    }

    pub fn emit_media(&self, state: MediaState) {
        if let Some(track) = &state.track {
            self.emit_ui(UiEvent::Accent { rgb: track.accent_rgb });
        }
        self.emit_ui(UiEvent::Media(state));
    }

    pub fn emit_volume(&self, volume: f32, muted: bool, sink: String) {
        self.emit_ui(UiEvent::Volume { volume, muted, sink });
    }

    pub fn emit_toggles(&self, wifi: bool, bluetooth: bool, dnd: bool, volume: f32, muted: bool) {
        self.emit_ui(UiEvent::Toggles { wifi, bluetooth, dnd, volume, muted });
    }

    pub fn emit_interactive(&self, enabled: bool) {
        self.emit_ui(UiEvent::Interactive { enabled });
    }
}
