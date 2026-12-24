//! UPower battery polling through `org.freedesktop.UPower.Device`.

use std::sync::mpsc::Sender;
use std::time::Duration;

use zbus::Connection;
use zbus::zvariant::OwnedValue;

use crate::dbus::{value_as_bool, value_as_f64, value_as_i64, value_as_u32};
use crate::model::{AppEvent, BatteryInfo};

const UPOWER_DEST: &str = "org.freedesktop.UPower";
const DISPLAY_DEVICE_PATH: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
const DEVICE_IFACE: &str = "org.freedesktop.UPower.Device";
const PROPS_IFACE: &str = "org.freedesktop.DBus.Properties";

async fn get_prop(conn: &Connection, name: &str) -> Option<OwnedValue> {
    let reply = conn
        .call_method(
            Some(UPOWER_DEST),
            DISPLAY_DEVICE_PATH,
            Some(PROPS_IFACE),
            "Get",
            &(DEVICE_IFACE, name),
        )
        .await
        .ok()?;
    reply.body().deserialize::<OwnedValue>().ok()
}

fn state_label(state: u32) -> &'static str {
    match state {
        1 => "charging",
        2 => "discharging",
        3 => "empty",
        4 => "full",
        5 => "pending",
        6 => "pending-charge",
        _ => "unknown",
    }
}

pub fn spawn_upower(tx: Sender<AppEvent>, handle: &tokio::runtime::Handle) {
    handle.spawn(async move {
        loop {
            let Ok(conn) = Connection::system().await else {
                let _ = tx.send(AppEvent::Battery(None));
                tokio::time::sleep(Duration::from_secs(15)).await;
                continue;
            };
            loop {
                let present = get_prop(&conn, "IsPresent")
                    .await
                    .as_ref()
                    .and_then(value_as_bool)
                    .unwrap_or(false);
                let info = if present {
                    let percent = get_prop(&conn, "Percentage")
                        .await
                        .as_ref()
                        .and_then(value_as_f64)
                        .unwrap_or(0.0) as f32;
                    let state = get_prop(&conn, "State")
                        .await
                        .as_ref()
                        .and_then(value_as_u32)
                        .unwrap_or(0);
                    let tte = get_prop(&conn, "TimeToEmpty")
                        .await
                        .as_ref()
                        .and_then(value_as_i64)
                        .filter(|v| *v > 0);
                    let ttf = get_prop(&conn, "TimeToFull")
                        .await
                        .as_ref()
                        .and_then(value_as_i64)
                        .filter(|v| *v > 0);
                    Some(BatteryInfo {
                        present: true,
                        percent: percent.clamp(0.0, 100.0),
                        state: state_label(state).to_string(),
                        time_to_empty_s: tte,
                        time_to_full_s: ttf,
                    })
                } else {
                    None
                };
                if tx.send(AppEvent::Battery(info)).is_err() {
                    return;
                }
                tokio::time::sleep(Duration::from_secs(10)).await;
            }
        }
    });
}
