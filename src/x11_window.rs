use crate::render::glass::pixmap_to_x11_bgra_into;
use crate::state::PinMode;
use std::collections::HashMap;
use std::os::fd::AsRawFd;
use tiny_skia::Pixmap;
use x11rb::connection::Connection;
use x11rb::protocol::{present, randr, shape, shm};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ClientMessageData, ClientMessageEvent, ClipOrdering, ColormapAlloc,
    ConfigureWindowAux, ConnectionExt, CreateGCAux, CreateWindowAux, EventMask, Gravity,
    ImageFormat, InputFocus, KeyButMask, NotifyMode, Pixmap as XPixmap, PropMode, Rectangle,
    VisualClass, Visualid, Window, WindowClass,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as WrapperExt;

pub type WindowId = Window;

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

/// Fixed full-size transparent hub canvas (matches largest widget: Checklist 404x538).
/// Because the hub window NEVER resizes on open/close/switch, Mutter XWayland never
/// reallocates or flickers the surface; `XShape` `SK::INPUT` keeps transparent areas click-through.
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

/// Choose inward-opening canvas quadrant based on where the Ball sits on its monitor.
pub fn choose_hub_anchor(ball_x: i32, ball_y: i32, mon: MonitorRect) -> HubAnchor {
    let cx = ball_x + BALL_WIN_W / 2;
    let cy = ball_y + BALL_WIN_H / 2;
    HubAnchor {
        right: cx >= mon.x + mon.w / 2,
        bottom: cy >= mon.y + mon.h / 2,
    }
}

/// Local `(offset_x, offset_y)` of a mode's pixmap `(mode_w, mode_h, gutter)` inside the fixed
/// `HUB_CANVAS_W × HUB_CANVAS_H` window so the visual card edges stay aligned to `anchor`.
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

/// Exact clickable visual rect inside the fixed hub canvas for `XShape` `SK::INPUT`.
pub fn hub_mode_input_rect(anchor: HubAnchor, mode_w: i32, mode_h: i32, gutter: i32) -> (i16, i16, u16, u16) {
    let (ox, oy) = hub_mode_offset(anchor, mode_w, mode_h, gutter);
    let pad = 4; // slight touch forgiveness outside hairline rim
    let rx = (ox + gutter - pad).max(0);
    let ry = (oy + gutter - pad).max(0);
    let rw = (mode_w - gutter * 2 + pad * 2).min(HUB_CANVAS_W - rx).max(1);
    let rh = (mode_h - gutter * 2 + pad * 2).min(HUB_CANVAS_H - ry).max(1);
    (rx as i16, ry as i16, rw as u16, rh as u16)
}

/// Compute hub canvas top-left `(canvas_x, canvas_y)` so the Ball sits at `(ball_x, ball_y)`
/// while keeping the entire `404×538` canvas inside `wa`.
pub fn canvas_pos_for_ball(ball_x: i32, ball_y: i32, anchor: HubAnchor, wa: MonitorRect) -> (i32, i32) {
    let (box_x, box_y) = hub_mode_offset(anchor, BALL_WIN_W, BALL_WIN_H, BALL_GUTTER);
    let raw_x = ball_x - box_x;
    let raw_y = ball_y - box_y;
    clamp_to_workarea(raw_x, raw_y, HUB_CANVAS_W, HUB_CANVAS_H, wa)
}

