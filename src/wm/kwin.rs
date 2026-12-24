//! KDE Plasma 6 (KWin) backend over `org.kde.KWin.VirtualDesktopManager` D-Bus.
//!
//! Desktops are exposed as `a(uss)` entries `(position, id, name)`, the current desktop
//! is the `current` property (string id) and switching calls `setCurrent(id)`.

use std::collections::HashMap;

use anyhow::{Context, Result, anyhow};
use async_trait::async_trait;
use zbus::Connection;
use zbus::zvariant::OwnedValue;

use super::WindowManagerBackend;
use crate::model::{WmSnapshot, WorkspaceInfo};

const SERVICE: &str = "org.kde.KWin";
const VDM_PATH: &str = "/VirtualDesktopManager";
const VDM_IFACE: &str = "org.kde.KWin.VirtualDesktopManager";

pub struct KWinBackend {
    conn: Connection,
}

fn as_string(v: &OwnedValue) -> Option<String> {
    use zbus::zvariant::Value;
    match &**v {
        Value::Str(s) => Some(s.to_string()),
        Value::ObjectPath(p) => Some(p.to_string()),
        _ => None,
    }
}

impl KWinBackend {
    pub async fn connect() -> Result<Self> {
        let conn = Connection::session()
            .await
            .context("connect session D-Bus for KWin")?;
        // Verify that KWin is actually on the bus.
        let has_owner = conn
            .call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "NameHasOwner",
                &(SERVICE,),
            )
            .await
            .ok()
            .and_then(|m| m.body().deserialize::<bool>().ok())
            .unwrap_or(false);
        if !has_owner {
            return Err(anyhow!("{SERVICE} is not on the session bus"));
        }
        Ok(Self { conn })
    }

    async fn get_prop<T>(&self, name: &str) -> Result<T>
    where
        T: for<'de> serde::Deserialize<'de>
            + zbus::zvariant::Type
            + TryFrom<OwnedValue>,
        <T as TryFrom<OwnedValue>>::Error: std::fmt::Debug,
    {
        let reply = self
            .conn
            .call_method(
                Some(SERVICE),
                VDM_PATH,
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &(VDM_IFACE, name),
            )
            .await?;
        let value: OwnedValue = reply.body().deserialize()?;
        T::try_from(value).map_err(|e| anyhow!("property {name}: {e:?}"))
    }

    async fn desktops(&self) -> Result<Vec<(u32, String, String)>> {
        let reply = self
            .conn
            .call_method(
                Some(SERVICE),
                VDM_PATH,
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &(VDM_IFACE, "desktops"),
            )
            .await?;
        let value: OwnedValue = reply.body().deserialize()?;
        let list: Vec<(u32, String, String)> = zbus::zvariant::Value::from(value)
            .try_into()
            .map_err(|e| anyhow!("property desktops: {e}"))?;
        let mut out: Vec<(u32, String, String)> = list
            .into_iter()
            .map(|(pos, id, name)| (pos, id, name))
            .collect();
        out.sort_by_key(|(pos, _, _)| *pos);
        Ok(out)
    }

    /// Best-effort active window lookup. Plasma 6 does not expose the active window
    /// through the public KWin D-Bus interface, so we probe optional properties and
    /// fall back to `None` gracefully.
    async fn active_window(&self) -> Option<(String, bool)> {
        // Some Plasma builds/scripts expose `activeWindow` (QVariantMap) on /KWin.
        let reply = self
            .conn
            .call_method(
                Some(SERVICE),
                "/KWin",
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &("org.kde.KWin", "activeWindow"),
            )
            .await
            .ok()?;
        let value: OwnedValue = reply.body().deserialize().ok()?;
        let mut map: HashMap<String, String> = HashMap::new();
        let mut fullscreen = false;
        let map_value: Result<HashMap<String, OwnedValue>, _> =
            value.try_clone().ok()?.try_into();
        if let Ok(dict) = map_value {
            if let Some(v) = dict.get("caption").and_then(as_string) {
                map.insert("title".into(), v);
            }
            if let Some(v) = dict
                .get("resourceClass")
                .and_then(as_string)
                .or_else(|| dict.get("desktopFile").and_then(as_string))
            {
                map.insert("app".into(), v);
            }
            if let Some(v) = dict.get("fullscreen") {
                if let Ok(b) = bool::try_from(v.try_clone().ok()?) {
                    fullscreen = b;
                }
            }
        }
        let title = map.remove("title").unwrap_or_default();
        let app = map.remove("app").unwrap_or_default();
        if title.is_empty() && app.is_empty() {
            None
        } else {
            Some((format!("{title}\u{1f}{app}"), fullscreen))
        }
    }
}

#[async_trait]
impl WindowManagerBackend for KWinBackend {
    fn name(&self) -> &'static str {
        "KWin"
    }

    async fn snapshot(&self) -> WmSnapshot {
        let mut snap = WmSnapshot {
            backend: self.name().to_string(),
            ..WmSnapshot::default()
        };
        let current = self.get_prop::<String>("current").await.unwrap_or_default();
        if let Ok(desktops) = self.desktops().await {
            snap.workspaces = desktops
                .into_iter()
                .map(|(pos, id, name)| WorkspaceInfo {
                    id: pos,
                    name: if name.trim().is_empty() {
                        format!("Рабочий стол {pos}")
                    } else {
                        name
                    },
                    active: !current.is_empty() && id == current,
                    urgent: false,
                })
                .collect();
            snap.active = snap.workspaces.iter().find(|w| w.active).map(|w| w.id);
        }
        if let Some((packed, fullscreen)) = self.active_window().await {
            let (title, app) = packed.split_once('\u{1f}').unwrap_or(("", packed.as_str()));
            snap.active_window = super::active_window(title.to_string(), app.to_string(), fullscreen);
        }
        snap
    }

    async fn switch_workspace(&self, id: u32) -> Result<()> {
        // `id` from the snapshot is the 1-based position; `current`/`setCurrent` use the
        // desktop UUID string, so resolve position -> id first.
        let desktops = self.desktops().await?;
        let target = desktops
            .iter()
            .find(|(pos, _, _)| *pos == id)
            .map(|(_, id, _)| id.clone())
            .ok_or_else(|| anyhow!("рабочий стол {id} не найден"))?;
        let reply = self
            .conn
            .call_method(
                Some(SERVICE),
                VDM_PATH,
                Some(VDM_IFACE),
                "setCurrent",
                &(target,),
            )
            .await?;
        let _ = reply;
        Ok(())
    }
}
