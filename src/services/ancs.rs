use chrono::Local;
use futures_util::StreamExt;
use std::collections::{HashMap, VecDeque};
use std::time::Duration;
use tokio::sync::mpsc;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
use zbus::{interface, Connection, Proxy};

pub const ANCS_SERVICE_UUID: &str = "7905f431-b5ce-4e99-a40f-4b1e122d00d0";
pub const ANCS_NOTIF_SOURCE_UUID: &str = "9fbf120d-6301-42d9-8c58-25e699a21dbd";
pub const ANCS_CONTROL_POINT_UUID: &str = "69d1d8f3-45e1-49a8-9821-9bbdfdaad9d9";
pub const ANCS_DATA_SOURCE_UUID: &str = "22eac6e9-29d6-45df-931d-68728301064b";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AncsEvent {
    pub event_id: u8,      // 0=Added, 1=Modified, 2=Removed
    pub event_flags: u8,   // bit 2 (0x04) = PreExisting
    pub category_id: u8,
    pub category_count: u8,
    pub uid: u32,
}

impl AncsEvent {
    pub fn is_preexisting(&self) -> bool {
        (self.event_flags & 0x04) != 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhoneNotification {
    pub uid: u32,
    pub app_id: String,
    pub app_name: String,
    pub title: String,
    pub subtitle: String,
    pub message: String,
    pub timestamp: String,
    pub unread: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AncsStatus {
    Advertising,
    Connected { device_name: String },
    Disconnected(String),
}

#[derive(Debug, Clone)]
pub struct AncsSnapshot {
    pub status: AncsStatus,
    pub notifications: Vec<PhoneNotification>,
}

impl Default for AncsSnapshot {
    fn default() -> Self {
        Self {
            status: AncsStatus::Advertising,
            notifications: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum AncsCommand {
    DismissOnPhone(u32),
    ClearLocal,
    MarkAllRead,
}

pub fn parse_notification_source(bytes: &[u8]) -> Option<AncsEvent> {
    if bytes.len() < 8 {
        return None;
    }
    let uid = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    Some(AncsEvent {
        event_id: bytes[0],
        event_flags: bytes[1],
        category_id: bytes[2],
        category_count: bytes[3],
        uid,
    })
}

pub fn parse_data_source(bytes: &[u8]) -> Option<(u32, Vec<(u8, String)>)> {
    if bytes.len() < 5 || bytes[0] != 0 {
        return None;
    }
    let uid = u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
    let mut attrs = Vec::new();
    let mut pos = 5usize;
    while pos + 3 <= bytes.len() {
        let attr_id = bytes[pos];
        let len = u16::from_le_bytes([bytes[pos + 1], bytes[pos + 2]]) as usize;
        pos += 3;
        if pos + len > bytes.len() {
            // Partial / truncated final attribute — take available UTF-8 slice safely
            let val = String::from_utf8_lossy(&bytes[pos..]).into_owned();
            attrs.push((attr_id, val));
            break;
        }
        let val = String::from_utf8_lossy(&bytes[pos..pos + len]).into_owned();
        attrs.push((attr_id, val));
        pos += len;
    }
    Some((uid, attrs))
}

pub fn friendly_ios_app_name(bundle_id: &str) -> String {
    match bundle_id {
        "net.whatsapp.WhatsApp" => "WhatsApp".into(),
        "com.apple.MobileSMS" => "Messages".into(),
        "com.apple.mobilephone" => "Phone".into(),
        "com.apple.facetime" => "FaceTime".into(),
        "com.apple.mobilemail" => "Mail".into(),
        "com.apple.mobilecal" => "Calendar".into(),
        "com.burbn.instagram" => "Instagram".into(),
        "com.atebits.Tweetie2" => "X".into(),
        "ph.telegra.Telegraph" => "Telegram".into(),
        "com.hammerandchisel.discord" => "Discord".into(),
        "com.google.Gmail" => "Gmail".into(),
        "com.google.ios.youtube" => "YouTube".into(),
        "com.spotify.client" => "Spotify".into(),
        "com.toyopagroup.picaboo" => "Snapchat".into(),
        other => other
            .rsplit('.')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("iPhone")
            .to_string(),
    }
}

/// D-Bus `org.bluez.LEAdvertisement1` object advertising ANCS solicitation so paired iPhone 11 auto-connects.
struct AncsAdvertisement;

#[interface(name = "org.bluez.LEAdvertisement1")]
impl AncsAdvertisement {
    fn release(&self) {}

    #[zbus(property)]
    fn type_(&self) -> String {
        "peripheral".into()
    }

    #[zbus(property)]
    fn solicit_uuids(&self) -> Vec<String> {
        vec![ANCS_SERVICE_UUID.to_uppercase()]
    }

    #[zbus(property)]
    fn local_name(&self) -> String {
        "Glass Assist".into()
    }
}

struct AncsDevicePaths {
    device_name: String,
    notif_src: String,
    ctrl_pt: String,
    data_src: String,
}

type ManagedObjects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

pub async fn run_ancs_loop(
    mut cmd_rx: mpsc::UnboundedReceiver<AncsCommand>,
    on_update: impl Fn(AncsSnapshot) + Send + Sync + 'static,
) {
    let Ok(conn) = Connection::system().await else {
        on_update(AncsSnapshot {
            status: AncsStatus::Disconnected("System D-Bus unavailable".into()),
            notifications: Vec::new(),
        });
        return;
    };

    // Export and register BLE ANCS solicitation advertisement on hci0 (best-effort, no sudo needed)
    let adv_path = "/dev/parth/glass_assist/ancs_adv";
    let _ = conn.object_server().at(adv_path, AncsAdvertisement).await;
    register_ancs_advertisement(&conn, adv_path).await;

    let mut feed: VecDeque<PhoneNotification> = VecDeque::new();
    let mut pending_unread: HashMap<u32, bool> = HashMap::new();

    on_update(AncsSnapshot {
        status: AncsStatus::Advertising,
        notifications: Vec::new(),
    });

    loop {
        // Scan for a connected Bluetooth device exposing Apple ANCS GATT characteristics
        if let Some(dev) = find_ancs_device(&conn).await {
            on_update(AncsSnapshot {
                status: AncsStatus::Connected {
                    device_name: dev.device_name.clone(),
                },
                notifications: feed.iter().cloned().collect(),
            });

            let disconnected = attach_and_listen(
                &conn,
                &dev,
                &mut feed,
                &mut pending_unread,
                &mut cmd_rx,
                &on_update,
            )
            .await;

            if disconnected {
                on_update(AncsSnapshot {
                    status: AncsStatus::Advertising,
                    notifications: feed.iter().cloned().collect(),
                });
            }
        }

        // Drain commands while waiting before next BlueZ scan
        let sleep = tokio::time::sleep(Duration::from_secs(3));
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                _ = &mut sleep => break,
                Some(cmd) = cmd_rx.recv() => {
                    handle_command(&conn, None, cmd, &mut feed).await;
                    on_update(AncsSnapshot {
                        status: AncsStatus::Advertising,
                        notifications: feed.iter().cloned().collect(),
                    });
                }
            }
        }
    }
}

async fn register_ancs_advertisement(conn: &Connection, adv_path: &str) {
    let Ok(proxy) = Proxy::new(
        conn,
        "org.bluez",
        "/org/bluez/hci0",
        "org.bluez.LEAdvertisingManager1",
    )
    .await
    else {
        return;
    };
    let opts: HashMap<&str, Value<'_>> = HashMap::new();
    if let Ok(op) = ObjectPath::try_from(adv_path) {
        let _: Result<(), _> = proxy.call("RegisterAdvertisement", &(op, opts)).await;
    }
}

async fn find_ancs_device(conn: &Connection) -> Option<AncsDevicePaths> {
    let om = Proxy::new(conn, "org.bluez", "/", "org.freedesktop.DBus.ObjectManager")
        .await
        .ok()?;
    let objs: ManagedObjects = om.call("GetManagedObjects", &()).await.ok()?;

    let mut device_names: HashMap<String, String> = HashMap::new();
    for (path, ifaces) in &objs {
        if let Some(dev_props) = ifaces.get("org.bluez.Device1") {
            let connected = dev_props
                .get("Connected")
                .and_then(|v| match &**v {
                    Value::Bool(b) => Some(*b),
                    _ => None,
                })
                .unwrap_or(false);
            if connected {
                let name = dev_props
                    .get("Alias")
                    .or_else(|| dev_props.get("Name"))
                    .and_then(|v| match &**v {
                        Value::Str(s) => Some(s.to_string()),
                        _ => None,
                    })
                    .unwrap_or_else(|| "iPhone".into());
                device_names.insert(path.as_str().to_string(), name);
            }
        }
    }

    // Group ANCS characteristics by parent device prefix
    let mut by_dev: HashMap<String, (Option<String>, Option<String>, Option<String>)> =
        HashMap::new();

    for (path, ifaces) in &objs {
        let Some(ch) = ifaces.get("org.bluez.GattCharacteristic1") else {
            continue;
        };
        let Some(uuid) = ch.get("UUID").and_then(|v| match &**v {
            Value::Str(s) => Some(s.to_lowercase()),
            _ => None,
        }) else {
            continue;
        };
        let pstr = path.as_str();
        let Some((dev_path, _)) = device_names.iter().find(|(dp, _)| pstr.starts_with(dp.as_str()))
        else {
            continue;
        };
        let entry = by_dev.entry(dev_path.clone()).or_default();
        if uuid == ANCS_NOTIF_SOURCE_UUID {
            entry.0 = Some(pstr.to_string());
        } else if uuid == ANCS_CONTROL_POINT_UUID {
            entry.1 = Some(pstr.to_string());
        } else if uuid == ANCS_DATA_SOURCE_UUID {
            entry.2 = Some(pstr.to_string());
        }
    }

    for (dev_path, (ns, cp, ds)) in by_dev {
        if let (Some(notif_src), Some(ctrl_pt), Some(data_src)) = (ns, cp, ds) {
            let device_name = device_names
                .get(&dev_path)
                .cloned()
                .unwrap_or_else(|| "iPhone 11".into());
            return Some(AncsDevicePaths {
                device_name,
                notif_src,
                ctrl_pt,
                data_src,
            });
        }
    }
    None
}

async fn attach_and_listen(
    conn: &Connection,
    dev: &AncsDevicePaths,
    feed: &mut VecDeque<PhoneNotification>,
    pending_unread: &mut HashMap<u32, bool>,
    cmd_rx: &mut mpsc::UnboundedReceiver<AncsCommand>,
    on_update: &(impl Fn(AncsSnapshot) + Send + Sync),
) -> bool {
    let Ok(ds_proxy) = Proxy::new(conn, "org.bluez", dev.data_src.as_str(), "org.bluez.GattCharacteristic1").await else {
        return true;
    };
    let Ok(ns_proxy) = Proxy::new(conn, "org.bluez", dev.notif_src.as_str(), "org.bluez.GattCharacteristic1").await else {
        return true;
    };
    let Ok(cp_proxy) = Proxy::new(conn, "org.bluez", dev.ctrl_pt.as_str(), "org.bluez.GattCharacteristic1").await else {
        return true;
    };

    let mut ds_stream = ds_proxy.receive_property_changed::<Vec<u8>>("Value").await;
    let mut ns_stream = ns_proxy.receive_property_changed::<Vec<u8>>("Value").await;

    let _: Result<(), _> = ds_proxy.call("StartNotify", &()).await;
    let _: Result<(), _> = ns_proxy.call("StartNotify", &()).await;

    let mut health_tick = tokio::time::interval(Duration::from_secs(5));
    health_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            Some(change) = ns_stream.next() => {
                if let Ok(bytes) = change.get().await {
                    if let Some(ev) = parse_notification_source(&bytes) {
                        if ev.event_id == 2 {
                            // Removed on iPhone
                            feed.retain(|n| n.uid != ev.uid);
                            on_update(AncsSnapshot {
                                status: AncsStatus::Connected { device_name: dev.device_name.clone() },
                                notifications: feed.iter().cloned().collect(),
                            });
                        } else if ev.event_id == 0 || ev.event_id == 1 {
                            pending_unread.insert(ev.uid, !ev.is_preexisting());
                            // Request AppID (0), Title (1, max 64), Subtitle (2, max 48), Message (3, max 160)
                            let mut req = Vec::with_capacity(16);
                            req.push(0u8); // CommandIDGetNotificationAttributes
                            req.extend_from_slice(&ev.uid.to_le_bytes());
                            req.push(0u8); // AppIdentifier (no max len)
                            req.push(1u8); req.extend_from_slice(&64u16.to_le_bytes());
                            req.push(2u8); req.extend_from_slice(&48u16.to_le_bytes());
                            req.push(3u8); req.extend_from_slice(&160u16.to_le_bytes());
                            let opts: HashMap<&str, Value<'_>> = HashMap::new();
                            let _: Result<(), _> = cp_proxy.call("WriteValue", &(req, opts)).await;
                        }
                    }
                }
            }
            Some(change) = ds_stream.next() => {
                if let Ok(bytes) = change.get().await {
                    if let Some((uid, attrs)) = parse_data_source(&bytes) {
                        let mut app_id = String::new();
                        let mut title = String::new();
                        let mut subtitle = String::new();
                        let mut message = String::new();
                        for (aid, val) in attrs {
                            match aid {
                                0 => app_id = val,
                                1 => title = val,
                                2 => subtitle = val,
                                3 => message = val,
                                _ => {}
                            }
                        }
                        let unread = pending_unread.remove(&uid).unwrap_or(true);
                        let notif = PhoneNotification {
                            uid,
                            app_name: friendly_ios_app_name(&app_id),
                            app_id,
                            title,
                            subtitle,
                            message,
                            timestamp: Local::now().format("%H:%M").to_string(),
                            unread,
                        };
                        feed.retain(|n| n.uid != uid);
                        feed.push_front(notif);
                        while feed.len() > 30 {
                            feed.pop_back();
                        }
                        on_update(AncsSnapshot {
                            status: AncsStatus::Connected { device_name: dev.device_name.clone() },
                            notifications: feed.iter().cloned().collect(),
                        });
                    }
                }
            }
            Some(cmd) = cmd_rx.recv() => {
                handle_command(conn, Some(dev.ctrl_pt.as_str()), cmd, feed).await;
                on_update(AncsSnapshot {
                    status: AncsStatus::Connected { device_name: dev.device_name.clone() },
                    notifications: feed.iter().cloned().collect(),
                });
            }
            _ = health_tick.tick() => {
                // Verify characteristic still exists on BlueZ
                if ns_proxy.get_property::<bool>("Notifying").await.is_err() {
                    return true;
                }
            }
        }
    }
}

async fn handle_command(
    conn: &Connection,
    ctrl_pt: Option<&str>,
    cmd: AncsCommand,
    feed: &mut VecDeque<PhoneNotification>,
) {
    match cmd {
        AncsCommand::ClearLocal => {
            feed.clear();
        }
        AncsCommand::MarkAllRead => {
            for n in feed.iter_mut() {
                n.unread = false;
            }
        }
        AncsCommand::DismissOnPhone(uid) => {
            feed.retain(|n| n.uid != uid);
            if let Some(cp_path) = ctrl_pt {
                if let Ok(cp) = Proxy::new(conn, "org.bluez", cp_path, "org.bluez.GattCharacteristic1").await {
                    let mut req = Vec::with_capacity(6);
                    req.push(2u8); // CommandIDPerformNotificationAction
                    req.extend_from_slice(&uid.to_le_bytes());
                    req.push(1u8); // ActionIDNegative (Dismiss)
                    let opts: HashMap<&str, Value<'_>> = HashMap::new();
                    let _: Result<(), _> = cp.call("WriteValue", &(req, opts)).await;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_notification_source_valid_and_truncated() {
        assert!(parse_notification_source(&[0, 0, 1]).is_none());
        let ev = parse_notification_source(&[0, 0x04, 4, 1, 0x78, 0x56, 0x34, 0x12]).unwrap();
        assert_eq!(ev.event_id, 0);
        assert!(ev.is_preexisting());
        assert_eq!(ev.category_id, 4);
        assert_eq!(ev.uid, 0x12345678);
    }

    #[test]
    fn test_parse_data_source_multi_attribute_packet() {
        let mut pkt = vec![0u8, 0x04, 0x03, 0x02, 0x01];
        for (id, s) in [
            (0u8, "net.whatsapp.WhatsApp"),
            (1u8, "Mom"),
            (3u8, "Dinner ready"),
        ] {
            pkt.push(id);
            pkt.extend_from_slice(&(s.len() as u16).to_le_bytes());
            pkt.extend_from_slice(s.as_bytes());
        }
        let (uid, attrs) = parse_data_source(&pkt).unwrap();
        assert_eq!(uid, 0x01020304);
        assert_eq!(attrs.len(), 3);
        assert_eq!(attrs[0], (0, "net.whatsapp.WhatsApp".to_string()));
        assert_eq!(attrs[1], (1, "Mom".to_string()));
        assert_eq!(attrs[2], (3, "Dinner ready".to_string()));
    }

    #[test]
    fn test_friendly_bundle_id_mapping() {
        assert_eq!(friendly_ios_app_name("net.whatsapp.WhatsApp"), "WhatsApp");
        assert_eq!(friendly_ios_app_name("com.apple.MobileSMS"), "Messages");
        assert_eq!(friendly_ios_app_name("com.burbn.instagram"), "Instagram");
        assert_eq!(friendly_ios_app_name("com.example.CustomApp"), "CustomApp");
    }
}