pub fn should_ignore_leave_mode(mode: NotifyMode) -> bool {
    mode != NotifyMode::NORMAL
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

pub fn intersect_workarea(mon: MonitorRect, global_wa: MonitorRect) -> MonitorRect {
    let x1 = mon.x.max(global_wa.x);
    let y1 = mon.y.max(global_wa.y);
    let x2 = (mon.x + mon.w).min(global_wa.x + global_wa.w);
    let y2 = (mon.y + mon.h).min(global_wa.y + global_wa.h);
    if x2 > x1 + 200 && y2 > y1 + 200 {
        MonitorRect {
            x: x1,
            y: y1,
            w: x2 - x1,
            h: y2 - y1,
        }
    } else {
        mon
    }
}

pub fn clamp_to_workarea(x: i32, y: i32, w: i32, h: i32, wa: MonitorRect) -> (i32, i32) {
    let min_x = wa.x - 10;
    let max_x = (wa.x + wa.w - w + 10).max(min_x);
    let min_y = wa.y - 10;
    let max_y = (wa.y + wa.h - h + 10).max(min_y);
    (x.clamp(min_x, max_x), y.clamp(min_y, max_y))
}

#[allow(clippy::too_many_arguments)]
pub fn compute_transition_pos(
    cur_x: i32,
    cur_y: i32,
    cur_w: i32,
    cur_gutter: i32,
    next_w: i32,
    next_h: i32,
    next_gutter: i32,
    wa: MonitorRect,
) -> (i32, i32) {
    let cur_vis_right = cur_x + cur_w - cur_gutter;
    let cur_vis_top = cur_y + cur_gutter;
    let raw_x = cur_vis_right - (next_w - next_gutter);
    let raw_y = cur_vis_top - next_gutter;
    clamp_to_workarea(raw_x, raw_y, next_w, next_h, wa)
}

#[derive(Debug, Clone)]
pub enum UiEvent {
    Expose { win: Window },
    Configure { win: Window, x: i32, y: i32, w: u16, h: u16 },
    Motion { win: Window, x: f32, y: f32, root_x: i32, root_y: i32 },
    Leave { win: Window },
    ButtonPress { win: Window, button: u8, x: f32, y: f32, root_x: i32, root_y: i32, time: u32 },
    ButtonRelease { win: Window, button: u8, x: f32, y: f32, root_x: i32, root_y: i32, time: u32 },
    KeyEscape { win: Window },
    KeyEnter { win: Window },
    KeyBackspace { win: Window },
    KeyChar { win: Window, ch: char },
    CloseRequested { win: Window },
    PresentComplete { win: Window, serial: u32 },
}

struct Atoms {
    wm_protocols: Atom,
    wm_delete_window: Atom,
    motif_wm_hints: Atom,
    net_wm_name: Atom,
    utf8_string: Atom,
    net_wm_window_type: Atom,
    net_wm_window_type_utility: Atom,
    net_wm_state: Atom,
    net_wm_state_sticky: Atom,
    net_wm_state_skip_taskbar: Atom,
    net_wm_state_skip_pager: Atom,
    net_wm_state_above: Atom,
    net_wm_state_hidden: Atom,
    net_wm_moveresize: Atom,
    net_wm_desktop: Atom,
    net_workarea: Atom,
}

impl Atoms {
    fn intern_all(conn: &RustConnection) -> Result<Self, Box<dyn std::error::Error>> {
        let intern = |name: &str| -> Result<Atom, Box<dyn std::error::Error>> {
            Ok(conn.intern_atom(false, name.as_bytes())?.reply()?.atom)
        };
        Ok(Self {
            wm_protocols: intern("WM_PROTOCOLS")?,
            wm_delete_window: intern("WM_DELETE_WINDOW")?,
            motif_wm_hints: intern("_MOTIF_WM_HINTS")?,
            net_wm_name: intern("_NET_WM_NAME")?,
            utf8_string: intern("UTF8_STRING")?,
            net_wm_window_type: intern("_NET_WM_WINDOW_TYPE")?,
            net_wm_window_type_utility: intern("_NET_WM_WINDOW_TYPE_UTILITY")?,
            net_wm_state: intern("_NET_WM_STATE")?,
            net_wm_state_sticky: intern("_NET_WM_STATE_STICKY")?,
            net_wm_state_skip_taskbar: intern("_NET_WM_STATE_SKIP_TASKBAR")?,
            net_wm_state_skip_pager: intern("_NET_WM_STATE_SKIP_PAGER")?,
            net_wm_state_above: intern("_NET_WM_STATE_ABOVE")?,
            net_wm_state_hidden: intern("_NET_WM_STATE_HIDDEN")?,
            net_wm_moveresize: intern("_NET_WM_MOVERESIZE")?,
            net_wm_desktop: intern("_NET_WM_DESKTOP")?,
            net_workarea: intern("_NET_WORKAREA")?,
        })
    }
}

/// Zero-copy MIT-SHM + double-buffered X11 Present swapchain for atomic, VSync-locked blitting.
struct ShmPresenter {
    seg: u32,
    ptr: *mut u8,
    byte_len: usize,
    w: u16,
    h: u16,
    pixmaps: [XPixmap; 2],
    pix_gc: u32,
    back_idx: usize,
    serial: u32,
    present_eid: u32,
    use_present: bool,
}

impl ShmPresenter {
    fn create(
        conn: &RustConnection,
        win: Window,
        depth: u8,
        w: u16,
        h: u16,
        has_present: bool,
    ) -> Option<Self> {
        let byte_len = (w as usize) * (h as usize) * 4;
        if byte_len == 0 {
            return None;
        }
        let shmid = unsafe { libc::shmget(libc::IPC_PRIVATE, byte_len, libc::IPC_CREAT | 0o600) };
        if shmid < 0 {
            return None;
        }
        let ptr = unsafe { libc::shmat(shmid, std::ptr::null(), 0) };
        if ptr as isize == -1 {
            unsafe {
                libc::shmctl(shmid, libc::IPC_RMID, std::ptr::null_mut());
            }
            return None;
        }
        let seg = conn.generate_id().ok()?;
        if shm::attach(conn, seg, shmid as u32, false).is_err() {
            unsafe {
                libc::shmdt(ptr);
                libc::shmctl(shmid, libc::IPC_RMID, std::ptr::null_mut());
            }
            return None;
        }
        // Flush attach before marking IPC_RMID so XWayland attaches cleanly, then auto-reap on detach
        let _ = conn.flush();
        unsafe {
            libc::shmctl(shmid, libc::IPC_RMID, std::ptr::null_mut());
        }

        let pix0 = conn.generate_id().ok()?;
        let pix1 = conn.generate_id().ok()?;
        let pix_gc = conn.generate_id().ok()?;
        if conn.create_pixmap(depth, pix0, win, w, h).is_err()
            || conn.create_pixmap(depth, pix1, win, w, h).is_err()
            || conn.create_gc(pix_gc, pix0, &CreateGCAux::new()).is_err()
        {
            let _ = shm::detach(conn, seg);
            unsafe {
                libc::shmdt(ptr);
            }
            return None;
        }

        let mut present_eid = 0u32;
        let mut use_present = false;
        if has_present {
            if let Ok(eid) = conn.generate_id() {
                if present::select_input(conn, eid, win, present::EventMask::COMPLETE_NOTIFY).is_ok()
                {
                    present_eid = eid;
                    use_present = true;
                }
            }
        }
        let _ = conn.flush();

        Some(Self {
            seg,
            ptr: ptr as *mut u8,
            byte_len,
            w,
            h,
            pixmaps: [pix0, pix1],
            pix_gc,
            back_idx: 0,
            serial: 0,
            present_eid,
            use_present,
        })
    }

    fn present_frame(&mut self, conn: &RustConnection, win: Window, win_gc: u32, depth: u8, pm: &Pixmap) -> Option<u32> {
        if pm.width() as u16 != self.w || pm.height() as u16 != self.h {
            return None;
        }
        // Convert RGBA directly into the shared-memory buffer (zero heap alloc, zero socket copy!)
        let src = pm.data();
        let dst = unsafe { std::slice::from_raw_parts_mut(self.ptr, self.byte_len) };
        for (s, d) in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = s[3];
        }

        let back = self.pixmaps[self.back_idx];
        let _ = shm::put_image(
            conn,
            back,
            self.pix_gc,
            self.w,
            self.h,
            0,
            0,
            self.w,
            self.h,
            0,
            0,
            depth,
            ImageFormat::Z_PIXMAP.into(),
            false,
            self.seg,
            0,
        );

        let serial = if self.use_present {
            self.serial = self.serial.wrapping_add(1).max(1);
            let _ = present::pixmap(
                conn,
                win,
                back,
                self.serial,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                1,
                0,
                &[],
            );
            Some(self.serial)
        } else {
            let _ = conn.copy_area(back, win, win_gc, 0, 0, 0, 0, self.w, self.h);
            None
        };

        self.back_idx ^= 1;
        let _ = conn.flush();
        serial
    }

    fn destroy(self, conn: &RustConnection, win: Window) {
        if self.use_present && self.present_eid != 0 {
            let _ = present::select_input(conn, self.present_eid, win, present::EventMask::NO_EVENT);
        }
        let _ = conn.free_gc(self.pix_gc);
        let _ = conn.free_pixmap(self.pixmaps[0]);
        let _ = conn.free_pixmap(self.pixmaps[1]);
        let _ = shm::detach(conn, self.seg);
        unsafe {
            libc::shmdt(self.ptr as *const libc::c_void);
        }
    }
}

