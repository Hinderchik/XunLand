//! Hyprland IPC backend (unix sockets `.socket.sock` / `.socket2.sock`).

use std::path::PathBuf;

use anyhow::{Context, Result, anyhow};
use async_trait::async_trait;
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

use super::{WindowManagerBackend, active_window};
use crate::model::{WmSnapshot, WorkspaceInfo};

pub struct HyprlandBackend {
    sig: String,
    socket_dir: PathBuf,
}

#[derive(Deserialize)]
struct HyprWorkspace {
    id: i64,
    name: Option<String>,
    #[serde(default)]
    windows: u32,
}

#[derive(Deserialize)]
struct HyprActiveWindow {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    class: Option<String>,
    #[serde(default)]
    initial_class: Option<String>,
    #[serde(default)]
    fullscreen: Option<u8>,
    #[serde(default)]
    fullscreen_client: Option<u8>,
}

impl HyprlandBackend {
    pub fn new() -> Result<Self> {
        let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE")
            .context("HYPRLAND_INSTANCE_SIGNATURE is not set")?;
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        let mut candidates = Vec::new();
        if let Some(rt) = runtime {
            candidates.push(rt.join("hypr").join(&sig));
        }
        candidates.push(PathBuf::from("/tmp/hypr").join(&sig));
        let socket_dir = candidates
            .into_iter()
            .find(|d| d.join(".socket.sock").exists())
            .ok_or_else(|| anyhow!("Hyprland socket for signature {sig} not found"))?;
        Ok(Self { sig, socket_dir })
    }

    async fn request(&self, cmd: &str) -> Result<String> {
        let path = self.socket_dir.join(".socket.sock");
        let mut stream = UnixStream::connect(&path)
            .await
            .with_context(|| format!("connect {}", path.display()))?;
        stream.write_all(cmd.as_bytes()).await?;
        stream.flush().await?;
        let mut buf = Vec::with_capacity(4096);
        stream.read_to_end(&mut buf).await?;
        Ok(String::from_utf8_lossy(&buf).into_owned())
    }

    async fn request_json<T: serde::de::DeserializeOwned>(&self, cmd: &str) -> Result<T> {
        let text = self.request(cmd).await?;
        serde_json::from_str(&text).with_context(|| format!("decode `{cmd}` reply: {text:.120}"))
    }
}

#[async_trait]
impl WindowManagerBackend for HyprlandBackend {
    fn name(&self) -> &'static str {
        "Hyprland"
    }

    async fn snapshot(&self) -> WmSnapshot {
        let mut snap = WmSnapshot {
            backend: self.name().to_string(),
            ..WmSnapshot::default()
        };
        if let Ok(ws) = self.request_json::<Vec<HyprWorkspace>>("j/workspaces").await {
            let active_id = self
                .request_json::<HyprWorkspace>("j/activeworkspace")
                .await
                .ok()
                .map(|w| w.id);
            snap.active = active_id.and_then(|id| u32::try_from(id).ok());
            let mut list: Vec<WorkspaceInfo> = ws
                .into_iter()
                .filter(|w| w.id > 0)
                .map(|w| WorkspaceInfo {
                    id: w.id as u32,
                    name: w
                        .name
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| w.id.to_string()),
                    active: Some(w.id) == active_id,
                    urgent: false,
                })
                .collect();
            list.sort_by_key(|w| w.id);
            snap.workspaces = list;
        }
        if let Ok(win) = self.request_json::<HyprActiveWindow>("j/activewindow").await {
            let app = win
                .class
                .or(win.initial_class)
                .unwrap_or_default();
            let fullscreen = win.fullscreen.unwrap_or(0) != 0 || win.fullscreen_client.unwrap_or(0) != 0;
            snap.active_window = active_window(
                win.title.unwrap_or_default(),
                app,
                fullscreen,
            );
        }
        snap
    }

    async fn switch_workspace(&self, id: u32) -> Result<()> {
        let reply = self.request(&format!("dispatch workspace {id}")).await?;
        if reply.trim().eq_ignore_ascii_case("ok") {
            Ok(())
        } else {
            Err(anyhow!("Hyprland dispatch failed: {reply}"))
        }
    }
}

impl Drop for HyprlandBackend {
    fn drop(&mut self) {
        tracing::debug!("Hyprland backend dropped (sig {})", self.sig);
    }
}
