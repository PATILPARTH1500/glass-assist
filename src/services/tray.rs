use tokio::sync::mpsc;
use zbus::{interface, Connection, Proxy};

#[derive(Debug, Clone, Copy)]
pub enum TrayEvent {
    ToggleMenu,
    ResetPosition,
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
    fn item_is_menu(&self) -> bool {
        false
    }
}

pub async fn run_tray_service(tx: mpsc::UnboundedSender<TrayEvent>) {
    let Ok(conn) = Connection::session().await else {
        return;
    };
    let path = "/StatusNotifierItem";
    if conn.object_server().at(path, GlassStatusItem { tx }).await.is_err() {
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
    // Keep D-Bus object alive for the lifetime of the app
    std::future::pending::<()>().await;
}