pub struct ManagedWindow {
    pub id: Window,
    pub gc: u32,
    pub x: i32,
    pub y: i32,
    pub w: u16,
    pub h: u16,
    pub pin_mode: PinMode,
    presenter: Option<ShmPresenter>,
}

pub struct X11Manager {
    conn: RustConnection,
    root: Window,
    depth: u8,
    visual: Visualid,
    colormap: u32,
    atoms: Atoms,
    has_shape: bool,
    has_shm: bool,
    has_present: bool,
    bgra_scratch: Vec<u8>,
    pub monitors: Vec<MonitorRect>,
    pub primary_monitor: MonitorRect,
    pub windows: HashMap<Window, ManagedWindow>,
}

impl X11Manager {
    pub fn connect() -> Result<Self, Box<dyn std::error::Error>> {
        let (conn, screen_num) = RustConnection::connect(None)?;
        let screen = &conn.setup().roots[screen_num];
        let root = screen.root;

        let (depth, visual) =
            find_argb_visual(screen).unwrap_or((screen.root_depth, screen.root_visual));

        let colormap = conn.generate_id()?;
        conn.create_colormap(ColormapAlloc::NONE, colormap, root, visual)?;

        let atoms = Atoms::intern_all(&conn)?;
        let has_shape = shape::query_version(&conn)
            .ok()
            .and_then(|c| c.reply().ok())
            .is_some();
        let has_shm = shm::query_version(&conn)
            .ok()
            .and_then(|c| c.reply().ok())
            .is_some();
        let has_present = present::query_version(&conn, 1, 0)
            .ok()
            .and_then(|c| c.reply().ok())
            .is_some();

        let (mut monitors, mut primary_monitor) = query_monitors(
            &conn,
            root,
            screen.width_in_pixels as i32,
            screen.height_in_pixels as i32,
        );
        if let Some(wa) = query_net_workarea(&conn, root, atoms.net_workarea) {
            monitors = monitors.into_iter().map(|m| intersect_workarea(m, wa)).collect();
            primary_monitor = intersect_workarea(primary_monitor, wa);
        }

        Ok(Self {
            conn,
            root,
            depth,
            visual,
            colormap,
            atoms,
            has_shape,
            has_shm,
            has_present,
            bgra_scratch: Vec::with_capacity((HUB_CANVAS_W * HUB_CANVAS_H * 4) as usize),
            monitors,
            primary_monitor,
            windows: HashMap::new(),
        })
    }

