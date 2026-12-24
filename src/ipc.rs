//! Unix-socket IPC: `/tmp/xunland.sock`. Used by `xunland --toggle`.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader as TokioBufReader};
use tokio::net::UnixListener;

use crate::model::AppEvent;

pub const SOCKET_PATH: &str = "/tmp/xunland.sock";

/// Removes the socket file when the daemon exits.
pub struct SocketGuard {
    path: PathBuf,
}

impl Drop for SocketGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Send `toggle` to a running instance. Returns an error if no instance listens.
pub fn send_toggle() -> Result<()> {
    let mut stream = StdUnixStream::connect(SOCKET_PATH)
        .with_context(|| format!("XunLand не запущен: сокет {SOCKET_PATH} недоступен"))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    stream.write_all(b"toggle\n")?;
    stream.flush()?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let line = line.trim();
    if line == "ok" || line.is_empty() {
        Ok(())
    } else {
        Err(anyhow!("XunLand ответил ошибкой: {line}"))
    }
}

/// Bind the listening socket and serve `toggle` (and `ping`) commands on the tokio runtime.
pub fn spawn_listener(
    path: &Path,
    tx: std::sync::mpsc::Sender<AppEvent>,
    handle: &tokio::runtime::Handle,
) -> Result<SocketGuard> {
    // Stale socket from a crashed instance?
    if path.exists() {
        if StdUnixStream::connect(path).is_ok() {
            return Err(anyhow!(
                "XunLand уже запущен (сокет {path:?} занят). Используйте `xunland --toggle`."
            ));
        }
        let _ = std::fs::remove_file(path);
    }
    let listener = UnixListener::bind(path)
        .with_context(|| format!("не удалось открыть IPC-сокет {}", path.display()))?;
    let _ = std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o600));

    handle.spawn(async move {
        loop {
            match listener.accept().await {
                Ok((stream, _addr)) => {
                    let tx = tx.clone();
                    tokio::spawn(async move {
                        let (read_half, mut write_half) = stream.into_split();
                        let mut lines = TokioBufReader::new(read_half).lines();
                        while let Ok(Some(line)) = lines.next_line().await {
                            match line.trim() {
                                "toggle" => {
                                    let _ = tx.send(AppEvent::Toggle);
                                    let _ = write_half.write_all(b"ok\n").await;
                                }
                                "ping" => {
                                    let _ = write_half.write_all(b"pong\n").await;
                                }
                                other => {
                                    let _ = write_half
                                        .write_all(format!("unknown: {other}\n").as_bytes())
                                        .await;
                                }
                            }
                            let _ = write_half.flush().await;
                        }
                    });
                }
                Err(e) => {
                    tracing::warn!("IPC accept error: {e}");
                    tokio::time::sleep(Duration::from_millis(150)).await;
                }
            }
        }
    });

    Ok(SocketGuard {
        path: path.to_path_buf(),
    })
}
