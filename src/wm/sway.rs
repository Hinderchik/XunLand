//! Sway / i3 IPC backend using the binary i3-ipc protocol (works on Sway and i3).

use std::path::PathBuf;

use anyhow::{Context, Result, anyhow};
use async_trait::async_trait;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

use super::{WindowManagerBackend, active_window};
use crate::model::{WmSnapshot, WorkspaceInfo};

const RUN_COMMAND: u32 = 0;
const GET_WORKSPACES: u32 = 1;
const GET_TREE: u32 = 4;

pub struct SwayBackend {
    socket: PathBuf,
}

impl SwayBackend {
    pub fn new() -> Result<Self> {
        let socket = std::env::var_os("SWAYSOCK")
            .or_else(|| std::env::var_os("I3SOCK"))
            .map(PathBuf::from)
            .context("SWAYSOCK / I3SOCK is not set")?;
        if !socket.exists() {
            return Err(anyhow!("sway socket {} does not exist", socket.display()));
        }
        Ok(Self { socket })
    }

    async fn request(&self, kind: u32, payload: &str) -> Result<Value> {
        let mut stream = UnixStream::connect(&self.socket)
            .await
            .with_context(|| format!("connect {}", self.socket.display()))?;
        let body = payload.as_bytes();
        let mut msg = Vec::with_capacity(14 + body.len());
        msg.extend_from_slice(b"i3-ipc");
        msg.extend_from_slice(&(body.len() as u32).to_le_bytes());
        msg.extend_from_slice(&kind.to_le_bytes());
        msg.extend_from_slice(body);
        stream.write_all(&msg).await?;
        stream.flush().await?;

        let mut header = [0u8; 14];
        stream.read_exact(&mut header).await?;
        if &header[0..6] != b"i3-ipc" {
            return Err(anyhow!("invalid i3-ipc header"));
        }
        let len = u32::from_le_bytes([header[6], header[7], header[8], header[9]]) as usize;
        let mut buf = vec![0u8; len];
        stream.read_exact(&mut buf).await?;
        serde_json::from_slice(&buf).context("decode i3-ipc JSON")
    }
}

fn find_focused_node<'a>(node: &'a Value, in_fullscreen_ancestor: bool) -> Option<(&'a Value, bool)> {
    let fullscreen_here = in_fullscreen_ancestor
        || node.get("fullscreen_mode").and_then(Value::as_u64).unwrap_or(0) > 0;
    let focused = node.get("focused").and_then(Value::as_bool).unwrap_or(false);
    let node_type = node.get("type").and_then(Value::as_str).unwrap_or("");
    if focused && (node_type == "con" || node_type == "floating_con") {
        return Some((node, fullscreen_here));
    }
    if let Some(nodes) = node.get("nodes").and_then(Value::as_array) {
        for child in nodes {
            if let Some(found) = find_focused_node(child, fullscreen_here) {
                return Some(found);
            }
        }
    }
    if let Some(nodes) = node.get("floating_nodes").and_then(Value::as_array) {
        for child in nodes {
            if let Some(found) = find_focused_node(child, fullscreen_here) {
                return Some(found);
            }
        }
    }
    None
}

fn window_app(node: &Value) -> String {
    if let Some(app) = node.get("app_id").and_then(Value::as_str) {
        if !app.is_empty() {
            return app.to_string();
        }
    }
    let props = node.get("window_properties");
    if let Some(props) = props {
        for key in ["class", "instance", "window_role"] {
            if let Some(v) = props.get(key).and_then(Value::as_str) {
                if !v.is_empty() {
                    return v.to_string();
                }
            }
        }
    }
    String::new()
}

#[async_trait]
impl WindowManagerBackend for SwayBackend {
    fn name(&self) -> &'static str {
        "Sway"
    }

    async fn snapshot(&self) -> WmSnapshot {
        let mut snap = WmSnapshot {
            backend: self.name().to_string(),
            ..WmSnapshot::default()
        };
        if let Ok(Value::Array(items)) = self.request(GET_WORKSPACES, "").await {
            let mut list = Vec::new();
            let mut active = None;
            for item in items {
                let num = item.get("num").and_then(Value::as_i64).unwrap_or(-1);
                let name = item
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let focused = item.get("focused").and_then(Value::as_bool).unwrap_or(false);
                let urgent = item.get("urgent").and_then(Value::as_bool).unwrap_or(false);
                if num >= 1 {
                    if focused {
                        active = Some(num as u32);
                    }
                    list.push(WorkspaceInfo {
                        id: num as u32,
                        name,
                        active: focused,
                        urgent,
                    });
                }
            }
            list.sort_by_key(|w| w.id);
            snap.workspaces = list;
            snap.active = active;
        }
        if let Ok(tree) = self.request(GET_TREE, "").await {
            if let Some((node, fullscreen)) = find_focused_node(&tree, false) {
                let title = node
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let app = window_app(node);
                snap.active_window = active_window(title, app, fullscreen);
            }
        }
        snap
    }

    async fn switch_workspace(&self, id: u32) -> Result<()> {
        let reply = self.request(RUN_COMMAND, &format!("workspace number {id}")).await?;
        let ok = reply
            .as_array()
            .map(|arr| arr.iter().all(|r| r.get("success").and_then(Value::as_bool).unwrap_or(false)))
            .unwrap_or(false);
        if ok {
            Ok(())
        } else {
            Err(anyhow!("sway command failed: {reply}"))
        }
    }
}
