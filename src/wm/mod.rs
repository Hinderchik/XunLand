//! Window-manager backends: workspace switching, active window and fullscreen detection.

pub mod hyprland;
pub mod kwin;
pub mod sway;

use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::Duration;

use async_trait::async_trait;

use crate::config::WmBackendKind;
use crate::model::{ActiveWindowInfo, AppEvent, WmCommand, WmSnapshot};

#[async_trait]
pub trait WindowManagerBackend: Send + Sync {
    fn name(&self) -> &'static str;
    async fn snapshot(&self) -> WmSnapshot;
    async fn switch_workspace(&self, id: u32) -> anyhow::Result<()>;
}

/// Detect the running compositor and construct the matching backend.
pub async fn detect(kind: WmBackendKind) -> Option<Arc<dyn WindowManagerBackend>> {
    let have_env = |k: &str| std::env::var(k).map(|v| !v.is_empty()).unwrap_or(false);
    let is_hypr = have_env("HYPRLAND_INSTANCE_SIGNATURE");
    let is_sway = have_env("SWAYSOCK") || have_env("I3SOCK");
    let is_kwin = have_env("KDE_FULL_SESSION")
        || std::env::var("XDG_CURRENT_DESKTOP")
            .map(|d| d.to_ascii_lowercase().contains("kde"))
            .unwrap_or(false);

    let try_kwin = async || -> Option<Arc<dyn WindowManagerBackend>> {
        kwin::KWinBackend::connect()
            .await
            .ok()
            .map(|b| Arc::new(b) as Arc<dyn WindowManagerBackend>)
    };

    match kind {
        WmBackendKind::Hyprland => hyprland::HyprlandBackend::new()
            .ok()
            .map(|b| Arc::new(b) as Arc<dyn WindowManagerBackend>),
        WmBackendKind::Sway => sway::SwayBackend::new()
            .ok()
            .map(|b| Arc::new(b) as Arc<dyn WindowManagerBackend>),
        WmBackendKind::Kwin => try_kwin().await,
        WmBackendKind::Auto => {
            if is_hypr {
                if let Ok(b) = hyprland::HyprlandBackend::new() {
                    return Some(Arc::new(b));
                }
            }
            if is_sway {
                if let Ok(b) = sway::SwayBackend::new() {
                    return Some(Arc::new(b));
                }
            }
            if is_kwin || !is_hypr && !is_sway {
                if let Some(b) = try_kwin().await {
                    return Some(b);
                }
            }
            // Last chance: environment lied or the compositor is nested.
            if let Ok(b) = hyprland::HyprlandBackend::new() {
                return Some(Arc::new(b));
            }
            if let Ok(b) = sway::SwayBackend::new() {
                return Some(Arc::new(b));
            }
            None
        }
    }
}

/// Poll the backend for workspace/window changes and execute incoming switch commands.
pub fn spawn_wm(
    backend: Arc<dyn WindowManagerBackend>,
    event_tx: Sender<AppEvent>,
    mut cmd_rx: tokio::sync::mpsc::UnboundedReceiver<WmCommand>,
    handle: &tokio::runtime::Handle,
) {
    handle.spawn(async move {
        tracing::info!("WM backend: {}", backend.name());
        let _ = event_tx.send(AppEvent::Wm(WmSnapshot {
            backend: backend.name().to_string(),
            ..WmSnapshot::default()
        }));
        let mut tick = tokio::time::interval(Duration::from_millis(600));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = tick.tick() => {
                    let snap = backend.snapshot().await;
                    if event_tx.send(AppEvent::Wm(snap)).is_err() {
                        break;
                    }
                }
                cmd = cmd_rx.recv() => {
                    match cmd {
                        Some(WmCommand::SwitchWorkspace(id)) => {
                            if let Err(e) = backend.switch_workspace(id).await {
                                tracing::warn!("switch_workspace({id}) failed: {e}");
                            }
                            tokio::time::sleep(Duration::from_millis(120)).await;
                            let snap = backend.snapshot().await;
                            let _ = event_tx.send(AppEvent::Wm(snap));
                        }
                        None => break,
                    }
                }
            }
        }
    });
}

/// Helper shared by backends: build an `ActiveWindowInfo` with an icon resolved from disk.
pub fn active_window(title: String, app: String, fullscreen: bool) -> Option<ActiveWindowInfo> {
    let app = app.trim().to_string();
    let title = title.trim().to_string();
    if app.is_empty() && title.is_empty() {
        return None;
    }
    let icon_path = crate::system::find_app_icon(&app);
    Some(ActiveWindowInfo {
        title,
        app,
        icon_path,
        fullscreen,
    })
}