    pub fn raw_fd(&self) -> i32 {
        self.conn.stream().as_raw_fd()
    }

    pub fn has_vsync_present(&self) -> bool {
        self.has_shm && self.has_present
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
    ) -> Result<Window, Box<dyn std::error::Error>> {
        let win = self.conn.generate_id()?;
        let aux = CreateWindowAux::new()
            .background_pixel(0)
            .border_pixel(0)
            .bit_gravity(Gravity::NORTH_WEST)
            .colormap(self.colormap)
            .event_mask(
                EventMask::EXPOSURE
                    | EventMask::STRUCTURE_NOTIFY
                    | EventMask::PROPERTY_CHANGE
                    | EventMask::POINTER_MOTION
                    | EventMask::LEAVE_WINDOW
                    | EventMask::BUTTON_PRESS
                    | EventMask::BUTTON_RELEASE
                    | EventMask::KEY_PRESS,
            );

        self.conn.create_window(
            self.depth,
            win,
            self.root,
            x as i16,
            y as i16,
            w,
            h,
            0,
            WindowClass::INPUT_OUTPUT,
            self.visual,
            &aux,
        )?;

        let gc = self.conn.generate_id()?;
        self.conn.create_gc(gc, win, &CreateGCAux::new())?;

        self.conn.change_property8(
            PropMode::REPLACE,
            win,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            title.as_bytes(),
        )?;
        self.conn.change_property8(
            PropMode::REPLACE,
            win,
            self.atoms.net_wm_name,
            self.atoms.utf8_string,
            title.as_bytes(),
        )?;
        self.conn.change_property8(
            PropMode::REPLACE,
            win,
            AtomEnum::WM_CLASS,
            AtomEnum::STRING,
            b"glass-assist\0GlassAssist\0",
        )?;

        self.conn.change_property32(
            PropMode::REPLACE,
            win,
            self.atoms.motif_wm_hints,
            self.atoms.motif_wm_hints,
            &[2u32, 0, 0, 0, 0],
        )?;

        self.conn.change_property32(
            PropMode::REPLACE,
            win,
            self.atoms.wm_protocols,
            AtomEnum::ATOM,
            &[self.atoms.wm_delete_window],
        )?;

        self.conn.change_property32(
            PropMode::REPLACE,
            win,
            self.atoms.net_wm_window_type,
            AtomEnum::ATOM,
            &[self.atoms.net_wm_window_type_utility],
        )?;

        self.conn.change_property32(
            PropMode::REPLACE,
            win,
            self.atoms.net_wm_desktop,
            AtomEnum::CARDINAL,
            &[0xFFFF_FFFFu32],
        )?;

        let mut states = vec![
            self.atoms.net_wm_state_sticky,
            self.atoms.net_wm_state_skip_taskbar,
            self.atoms.net_wm_state_skip_pager,
        ];
        if pin_mode == PinMode::Top {
            states.push(self.atoms.net_wm_state_above);
        }
        self.conn.change_property32(
            PropMode::REPLACE,
            win,
            self.atoms.net_wm_state,
            AtomEnum::ATOM,
            &states,
        )?;

        let presenter = if self.has_shm {
            ShmPresenter::create(&self.conn, win, self.depth, w, h, self.has_present)
        } else {
            None
        };

        self.conn.map_window(win)?;
        self.conn.configure_window(
            win,
            &ConfigureWindowAux::new()
                .x(x)
                .y(y)
                .width(w as u32)
                .height(h as u32),
        )?;
        self.conn.flush()?;

        self.windows.insert(
            win,
            ManagedWindow {
                id: win,
                gc,
                x,
                y,
                w,
                h,
                pin_mode,
                presenter,
            },
        );
        Ok(win)
    }

