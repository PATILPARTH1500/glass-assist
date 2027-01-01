use chrono::Local;
#[cfg(target_os = "linux")]
use futures_util::StreamExt;
use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::collections::VecDeque;
use std::time::Duration;
use tokio::sync::mpsc;
#[cfg(target_os = "linux")]
use zbus::fdo::PropertiesProxy;
#[cfg(target_os = "linux")]
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
#[cfg(target_os = "linux")]
use zbus::{interface, Connection, Proxy};

pub const ANCS_SERVICE_UUID: &str = "7905f431-b5ce-4e99-a40f-4b1e122d00d0";
pub const ANCS_NOTIF_SOURCE_UUID: &str = "9fbf120d-6301-42d9-8c58-25e699a21dbd";
pub const ANCS_CONTROL_POINT_UUID: &str = "69d1d8f3-45e1-49a8-9821-9bbdfdaad9d9";
pub const ANCS_DATA_SOURCE_UUID: &str = "22eac6e9-29d6-45df-931d-68728301064b";

const REQUESTED_ATTR_COUNT: usize = 4; // AppID(0), Title(1), Subtitle(2), Message(3)
const MAX_REASM_BUF: usize = 4096;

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
            return None; // Incomplete packet — caller must wait for remaining fragments
        }
        let val = String::from_utf8_lossy(&bytes[pos..pos + len]).into_owned();
        attrs.push((attr_id, val));
        pos += len;
    }
    if pos != bytes.len() {
        return None;
    }
    Some((uid, attrs))
}

/// Reassembles fragmented BLE MTU Data Source notifications until all 4 requested attributes arrive.
pub struct AncsReassembler {
    buf: Vec<u8>,
    expected_attrs: usize,
}

impl AncsReassembler {
    pub fn new() -> Self {
        Self {
            buf: Vec::with_capacity(512),
            expected_attrs: REQUESTED_ATTR_COUNT,
        }
    }

    pub fn clear(&mut self) {
        self.buf.clear();
    }

    pub fn push_chunk(&mut self, chunk: &[u8]) -> Option<(u32, Vec<(u8, String)>)> {
        if chunk.is_empty() {
            return None;
        }
        if self.buf.is_empty() && chunk[0] != 0 {
            return None;
        }
        if self.buf.len() + chunk.len() > MAX_REASM_BUF {
            self.buf.clear();
            if chunk[0] != 0 {
                return None;
            }
        }
        self.buf.extend_from_slice(chunk);

        if self.buf.len() < 5 {
            return None;
        }
        let uid = u32::from_le_bytes([self.buf[1], self.buf[2], self.buf[3], self.buf[4]]);
        let mut pos = 5usize;
        let mut attrs = Vec::with_capacity(self.expected_attrs);

        for _ in 0..self.expected_attrs {
            if pos + 3 > self.buf.len() {
                return None; // Need more chunks for header
            }
            let attr_id = self.buf[pos];
            let len = u16::from_le_bytes([self.buf[pos + 1], self.buf[pos + 2]]) as usize;
            pos += 3;
            if pos + len > self.buf.len() {
                return None; // Need more chunks for payload
            }
            let val = String::from_utf8_lossy(&self.buf[pos..pos + len]).into_owned();
            attrs.push((attr_id, val));
            pos += len;
        }

        // Consume parsed frame (preserve any trailing bytes of a pipelined next frame)
        self.buf.drain(..pos);
        Some((uid, attrs))
    }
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
#[cfg(target_os = "linux")]
struct AncsAdvertisement;

#[cfg(target_os = "linux")]
#[interface(name = "org.bluez.LEAdvertisement1")]
impl AncsAdvertisement {
    fn release(&self) {}

    #[zbus(property)]
    fn type_(&self) -> String {
        "peripheral".into()
    }

    #[zbus(property, name = "SolicitUUIDs")]
    fn solicit_uuids(&self) -> Vec<String> {
        vec![ANCS_SERVICE_UUID.to_uppercase()]
    }

    #[zbus(property)]
    fn local_name(&self) -> String {
        "Glass Assist".into()
    }
}

#[cfg(target_os = "linux")]
struct AncsDevicePaths {
    device_name: String,
    notif_src: String,
    ctrl_pt: String,
    data_src: String,
}

#[cfg(target_os = "linux")]
type ManagedObjects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

#[cfg(target_os = "linux")]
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

    let adv_path = "/dev/parth/glass_assist/ancs_adv";
    let _ = conn.object_server().at(adv_path, AncsAdvertisement).await;
    let mut adv_registered = register_ancs_advertisement(&conn, adv_path).await;

