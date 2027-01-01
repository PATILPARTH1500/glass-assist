use crate::render::glass::pixmap_to_x11_bgra_into;
use crate::state::PinMode;
use std::cell::RefCell;
use std::collections::HashMap;
use tiny_skia::Pixmap;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EnumDisplayMonitors,
    GetMonitorInfoW, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO,
    BITMAPINFOHEADER, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, HMONITOR, MONITORINFO,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos,
    GetWindowLongPtrW, GetWindowRect, LoadCursorW, MsgWaitForMultipleObjects, PeekMessageW,
    PostMessageW, RegisterClassExW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, TranslateMessage, UpdateLayeredWindow, CS_HREDRAW, CS_VREDRAW,
    GWL_EXSTYLE, HTCAPTION, HWND_BOTTOM, HWND_TOPMOST, IDC_ARROW, MONITORINFOF_PRIMARY, MSG,
    PM_REMOVE, QS_ALLINPUT, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOWNOACTIVATE, ULW_ALPHA,
    WM_APP, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_EXITSIZEMOVE, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCLBUTTONDOWN, WM_PAINT, WM_WINDOWPOSCHANGED,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

pub type WindowId = isize;

pub const WM_GLASS_WAKE: u32 = WM_APP + 42;
const WM_MOUSELEAVE: u32 = 0x02A3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

pub const BALL_GUTTER: i32 = 14;
pub const BALL_D: i32 = 64;
pub const BALL_WIN_W: i32 = BALL_D + BALL_GUTTER * 2; // 92
pub const BALL_WIN_H: i32 = BALL_D + BALL_GUTTER * 2; // 92

pub const HUB_GUTTER: i32 = 20;
pub const HUB_CANVAS_W: i32 = 404;
pub const HUB_CANVAS_H: i32 = 538;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HubAnchor {
    pub right: bool,
    pub bottom: bool,
}

impl Default for HubAnchor {
    fn default() -> Self {
        Self {
            right: true,
            bottom: false,
        }
    }
}

pub fn choose_hub_anchor(ball_x: i32, ball_y: i32, mon: MonitorRect) -> HubAnchor {
    let cx = ball_x + BALL_WIN_W / 2;
    let cy = ball_y + BALL_WIN_H / 2;
    HubAnchor {
        right: cx >= mon.x + mon.w / 2,
        bottom: cy >= mon.y + mon.h / 2,
    }
}

pub fn hub_mode_offset(anchor: HubAnchor, mode_w: i32, mode_h: i32, gutter: i32) -> (i32, i32) {
    let vis_w = mode_w - gutter * 2;
    let vis_h = mode_h - gutter * 2;
    let vis_x = if anchor.right {
        HUB_CANVAS_W - HUB_GUTTER - vis_w
    } else {
        HUB_GUTTER
    };
    let vis_y = if anchor.bottom {
        HUB_CANVAS_H - HUB_GUTTER - vis_h
    } else {
        HUB_GUTTER
    };
    (vis_x - gutter, vis_y - gutter)
}

pub fn hub_mode_input_rect(
    anchor: HubAnchor,
    mode_w: i32,
    mode_h: i32,
    gutter: i32,
) -> (i16, i16, u16, u16) {
    let (ox, oy) = hub_mode_offset(anchor, mode_w, mode_h, gutter);
    let pad = 4;
    let rx = (ox + gutter - pad).max(0);
    let ry = (oy + gutter - pad).max(0);
    let rw = (mode_w - gutter * 2 + pad * 2).min(HUB_CANVAS_W - rx).max(1);
    let rh = (mode_h - gutter * 2 + pad * 2).min(HUB_CANVAS_H - ry).max(1);
    (rx as i16, ry as i16, rw as u16, rh as u16)
}

