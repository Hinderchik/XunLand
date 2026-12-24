//! Bluetooth devices through BlueZ `org.freedesktop.DBus.ObjectManager`.

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::time::Duration;

use zbus::Connection;
use zbus::zvariant::{ObjectPath, OwnedObjectPath};

use crate::config::ModulesConfig;
use crate::dbus::{value_as_bool, value_as_string, value_as_u32};
use crate::model::{AppEvent, BtDevice};

const BLUEZ: &str = "org.bluez";

type ManagedObjects = HashMap<
    OwnedObjectPath,
    HashMap<zbus::names::OwnedInterfaceName, HashMap<String, zbus::zvariant::OwnedValue>>,
>;

fn interface<'a>(
    interfaces: &'a HashMap<zbus::names::OwnedInterfaceName, HashMap<String, zbus::zvariant::OwnedValue>>,
    name: &str,
) -> Option<&'a HashMap<String, zbus::zvariant::OwnedValue>> {
    interfaces
        .iter()
        .find(|(iface, _)| iface.as_str() == name)
        .map(|(_, props)| props)
}

fn parse_devices(objects: &ManagedObjects) -> Vec<BtDevice> {
    let mut devices = Vec::new();
    for (path, interfaces) in objects {
        let Some(dev) = interface(interfaces, "org.bluez.Device1") else {
            continue;
        };
        let connected = dev.get("Connected").and_then(value_as_bool).unwrap_or(false);
        let paired = dev.get("Paired").and_then(value_as_bool).unwrap_or(false);
        if !connected && !paired {
            continue;
        }
        let name = dev
            .get("Name")
            .and_then(value_as_string)
            .or_else(|| dev.get("Alias").and_then(value_as_string))
            .or_else(|| dev.get("Address").and_then(value_as_string))
            .unwrap_or_else(|| "Bluetooth".to_string());
        // Battery lives either on Device1 (newer BlueZ) or on the child Battery1 object.
        let mut battery = dev.get("Battery").and_then(value_as_u32).map(|v| v as u8);
        if battery.is_none() {
            let child = format!("{path}/battery");
            if let Some(child_ifaces) = objects.get(&OwnedObjectPath::try_from(child).ok().unwrap_or_else(|| path.clone())) {
                if let Some(bat) = interface(child_ifaces, "org.bluez.Battery1") {
                    battery = bat.get("Percentage").and_then(value_as_u32).map(|v| v as u8);
                }
            }
        }
        devices.push(BtDevice {
            name,
            connected,
            battery,
        });
    }
    devices.sort_by(|a, b| b.connected.cmp(&a.connected).then_with(|| a.name.cmp(&b.name)));
    devices.truncate(8);
    devices
}

pub fn spawn_bluetooth(cfg: &ModulesConfig, tx: Sender<AppEvent>, handle: &tokio::runtime::Handle) {
    if !cfg.bluetooth {
        return;
    }
    handle.spawn(async move {
        loop {
            match Connection::system().await {
                Ok(conn) => match zbus::fdo::ObjectManagerProxy::new(&conn, BLUEZ, "/").await {
                    Ok(om) => loop {
                        match om.get_managed_objects().await {
                            Ok(objects) => {
                                let devices = parse_devices(&objects);
                                if tx.send(AppEvent::Bluetooth(devices)).is_err() {
                                    return;
                                }
                            }
                            Err(e) => {
                                tracing::debug!("BlueZ GetManagedObjects failed: {e}");
                                let _ = tx.send(AppEvent::Bluetooth(Vec::new()));
                            }
                        }
                        tokio::time::sleep(Duration::from_secs(9)).await;
                    },
                    Err(e) => {
                        tracing::debug!("BlueZ object manager unavailable: {e}");
                        let _ = tx.send(AppEvent::Bluetooth(Vec::new()));
                    }
                },
                Err(e) => {
                    tracing::debug!("system bus unavailable for BlueZ: {e}");
                }
            }
            tokio::time::sleep(Duration::from_secs(20)).await;
        }
    });
}

#[allow(dead_code)]
fn _path_helper(p: &ObjectPath<'_>) -> String {
    p.to_string()
}