    /// Restrict clickable input region inside a transparent window via `XShape` `SK::INPUT`
    /// so every pixel outside the active orb/card passes clicks straight through to apps below.
    pub fn set_input_rect(&self, win: Window, x: i16, y: i16, w: u16, h: u16) {
        if !self.has_shape {
            return;
        }
        let rect = Rectangle {
            x,
            y,
            width: w.max(1),
            height: h.max(1),
        };
        let _ = shape::rectangles(
            &self.conn,
            shape::SO::SET,
            shape::SK::INPUT,
            ClipOrdering::UNSORTED,
            win,
            0,
            0,
            &[rect],
        );
        let _ = self.conn.flush();
    }

    pub fn destroy_window(&mut self, win: Window) {
        if let Some(mw) = self.windows.remove(&win) {
            if let Some(p) = mw.presenter {
                p.destroy(&self.conn, mw.id);
            }
            let _ = self.conn.free_gc(mw.gc);
            let _ = self.conn.destroy_window(mw.id);
            let _ = self.conn.flush();
        }
    }

    pub fn set_focus_for_typing(&self, win: Window, enable: bool) {
        if enable {
            let _ = self
                .conn
                .set_input_focus(InputFocus::PARENT, win, x11rb::CURRENT_TIME);
            let _ = self.conn.flush();
        }
    }

    pub fn set_pin_mode(&mut self, win: Window, mode: PinMode) {
        if let Some(mw) = self.windows.get_mut(&win) {
            mw.pin_mode = mode;
        }
        let action: u32 = if mode == PinMode::Top { 1 } else { 0 };
        let ev = ClientMessageEvent {
            response_type: x11rb::protocol::xproto::CLIENT_MESSAGE_EVENT,
            format: 32,
            sequence: 0,
            window: win,
            type_: self.atoms.net_wm_state,
            data: ClientMessageData::from([action, self.atoms.net_wm_state_above, 0, 1, 0]),
        };
        let _ = self.conn.send_event(
            false,
            self.root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            ev,
        );
        let _ = self.conn.flush();
    }

    pub fn move_window(&mut self, win: Window, x: i32, y: i32) {
        if let Some(mw) = self.windows.get_mut(&win) {
            mw.x = x;
            mw.y = y;
        }
        let _ = self
            .conn
            .configure_window(win, &ConfigureWindowAux::new().x(x).y(y));
        let _ = self.conn.flush();
    }

    pub fn start_move_drag(&self, win: Window, root_x: i32, root_y: i32) {
        let _ = self.conn.ungrab_pointer(x11rb::CURRENT_TIME);
        let ev = ClientMessageEvent {
            response_type: x11rb::protocol::xproto::CLIENT_MESSAGE_EVENT,
            format: 32,
            sequence: 0,
            window: win,
            type_: self.atoms.net_wm_moveresize,
            data: ClientMessageData::from([
                root_x as u32,
                root_y as u32,
                8, // _NET_WM_MOVERESIZE_MOVE
                1, // Left mouse button
                1, // Normal application
            ]),
        };
        let _ = self.conn.send_event(
            false,
            self.root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            ev,
        );
        let _ = self.conn.flush();
    }