pub fn canvas_pos_for_ball(
    ball_x: i32,
    ball_y: i32,
    anchor: HubAnchor,
    wa: MonitorRect,
) -> (i32, i32) {
    let (box_x, box_y) = hub_mode_offset(anchor, BALL_WIN_W, BALL_WIN_H, BALL_GUTTER);
    let raw_x = ball_x - box_x;
    let raw_y = ball_y - box_y;
    clamp_to_workarea(raw_x, raw_y, HUB_CANVAS_W, HUB_CANVAS_H, wa)
}

pub fn pick_closest_monitor(monitors: &[MonitorRect], x: i32, y: i32) -> MonitorRect {
    let mut best = monitors[0];
    let mut best_dist = i64::MAX;
    for &m in monitors {
        let cx = x.clamp(m.x, m.x + m.w - 1);
        let cy = y.clamp(m.y, m.y + m.h - 1);
        let dx = (x - cx) as i64;
        let dy = (y - cy) as i64;
        let d2 = dx * dx + dy * dy;
        if d2 < best_dist {
            best_dist = d2;
            best = m;
        }
    }
    best
}

pub fn clamp_to_workarea(x: i32, y: i32, w: i32, h: i32, wa: MonitorRect) -> (i32, i32) {
    let min_x = wa.x - 10;
    let max_x = (wa.x + wa.w - w + 10).max(min_x);
    let min_y = wa.y - 10;
    let max_y = (wa.y + wa.h - h + 10).max(min_y);
    (x.clamp(min_x, max_x), y.clamp(min_y, max_y))
}

#[derive(Debug, Clone)]
pub enum UiEvent {
    Expose { win: WindowId },
    Configure { win: WindowId, x: i32, y: i32, w: u16, h: u16 },
    Motion { win: WindowId, x: f32, y: f32, root_x: i32, root_y: i32 },
    Leave { win: WindowId },
    ButtonPress { win: WindowId, button: u8, x: f32, y: f32, root_x: i32, root_y: i32, time: u32 },
    ButtonRelease { win: WindowId, button: u8, x: f32, y: f32, root_x: i32, root_y: i32, time: u32 },
    KeyEscape { win: WindowId },
    KeyEnter { win: WindowId },
    KeyBackspace { win: WindowId },
    KeyChar { win: WindowId, ch: char },
    CloseRequested { win: WindowId },
    PresentComplete { win: WindowId, serial: u32 },
}

thread_local! {
    static PENDING_EVENTS: RefCell<Vec<UiEvent>> = const { RefCell::new(Vec::new()) };
    static TRACKING_LEAVE: RefCell<HashMap<isize, bool>> = RefCell::new(HashMap::new());
}

fn push_ui_event(ev: UiEvent) {
    PENDING_EVENTS.with(|q| q.borrow_mut().push(ev));
}

#[inline]
fn lo_word_signed(lparam: LPARAM) -> i32 {
    (lparam.0 as u32 & 0xFFFF) as i16 as i32
}