    let mut feed: VecDeque<PhoneNotification> = VecDeque::new();
    let mut pending_unread: HashMap<u32, bool> = HashMap::new();

    on_update(AncsSnapshot {
        status: AncsStatus::Advertising,
        notifications: Vec::new(),
    });

    loop {
        if !adv_registered {
            adv_registered = register_ancs_advertisement(&conn, adv_path).await;
        }

        if let Some(dev) = find_ancs_device(&conn).await {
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
                adv_registered = false; // Re-verify/re-register advertisement after disconnect
                on_update(AncsSnapshot {
                    status: AncsStatus::Advertising,
                    notifications: feed.iter().cloned().collect(),
                });
            }
        }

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

#[cfg(target_os = "linux")]
async fn find_advertising_adapter(conn: &Connection) -> Option<String> {
    let om = Proxy::new(conn, "org.bluez", "/", "org.freedesktop.DBus.ObjectManager")
        .await
        .ok()?;
    let objs: ManagedObjects = om.call("GetManagedObjects", &()).await.ok()?;
    for (path, ifaces) in &objs {
        if ifaces.contains_key("org.bluez.LEAdvertisingManager1") {
            let powered = ifaces
                .get("org.bluez.Adapter1")
                .and_then(|p| p.get("Powered"))
                .and_then(|v| match &**v {
                    Value::Bool(b) => Some(*b),
                    _ => None,
                })
                .unwrap_or(true);
            if powered {
                return Some(path.as_str().to_string());
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
async fn register_ancs_advertisement(conn: &Connection, adv_path: &str) -> bool {
    let adapter = find_advertising_adapter(conn)
        .await
        .unwrap_or_else(|| "/org/bluez/hci0".into());
    let Ok(proxy) = Proxy::new(
        conn,
        "org.bluez",
        adapter.as_str(),
        "org.bluez.LEAdvertisingManager1",
    )
    .await
    else {
        return false;
    };
    let opts: HashMap<&str, Value<'_>> = HashMap::new();
    let Ok(op) = ObjectPath::try_from(adv_path) else {
        return false;
    };
    match proxy.call::<_, _, ()>("RegisterAdvertisement", &(op, opts)).await {
        Ok(()) => true,
        Err(e) => {
            let s = e.to_string();
            if s.contains("AlreadyExists") {
                true
            } else {
                eprintln!("[glass-assist] BlueZ ANCS advertisement registration failed: {e}");
                false
            }
        }
    }
}

#[cfg(target_os = "linux")]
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
        let Some((dev_path, _)) = device_names.iter().find(|(dp, _)| {
            pstr.starts_with(dp.as_str()) && pstr.as_bytes().get(dp.len()) == Some(&b'/')
        }) else {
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

#[cfg(target_os = "linux")]
fn extract_value_bytes(changed: &HashMap<&str, Value<'_>>) -> Option<Vec<u8>> {
    match changed.get("Value")? {
        Value::Array(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr.iter() {
                if let Value::U8(b) = item {
                    out.push(*b);
                }
            }
            Some(out)
        }
        _ => None,
    }
}

#[cfg(target_os = "linux")]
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

    // Queued D-Bus PropertiesChanged signal streams (never coalesces/drops back-to-back GATT packets!)
    let Ok(ds_props) = PropertiesProxy::builder(conn)
        .destination("org.bluez")
        .ok()
        .and_then(|b| b.path(dev.data_src.as_str()).ok())
        .unwrap()
        .build()
        .await
    else {
        return true;
    };
    let Ok(ns_props) = PropertiesProxy::builder(conn)
        .destination("org.bluez")
        .ok()
        .and_then(|b| b.path(dev.notif_src.as_str()).ok())
        .unwrap()
        .build()
        .await
    else {
        return true;
    };

    let Ok(mut ds_stream) = ds_props.receive_properties_changed().await else {
        return true;
    };
    let Ok(mut ns_stream) = ns_props.receive_properties_changed().await else {
        return true;
    };

    if let Err(e) = ds_proxy.call::<_, _, ()>("StartNotify", &()).await {
        eprintln!("[glass-assist] ANCS Data Source StartNotify failed: {e}");
        return true;
    }
    if let Err(e) = ns_proxy.call::<_, _, ()>("StartNotify", &()).await {
        eprintln!("[glass-assist] ANCS Notification Source StartNotify failed: {e}");
        return true;
    }

    on_update(AncsSnapshot {
        status: AncsStatus::Connected {
            device_name: dev.device_name.clone(),
        },
        notifications: feed.iter().cloned().collect(),
    });

    let mut reasm = AncsReassembler::new();
    let mut health_tick = tokio::time::interval(Duration::from_secs(5));
    health_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            Some(sig) = ns_stream.next() => {
                if let Ok(args) = sig.args() {
                    if let Some(bytes) = extract_value_bytes(&args.changed_properties) {
                        if let Some(ev) = parse_notification_source(&bytes) {
                            if ev.event_id == 2 {
                                pending_unread.remove(&ev.uid);
                                feed.retain(|n| n.uid != ev.uid);
                                on_update(AncsSnapshot {
                                    status: AncsStatus::Connected { device_name: dev.device_name.clone() },
                                    notifications: feed.iter().cloned().collect(),
                                });
                            } else if ev.event_id == 0 || ev.event_id == 1 {
                                if pending_unread.len() > 200 {
                                    pending_unread.clear();
                                }
                                pending_unread.insert(ev.uid, !ev.is_preexisting());
                                let mut req = Vec::with_capacity(16);
                                req.push(0u8); // CommandIDGetNotificationAttributes
                                req.extend_from_slice(&ev.uid.to_le_bytes());
                                req.push(0u8); // AppIdentifier
                                req.push(1u8); req.extend_from_slice(&64u16.to_le_bytes());
                                req.push(2u8); req.extend_from_slice(&48u16.to_le_bytes());
                                req.push(3u8); req.extend_from_slice(&160u16.to_le_bytes());
                                let mut opts: HashMap<&str, Value<'_>> = HashMap::new();
                                opts.insert("type", Value::Str("request".into()));
                                if let Err(e) = cp_proxy.call::<_, _, ()>("WriteValue", &(req, opts)).await {
                                    eprintln!("[glass-assist] ANCS Control Point write failed: {e}");
                                }
                            }
                        }
                    }
                }
            }
            Some(sig) = ds_stream.next() => {
                if let Ok(args) = sig.args() {
                    if let Some(bytes) = extract_value_bytes(&args.changed_properties) {
                        if let Some((uid, attrs)) = reasm.push_chunk(&bytes) {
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
            }
            Some(cmd) = cmd_rx.recv() => {
                handle_command(conn, Some(dev.ctrl_pt.as_str()), cmd, feed).await;
                on_update(AncsSnapshot {
                    status: AncsStatus::Connected { device_name: dev.device_name.clone() },
                    notifications: feed.iter().cloned().collect(),
                });
            }
            _ = health_tick.tick() => {
                // Treat BOTH D-Bus error AND Notifying==false as disconnected!
                match ns_proxy.get_property::<bool>("Notifying").await {
                    Ok(true) => {}
                    _ => return true,
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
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
                    let mut opts: HashMap<&str, Value<'_>> = HashMap::new();
                    opts.insert("type", Value::Str("request".into()));
                    let _: Result<(), _> = cp.call("WriteValue", &(req, opts)).await;
                }
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub async fn run_ancs_loop(
    mut cmd_rx: mpsc::UnboundedReceiver<AncsCommand>,
    on_update: impl Fn(AncsSnapshot) + Send + Sync + 'static,
) {
    use windows::core::HSTRING;
    use windows::UI::Notifications::Management::{
        UserNotificationListener, UserNotificationListenerAccessStatus,
    };
    use windows::UI::Notifications::NotificationKinds;

    let mut snap = AncsSnapshot {
        status: AncsStatus::Advertising,
        notifications: Vec::new(),
    };
    let mut seen_ids: HashMap<u32, bool> = HashMap::new(); // uid -> unread

    let access = tokio::task::spawn_blocking(|| {
        let listener = UserNotificationListener::Current().ok()?;
        let status = listener.RequestAccessAsync().ok()?.get().ok()?;
        Some(status == UserNotificationListenerAccessStatus::Allowed)
    })
    .await
    .ok()
    .flatten()
    .unwrap_or(false);

    if access {
        snap.status = AncsStatus::Connected {
            device_name: "Phone Link & Windows".into(),
        };
    } else {
        snap.status = AncsStatus::Disconnected("Connect Phone Link & enable notifications".into());
    }
    on_update(snap.clone());

    let mut ticker = tokio::time::interval(Duration::from_secs(2));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            _ = ticker.tick(), if access => {
                let polled = tokio::task::spawn_blocking(|| -> Vec<(u32, String, String, String)> {
                    let Ok(listener) = UserNotificationListener::Current() else {
                        return Vec::new();
                    };
                    let Ok(op) = listener.GetNotificationsAsync(NotificationKinds::Toast) else {
                        return Vec::new();
                    };
                    let Ok(list) = op.get() else {
                        return Vec::new();
                    };
                    let count = list.Size().unwrap_or(0);
                    let mut out = Vec::new();
                    let toast_generic = HSTRING::from("ToastGeneric");
                    for i in 0..count {
                        let Ok(n) = list.GetAt(i) else { continue };
                        let uid = n.Id().unwrap_or(0);
                        let app_name = n
                            .AppInfo()
                            .and_then(|a| a.DisplayInfo())
                            .and_then(|d| d.DisplayName())
                            .map(|h| h.to_string())
                            .unwrap_or_else(|_| "Notification".into());
                        let (mut title, mut message) = (String::new(), String::new());
                        if let Ok(binding) = n
                            .Notification()
                            .and_then(|nn| nn.Visual())
                            .and_then(|v| v.GetBinding(&toast_generic))
                        {
                            if let Ok(elems) = binding.GetTextElements() {
                                let ec = elems.Size().unwrap_or(0);
                                if ec >= 1 {
                                    title = elems
                                        .GetAt(0)
                                        .and_then(|e| e.Text())
                                        .map(|h| h.to_string())
                                        .unwrap_or_default();
                                }
                                if ec >= 2 {
                                    let mut parts = Vec::new();
                                    for j in 1..ec {
                                        if let Ok(t) = elems.GetAt(j).and_then(|e| e.Text()) {
                                            let s = t.to_string();
                                            if !s.is_empty() {
                                                parts.push(s);
                                            }
                                        }
                                    }
                                    message = parts.join(" ");
                                }
                            }
                        }
                        if title.is_empty() && message.is_empty() {
                            continue;
                        }
                        out.push((uid, app_name, title, message));
                    }
                    out
                })
                .await
                .unwrap_or_default();

                let ts = Local::now().format("%H:%M").to_string();
                let mut next_notifs = Vec::with_capacity(polled.len());
                for (uid, app_name, title, message) in polled.into_iter().rev().take(24) {
                    let unread = *seen_ids.entry(uid).or_insert(true);
                    let existing_ts = snap
                        .notifications
                        .iter()
                        .find(|n| n.uid == uid)
                        .map(|n| n.timestamp.clone())
                        .unwrap_or_else(|| ts.clone());
                    next_notifs.push(PhoneNotification {
                        uid,
                        app_id: app_name.clone(),
                        app_name,
                        title,
                        subtitle: String::new(),
                        message,
                        timestamp: existing_ts,
                        unread,
                    });
                }
                if next_notifs != snap.notifications {
                    snap.notifications = next_notifs;
                    on_update(snap.clone());
                }
            }
            Some(cmd) = cmd_rx.recv() => {
                match cmd {
                    AncsCommand::MarkAllRead => {
                        for n in &mut snap.notifications {
                            n.unread = false;
                            seen_ids.insert(n.uid, false);
                        }
                        on_update(snap.clone());
                    }
                    AncsCommand::ClearLocal => {
                        snap.notifications.clear();
                        on_update(snap.clone());
                    }
                    AncsCommand::DismissOnPhone(uid) => {
                        snap.notifications.retain(|n| n.uid != uid);
                        on_update(snap.clone());
                        if access {
                            tokio::task::spawn_blocking(move || {
                                if let Ok(listener) = UserNotificationListener::Current() {
                                    let _ = listener.RemoveNotification(uid);
                                }
                            });
                        }
                    }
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

    #[test]
    fn test_ancs_reassembler_handles_20byte_mtu_fragmentation() {
        let mut full = vec![0u8, 0x09, 0x08, 0x07, 0x06];
        for (id, s) in [
            (0u8, "net.whatsapp.WhatsApp"),
            (1u8, "Aarav"),
            (2u8, ""),
            (3u8, "Hey! Are we hitting the gym at 7pm today? Don't forget water."),
        ] {
            full.push(id);
            full.extend_from_slice(&(s.len() as u16).to_le_bytes());
            full.extend_from_slice(s.as_bytes());
        }
        let mut reasm = AncsReassembler::new();
        let mut got = None;
        for chunk in full.chunks(20) {
            if let Some(res) = reasm.push_chunk(chunk) {
                got = Some(res);
            }
        }
        let (uid, attrs) = got.expect("reassembler should emit complete notification");
        assert_eq!(uid, 0x06070809);
        assert_eq!(attrs.len(), 4);
        assert_eq!(attrs[0], (0, "net.whatsapp.WhatsApp".into()));
        assert_eq!(
            attrs[3].1,
            "Hey! Are we hitting the gym at 7pm today? Don't forget water."
        );
    }
}