    /// Atomically present a full pixmap using MIT-SHM + X11 Present (VSync-locked, zero-tear).
    /// Returns `Some(serial)` if a `PresentComplete` VSync event will arrive for this frame.
    pub fn blit_pixmap(&mut self, win: Window, pixmap: &Pixmap) -> Option<u32> {
        let Some(mw) = self.windows.get_mut(&win) else {
            return None;
        };
        if let Some(ref mut pres) = mw.presenter {
            if let Some(serial) = pres.present_frame(&self.conn, win, mw.gc, self.depth, pixmap) {
                return Some(serial);
            }
            if pres.w == pixmap.width() as u16 && pres.h == pixmap.height() as u16 {
                return None;
            }
        }
        // Fallback path if SHM/Present wasn't available
        let gc = mw.gc;
        let w = pixmap.width() as u16;
        let h = pixmap.height() as u16;
        pixmap_to_x11_bgra_into(pixmap, &mut self.bgra_scratch);
        let max_bytes = 256 * 1024;
        let row_bytes = w as usize * 4;
        let strip_h = (max_bytes / row_bytes.max(1)).max(1) as u16;
        let mut y = 0u16;
        while y < h {
            let chunk_h = (h - y).min(strip_h);
            let start = y as usize * row_bytes;
            let end = (y as usize + chunk_h as usize) * row_bytes;
            let _ = self.conn.put_image(
                ImageFormat::Z_PIXMAP,
                win,
                gc,
                w,
                chunk_h,
                0,
                y as i16,
                0,
                self.depth,
                &self.bgra_scratch[start..end],
            );
            y += chunk_h;
        }
        let _ = self.conn.flush();
        None
    }

