use std::collections::HashMap;
use tokio::sync::mpsc;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
use zbus::{interface, Connection, Proxy};

#[derive(Debug, Clone, Copy)]
pub enum TrayEvent {
    ToggleMenu,
    TogglePin,
    ToggleLock,
    ResetPosition,
    ToggleAutostart,
    Quit,
}

type MenuItemTuple = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

fn make_item(id: i32, label: &str) -> OwnedValue {
    let mut props: HashMap<String, OwnedValue> = HashMap::new();
    props.insert("label".into(), Value::Str(label.into()).try_into().unwrap());
    props.insert("enabled".into(), Value::Bool(true).try_into().unwrap());
    props.insert("visible".into(), Value::Bool(true).try_into().unwrap());
    let children: Vec<OwnedValue> = Vec::new();
    Value::from((id, props, children)).try_into().unwrap()
}

fn make_sep(id: i32) -> OwnedValue {
    let mut props: HashMap<String, OwnedValue> = HashMap::new();
    props.insert("type".into(), Value::Str("separator".into()).try_into().unwrap());
    props.insert("visible".into(), Value::Bool(true).try_into().unwrap());
    let children: Vec<OwnedValue> = Vec::new();
    Value::from((id, props, children)).try_into().unwrap()
}

struct GlassDbusMenu {
    tx: mpsc::UnboundedSender<TrayEvent>,
}

#[interface(name = "com.canonical.dbusmenu")]
impl GlassDbusMenu {
    fn get_layout(
        &self,
        _parent_id: i32,
        _recursion_depth: i32,
        _property_names: Vec<String>,
    ) -> (u32, MenuItemTuple) {
        let mut root_props: HashMap<String, OwnedValue> = HashMap::new();
        root_props.insert(
            "children-display".into(),
            Value::Str("submenu".into()).try_into().unwrap(),
        );
        let children = vec![
            make_item(1, "Open / Collapse Assistive Ball"),
            make_sep(2),
            make_item(3, "Toggle Float on Top / Desktop"),
            make_item(4, "Toggle Lock Ball Position"),
            make_item(5, "Reset Position (Top-Right)"),
            make_item(6, "Toggle Start on Login"),
            make_sep(7),
            make_item(8, "Quit Glass Assist"),
        ];
        (1u32, (0i32, root_props, children))
    }

    fn event(&self, id: i32, event_id: String, _data: Value<'_>, _timestamp: u32) {
        if event_id != "clicked" {
            return;
        }
        let ev = match id {
            1 => Some(TrayEvent::ToggleMenu),
            3 => Some(TrayEvent::TogglePin),
            4 => Some(TrayEvent::ToggleLock),
            5 => Some(TrayEvent::ResetPosition),
            6 => Some(TrayEvent::ToggleAutostart),
            8 => Some(TrayEvent::Quit),
            _ => None,
        };
        if let Some(e) = ev {
            let _ = self.tx.send(e);
        }
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn status(&self) -> String {
        "normal".into()
    }
}

struct GlassStatusItem {
    tx: mpsc::UnboundedSender<TrayEvent>,
}

#[interface(name = "org.kde.StatusNotifierItem")]
impl GlassStatusItem {
    fn activate(&self, _x: i32, _y: i32) {
        let _ = self.tx.send(TrayEvent::ToggleMenu);
    }

    fn secondary_activate(&self, _x: i32, _y: i32) {
        let _ = self.tx.send(TrayEvent::ResetPosition);
    }

    fn context_menu(&self, _x: i32, _y: i32) {
        let _ = self.tx.send(TrayEvent::ToggleMenu);
    }

    fn scroll(&self, _delta: i32, _orientation: &str) {}

    #[zbus(property)]
    fn category(&self) -> String {
        "ApplicationStatus".into()
    }

    #[zbus(property)]
    fn id(&self) -> String {
        "glass-assist".into()
    }

    #[zbus(property)]
    fn title(&self) -> String {
        "Glass Assist".into()
    }

    #[zbus(property)]
    fn status(&self) -> String {
        "Active".into()
    }

    #[zbus(property)]
    fn icon_name(&self) -> String {
        "emblem-default-symbolic".into()
    }

    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        ObjectPath::try_from("/MenuBar").unwrap().into()
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }
}

pub async fn run_tray_service(tx: mpsc::UnboundedSender<TrayEvent>) {
    let Ok(conn) = Connection::session().await else {
        return;
    };
    if conn
        .object_server()
        .at("/MenuBar", GlassDbusMenu { tx: tx.clone() })
        .await
        .is_err()
    {
        return;
    }
    if conn
        .object_server()
        .at("/StatusNotifierItem", GlassStatusItem { tx })
        .await
        .is_err()
    {
        return;
    }
    let service_name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
    if conn.request_name(service_name.as_str()).await.is_err() {
        return;
    }
    if let Ok(watcher) = Proxy::new(
        &conn,
        "org.kde.StatusNotifierWatcher",
        "/StatusNotifierWatcher",
        "org.kde.StatusNotifierWatcher",
    )
    .await
    {
        let _: Result<(), _> = watcher
            .call("RegisterStatusNotifierItem", &(service_name.as_str(),))
            .await;
    }
    std::future::pending::<()>().await;
}
