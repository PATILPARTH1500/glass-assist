use crate::render::glass::pixmap_to_x11_bgra_into;
use crate::state::PinMode;
use std::collections::HashMap;
use std::os::fd::AsRawFd;
use tiny_skia::Pixmap;
use x11rb::connection::Connection;
use x11rb::protocol::randr;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ClientMessageData, ClientMessageEvent, ColormapAlloc, ConfigureWindowAux,
    ConnectionExt, CreateGCAux, CreateWindowAux, EventMask, Gravity, ImageFormat, NotifyMode,
    PropMode, VisualClass, Visualid, Window, WindowClass,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as WrapperExt;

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

/// Anchor a target window's top-right visual edge to the source window's top-right visual edge,
/// then clamp cleanly inside `wa` so round-trip Ball ↔ Menu ↔ Widget has zero drift.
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
    CloseRequested { win: Window },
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

pub struct ManagedWindow {
    pub id: Window,
    pub gc: u32,
    pub x: i32,
    pub y: i32,
    pub w: u16,
    pub h: u16,
    pub pin_mode: PinMode,
}

pub struct X11Manager {
    conn: RustConnection,
    root: Window,
    depth: u8,
    visual: Visualid,
    colormap: u32,
    atoms: Atoms,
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

        let (depth, visual) = find_argb_visual(screen)
            .unwrap_or((screen.root_depth, screen.root_visual));

        let colormap = conn.generate_id()?;
        conn.create_colormap(ColormapAlloc::NONE, colormap, root, visual)?;

        let atoms = Atoms::intern_all(&conn)?;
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
            bgra_scratch: Vec::with_capacity(404 * 538 * 4),
            monitors,
            primary_monitor,
            windows: HashMap::new(),
        })
    }

    pub fn raw_fd(&self) -> i32 {
        self.conn.stream().as_raw_fd()
    }

    pub fn flush(&self) {
        let _ = self.conn.flush();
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

        // Title & WM_CLASS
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

        // Borderless Motif hints: flags=2 (decorations), decorations=0
        self.conn.change_property32(
            PropMode::REPLACE,
            win,
            self.atoms.motif_wm_hints,
            self.atoms.motif_wm_hints,
            &[2u32, 0, 0, 0, 0],
        )?;

        // WM_DELETE_WINDOW protocol
        self.conn.change_property32(
            PropMode::REPLACE,
            win,
            self.atoms.wm_protocols,
            AtomEnum::ATOM,
            &[self.atoms.wm_delete_window],
        )?;

        // Window type = UTILITY
        self.conn.change_property32(
            PropMode::REPLACE,
            win,
            self.atoms.net_wm_window_type,
            AtomEnum::ATOM,
            &[self.atoms.net_wm_window_type_utility],
        )?;

        // Sticky on all workspaces (_NET_WM_DESKTOP = 0xFFFFFFFF)
        self.conn.change_property32(
            PropMode::REPLACE,
            win,
            self.atoms.net_wm_desktop,
            AtomEnum::CARDINAL,
            &[0xFFFF_FFFFu32],
        )?;

        // Initial _NET_WM_STATE (NEVER _NET_WM_STATE_BELOW so zorin-desktop-icons won't eat clicks!)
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

        self.conn.map_window(win)?;
        self.conn.configure_window(
            win,
            &ConfigureWindowAux::new().x(x).y(y).width(w as u32).height(h as u32),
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
            },
        );
        Ok(win)
    }

    pub fn destroy_window(&mut self, win: Window) {
        if let Some(mw) = self.windows.remove(&win) {
            let _ = self.conn.free_gc(mw.gc);
            let _ = self.conn.destroy_window(mw.id);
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

    /// Atomically move and resize a window in a single X11 ConfigureWindow request
    /// (prevents intermediate 1-frame teleports/flashes under GNOME/Mutter XWayland).
    pub fn configure_geometry(&mut self, win: Window, x: i32, y: i32, w: u16, h: u16) {
        if let Some(mw) = self.windows.get_mut(&win) {
            mw.x = x;
            mw.y = y;
            mw.w = w;
            mw.h = h;
        }
        let _ = self.conn.configure_window(
            win,
            &ConfigureWindowAux::new()
                .x(x)
                .y(y)
                .width(w as u32)
                .height(h as u32),
        );
        let _ = self.conn.flush();
    }

    pub fn move_resize(&mut self, win: Window, x: i32, y: i32, w: u16, h: u16, _shrink_first: bool) {
        self.configure_geometry(win, x, y, w, h);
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
        // Ungrab pointer first so WM can immediately initiate interactive move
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

    pub fn blit_pixmap(&mut self, win: Window, pixmap: &Pixmap) {
        let Some(gc) = self.windows.get(&win).map(|mw| mw.gc) else {
            return;
        };
        let w = pixmap.width() as u16;
        let h = pixmap.height() as u16;
        pixmap_to_x11_bgra_into(pixmap, &mut self.bgra_scratch);
        // Send in horizontal strips so we never exceed X11 maximum request length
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
    }

    pub fn query_window_pos(&mut self, win: Window) -> Option<(i32, i32)> {
        let tr = self.conn.translate_coordinates(win, self.root, 0, 0).ok()?.reply().ok()?;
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
                    // Ignore synthetic Grab/Ungrab LeaveNotify fired by X11/Mutter on mouse click!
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
                    // X11 keycode 9 is Escape on Linux/evdev
                    if e.detail == 9 {
                        out.push(UiEvent::KeyEscape { win: e.event });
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
                                        // Restore if GNOME Show Desktop minimized us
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
        let Ok(out_info) = randr::get_output_info(conn, output, res.config_timestamp)
            .and_then(|c| Ok(c.reply()))
        else {
            continue;
        };
        let Ok(out_info) = out_info else { continue };
        if out_info.crtc == 0 {
            continue;
        }
        let Ok(crtc_cookie) = randr::get_crtc_info(conn, out_info.crtc, res.config_timestamp) else {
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
    fn test_expand_clamps_cleanly_on_dual_monitor_edges() {
        let left = MonitorRect { x: 0, y: 0, w: 1920, h: 1080 };
        let (mx, my) = compute_transition_pos(
            0, 0, BALL_WIN_W, BALL_GUTTER,
            404, 520, HUB_GUTTER, left,
        );
        assert!(mx >= -10 && mx + 404 <= 1930);
        assert!(my >= -10 && my + 520 <= 1090);

        let right = MonitorRect { x: 1920, y: 0, w: 1920, h: 1080 };
        let (rx, ry) = compute_transition_pos(
            3760, 1000, BALL_WIN_W, BALL_GUTTER,
            404, 520, HUB_GUTTER, right,
        );
        assert!(rx >= 1910 && rx + 404 <= 3850);
        assert!(ry >= -10 && ry + 520 <= 1090);
    }

    #[test]
    fn test_monitor_for_point_picks_closest_monitor_at_edge() {
        let mons = [
            MonitorRect { x: 1920, y: 0, w: 1920, h: 1080 },
            MonitorRect { x: 0, y: 0, w: 1920, h: 1080 },
        ];
        // Point slightly past bottom of left monitor (0, 1110) must pick left monitor, not jump to primary!
        let picked = pick_closest_monitor(&mons, 46, 1110);
        assert_eq!(picked, mons[1]);
    }

    #[test]
    fn test_intersect_workarea_respects_panels() {
        let mon = MonitorRect { x: 1920, y: 0, w: 1920, h: 1080 };
        let global_wa = MonitorRect { x: 0, y: 28, w: 3840, h: 1004 }; // 28px top bar + 48px bottom taskbar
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