    pub fn query_window_pos(&mut self, win: Window) -> Option<(i32, i32)> {
        let tr = self
            .conn
            .translate_coordinates(win, self.root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        let (x, y) = (tr.dst_x as i32, tr.dst_y as i32);
        if let Some(mw) = self.windows.get_mut(&win) {
            mw.x = x;
            mw.y = y;
        }
        Some((x, y))
    }

    pub fn drain_events(&mut self, skip_pos_query: bool) -> Vec<UiEvent> {
        let mut out = Vec::new();
        while let Ok(Some(ev)) = self.conn.poll_for_event() {
            match ev {
                Event::PresentCompleteNotify(e) => {
                    out.push(UiEvent::PresentComplete {
                        win: e.window,
                        serial: e.serial,
                    });
                }
                Event::Expose(e) if e.count == 0 => {
                    out.push(UiEvent::Expose { win: e.window });
                }
                Event::ConfigureNotify(e) => {
                    let (rx, ry) = if skip_pos_query {
                        self.windows
                            .get(&e.window)
                            .map(|mw| (mw.x, mw.y))
                            .unwrap_or((e.x as i32, e.y as i32))
                    } else {
                        self.query_window_pos(e.window)
                            .unwrap_or((e.x as i32, e.y as i32))
                    };
                    if let Some(mw) = self.windows.get_mut(&e.window) {
                        mw.x = rx;
                        mw.y = ry;
                        mw.w = e.width;
                        mw.h = e.height;
                    }
                    out.push(UiEvent::Configure {
                        win: e.window,
                        x: rx,
                        y: ry,
                        w: e.width,
                        h: e.height,
                    });
                }
                Event::MotionNotify(e) => {
                    out.push(UiEvent::Motion {
                        win: e.event,
                        x: e.event_x as f32,
                        y: e.event_y as f32,
                        root_x: e.root_x as i32,
                        root_y: e.root_y as i32,
                    });
                }
                Event::LeaveNotify(e) => {
                    if !should_ignore_leave_mode(e.mode) {
                        out.push(UiEvent::Leave { win: e.event });
                    }
                }
                Event::ButtonPress(e) => {
                    out.push(UiEvent::ButtonPress {
                        win: e.event,
                        button: e.detail,
                        x: e.event_x as f32,
                        y: e.event_y as f32,
                        root_x: e.root_x as i32,
                        root_y: e.root_y as i32,
                        time: e.time,
                    });
                }
                Event::ButtonRelease(e) => {
                    out.push(UiEvent::ButtonRelease {
                        win: e.event,
                        button: e.detail,
                        x: e.event_x as f32,
                        y: e.event_y as f32,
                        root_x: e.root_x as i32,
                        root_y: e.root_y as i32,
                        time: e.time,
                    });
                }
                Event::KeyPress(e) => {
                    match e.detail {
                        9 => out.push(UiEvent::KeyEscape { win: e.event }),
                        22 => out.push(UiEvent::KeyBackspace { win: e.event }),
                        36 | 104 => out.push(UiEvent::KeyEnter { win: e.event }),
                        code => {
                            let shift = e.state.contains(KeyButMask::SHIFT);
                            if let Some(ch) = evdev_keycode_to_char(code, shift) {
                                out.push(UiEvent::KeyChar { win: e.event, ch });
                            }
                        }
                    }
                }
                Event::PropertyNotify(e) => {
                    if e.atom == self.atoms.net_wm_state {
                        if let Ok(cookie) = self.conn.get_property(
                            false,
                            e.window,
                            self.atoms.net_wm_state,
                            AtomEnum::ATOM,
                            0,
                            32,
                        ) {
                            if let Ok(reply) = cookie.reply() {
                                if let Some(mut vals) = reply.value32() {
                                    if vals.any(|a| a == self.atoms.net_wm_state_hidden) {
                                        let _ = self.conn.map_window(e.window);
                                        let _ = self.conn.flush();
                                    }
                                }
                            }
                        }
                    }
                }
                Event::ClientMessage(e) => {
                    if e.type_ == self.atoms.wm_protocols
                        && e.data.as_data32()[0] == self.atoms.wm_delete_window
                    {
                        out.push(UiEvent::CloseRequested { win: e.window });
                    }
                }
                _ => {}
            }
        }
        out
    }
}

fn evdev_keycode_to_char(code: u8, shift: bool) -> Option<char> {
    let pair = match code {
        10 => ('1', '!'),
        11 => ('2', '@'),
        12 => ('3', '#'),
        13 => ('4', '$'),
        14 => ('5', '%'),
        15 => ('6', '^'),
        16 => ('7', '&'),
        17 => ('8', '*'),
        18 => ('9', '('),
        19 => ('0', ')'),
        20 => ('-', '_'),
        21 => ('=', '+'),
        24 => ('q', 'Q'),
        25 => ('w', 'W'),
        26 => ('e', 'E'),
        27 => ('r', 'R'),
        28 => ('t', 'T'),
        29 => ('y', 'Y'),
        30 => ('u', 'U'),
        31 => ('i', 'I'),
        32 => ('o', 'O'),
        33 => ('p', 'P'),
        38 => ('a', 'A'),
        39 => ('s', 'S'),
        40 => ('d', 'D'),
        41 => ('f', 'F'),
        42 => ('g', 'G'),
        43 => ('h', 'H'),
        44 => ('j', 'J'),
        45 => ('k', 'K'),
        46 => ('l', 'L'),
        47 => (';', ':'),
        48 => ('\'', '"'),
        52 => ('z', 'Z'),
        53 => ('x', 'X'),
        54 => ('c', 'C'),
        55 => ('v', 'V'),
        56 => ('b', 'B'),
        57 => ('n', 'N'),
        58 => ('m', 'M'),
        59 => (',', '<'),
        60 => ('.', '>'),
        61 => ('/', '?'),
        65 => (' ', ' '),
        _ => return None,
    };
    Some(if shift { pair.1 } else { pair.0 })
}

fn query_net_workarea(conn: &RustConnection, root: Window, atom: Atom) -> Option<MonitorRect> {
    let reply = conn
        .get_property(false, root, atom, AtomEnum::CARDINAL, 0, 4)
        .ok()?
        .reply()
        .ok()?;
    let vals: Vec<u32> = reply.value32()?.collect();
    if vals.len() >= 4 && vals[2] > 200 && vals[3] > 200 {
        Some(MonitorRect {
            x: vals[0] as i32,
            y: vals[1] as i32,
            w: vals[2] as i32,
            h: vals[3] as i32,
        })
    } else {
        None
    }
}

fn find_argb_visual(screen: &x11rb::protocol::xproto::Screen) -> Option<(u8, Visualid)> {
    for depth in &screen.allowed_depths {
        if depth.depth == 32 {
            for vis in &depth.visuals {
                if vis.class == VisualClass::TRUE_COLOR {
                    return Some((32, vis.visual_id));
                }
            }
        }
    }
    None
}

fn query_monitors(
    conn: &RustConnection,
    root: Window,
    fallback_w: i32,
    fallback_h: i32,
) -> (Vec<MonitorRect>, MonitorRect) {
    let fallback = MonitorRect {
        x: 0,
        y: 0,
        w: fallback_w.max(800),
        h: fallback_h.max(600),
    };
    let Ok(res_cookie) = randr::get_screen_resources_current(conn, root) else {
        return (vec![fallback], fallback);
    };
    let Ok(res) = res_cookie.reply() else {
        return (vec![fallback], fallback);
    };
    let primary_out = randr::get_output_primary(conn, root)
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|r| r.output)
        .unwrap_or(0);

    let mut monitors = Vec::new();
    let mut primary = None;
    for &output in &res.outputs {
        let Ok(out_info) =
            randr::get_output_info(conn, output, res.config_timestamp).and_then(|c| Ok(c.reply()))
        else {
            continue;
        };
        let Ok(out_info) = out_info else { continue };
        if out_info.crtc == 0 {
            continue;
        }
        let Ok(crtc_cookie) = randr::get_crtc_info(conn, out_info.crtc, res.config_timestamp)
        else {
            continue;
        };
        let Ok(crtc) = crtc_cookie.reply() else { continue };
        if crtc.width == 0 || crtc.height == 0 {
            continue;
        }
        let rect = MonitorRect {
            x: crtc.x as i32,
            y: crtc.y as i32,
            w: crtc.width as i32,
            h: crtc.height as i32,
        };
        if output == primary_out {
            primary = Some(rect);
        }
        monitors.push(rect);
    }

