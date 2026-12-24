//! Hot reload for `~/.config/xunland/config.toml` via `notify`, debounced so
//! editors' write bursts produce a single reload.
//!
//! Only the Tauri shell's `[dock]`/`[media]`/`[system]` sections are acted on.
//! The watcher runs on a plain OS thread and stores the new config in the
//! shared state before notifying the frontend.

use std::path::{Path, PathBuf};
use std::time::Duration;

use notify::{RecursiveMode, Watcher};
use xunland_core::config;

use crate::bridge::Bridge;
use crate::state::AppState;

pub fn spawn(path: PathBuf, bridge: Bridge) {
    std::thread::Builder::new()
        .name("xunland-config-watch".into())
        .spawn(move || watch_loop(path, bridge))
        .ok();
}

fn watch_loop(path: PathBuf, bridge: Bridge) {
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_else(config::config_dir);
    let _ = std::fs::create_dir_all(&dir);
    let (tx, rx) = std::sync::mpsc::channel::<notify::Result<notify::Event>>();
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
    while let Ok(Ok(ev)) = rx.recv() {
        let relevant = ev.paths.is_empty()
            || ev.paths.iter().any(|p| p.file_name().map(|n| n.to_os_string()) == file_name);
        if !relevant {
            continue;
        }
        // Debounce editor write bursts.
        while rx.recv_timeout(Duration::from_millis(160)).is_ok() {}

        match config::load_or_create(&path) {
            Ok(cfg) => {
                let state = bridge.state();
                let prev_mode = state.config().dock.mode;
                state.set_config(cfg.clone());
                bridge.emit_config(&cfg);
                if cfg.dock.mode != prev_mode {
                    bridge.emit_dock(cfg.dock.mode);
                    // Re-apply layer-shell anchors on the GTK main thread.
                    crate::linux::request_dock_mode(bridge.app(), cfg.dock.mode);
                }
            }
            Err(e) => tracing::warn!("config reload failed: {e}"),
        }
    }
}

#[allow(dead_code)]
fn _assert_state_used(_: &AppState) {}
