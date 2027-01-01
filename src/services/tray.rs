use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy)]
pub enum TrayEvent {
    ToggleMenu,
    ToggleGlassStyle,
    TogglePin,
    ToggleLock,
    ResetPosition,
    ToggleAutostart,
    CheckUpdates,
    Quit,
}

#[cfg(target_os = "linux")]
mod linux_impl {
    use super::TrayEvent;
    use std::collections::HashMap;
    use tokio::sync::mpsc;
    use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
    use zbus::{interface, Connection, Proxy};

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
                make_item(10, "Toggle Muelle Glass Effect"),
                make_item(3, "Toggle Float on Top / Desktop"),
                make_item(4, "Toggle Lock Ball Position"),
                make_item(5, "Reset Position (Top-Right)"),
                make_item(6, "Toggle Start on Login"),
                make_item(9, "Check for Updates"),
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
                10 => Some(TrayEvent::ToggleGlassStyle),
                3 => Some(TrayEvent::TogglePin),
                4 => Some(TrayEvent::ToggleLock),
                5 => Some(TrayEvent::ResetPosition),
                6 => Some(TrayEvent::ToggleAutostart),
                9 => Some(TrayEvent::CheckUpdates),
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
}

#[cfg(target_os = "windows")]
mod win_impl {
    use super::TrayEvent;
    use std::cell::RefCell;
    use tokio::sync::mpsc;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
        DispatchMessageW, GetCursorPos, GetMessageW, LoadIconW, PostMessageW, RegisterClassExW,
        SetForegroundWindow, TrackPopupMenu, TranslateMessage, HWND_MESSAGE, IDI_APPLICATION,
        MF_SEPARATOR, MF_STRING, MSG, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD,
        WM_APP, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSEXW,
    };

    const WM_TRAY_ICON: u32 = WM_APP + 101;
    const TRAY_CLASS: PCWSTR = w!("GlassAssistTrayHiddenWnd");

    thread_local! {
        static TRAY_TX: RefCell<Option<mpsc::UnboundedSender<TrayEvent>>> = const { RefCell::new(None) };
    }

    fn emit(ev: TrayEvent) {
        TRAY_TX.with(|cell| {
            if let Some(ref tx) = *cell.borrow() {
                let _ = tx.send(ev);
            }
        });
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_TRAY_ICON {
            let ev = lparam.0 as u32;
            if ev == WM_LBUTTONUP {
                emit(TrayEvent::ToggleMenu);
                return LRESULT(0);
            } else if ev == WM_RBUTTONUP {
                if let Ok(menu) = CreatePopupMenu() {
                    let _ = AppendMenuW(menu, MF_STRING, 1, w!("Open / Collapse Assistive Ball"));
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
                    let _ = AppendMenuW(menu, MF_STRING, 10, w!("Toggle Muelle Glass Effect"));
                    let _ = AppendMenuW(menu, MF_STRING, 3, w!("Toggle Float on Top / Desktop"));
                    let _ = AppendMenuW(menu, MF_STRING, 4, w!("Toggle Lock Ball Position"));
                    let _ = AppendMenuW(menu, MF_STRING, 5, w!("Reset Position (Top-Right)"));
                    let _ = AppendMenuW(menu, MF_STRING, 6, w!("Toggle Start with Windows"));
                    let _ = AppendMenuW(menu, MF_STRING, 9, w!("Check for Updates"));
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
                    let _ = AppendMenuW(menu, MF_STRING, 8, w!("Quit Glass Assist"));

                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let _ = SetForegroundWindow(hwnd);
                    let cmd = TrackPopupMenu(
                        menu,
                        TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD | TPM_NONOTIFY,
                        pt.x,
                        pt.y,
                        0,
                        hwnd,
                        None,
                    );
                    let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
                    let _ = DestroyMenu(menu);

                    let selected = match cmd.0 {
                        1 => Some(TrayEvent::ToggleMenu),
                        10 => Some(TrayEvent::ToggleGlassStyle),
                        3 => Some(TrayEvent::TogglePin),
                        4 => Some(TrayEvent::ToggleLock),
                        5 => Some(TrayEvent::ResetPosition),
                        6 => Some(TrayEvent::ToggleAutostart),
                        9 => Some(TrayEvent::CheckUpdates),
                        8 => Some(TrayEvent::Quit),
                        _ => None,
                    };
                    if let Some(te) = selected {
                        emit(te);
                    }
                }
                return LRESULT(0);
            }
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    pub async fn run_tray_service(tx: mpsc::UnboundedSender<TrayEvent>) {
        let _ = tokio::task::spawn_blocking(move || {
            TRAY_TX.with(|c| *c.borrow_mut() = Some(tx));
            unsafe {
                let Ok(hinst) = GetModuleHandleW(None) else {
                    return;
                };
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(tray_wnd_proc),
                    hInstance: hinst.into(),
                    lpszClassName: TRAY_CLASS,
                    ..Default::default()
                };
                let _ = RegisterClassExW(&wc);
                let Ok(hwnd) = CreateWindowExW(
                    Default::default(),
                    TRAY_CLASS,
                    w!("Glass Assist Tray"),
                    Default::default(),
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    None,
                    hinst,
                    None,
                ) else {
                    return;
                };

                let mut nid = NOTIFYICONDATAW {
                    cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: hwnd,
                    uID: 1,
                    uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                    uCallbackMessage: WM_TRAY_ICON,
                    hIcon: LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
                    ..Default::default()
                };
                let tip: Vec<u16> = "Glass Assist".encode_utf16().collect();
                for (i, &c) in tip.iter().take(nid.szTip.len() - 1).enumerate() {
                    nid.szTip[i] = c;
                }
                let _ = Shell_NotifyIconW(NIM_ADD, &nid);

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
        })
        .await;
    }
}

pub async fn run_tray_service(tx: mpsc::UnboundedSender<TrayEvent>) {
    #[cfg(target_os = "linux")]
    linux_impl::run_tray_service(tx).await;

    #[cfg(target_os = "windows")]
    win_impl::run_tray_service(tx).await;
}