    if monitors.is_empty() {
        return (vec![fallback], fallback);
    }
    let prim = primary.unwrap_or(monitors[0]);
    (monitors, prim)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_roundtrip_ball_menu_widget_zero_drift() {
        let wa = MonitorRect { x: 1920, y: 0, w: 1920, h: 1080 };
        let ball_x = 3720;
        let ball_y = 40;

        let (menu_x, menu_y) = compute_transition_pos(
            ball_x, ball_y, BALL_WIN_W, BALL_GUTTER,
            312, 328, HUB_GUTTER, wa,
        );
        let (back_x, back_y) = compute_transition_pos(
            menu_x, menu_y, 312, HUB_GUTTER,
            BALL_WIN_W, BALL_WIN_H, BALL_GUTTER, wa,
        );
        assert_eq!((back_x, back_y), (ball_x, ball_y));
    }

    #[test]
    fn test_fixed_hub_canvas_anchors_ball_and_menu_consistently() {
        let tr = HubAnchor { right: true, bottom: false };
        let (bx, by) = hub_mode_offset(tr, BALL_WIN_W, BALL_WIN_H, BALL_GUTTER);
        let (mx, my) = hub_mode_offset(tr, 320, 332, HUB_GUTTER);
        // Visual right edges must align at HUB_CANVAS_W - HUB_GUTTER = 384
        assert_eq!(bx + BALL_WIN_W - BALL_GUTTER, HUB_CANVAS_W - HUB_GUTTER);
        assert_eq!(mx + 320 - HUB_GUTTER, HUB_CANVAS_W - HUB_GUTTER);
        // Visual top edges must align at HUB_GUTTER = 20
        assert_eq!(by + BALL_GUTTER, HUB_GUTTER);
        assert_eq!(my + HUB_GUTTER, HUB_GUTTER);

        let (ix, iy, iw, ih) = hub_mode_input_rect(tr, BALL_WIN_W, BALL_WIN_H, BALL_GUTTER);
        assert_eq!((ix, iy, iw, ih), (316, 16, 72, 72));
    }

    #[test]
    fn test_choose_hub_anchor_all_four_quadrants() {
        let mon = MonitorRect { x: 0, y: 0, w: 1920, h: 1080 };
        assert_eq!(choose_hub_anchor(1800, 40, mon), HubAnchor { right: true, bottom: false });
        assert_eq!(choose_hub_anchor(40, 40, mon), HubAnchor { right: false, bottom: false });
        assert_eq!(choose_hub_anchor(1800, 960, mon), HubAnchor { right: true, bottom: true });
        assert_eq!(choose_hub_anchor(40, 960, mon), HubAnchor { right: false, bottom: true });
    }

    #[test]
    fn test_expand_clamps_cleanly_on_dual_monitor_edges() {
        let left = MonitorRect { x: 0, y: 0, w: 1920, h: 1080 };
        let (mx, my) = compute_transition_pos(
            0, 0, BALL_WIN_W, BALL_GUTTER,
            404, 520, HUB_GUTTER, left,
        );
        assert!(mx >= -10 && mx + 404 <= 1930);
        assert!(my >= -10 && my + 520 <= 1090);
    }

    #[test]
    fn test_monitor_for_point_picks_closest_monitor_at_edge() {
        let mons = [
            MonitorRect { x: 1920, y: 0, w: 1920, h: 1080 },
            MonitorRect { x: 0, y: 0, w: 1920, h: 1080 },
        ];
        let picked = pick_closest_monitor(&mons, 46, 1110);
        assert_eq!(picked, mons[1]);
    }

    #[test]
    fn test_intersect_workarea_respects_panels() {
        let mon = MonitorRect { x: 1920, y: 0, w: 1920, h: 1080 };
        let global_wa = MonitorRect { x: 0, y: 28, w: 3840, h: 1004 };
        let clipped = intersect_workarea(mon, global_wa);
        assert_eq!(clipped, MonitorRect { x: 1920, y: 28, w: 1920, h: 1004 });
    }

    #[test]
    fn test_leave_notify_ignores_grab_and_ungrab_on_click() {
        assert!(should_ignore_leave_mode(NotifyMode::GRAB));
        assert!(should_ignore_leave_mode(NotifyMode::UNGRAB));
        assert!(!should_ignore_leave_mode(NotifyMode::NORMAL));
    }
}