#[inline]
fn hi_word_signed(lparam: LPARAM) -> i32 {
    ((lparam.0 as u32 >> 16) & 0xFFFF) as i16 as i32
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let win_id = hwnd.0 as isize;
    match msg {
        WM_MOUSEMOVE => {
            let x = lo_word_signed(lparam) as f32;
            let y = hi_word_signed(lparam) as f32;
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let need_track = TRACKING_LEAVE.with(|m| {
                let mut map = m.borrow_mut();
                let entry = map.entry(win_id).or_insert(false);
                if !*entry {
                    *entry = true;
                    true
                } else {
                    false
                }
            });
            if need_track {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
            }
            push_ui_event(UiEvent::Motion {
                win: win_id,
                x,
                y,
                root_x: pt.x,
                root_y: pt.y,
            });
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            TRACKING_LEAVE.with(|m| {
                m.borrow_mut().insert(win_id, false);
            });
            push_ui_event(UiEvent::Leave { win: win_id });
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = lo_word_signed(lparam) as f32;
            let y = hi_word_signed(lparam) as f32;
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            push_ui_event(UiEvent::ButtonPress {
                win: win_id,
                button: 1,
                x,
                y,
                root_x: pt.x,
                root_y: pt.y,
                time: 0,
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = lo_word_signed(lparam) as f32;
            let y = hi_word_signed(lparam) as f32;
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            push_ui_event(UiEvent::ButtonRelease {
                win: win_id,
                button: 1,
                x,
                y,
                root_x: pt.x,
                root_y: pt.y,
                time: 0,
            });
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as u16) as i16;
            let button = if delta > 0 { 4u8 } else { 5u8 };
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let mut rc = RECT::default();
            let _ = GetWindowRect(hwnd, &mut rc);
            push_ui_event(UiEvent::ButtonPress {
                win: win_id,
                button,
                x: (pt.x - rc.left) as f32,
                y: (pt.y - rc.top) as f32,
                root_x: pt.x,
                root_y: pt.y,
                time: 0,
            });
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 as u16 == VK_ESCAPE.0 {
                push_ui_event(UiEvent::KeyEscape { win: win_id });
            }
            LRESULT(0)
        }
        WM_CHAR => {
            let code = wparam.0 as u32;
            match code {
                0x08 => push_ui_event(UiEvent::KeyBackspace { win: win_id }),
                0x0D => push_ui_event(UiEvent::KeyEnter { win: win_id }),
                0x1B => push_ui_event(UiEvent::KeyEscape { win: win_id }),
                c if c >= 0x20 && c != 0x7F => {
                    if let Some(ch) = char::from_u32(c) {
                        push_ui_event(UiEvent::KeyChar { win: win_id, ch });
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_EXITSIZEMOVE | WM_WINDOWPOSCHANGED => {
            let mut rc = RECT::default();
            if GetWindowRect(hwnd, &mut rc).is_ok() {
                push_ui_event(UiEvent::Configure {
                    win: win_id,
                    x: rc.left,
                    y: rc.top,
                    w: (rc.right - rc.left).max(1) as u16,
                    h: (rc.bottom - rc.top).max(1) as u16,
                });
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_PAINT => {
            push_ui_event(UiEvent::Expose { win: win_id });
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            push_ui_event(UiEvent::CloseRequested { win: win_id });
            LRESULT(0)
        }
        WM_DESTROY => {
            TRACKING_LEAVE.with(|m| {
                m.borrow_mut().remove(&win_id);
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

struct LayeredSurface {
    hdc: HDC,
    hbmp: HBITMAP,
    old_obj: HGDIOBJ,
    bits: *mut u8,
    w: u16,
    h: u16,
}

impl LayeredSurface {
    fn create(w: u16, h: u16) -> Option<Self> {
        unsafe {
            let hdc = CreateCompatibleDC(HDC::default());
            if hdc.is_invalid() {
                return None;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32), // top-down BGRA DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let Ok(hbmp) = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(hdc);
                return None;
            };
            if bits.is_null() {
                let _ = DeleteObject(hbmp);
                let _ = DeleteDC(hdc);
                return None;
            }
            let old_obj = SelectObject(hdc, hbmp);
            Some(Self {
                hdc,
                hbmp,
                old_obj,
                bits: bits as *mut u8,
                w,
                h,
            })
        }
    }

    fn destroy(self) {
        unsafe {
            SelectObject(self.hdc, self.old_obj);
            let _ = DeleteObject(self.hbmp);
            let _ = DeleteDC(self.hdc);
        }
    }
}

pub struct ManagedWindow {
    pub id: WindowId,
    pub x: i32,
    pub y: i32,
    pub w: u16,
    pub h: u16,
    pub pin_mode: PinMode,
    surface: Option<LayeredSurface>,
}

pub struct X11Manager {
    bgra_scratch: Vec<u8>,
    pub monitors: Vec<MonitorRect>,
    pub primary_monitor: MonitorRect,
    pub windows: HashMap<WindowId, ManagedWindow>,
}

const WIN_CLASS_NAME: PCWSTR = w!("GlassAssistLayeredWnd");

impl X11Manager {
    pub fn connect() -> Result<Self, Box<dyn std::error::Error>> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: WIN_CLASS_NAME,
                ..Default::default()
            };
            let _ = RegisterClassExW(&wc);
        }

        let (monitors, primary_monitor) = query_windows_monitors();
        Ok(Self {
            bgra_scratch: Vec::with_capacity((HUB_CANVAS_W * HUB_CANVAS_H * 4) as usize),
            monitors,
            primary_monitor,
            windows: HashMap::new(),
        })
    }

    pub fn monitor_for_point(&self, x: i32, y: i32) -> MonitorRect {
        if self.monitors.is_empty() {
            return self.primary_monitor;
        }
        pick_closest_monitor(&self.monitors, x, y)
    }

    pub fn create_window(
        &mut self,
        title: &str,
        x: i32,
        y: i32,
        w: u16,
        h: u16,
        pin_mode: PinMode,
    ) -> Result<WindowId, Box<dyn std::error::Error>> {
        let wide_title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        let ex_style = WS_EX_LAYERED
            | WS_EX_TOOLWINDOW
            | WS_EX_NOACTIVATE
            | if pin_mode == PinMode::Top {
                WS_EX_TOPMOST
            } else {
                Default::default()
            };

        let hwnd = unsafe {
            let hinst = GetModuleHandleW(None)?;
            CreateWindowExW(
                ex_style,
                WIN_CLASS_NAME,
                PCWSTR(wide_title.as_ptr()),
                WS_POPUP,
                x,
                y,
                w as i32,
                h as i32,
                None,
                None,
                hinst,
                None,
            )?
        };
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }

        let id = hwnd.0 as isize;
        let surface = LayeredSurface::create(w, h);
        self.windows.insert(
            id,
            ManagedWindow {
                id,
                x,
                y,
                w,
                h,
                pin_mode,
                surface,
            },
        );
        Ok(id)
    }

    /// Win32 `WS_EX_LAYERED` + `UpdateLayeredWindow` makes alpha==0 pixels natively click-through,
    /// so no explicit input shape region is required.
    pub fn set_input_rect(&self, _win: WindowId, _x: i16, _y: i16, _w: u16, _h: u16) {}

    pub fn destroy_window(&mut self, win: WindowId) {
        if let Some(mw) = self.windows.remove(&win) {
            if let Some(surf) = mw.surface {
                surf.destroy();
            }
            unsafe {
                let _ = DestroyWindow(HWND(win as *mut _));
            }
        }
    }

    pub fn set_focus_for_typing(&self, win: WindowId, enable: bool) {
        let hwnd = HWND(win as *mut _);
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let no_act = WS_EX_NOACTIVATE.0 as isize;
            if enable {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex & !no_act);
                let _ = SetForegroundWindow(hwnd);
                let _ = SetFocus(hwnd);
            } else {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | no_act);
            }
        }
    }

    pub fn set_pin_mode(&mut self, win: WindowId, mode: PinMode) {
        if let Some(mw) = self.windows.get_mut(&win) {
            mw.pin_mode = mode;
        }
        let z_order = if mode == PinMode::Top {
            HWND_TOPMOST
        } else {
            HWND_BOTTOM
        };
        unsafe {
            let _ = SetWindowPos(
                HWND(win as *mut _),
                z_order,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    pub fn move_window(&mut self, win: WindowId, x: i32, y: i32) {
        if let Some(mw) = self.windows.get_mut(&win) {
            mw.x = x;
            mw.y = y;
        }
        unsafe {
            let _ = SetWindowPos(
                HWND(win as *mut _),
                None,
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    pub fn start_move_drag(&self, win: WindowId, _root_x: i32, _root_y: i32) {
        unsafe {
            let _ = ReleaseCapture();
            let _ = SendMessageW(
                HWND(win as *mut _),
                WM_NCLBUTTONDOWN,
                WPARAM(HTCAPTION as usize),
                LPARAM(0),
            );
        }
    }

    /// Atomically update the Win32 layered window with premultiplied BGRA pixels.
    pub fn blit_pixmap(&mut self, win: WindowId, pixmap: &Pixmap) -> Option<u32> {
        let Some(mw) = self.windows.get_mut(&win) else {
            return None;
        };
        let w = pixmap.width() as u16;
        let h = pixmap.height() as u16;
        if mw.surface.as_ref().map(|s| (s.w, s.h)) != Some((w, h)) {
            if let Some(old) = mw.surface.take() {
                old.destroy();
            }
            mw.surface = LayeredSurface::create(w, h);
        }
        let Some(ref surf) = mw.surface else {
            return None;
        };

        pixmap_to_x11_bgra_into(pixmap, &mut self.bgra_scratch);
        let len = (w as usize) * (h as usize) * 4;
        unsafe {
            std::ptr::copy_nonoverlapping(self.bgra_scratch.as_ptr(), surf.bits, len);
            let src_pt = POINT { x: 0, y: 0 };
            let sz = SIZE {
                cx: w as i32,
                cy: h as i32,
            };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(
                HWND(win as *mut _),
                HDC::default(),
                None,
                Some(&sz),
                surf.hdc,
                Some(&src_pt),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
        }
        None
    }

    pub fn wait_for_events(&self, timeout_ms: u32) {
        unsafe {
            let _ = MsgWaitForMultipleObjects(None, false, timeout_ms, QS_ALLINPUT);
        }
    }

    pub fn drain_events(&mut self, _skip_pos_query: bool) -> Vec<UiEvent> {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let mut drained = PENDING_EVENTS.with(|q| std::mem::take(&mut *q.borrow_mut()));
        for ev in &drained {
            if let UiEvent::Configure { win, x, y, w, h } = ev {
                if let Some(mw) = self.windows.get_mut(win) {
                    mw.x = *x;
                    mw.y = *y;
                    mw.w = *w;
                    mw.h = *h;
                }
            }
        }
        // Coalesce consecutive Motion events for the same window to keep 60fps silky
        if drained.len() > 4 {
            let mut compact = Vec::with_capacity(drained.len());
            for ev in drained.drain(..) {
                if let UiEvent::Motion { win, .. } = ev {
                    if matches!(compact.last(), Some(UiEvent::Motion { win: prev, .. }) if *prev == win)
                    {
                        compact.pop();
                    }
                }
                compact.push(ev);
            }
            drained = compact;
        }
        drained
    }
}

pub fn post_wake_to_window(win: WindowId) {
    unsafe {
        let _ = PostMessageW(HWND(win as *mut _), WM_GLASS_WAKE, WPARAM(0), LPARAM(0));
    }
}

struct EnumState {
    monitors: Vec<MonitorRect>,
    primary: Option<MonitorRect>,
}

unsafe extern "system" fn enum_mon_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _lprc: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let state = &mut *(lparam.0 as *mut EnumState);
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(hmon, &mut info).as_bool() {
        let r = info.rcWork;
        let rect = MonitorRect {
            x: r.left,
            y: r.top,
            w: (r.right - r.left).max(400),
            h: (r.bottom - r.top).max(300),
        };
        if (info.dwFlags & MONITORINFOF_PRIMARY) != 0 {
            state.primary = Some(rect);
        }
        state.monitors.push(rect);
    }
    BOOL(1)
}

fn query_windows_monitors() -> (Vec<MonitorRect>, MonitorRect) {
    let mut state = EnumState {
        monitors: Vec::new(),
        primary: None,
    };
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(enum_mon_proc),
            LPARAM(&mut state as *mut EnumState as isize),
        );
    }
    if state.monitors.is_empty() {
        let fb = MonitorRect {
            x: 0,
            y: 0,
            w: 1920,
            h: 1080,
        };
        return (vec![fb], fb);
    }
    let prim = state.primary.unwrap_or(state.monitors[0]);
    (state.monitors, prim)
}
