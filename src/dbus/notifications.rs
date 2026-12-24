//! freedesktop.org notifications.
//!
//! * `monitor` — passive `BecomeMonitor` connection (never steals the bus name and coexists
//!   with dunst / mako / swaync / Plasma notifications).
//! * `daemon` — implement `org.freedesktop.Notifications` ourselves on the session bus.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use zbus::message::Type as MessageType;
use zbus::zvariant::OwnedValue;
use zbus::object_server::SignalEmitter;
use zbus::{Connection, MatchRule, MessageStream};

use crate::config::{NotificationMode, NotificationsConfig};
use crate::dbus::{value_as_i64, value_as_string, value_as_u32};
use crate::model::{AppEvent, NotificationItem};

fn hints_urgency(hints: &HashMap<String, OwnedValue>) -> u8 {
    hints
        .get("urgency")
        .and_then(value_as_u32)
        .map(|u| u.min(2) as u8)
        .unwrap_or(1)
}

fn hints_progress(hints: &HashMap<String, OwnedValue>) -> Option<i32> {
    let v = hints.get("value")?;
    let n = value_as_i64(v)?;
    Some(n.clamp(0, 100) as i32)
}

fn extras_from_hints(app_name: &str, app_icon: &str) -> (String, String) {
    // Some applications pass the binary name only; make the card slightly nicer.
    let name = app_name.trim();
    let fallback = if name.is_empty() {
        "Уведомление".to_string()
    } else {
        name.to_string()
    };
    (fallback, app_icon.to_string())
}

fn spawn_monitor(tx: Sender<AppEvent>, handle: &tokio::runtime::Handle) {
    handle.spawn(async move {
        loop {
            match run_monitor(tx.clone()).await {
                Ok(()) => tracing::debug!("notification monitor stream ended"),
                Err(e) => tracing::warn!("notification monitor unavailable: {e}"),
            }
            // Keep the UI alive and retry silently if the bus restarts.
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });
}

async fn run_monitor(tx: Sender<AppEvent>) -> anyhow::Result<()> {
    let conn = Connection::session().await?;
    let monitoring = zbus::fdo::MonitoringProxy::new(&conn).await?;
    let rule = MatchRule::builder()
        .msg_type(MessageType::MethodCall)
        .interface("org.freedesktop.Notifications")
        .member("Notify")
        .build()?;
    monitoring.become_monitor(&[rule], 0).await?;
    tracing::info!("notification monitor active (BecomeMonitor)");
    let mut stream = MessageStream::from(&conn);
    let mut next_id = 1u32;
    while let Some(msg) = stream.next().await {
        let Ok(msg) = msg else { break };
        let header = msg.header();
        if header.message_type() != MessageType::MethodCall {
            continue;
        }
        let iface_ok = header
            .interface()
            .map(|i| i.as_str() == "org.freedesktop.Notifications")
            .unwrap_or(false);
        let member_ok = header
            .member()
            .map(|m| m.as_str() == "Notify")
            .unwrap_or(false);
        if !iface_ok || !member_ok {
            continue;
        }
        let parsed = msg.body().deserialize::<(
            String,
            u32,
            String,
            String,
            String,
            Vec<String>,
            HashMap<String, OwnedValue>,
            i32,
        )>();
        let Ok((app_name, replaces_id, app_icon, summary, body, actions, hints, timeout)) = parsed else {
            tracing::debug!("notification body did not deserialize as Notify");
            continue;
        };
        if summary.trim().is_empty() && body.trim().is_empty() {
            continue;
        }
        let id = if replaces_id != 0 {
            replaces_id
        } else {
            let id = next_id;
            next_id = next_id.wrapping_add(1).max(1);
            id
        };
        let (app, icon) = extras_from_hints(&app_name, &app_icon);
        let urgency = hints_urgency(&hints);
        let progress = hints_progress(&hints);
        let item = NotificationItem::from_raw(
            id,
            app,
            icon,
            summary,
            body,
            actions,
            urgency,
            timeout as i64,
            progress,
        );
        if tx.send(AppEvent::Notification(item)).is_err() {
            break;
        }
    }
    Ok(())
}

/// D-Bus object implementing `org.freedesktop.Notifications`.
struct NotificationsDaemon {
    tx: Sender<AppEvent>,
    next_id: Arc<AtomicU32>,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl NotificationsDaemon {
    #[allow(clippy::too_many_arguments)]
    async fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id != 0 {
            replaces_id
        } else {
            let id = self.next_id.fetch_add(1, Ordering::SeqCst).max(1);
            if id == 0 || id == u32::MAX {
                self.next_id.store(2, Ordering::SeqCst);
                1
            } else {
                id
            }
        };
        let (app, icon) = extras_from_hints(&app_name, &app_icon);
        let urgency = hints_urgency(&hints);
        let progress = hints_progress(&hints);
        let item = NotificationItem::from_raw(
            id,
            app,
            icon,
            summary,
            body,
            actions,
            urgency,
            expire_timeout as i64,
            progress,
        );
        let _ = self.tx.send(AppEvent::Notification(item));
        id
    }

    async fn close_notification(&self, id: u32, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) {
        let _ = self.tx.send(AppEvent::DismissNotification(id));
        let _ = emitter.notification_closed(id, 3).await;
    }

    fn get_capabilities(&self) -> Vec<String> {
        ["body", "actions", "body-markup", "persistence", "icon-static"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        (
            "XunLand".to_string(),
            "xunkal1".to_string(),
            env!("CARGO_PKG_VERSION").to_string(),
            "1.2".to_string(),
        )
    }

    #[zbus(signal)]
    async fn notification_closed(
        emitter: &SignalEmitter<'_>,
        id: u32,
        reason: u32,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn action_invoked(emitter: &SignalEmitter<'_>, id: u32, action_key: &str)
        -> zbus::Result<()>;

    #[zbus(signal)]
    async fn activation_token(
        emitter: &SignalEmitter<'_>,
        id: u32,
        activation_token: &str,
    ) -> zbus::Result<()>;
}

fn spawn_daemon(tx: Sender<AppEvent>, handle: &tokio::runtime::Handle) {
    handle.spawn(async move {
        loop {
            match run_daemon(tx.clone()).await {
                Ok(()) => tracing::debug!("notification daemon ended"),
                Err(e) => tracing::warn!("notification daemon failed: {e}"),
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });
}

async fn run_daemon(tx: Sender<AppEvent>) -> anyhow::Result<()> {
    let conn = Connection::session().await?;
    let daemon = NotificationsDaemon {
        tx,
        next_id: Arc::new(AtomicU32::new(1)),
    };
    conn.object_server()
        .at("/org/freedesktop/Notifications", daemon)
        .await?;
    conn.request_name("org.freedesktop.Notifications").await?;
    tracing::info!("notification daemon registered as org.freedesktop.Notifications");
    std::future::pending::<()>().await;
    Ok(())
}

/// Start the configured notification source. Respects `notifications.mode`.
pub fn spawn_notifications(
    cfg: &NotificationsConfig,
    tx: Sender<AppEvent>,
    handle: &tokio::runtime::Handle,
) {
    match cfg.mode {
        NotificationMode::Off => tracing::info!("notifications disabled in config"),
        NotificationMode::Monitor => spawn_monitor(tx, handle),
        NotificationMode::Daemon => spawn_daemon(tx, handle),
    }
}
