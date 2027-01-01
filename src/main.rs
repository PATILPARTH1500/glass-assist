#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use glass_assist::render::anim::{
    advance_frame_deadline, gnome_animations_enabled, AnimRect, TransitionAnim, TransitionKind,
    FRAME_INTERVAL,
};
use glass_assist::render::ball::{render_ball, BallRenderInput};
use glass_assist::render::glass::{render_without_shell, set_glass_style, FontEngine, Hitbox};
use glass_assist::render::menu::{render_menu, MenuRenderInput, MENU_WIN_H, MENU_WIN_W};
use glass_assist::render::widgets::checklist::{
    render_checklist, ChecklistEditField, ChecklistEditState,
};
use glass_assist::render::widgets::controls::{controls_slider_track_x_w, render_controls};
use glass_assist::render::widgets::focus::render_focus;
use glass_assist::render::widgets::iphone::render_iphone;
use glass_assist::render::widgets::spotify::render_spotify;
use glass_assist::render::widgets::system::render_system;
use glass_assist::render::widgets::widget_window_size;
use glass_assist::services::ancs::{run_ancs_loop, AncsCommand, AncsSnapshot};
use glass_assist::services::controls::{
    run_control_action, run_volume_worker, send_desktop_notification, slider_x_to_volume_pct,
    ControlAction, SystemSampler, SystemSnapshot, VolumeCommand,
};
use glass_assist::services::mpris::{run_mpris_loop, MediaCommand, MediaSnapshot};
use glass_assist::services::tray::{run_tray_service, TrayEvent};
use glass_assist::services::updater::{cleanup_old_binary, run_updater_loop};
use glass_assist::state::{
    default_config_path, default_legacy_path, today_key, AppState, FocusTimerState, GlassStyle,
    PinMode, WidgetKind, WindowPos,
};
use glass_assist::wallpaper::WallpaperCache;
use glass_assist::x11_window::{
    canvas_pos_for_ball, choose_hub_anchor, clamp_to_workarea, hub_mode_input_rect,
    hub_mode_offset, HubAnchor, UiEvent, WindowId as Window, X11Manager, BALL_GUTTER, BALL_WIN_H,
    BALL_WIN_W, HUB_CANVAS_H, HUB_CANVAS_W, HUB_GUTTER,
};
use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::fs::OpenOptions;
#[cfg(target_os = "linux")]
use std::os::fd::AsRawFd;
#[cfg(target_os = "linux")]
use std::path::PathBuf;
use std::sync::{mpsc as std_mpsc, Arc};
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;
use tokio::sync::mpsc as tokio_mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HubMode {
    Ball,
    Menu,
    Widget(WidgetKind),
}

enum BgEvent {
    Media(MediaSnapshot),
    Ancs(AncsSnapshot),
    Tray(TrayEvent),
    Volume(u8, bool, u8),
    UpdateRestart(String),
}

enum BgCommand {
    Media(MediaCommand),
    Ancs(AncsCommand),
    Control(ControlAction),
    Volume(VolumeCommand),
    CheckUpdates,
    Notify(String, String),
}

struct WindowUiState {
    hitboxes: Vec<Hitbox>,
    hover_id: Option<String>,
    pressed_id: Option<String>,
    pointer: Option<(f32, f32)>,
    scroll_idx: usize,
}

impl WindowUiState {
    fn new() -> Self {
        Self {
            hitboxes: Vec::new(),
            hover_id: None,
            pressed_id: None,
            pointer: None,
            scroll_idx: 0,
        }
    }

    fn hit_test(&self, x: f32, y: f32) -> Option<String> {
        for hb in self.hitboxes.iter().rev() {
            if hb.contains(x, y) {
                return Some(hb.id.clone());
            }
        }
        None
    }
}

#[cfg(target_os = "linux")]
struct WakePipe {
    read_fd: i32,
    write_fd: i32,
}

#[cfg(target_os = "linux")]
impl WakePipe {
    fn new(_hub_win: Window) -> Self {
        let mut fds = [0i32; 2];
        unsafe {
            assert_eq!(libc::pipe(fds.as_mut_ptr()), 0);
            for fd in fds {
                let flags = libc::fcntl(fd, libc::F_GETFL);
                libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
            }
        }
        Self {
            read_fd: fds[0],
            write_fd: fds[1],
        }
    }

    fn wake(&self) {
        let b = [1u8];
        unsafe {
            libc::write(self.write_fd, b.as_ptr() as *const _, 1);
        }
    }

    fn drain(&self) {
        let mut buf = [0u8; 64];
        loop {
            let n = unsafe { libc::read(self.read_fd, buf.as_mut_ptr() as *mut _, buf.len()) };
            if n <= 0 {
                break;
            }
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for WakePipe {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.read_fd);
            libc::close(self.write_fd);
        }
    }
}

#[cfg(target_os = "windows")]
struct WakePipe {
    hub_win: Window,
}

#[cfg(target_os = "windows")]
impl WakePipe {
    fn new(hub_win: Window) -> Self {
        Self { hub_win }
    }

    fn wake(&self) {
        glass_assist::win_window::post_wake_to_window(self.hub_win);
    }
}

#[cfg(target_os = "linux")]
struct SingleInstanceGuard(#[allow(dead_code)] std::fs::File);

#[cfg(target_os = "linux")]
fn acquire_single_instance_lock() -> Option<SingleInstanceGuard> {
    let uid = unsafe { libc::getuid() };
    let path = format!("/tmp/glass-assist-{uid}.lock");
    let file = OpenOptions::new().create(true).write(true).open(path).ok()?;
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc == 0 {
        Some(SingleInstanceGuard(file))
    } else {
        None
    }
}

#[cfg(target_os = "windows")]
struct SingleInstanceGuard(windows::Win32::Foundation::HANDLE);

#[cfg(target_os = "windows")]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[cfg(target_os = "windows")]
fn acquire_single_instance_lock() -> Option<SingleInstanceGuard> {
    use windows::core::w;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    unsafe {
        let handle = CreateMutexW(None, false, w!("Local\\GlassAssistSingleInstance")).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = windows::Win32::Foundation::CloseHandle(handle);
            None
        } else {
            Some(SingleInstanceGuard(handle))
        }
    }
}

fn hub_dims(mode: HubMode) -> (i32, i32, i32) {
    match mode {
        HubMode::Ball => (BALL_WIN_W, BALL_WIN_H, BALL_GUTTER),
        HubMode::Menu => (MENU_WIN_W, MENU_WIN_H, HUB_GUTTER),
        HubMode::Widget(k) => {
            let (w, h) = widget_window_size(k);
            (w, h, HUB_GUTTER)
        }
    }
}

fn hub_radius(mode: HubMode) -> f32 {
    match mode {
        HubMode::Ball => 32.0,
        HubMode::Menu => 28.0,
        HubMode::Widget(_) => 26.0,
    }
}

/// Place a mode pixmap cleanly inside the fixed `HUB_CANVAS_W × HUB_CANVAS_H` canvas.
fn compose_onto_hub_canvas(src: &Pixmap, off_x: i32, off_y: i32) -> Pixmap {
    let mut canvas = Pixmap::new(HUB_CANVAS_W as u32, HUB_CANVAS_H as u32).unwrap();
    let sw = src.width() as i32;
    let sh = src.height() as i32;
    let sdata = src.data();
    let ddata = canvas.data_mut();
    let y0 = off_y.max(0);
    let y1 = (off_y + sh).min(HUB_CANVAS_H);
    let x0 = off_x.max(0);
    let x1 = (off_x + sw).min(HUB_CANVAS_W);
    if x0 < x1 && y0 < y1 {
        let copy_bytes = ((x1 - x0) * 4) as usize;
        for dy in y0..y1 {
            let sy = dy - off_y;
            let s_idx = ((sy * sw + (x0 - off_x)) * 4) as usize;
            let d_idx = ((dy * HUB_CANVAS_W + x0) * 4) as usize;
            ddata[d_idx..d_idx + copy_bytes].copy_from_slice(&sdata[s_idx..s_idx + copy_bytes]);
        }
    }
    canvas
}

fn shift_hitboxes(mut hits: Vec<Hitbox>, dx: f32, dy: f32) -> Vec<Hitbox> {
    for h in &mut hits {
        h.x += dx;
        h.y += dy;
    }
    hits
}

fn toggle_autostart_file() {
    #[cfg(target_os = "linux")]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        let path = PathBuf::from(&home).join(".config/autostart/glass-assist.desktop");
        if path.exists() {
            let _ = std::fs::remove_file(&path);
        } else {
            if let Some(p) = path.parent() {
                let _ = std::fs::create_dir_all(p);
            }
            let content = format!(
                "[Desktop Entry]\nType=Application\nName=Glass Assist\nComment=Frosted White Assistive Ball\nExec={home}/.local/bin/glass-assist\nIcon={home}/.local/share/daily-glass-widget/icon.svg\nTerminal=false\nCategories=Utility;\nStartupNotify=false\nX-GNOME-Autostart-enabled=true\nX-GNOME-Autostart-Delay=2\n"
            );
            let _ = std::fs::write(&path, content);
        }
    }
    #[cfg(target_os = "windows")]
    {
        use windows::core::w;
        use windows::Win32::System::Registry::{
            RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
            HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
        };
        let subkey = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
        let val_name = w!("GlassAssist");
        unsafe {
            let mut hkey = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, subkey, 0, KEY_READ | KEY_WRITE, &mut hkey).is_ok() {
                let exists = RegQueryValueExW(hkey, val_name, None, None, None, None).is_ok();
                if exists {
                    let _ = RegDeleteValueW(hkey, val_name);
                } else if let Ok(exe) = std::env::current_exe() {
                    let cmd = format!("\"{}\"", exe.display());
                    let wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
                    let bytes = std::slice::from_raw_parts(
                        wide.as_ptr() as *const u8,
                        wide.len() * std::mem::size_of::<u16>(),
                    );
                    let _ = RegSetValueExW(hkey, val_name, 0, REG_SZ, Some(bytes));
                }
                let _ = RegCloseKey(hkey);
            }
        }
    }
}

fn main() {
    cleanup_old_binary();
    let after_update = std::env::args().any(|a| a == "--after-update");
    let _lock = {
        let mut acquired = None;
        let attempts = if after_update { 60 } else { 1 };
        for _ in 0..attempts {
            if let Some(f) = acquire_single_instance_lock() {
                acquired = Some(f);
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        match acquired {
            Some(f) => f,
            None => {
                eprintln!("[glass-assist] Already running.");
                return;
            }
        }
    };

    let config_path = default_config_path();
    let legacy_path = default_legacy_path();
    let mut state = AppState::load_or_migrate(&config_path, &legacy_path);
    set_glass_style(state.glass_style);
    let animations_enabled = gnome_animations_enabled();

    let mut x11 = match X11Manager::connect() {
        Ok(m) => m,
        Err(e) => {
            eprintln!("[glass-assist] X11 connection failed: {e}");
            return;
        }
    };

    let fonts = FontEngine::new();
    let mut wp = WallpaperCache::load_from_gnome(
        x11.primary_monitor.w as u32,
        x11.primary_monitor.h as u32,
    );

    let mut hub_mode = HubMode::Ball;
    let init_ball = state.ball_pos.unwrap_or_else(|| {
        let pm = x11.primary_monitor;
        WindowPos {
            x: pm.x + pm.w - BALL_WIN_W - 22,
            y: pm.y + 36,
        }
    });
    let init_mon = x11.monitor_for_point(init_ball.x, init_ball.y);
    let (ibx, iby) = clamp_to_workarea(init_ball.x, init_ball.y, BALL_WIN_W, BALL_WIN_H, init_mon);
    let mut hub_anchor = choose_hub_anchor(ibx, iby, init_mon);
    let (canvas_x, canvas_y) = canvas_pos_for_ball(ibx, iby, hub_anchor, init_mon);
    let (ball_ox, ball_oy) = hub_mode_offset(hub_anchor, BALL_WIN_W, BALL_WIN_H, BALL_GUTTER);
    state.ball_pos = Some(WindowPos {
        x: canvas_x + ball_ox,
        y: canvas_y + ball_oy,
    });
    let _ = state.save_atomic(&config_path);

    // Fixed 404×538 transparent hub canvas: NEVER resizes or moves on open/close/switch!
    let hub_win = match x11.create_window(
        "Glass Assist",
        canvas_x,
        canvas_y,
        HUB_CANVAS_W as u16,
        HUB_CANVAS_H as u16,
        state.pin_mode,
    ) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("[glass-assist] Failed to create hub window: {e}");
            return;
        }
    };
    let (ix, iy, iw, ih) = hub_mode_input_rect(hub_anchor, BALL_WIN_W, BALL_WIN_H, BALL_GUTTER);
    x11.set_input_rect(hub_win, ix, iy, iw, ih);

    let wake = Arc::new(WakePipe::new(hub_win));
    let (bg_ev_tx, bg_ev_rx) = std_mpsc::channel::<BgEvent>();
    let (bg_cmd_tx, mut bg_cmd_rx) = tokio_mpsc::unbounded_channel::<BgCommand>();

    let wake_bg = Arc::clone(&wake);
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio current_thread runtime");
        rt.block_on(async move {
            let (mpris_cmd_tx, mpris_cmd_rx) = tokio_mpsc::unbounded_channel::<MediaCommand>();
            let (ancs_cmd_tx, ancs_cmd_rx) = tokio_mpsc::unbounded_channel::<AncsCommand>();
            let (tray_tx, mut tray_rx) = tokio_mpsc::unbounded_channel::<TrayEvent>();

            let ev_m = bg_ev_tx.clone();
            let w_m = Arc::clone(&wake_bg);
            tokio::spawn(async move {
                run_mpris_loop(mpris_cmd_rx, move |snap| {
                    let _ = ev_m.send(BgEvent::Media(snap));
                    w_m.wake();
                })
                .await;
            });

            let ev_a = bg_ev_tx.clone();
            let w_a = Arc::clone(&wake_bg);
            tokio::spawn(async move {
                run_ancs_loop(ancs_cmd_rx, move |snap| {
                    let _ = ev_a.send(BgEvent::Ancs(snap));
                    w_a.wake();
                })
                .await;
            });

            tokio::spawn(async move {
                run_tray_service(tray_tx).await;
            });

            let ev_t = bg_ev_tx.clone();
            let w_t = Arc::clone(&wake_bg);
            tokio::spawn(async move {
                while let Some(te) = tray_rx.recv().await {
                    let _ = ev_t.send(BgEvent::Tray(te));
                    w_t.wake();
                }
            });

            let (vol_cmd_tx, vol_cmd_rx) = tokio_mpsc::unbounded_channel::<VolumeCommand>();
            let ev_v = bg_ev_tx.clone();
            let w_v = Arc::clone(&wake_bg);
            tokio::spawn(async move {
                run_volume_worker(vol_cmd_rx, move |vol, muted, max_vol| {
                    let _ = ev_v.send(BgEvent::Volume(vol, muted, max_vol));
                    w_v.wake();
                })
                .await;
            });

            let (upd_tx, upd_rx) = tokio_mpsc::unbounded_channel::<()>();
            let ev_u = bg_ev_tx.clone();
            let w_u = Arc::clone(&wake_bg);
            tokio::spawn(async move {
                run_updater_loop(upd_rx, move |sha| {
                    let _ = ev_u.send(BgEvent::UpdateRestart(sha));
                    w_u.wake();
                })
                .await;
            });

            while let Some(cmd) = bg_cmd_rx.recv().await {
                match cmd {
                    BgCommand::Media(mc) => {
                        let _ = mpris_cmd_tx.send(mc);
                    }
                    BgCommand::Ancs(ac) => {
                        let _ = ancs_cmd_tx.send(ac);
                    }
                    BgCommand::Control(ca) => {
                        tokio::spawn(async move {
                            let _ = run_control_action(ca).await;
                        });
                    }
                    BgCommand::Volume(vc) => {
                        let _ = vol_cmd_tx.send(vc);
                    }
                    BgCommand::CheckUpdates => {
                        let _ = upd_tx.send(());
                    }
                    BgCommand::Notify(title, body) => {
                        tokio::spawn(async move {
                            send_desktop_notification(&title, &body).await;
                        });
                    }
                }
            }
        });
    });

    let mut media = MediaSnapshot::default();
    let mut ancs = AncsSnapshot::default();
    let mut sys_sampler = SystemSampler::new();
    let mut sys_snap: SystemSnapshot = sys_sampler.sample_proc(50, false, 100);
    let mut focus_timer = FocusTimerState::default();

    let mut ui_states: HashMap<Window, WindowUiState> = HashMap::new();
    ui_states.insert(hub_win, WindowUiState::new());
    let mut popouts: HashMap<Window, WidgetKind> = HashMap::new();

    let mut ball_press_root: Option<(i32, i32)> = None;
    let mut ball_drag_started = false;
    let mut ignore_next_reanchor = false;
    let mut vol_dragging_win: Option<Window> = None;
    let mut checklist_edit = ChecklistEditState::default();

    let mut active_anim: Option<TransitionAnim> = None;
    let mut pending_anim_hits: Option<Vec<Hitbox>> = None;

    let mut reset_confirm_until: Option<Instant> = None;
    let mut last_sys_sample = Instant::now();
    let mut last_vol_poll = Instant::now();
    let mut last_day_key = today_key();
    let mut last_wp_check = Instant::now();
    let mut dirty_windows: Vec<Window> = vec![hub_win];
    let mut should_quit = false;

    let mut start_transition = |next_mode: HubMode,
                                x11: &mut X11Manager,
                                state: &mut AppState,
                                ui_states: &mut HashMap<Window, WindowUiState>,
                                hub_mode: &mut HubMode,
                                hub_anchor: HubAnchor,
                                active_anim: &mut Option<TransitionAnim>,
                                pending_anim_hits: &mut Option<Vec<Hitbox>>,
                                dirty: &mut Vec<Window>,
                                media: &MediaSnapshot,
                                ancs: &AncsSnapshot,
                                sys_snap: &SystemSnapshot,
                                focus_timer: &FocusTimerState,
                                reset_confirming: bool,
                                wp: &WallpaperCache| {
        if *hub_mode == next_mode {
            return;
        }
        let prev_mode = *hub_mode;
        let (cur_w, cur_h, cur_gutter) = hub_dims(prev_mode);
        let (next_w, next_h, next_gutter) = hub_dims(next_mode);

        let (from_ox, from_oy) = hub_mode_offset(hub_anchor, cur_w, cur_h, cur_gutter);
        let (to_ox, to_oy) = hub_mode_offset(hub_anchor, next_w, next_h, next_gutter);

        let interrupt_rect = active_anim.take().map(|prev| prev.current_rect(Instant::now()));

        *hub_mode = next_mode;
        let prev_scroll = ui_states.get(&hub_win).map(|u| u.scroll_idx).unwrap_or(0);
        if let Some(u) = ui_states.get_mut(&hub_win) {
            u.hover_id = None;
            u.pressed_id = None;
            u.pointer = None;
            u.scroll_idx = 0;
        }

        // Update XShape clickable input region immediately (ZERO window resize or move!)
        let (ix, iy, iw, ih) = hub_mode_input_rect(hub_anchor, next_w, next_h, next_gutter);
        x11.set_input_rect(hub_win, ix, iy, iw, ih);

        let (win_x, win_y) = x11
            .windows
            .get(&hub_win)
            .map(|mw| (mw.x, mw.y))
            .unwrap_or((0, 0));
        let mon = x11.monitor_for_point(win_x + HUB_CANVAS_W / 2, win_y + HUB_CANVAS_H / 2);
        let canvas_rel_x = (win_x - mon.x) as f32;
        let canvas_rel_y = (win_y - mon.y) as f32;

        // Pre-render the exact resting 404×538 target snapshot + shifted hitboxes once
        let no_edit = ChecklistEditState::default();
        let (to_raw_pm, to_raw_hits) = render_hub_mode(
            next_mode,
            &fonts,
            wp,
            state,
            &no_edit,
            media,
            ancs,
            sys_snap,
            focus_timer,
            reset_confirming,
            0,
            None,
            None,
            None,
            false,
            canvas_rel_x + to_ox as f32,
            canvas_rel_y + to_oy as f32,
        );
        let to_pm = compose_onto_hub_canvas(&to_raw_pm, to_ox, to_oy);
        let to_hits = shift_hitboxes(to_raw_hits, to_ox as f32, to_oy as f32);

        let kind = match (prev_mode, next_mode) {
            (HubMode::Ball, _) => TransitionKind::ExpandFromBall,
            (_, HubMode::Ball) => TransitionKind::CollapseToBall,
            (HubMode::Menu, HubMode::Widget(_)) => TransitionKind::SlideForward,
            _ => TransitionKind::SlideBack,
        };

        if animations_enabled {
            let from_rect = interrupt_rect.unwrap_or(AnimRect {
                x: (from_ox + cur_gutter) as f32,
                y: (from_oy + cur_gutter) as f32,
                w: (cur_w - cur_gutter * 2) as f32,
                h: (cur_h - cur_gutter * 2) as f32,
                r: hub_radius(prev_mode),
            });
            let to_rect = AnimRect {
                x: (to_ox + next_gutter) as f32,
                y: (to_oy + next_gutter) as f32,
                w: (next_w - next_gutter * 2) as f32,
                h: (next_h - next_gutter * 2) as f32,
                r: hub_radius(next_mode),
            };

            let (from_content, _) = render_without_shell(|| {
                render_hub_mode(
                    prev_mode,
                    &fonts,
                    wp,
                    state,
                    &no_edit,
                    media,
                    ancs,
                    sys_snap,
                    focus_timer,
                    reset_confirming,
                    prev_scroll,
                    None,
                    None,
                    None,
                    false,
                    0.0,
                    0.0,
                )
            });
            let (to_content, _) = render_without_shell(|| {
                render_hub_mode(
                    next_mode,
                    &fonts,
                    wp,
                    state,
                    &no_edit,
                    media,
                    ancs,
                    sys_snap,
                    focus_timer,
                    reset_confirming,
                    0,
                    None,
                    None,
                    None,
                    false,
                    0.0,
                    0.0,
                )
            });

            let duration_ms = match kind {
                TransitionKind::ExpandFromBall => 260,
                TransitionKind::CollapseToBall => 235,
                TransitionKind::SlideForward | TransitionKind::SlideBack => 240,
            };

            let mut anim = TransitionAnim::new(
                kind,
                from_content,
                to_content,
                to_pm,
                from_rect,
                to_rect,
                (from_ox as f32, from_oy as f32),
                (to_ox as f32, to_oy as f32),
                HUB_CANVAS_W as u32,
                HUB_CANVAS_H as u32,
                Duration::from_millis(duration_ms),
                wp,
                canvas_rel_x,
                canvas_rel_y,
            );

            // Present frame 0 atomically via MIT-SHM + X11 Present (VSync-locked!)
            let start_now = Instant::now();
            anim.started_at = start_now;
            anim.last_present_at = start_now;
            anim.render_into_buffer(start_now);
            let serial = x11.blit_pixmap(hub_win, anim.current_frame());
            anim.awaiting_vsync_serial = serial;
            anim.next_frame_at = start_now + FRAME_INTERVAL;

            // Keep target hitboxes active immediately so fast clicks work without lag
            if let Some(u) = ui_states.get_mut(&hub_win) {
                u.hitboxes = to_hits.clone();
            }
            *pending_anim_hits = Some(to_hits);
            *active_anim = Some(anim);
            return;
        }

        // Reduced-motion / instant path (still zero-resize + atomic SHM Present!)
        if let Some(u) = ui_states.get_mut(&hub_win) {
            u.hitboxes = to_hits;
        }
        x11.blit_pixmap(hub_win, &to_pm);
        dirty.retain(|&w| w != hub_win);
    };

    while !should_quit {
        // 1. Advance active VSync-locked transition (1 frame per Mutter VSync, 0 resizes!)
        if let Some(mut anim) = active_anim.take() {
            let now = Instant::now();
            let vsync_ready = match anim.awaiting_vsync_serial {
                None => now >= anim.next_frame_at,
                // Safety watchdog if XWayland skips a PresentCompleteNotify while occluded
                Some(_) => now.duration_since(anim.last_present_at) >= Duration::from_millis(28),
            };

            if vsync_ready {
                let finished = anim.render_into_buffer(now);
                if finished {
                    let final_pm = anim.into_target_pm();
                    if let Some(hits) = pending_anim_hits.take() {
                        if let Some(u) = ui_states.get_mut(&hub_win) {
                            u.hitboxes = hits;
                        }
                    }
                    x11.blit_pixmap(hub_win, &final_pm);
                } else {
                    let serial = x11.blit_pixmap(hub_win, anim.current_frame());
                    let after = Instant::now();
                    anim.awaiting_vsync_serial = serial;
                    anim.last_present_at = after;
                    anim.next_frame_at = advance_frame_deadline(anim.next_frame_at, after);
                    active_anim = Some(anim);
                }
            } else {
                active_anim = Some(anim);
            }
            dirty_windows.retain(|&w| w != hub_win);
        }

        // 2. Render dirty static windows
        for win in dirty_windows.drain(..) {
            let Some(mw) = x11.windows.get(&win) else {
                continue;
            };
            let (wx, wy, ww, wh) = (mw.x, mw.y, mw.w as i32, mw.h as i32);
            let mon = x11.monitor_for_point(wx + ww / 2, wy + wh / 2);
            let win_rel_x = (wx - mon.x) as f32;
            let win_rel_y = (wy - mon.y) as f32;
            let u = ui_states.entry(win).or_insert_with(WindowUiState::new);
            let hover_ref = u.hover_id.as_deref();
            let press_ref = u.pressed_id.as_deref();

            let (pm, hits) = if win == hub_win {
                let (mw_m, mh_m, mg_m) = hub_dims(hub_mode);
                let (ox, oy) = hub_mode_offset(hub_anchor, mw_m, mh_m, mg_m);
                let local_ptr = u.pointer.map(|(px, py)| (px - ox as f32, py - oy as f32));
                let (raw_pm, raw_hits) = render_hub_mode(
                    hub_mode,
                    &fonts,
                    &wp,
                    &state,
                    &checklist_edit,
                    &media,
                    &ancs,
                    &sys_snap,
                    &focus_timer,
                    reset_confirm_until.is_some(),
                    u.scroll_idx,
                    hover_ref,
                    press_ref,
                    local_ptr,
                    ball_drag_started,
                    win_rel_x + ox as f32,
                    win_rel_y + oy as f32,
                );
                (
                    compose_onto_hub_canvas(&raw_pm, ox, oy),
                    shift_hitboxes(raw_hits, ox as f32, oy as f32),
                )
            } else if let Some(&kind) = popouts.get(&win) {
                render_widget_kind(
                    kind,
                    true,
                    &fonts,
                    &wp,
                    &state,
                    &checklist_edit,
                    &media,
                    &ancs,
                    &sys_snap,
                    &focus_timer,
                    reset_confirm_until.is_some(),
                    u.scroll_idx,
                    hover_ref,
                    press_ref,
                    u.pointer,
                    win_rel_x,
                    win_rel_y,
                )
            } else {
                continue;
            };

            u.hitboxes = hits;
            x11.blit_pixmap(win, &pm);
        }

        // 3. Adaptive poll timeout (wakes instantaneously on X11 PresentComplete VSync!)
        let sys_visible = hub_mode == HubMode::Widget(WidgetKind::System)
            || popouts.values().any(|k| *k == WidgetKind::System);
        let controls_visible = hub_mode == HubMode::Widget(WidgetKind::Controls)
            || popouts.values().any(|k| *k == WidgetKind::Controls);

        let timeout_ms: i32 = if let Some(ref anim) = active_anim {
            if anim.awaiting_vsync_serial.is_some() {
                // Wakes immediately on PresentCompleteNotify; 28ms watchdog prevents hangs
                28
            } else {
                anim.next_frame_at
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .clamp(1, 17) as i32
            }
        } else if focus_timer.running || reset_confirm_until.is_some() {
            250
        } else if controls_visible {
            1500
        } else if sys_visible {
            2000
        } else {
            30_000
        };

        #[cfg(target_os = "linux")]
        {
            let mut fds = [
                libc::pollfd {
                    fd: x11.raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: wake.read_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            unsafe {
                libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout_ms);
            }
            if (fds[1].revents & libc::POLLIN) != 0 {
                wake.drain();
            }
        }
        #[cfg(target_os = "windows")]
        {
            x11.wait_for_events(timeout_ms.max(0) as u32);
        }

        // 4. Process timers & periodic checks
        let now = Instant::now();
        if let Some(until) = reset_confirm_until {
            if now >= until {
                reset_confirm_until = None;
                mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
            }
        }

        if focus_timer.running {
            let prev_rem = focus_timer.remaining_secs;
            if let Some(mins) = focus_timer.sync_at(now) {
                state.credit_study_minutes(mins);
                let _ = state.save_atomic(&config_path);
                let _ = bg_cmd_tx.send(BgCommand::Notify(
                    "Focus Session Complete".into(),
                    format!("Added {mins}m to your daily Study Session goal."),
                ));
                mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
            } else if focus_timer.remaining_secs != prev_rem {
                mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
            }
        }

        if sys_visible && now.duration_since(last_sys_sample) >= Duration::from_secs(2) {
            last_sys_sample = now;
            sys_snap = sys_sampler.sample_proc(
                sys_snap.volume_pct,
                sys_snap.muted,
                sys_snap.max_volume_pct,
            );
            mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
        }

        if controls_visible
            && vol_dragging_win.is_none()
            && now.duration_since(last_vol_poll) >= Duration::from_millis(1500)
        {
            last_vol_poll = now;
            let _ = bg_cmd_tx.send(BgCommand::Volume(VolumeCommand::Refresh));
        }

        if now.duration_since(last_wp_check) >= Duration::from_secs(20) {
            last_wp_check = now;
            let today = today_key();
            if today != last_day_key {
                last_day_key = today;
                mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
            }
            if wp.refresh_if_changed(
                x11.primary_monitor.w as u32,
                x11.primary_monitor.h as u32,
            ) {
                mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
            }
        }

        // 5. Drain background D-Bus events
        while let Ok(ev) = bg_ev_rx.try_recv() {
            match ev {
                BgEvent::Media(snap) => {
                    media = snap;
                    mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
                }
                BgEvent::Ancs(snap) => {
                    ancs = snap;
                    mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
                }
                BgEvent::Volume(vol, muted, max_vol) => {
                    sys_snap.max_volume_pct = max_vol.max(100);
                    if vol_dragging_win.is_none() {
                        sys_snap.volume_pct = vol;
                        sys_snap.muted = muted;
                        mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
                    }
                }
                BgEvent::UpdateRestart(_sha) => {
                    should_quit = true;
                }
                BgEvent::Tray(TrayEvent::CheckUpdates) => {
                    let _ = bg_cmd_tx.send(BgCommand::CheckUpdates);
                }
                BgEvent::Tray(TrayEvent::ToggleMenu) => {
                    checklist_edit.close();
                    x11.set_focus_for_typing(hub_win, false);
                    let next = if hub_mode == HubMode::Ball {
                        HubMode::Menu
                    } else {
                        HubMode::Ball
                    };
                    start_transition(
                        next,
                        &mut x11,
                        &mut state,
                        &mut ui_states,
                        &mut hub_mode,
                        hub_anchor,
                        &mut active_anim,
                        &mut pending_anim_hits,
                        &mut dirty_windows,
                        &media,
                        &ancs,
                        &sys_snap,
                        &focus_timer,
                        reset_confirm_until.is_some(),
                        &wp,
                    );
                }
                BgEvent::Tray(TrayEvent::ToggleGlassStyle) => {
                    state.glass_style = state.glass_style.toggle();
                    set_glass_style(state.glass_style);
                    let _ = state.save_atomic(&config_path);
                    mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
                }
                BgEvent::Tray(TrayEvent::TogglePin) => {
                    state.pin_mode = if state.pin_mode == PinMode::Top {
                        PinMode::Desktop
                    } else {
                        PinMode::Top
                    };
                    let _ = state.save_atomic(&config_path);
                    x11.set_pin_mode(hub_win, state.pin_mode);
                    mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
                }
                BgEvent::Tray(TrayEvent::ToggleLock) => {
                    state.locked = !state.locked;
                    let _ = state.save_atomic(&config_path);
                    mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
                }
                BgEvent::Tray(TrayEvent::ResetPosition) => {
                    let pm = x11.primary_monitor;
                    hub_anchor = HubAnchor::default();
                    let bx = pm.x + pm.w - BALL_WIN_W - 22;
                    let by = pm.y + 36;
                    let (cx, cy) = canvas_pos_for_ball(bx, by, hub_anchor, pm);
                    ignore_next_reanchor = true;
                    x11.move_window(hub_win, cx, cy);
                    let (mw_m, mh_m, mg_m) = hub_dims(hub_mode);
                    let (ix, iy, iw, ih) = hub_mode_input_rect(hub_anchor, mw_m, mh_m, mg_m);
                    x11.set_input_rect(hub_win, ix, iy, iw, ih);
                    let (box_x, box_y) = hub_mode_offset(hub_anchor, BALL_WIN_W, BALL_WIN_H, BALL_GUTTER);
                    state.ball_pos = Some(WindowPos {
                        x: cx + box_x,
                        y: cy + box_y,
                    });
                    let _ = state.save_atomic(&config_path);
                    mark_dirty(&mut dirty_windows, hub_win);
                }
                BgEvent::Tray(TrayEvent::ToggleAutostart) => {
                    toggle_autostart_file();
                }
                BgEvent::Tray(TrayEvent::Quit) => {
                    should_quit = true;
                }
            }
        }

        // 6. Drain X11 UI + VSync Present events
        for ev in x11.drain_events(active_anim.is_some()) {
            match ev {
                UiEvent::PresentComplete { win, serial } => {
                    if win == hub_win {
                        if let Some(ref mut anim) = active_anim {
                            if anim.awaiting_vsync_serial == Some(serial) {
                                // VSync flipped! Render next frame immediately on top of loop.
                                anim.awaiting_vsync_serial = None;
                                anim.next_frame_at = Instant::now();
                            }
                        }
                    }
                }
                UiEvent::Expose { win } => {
                    if win == hub_win {
                        if let Some(ref anim) = active_anim {
                            x11.blit_pixmap(hub_win, anim.current_frame());
                        } else {
                            mark_dirty(&mut dirty_windows, win);
                        }
                    } else {
                        mark_dirty(&mut dirty_windows, win);
                    }
                }
                UiEvent::Configure { win, x, y, .. } => {
                    if win == hub_win && active_anim.is_none() {
                        let (box_x, box_y) =
                            hub_mode_offset(hub_anchor, BALL_WIN_W, BALL_WIN_H, BALL_GUTTER);
                        let ball_x = x + box_x;
                        let ball_y = y + box_y;
                        let new_pos = WindowPos { x: ball_x, y: ball_y };
                        if state.ball_pos != Some(new_pos) {
                            state.ball_pos = Some(new_pos);
                            let _ = state.save_atomic(&config_path);
                        }
                        if hub_mode == HubMode::Ball && !ignore_next_reanchor {
                            let mon = x11.monitor_for_point(
                                ball_x + BALL_WIN_W / 2,
                                ball_y + BALL_WIN_H / 2,
                            );
                            let desired = choose_hub_anchor(ball_x, ball_y, mon);
                            if desired != hub_anchor {
                                hub_anchor = desired;
                                let (ncx, ncy) = canvas_pos_for_ball(ball_x, ball_y, hub_anchor, mon);
                                ignore_next_reanchor = true;
                                x11.move_window(hub_win, ncx, ncy);
                                let (ix, iy, iw, ih) =
                                    hub_mode_input_rect(hub_anchor, BALL_WIN_W, BALL_WIN_H, BALL_GUTTER);
                                x11.set_input_rect(hub_win, ix, iy, iw, ih);
                            }
                        } else {
                            ignore_next_reanchor = false;
                        }
                        mark_dirty(&mut dirty_windows, win);
                    } else if let Some(&kind) = popouts.get(&win) {
                        let key = kind.key().to_string();
                        if state.popout_positions.get(&key) != Some(&WindowPos { x, y }) {
                            state.popout_positions.insert(key, WindowPos { x, y });
                            let _ = state.save_atomic(&config_path);
                        }
                        mark_dirty(&mut dirty_windows, win);
                    }
                }
                UiEvent::Motion {
                    win,
                    x,
                    y,
                    root_x,
                    root_y,
                } => {
                    if vol_dragging_win == Some(win) {
                        let (local_bar_x, bar_w) = controls_slider_track_x_w();
                        let offset_x = if win == hub_win {
                            let (cw, ch, cg) = hub_dims(HubMode::Widget(WidgetKind::Controls));
                            hub_mode_offset(hub_anchor, cw, ch, cg).0 as f32
                        } else {
                            0.0
                        };
                        let pct = slider_x_to_volume_pct(
                            x,
                            offset_x + local_bar_x,
                            bar_w,
                            sys_snap.max_volume_pct.max(100),
                        );
                        if pct != sys_snap.volume_pct || (pct > 0 && sys_snap.muted) {
                            sys_snap.volume_pct = pct;
                            if pct > 0 {
                                sys_snap.muted = false;
                            }
                            let _ = bg_cmd_tx.send(BgCommand::Volume(VolumeCommand::SetExact(pct)));
                            mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
                        }
                        continue;
                    }
                    if win == hub_win
                        && hub_mode == HubMode::Ball
                        && active_anim.is_none()
                        && !ball_drag_started
                        && !state.locked
                    {
                        if let Some((sx, sy)) = ball_press_root {
                            let d = (((root_x - sx).pow(2) + (root_y - sy).pow(2)) as f32).sqrt();
                            if d > 5.0 {
                                ball_drag_started = true;
                                if let Some(u) = ui_states.get_mut(&win) {
                                    u.pressed_id = None;
                                }
                                x11.start_move_drag(win, root_x, root_y);
                                mark_dirty(&mut dirty_windows, win);
                                continue;
                            }
                        }
                    }
                    if let Some(u) = ui_states.get_mut(&win) {
                        let new_hover = u.hit_test(x, y);
                        let changed = new_hover != u.hover_id;
                        u.hover_id = new_hover;
                        u.pointer = Some((x, y));
                        if changed && (win != hub_win || active_anim.is_none()) {
                            mark_dirty(&mut dirty_windows, win);
                        }
                    }
                }
                UiEvent::Leave { win } => {
                    if let Some(u) = ui_states.get_mut(&win) {
                        if u.hover_id.is_some() {
                            u.hover_id = None;
                            u.pointer = None;
                            if win != hub_win || active_anim.is_none() {
                                mark_dirty(&mut dirty_windows, win);
                            }
                        }
                    }
                }
                UiEvent::KeyChar { win, ch } => {
                    if checklist_edit.is_typing() && checklist_edit.draft.chars().count() < 36 {
                        checklist_edit.draft.push(ch);
                        mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
                        let _ = win;
                    }
                }
                UiEvent::KeyBackspace { win } => {
                    if checklist_edit.is_typing() {
                        checklist_edit.draft.pop();
                        mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
                        let _ = win;
                    }
                }
                UiEvent::KeyEnter { win } => {
                    if let Some(field) = checklist_edit.active_field.take() {
                        let draft = std::mem::take(&mut checklist_edit.draft);
                        match field {
                            ChecklistEditField::AddNew => {
                                if state.add_task(&draft).is_some() {
                                    let _ = state.save_atomic(&config_path);
                                }
                            }
                            ChecklistEditField::Rename(id) => {
                                if state.rename_task(&id, &draft) {
                                    let _ = state.save_atomic(&config_path);
                                }
                            }
                        }
                        x11.set_focus_for_typing(win, false);
                        mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
                    }
                }
                UiEvent::KeyEscape { win } => {
                    if checklist_edit.active_field.is_some() {
                        checklist_edit.active_field = None;
                        checklist_edit.draft.clear();
                        x11.set_focus_for_typing(win, false);
                        mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
                    } else if checklist_edit.editing {
                        checklist_edit.close();
                        x11.set_focus_for_typing(win, false);
                        mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
                    } else if win == hub_win && hub_mode != HubMode::Ball {
                        start_transition(
                            HubMode::Ball,
                            &mut x11,
                            &mut state,
                            &mut ui_states,
                            &mut hub_mode,
                            hub_anchor,
                            &mut active_anim,
                            &mut pending_anim_hits,
                            &mut dirty_windows,
                            &media,
                            &ancs,
                            &sys_snap,
                            &focus_timer,
                            reset_confirm_until.is_some(),
                            &wp,
                        );
                    } else if popouts.remove(&win).is_some() {
                        ui_states.remove(&win);
                        x11.destroy_window(win);
                    }
                }
                UiEvent::CloseRequested { win } => {
                    if popouts.remove(&win).is_some() {
                        ui_states.remove(&win);
                        x11.destroy_window(win);
                    }
                }
                UiEvent::ButtonPress {
                    win,
                    button,
                    x,
                    y,
                    root_x,
                    root_y,
                    ..
                } => {
                    if button == 4 || button == 5 {
                        let is_iphone = (win == hub_win && hub_mode == HubMode::Widget(WidgetKind::Iphone))
                            || popouts.get(&win) == Some(&WidgetKind::Iphone);
                        let is_checklist = (win == hub_win && hub_mode == HubMode::Widget(WidgetKind::Checklist))
                            || popouts.get(&win) == Some(&WidgetKind::Checklist);
                        let is_controls = (win == hub_win && hub_mode == HubMode::Widget(WidgetKind::Controls))
                            || popouts.get(&win) == Some(&WidgetKind::Controls);
                        if is_iphone {
                            if let Some(u) = ui_states.get_mut(&win) {
                                let max_scroll = ancs.notifications.len().saturating_sub(4);
                                if button == 4 {
                                    u.scroll_idx = u.scroll_idx.saturating_sub(1);
                                } else {
                                    u.scroll_idx = (u.scroll_idx + 1).min(max_scroll);
                                }
                                mark_dirty(&mut dirty_windows, win);
                            }
                        } else if is_checklist {
                            if let Some(u) = ui_states.get_mut(&win) {
                                let max_scroll = state.tasks.len().saturating_sub(6);
                                if button == 4 {
                                    u.scroll_idx = u.scroll_idx.saturating_sub(1);
                                } else {
                                    u.scroll_idx = (u.scroll_idx + 1).min(max_scroll);
                                }
                                mark_dirty(&mut dirty_windows, win);
                            }
                        } else if is_controls {
                            let max_vol = sys_snap.max_volume_pct.max(100) as i32;
                            let delta = if button == 4 { 2 } else { -2 };
                            let next_pct = (sys_snap.volume_pct as i32 + delta).clamp(0, max_vol) as u8;
                            sys_snap.volume_pct = next_pct;
                            if delta > 0 && next_pct > 0 {
                                sys_snap.muted = false;
                            }
                            let _ = bg_cmd_tx.send(BgCommand::Volume(VolumeCommand::SetExact(next_pct)));
                            mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
                        }
                        continue;
                    }
                    if button != 1 {
                        continue;
                    }
                    let hid = ui_states.get(&win).and_then(|u| u.hit_test(x, y));
                    if hid.as_deref() == Some("ctrl_vol_slider") {
                        let (local_bar_x, bar_w) = controls_slider_track_x_w();
                        let offset_x = if win == hub_win {
                            let (cw, ch, cg) = hub_dims(HubMode::Widget(WidgetKind::Controls));
                            hub_mode_offset(hub_anchor, cw, ch, cg).0 as f32
                        } else {
                            0.0
                        };
                        let pct = slider_x_to_volume_pct(
                            x,
                            offset_x + local_bar_x,
                            bar_w,
                            sys_snap.max_volume_pct.max(100),
                        );
                        vol_dragging_win = Some(win);
                        if let Some(u) = ui_states.get_mut(&win) {
                            u.pressed_id = Some("ctrl_vol_slider".into());
                        }
                        sys_snap.volume_pct = pct;
                        if pct > 0 {
                            sys_snap.muted = false;
                        }
                        let _ = bg_cmd_tx.send(BgCommand::Volume(VolumeCommand::SetExact(pct)));
                        mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
                        continue;
                    }
                    if win == hub_win && hub_mode == HubMode::Ball && hid.as_deref() == Some("orb_main") {
                        ball_press_root = Some((root_x, root_y));
                        ball_drag_started = false;
                        if let Some(u) = ui_states.get_mut(&win) {
                            u.pressed_id = Some("orb_main".into());
                        }
                        mark_dirty(&mut dirty_windows, win);
                        continue;
                    }
                    if hid.as_deref() == Some("header_drag") {
                        if !state.locked || win != hub_win {
                            x11.start_move_drag(win, root_x, root_y);
                        }
                        continue;
                    }
                    if let Some(u) = ui_states.get_mut(&win) {
                        u.pressed_id = hid;
                        if win != hub_win || active_anim.is_none() {
                            mark_dirty(&mut dirty_windows, win);
                        }
                    }
                }
                UiEvent::ButtonRelease { win, button, x, y, .. } => {
                    if button != 1 {
                        continue;
                    }
                    if win == hub_win && hub_mode == HubMode::Ball {
                        let was_drag = ball_drag_started;
                        let was_pressed = ui_states
                            .get(&win)
                            .and_then(|u| u.pressed_id.as_deref())
                            == Some("orb_main");
                        ball_press_root = None;
                        ball_drag_started = false;
                        if let Some(u) = ui_states.get_mut(&win) {
                            u.pressed_id = None;
                        }
                        if was_pressed && !was_drag {
                            start_transition(
                                HubMode::Menu,
                                &mut x11,
                                &mut state,
                                &mut ui_states,
                                &mut hub_mode,
                                hub_anchor,
                                &mut active_anim,
                                &mut pending_anim_hits,
                                &mut dirty_windows,
                                &media,
                                &ancs,
                                &sys_snap,
                                &focus_timer,
                                reset_confirm_until.is_some(),
                                &wp,
                            );
                        } else {
                            mark_dirty(&mut dirty_windows, win);
                        }
                        continue;
                    }

                    if vol_dragging_win == Some(win) {
                        let (local_bar_x, bar_w) = controls_slider_track_x_w();
                        let offset_x = if win == hub_win {
                            let (cw, ch, cg) = hub_dims(HubMode::Widget(WidgetKind::Controls));
                            hub_mode_offset(hub_anchor, cw, ch, cg).0 as f32
                        } else {
                            0.0
                        };
                        let pct = slider_x_to_volume_pct(
                            x,
                            offset_x + local_bar_x,
                            bar_w,
                            sys_snap.max_volume_pct.max(100),
                        );
                        vol_dragging_win = None;
                        if let Some(u) = ui_states.get_mut(&win) {
                            u.pressed_id = None;
                        }
                        sys_snap.volume_pct = pct;
                        if pct > 0 {
                            sys_snap.muted = false;
                        }
                        let _ = bg_cmd_tx.send(BgCommand::Volume(VolumeCommand::SetExact(pct)));
                        mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
                        continue;
                    }

                    let target = ui_states.get_mut(&win).and_then(|u| u.pressed_id.take());
                    let hit_now = ui_states.get(&win).and_then(|u| u.hit_test(x, y));
                    if win != hub_win || active_anim.is_none() {
                        mark_dirty(&mut dirty_windows, win);
                    }

                    if let (Some(t), Some(h)) = (target, hit_now) {
                        if t != h {
                            continue;
                        }
                        handle_action(
                            &t,
                            win,
                            hub_win,
                            &mut hub_mode,
                            hub_anchor,
                            &mut x11,
                            &mut state,
                            &mut checklist_edit,
                            &config_path,
                            &mut ui_states,
                            &mut popouts,
                            &mut focus_timer,
                            &mut sys_sampler,
                            &mut sys_snap,
                            &mut reset_confirm_until,
                            &bg_cmd_tx,
                            &mut start_transition,
                            &mut active_anim,
                            &mut pending_anim_hits,
                            &mut dirty_windows,
                            &media,
                            &ancs,
                            &wp,
                        );
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_hub_mode(
    mode: HubMode,
    fonts: &FontEngine,
    wp: &WallpaperCache,
    state: &AppState,
    checklist_edit: &ChecklistEditState,
    media: &MediaSnapshot,
    ancs: &AncsSnapshot,
    sys_snap: &SystemSnapshot,
    focus_timer: &FocusTimerState,
    reset_confirming: bool,
    scroll_idx: usize,
    hover_id: Option<&str>,
    pressed_id: Option<&str>,
    pointer: Option<(f32, f32)>,
    ball_drag_started: bool,
    win_rel_x: f32,
    win_rel_y: f32,
) -> (Pixmap, Vec<Hitbox>) {
    let unread_iphone = ancs.notifications.iter().filter(|n| n.unread).count();
    match mode {
        HubMode::Ball => render_ball(
            wp,
            &BallRenderInput {
                daily_done: state.daily_completed_count(),
                daily_total: state.daily_total(),
                unread_iphone,
                media_playing: media.playing,
                focus_running: focus_timer.running,
                hover: hover_id == Some("orb_main"),
                pressed: pressed_id == Some("orb_main") && !ball_drag_started,
                win_rel_x,
                win_rel_y,
            },
        ),
        HubMode::Menu => render_menu(
            fonts,
            wp,
            &MenuRenderInput {
                daily_done: state.daily_completed_count(),
                daily_total: state.daily_total(),
                unread_iphone,
                iphone_connected: matches!(
                    ancs.status,
                    glass_assist::services::ancs::AncsStatus::Connected { .. }
                ),
                media_playing: media.playing,
                focus_running: focus_timer.running,
                locked: state.locked,
                pin_mode: state.pin_mode,
                hover_id,
                pressed_id,
                pointer,
                win_rel_x,
                win_rel_y,
            },
        ),
        HubMode::Widget(kind) => render_widget_kind(
            kind, false, fonts, wp, state, checklist_edit, media, ancs, sys_snap, focus_timer,
            reset_confirming, scroll_idx, hover_id, pressed_id, pointer, win_rel_x, win_rel_y,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn render_widget_kind(
    kind: WidgetKind,
    is_popout: bool,
    fonts: &FontEngine,
    wp: &WallpaperCache,
    state: &AppState,
    checklist_edit: &ChecklistEditState,
    media: &MediaSnapshot,
    ancs: &AncsSnapshot,
    sys_snap: &SystemSnapshot,
    focus_timer: &FocusTimerState,
    reset_confirming: bool,
    scroll_idx: usize,
    hover_id: Option<&str>,
    pressed_id: Option<&str>,
    pointer: Option<(f32, f32)>,
    win_rel_x: f32,
    win_rel_y: f32,
) -> (Pixmap, Vec<Hitbox>) {
    match kind {
        WidgetKind::Checklist => render_checklist(
            fonts, wp, state, checklist_edit, scroll_idx, reset_confirming, is_popout, hover_id, pressed_id, pointer, win_rel_x, win_rel_y,
        ),
        WidgetKind::Spotify => render_spotify(
            fonts, wp, media, is_popout, hover_id, pressed_id, pointer, win_rel_x, win_rel_y,
        ),
        WidgetKind::Iphone => render_iphone(
            fonts, wp, ancs, scroll_idx, is_popout, hover_id, pressed_id, pointer, win_rel_x, win_rel_y,
        ),
        WidgetKind::Focus => render_focus(
            fonts, wp, focus_timer, state.today().study, is_popout, hover_id, pressed_id, pointer, win_rel_x, win_rel_y,
        ),
        WidgetKind::Controls => render_controls(
            fonts,
            wp,
            sys_snap,
            state.pin_mode,
            state.locked,
            state.glass_style,
            is_popout,
            hover_id,
            pressed_id,
            pointer,
            win_rel_x,
            win_rel_y,
        ),
        WidgetKind::System => render_system(
            fonts, wp, sys_snap, is_popout, hover_id, pressed_id, pointer, win_rel_x, win_rel_y,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_action<F>(
    action: &str,
    win: Window,
    hub_win: Window,
    hub_mode: &mut HubMode,
    hub_anchor: HubAnchor,
    x11: &mut X11Manager,
    state: &mut AppState,
    checklist_edit: &mut ChecklistEditState,
    config_path: &std::path::Path,
    ui_states: &mut HashMap<Window, WindowUiState>,
    popouts: &mut HashMap<Window, WidgetKind>,
    focus_timer: &mut FocusTimerState,
    sys_sampler: &mut SystemSampler,
    sys_snap: &mut SystemSnapshot,
    reset_confirm_until: &mut Option<Instant>,
    bg_cmd_tx: &tokio_mpsc::UnboundedSender<BgCommand>,
    start_transition: &mut F,
    active_anim: &mut Option<TransitionAnim>,
    pending_anim_hits: &mut Option<Vec<Hitbox>>,
    dirty: &mut Vec<Window>,
    media: &MediaSnapshot,
    ancs: &AncsSnapshot,
    wp: &WallpaperCache,
) where
    F: FnMut(
        HubMode,
        &mut X11Manager,
        &mut AppState,
        &mut HashMap<Window, WindowUiState>,
        &mut HubMode,
        HubAnchor,
        &mut Option<TransitionAnim>,
        &mut Option<Vec<Hitbox>>,
        &mut Vec<Window>,
        &MediaSnapshot,
        &AncsSnapshot,
        &SystemSnapshot,
        &FocusTimerState,
        bool,
        &WallpaperCache,
    ),
{
    match action {
        "collapse_btn" | "collapse_home" if win == hub_win => {
            checklist_edit.close();
            x11.set_focus_for_typing(hub_win, false);
            start_transition(
                HubMode::Ball, x11, state, ui_states, hub_mode, hub_anchor,
                active_anim, pending_anim_hits, dirty, media, ancs, sys_snap, focus_timer,
                reset_confirm_until.is_some(), wp,
            );
        }
        "back_menu" if win == hub_win => {
            checklist_edit.close();
            x11.set_focus_for_typing(hub_win, false);
            start_transition(
                HubMode::Menu, x11, state, ui_states, hub_mode, hub_anchor,
                active_anim, pending_anim_hits, dirty, media, ancs, sys_snap, focus_timer,
                reset_confirm_until.is_some(), wp,
            );
        }
        "checklist_edit_toggle" => {
            if checklist_edit.editing {
                checklist_edit.close();
                x11.set_focus_for_typing(win, false);
            } else {
                checklist_edit.editing = true;
                checklist_edit.active_field = None;
                checklist_edit.draft.clear();
            }
            mark_all_dirty(dirty, hub_win, popouts);
        }
        "task_add_box" => {
            checklist_edit.editing = true;
            checklist_edit.active_field = Some(ChecklistEditField::AddNew);
            checklist_edit.draft.clear();
            x11.set_focus_for_typing(win, true);
            mark_all_dirty(dirty, hub_win, popouts);
        }
        "task_add_submit" => {
            let draft = std::mem::take(&mut checklist_edit.draft);
            if state.add_task(&draft).is_some() {
                let _ = state.save_atomic(config_path);
            }
            checklist_edit.active_field = None;
            x11.set_focus_for_typing(win, false);
            mark_all_dirty(dirty, hub_win, popouts);
        }
        "tasks_reset_defaults" => {
            state.reset_default_tasks();
            let _ = state.save_atomic(config_path);
            checklist_edit.active_field = None;
            checklist_edit.draft.clear();
            x11.set_focus_for_typing(win, false);
            mark_all_dirty(dirty, hub_win, popouts);
        }
        "close_popout" if win != hub_win => {
            if popouts.remove(&win).is_some() {
                ui_states.remove(&win);
                x11.destroy_window(win);
            }
        }
        "popout_btn" if win == hub_win => {
            if let HubMode::Widget(kind) = *hub_mode {
                if !popouts.values().any(|k| *k == kind) {
                    let (pw, ph) = widget_window_size(kind);
                    let default_pos = {
                        let pm = x11.primary_monitor;
                        let offset = (popouts.len() as i32) * 28;
                        WindowPos {
                            x: pm.x + pm.w - pw - 110 - offset,
                            y: pm.y + 44 + offset,
                        }
                    };
                    let pos = state
                        .popout_positions
                        .get(kind.key())
                        .copied()
                        .unwrap_or(default_pos);
                    let mon = x11.monitor_for_point(pos.x, pos.y);
                    let (px, py) = clamp_to_workarea(pos.x, pos.y, pw, ph, mon);
                    if let Ok(pwin) = x11.create_window(
                        &format!("Glass Assist · {}", kind.title()),
                        px,
                        py,
                        pw as u16,
                        ph as u16,
                        PinMode::Desktop,
                    ) {
                        popouts.insert(pwin, kind);
                        ui_states.insert(pwin, WindowUiState::new());
                        mark_dirty(dirty, pwin);
                    }
                }
                start_transition(
                    HubMode::Ball, x11, state, ui_states, hub_mode, hub_anchor,
                    active_anim, pending_anim_hits, dirty, media, ancs, sys_snap, focus_timer,
                    reset_confirm_until.is_some(), wp,
                );
            }
        }
        "pin_btn" => {
            state.pin_mode = if state.pin_mode == PinMode::Top {
                PinMode::Desktop
            } else {
                PinMode::Top
            };
            let _ = state.save_atomic(config_path);
            x11.set_pin_mode(hub_win, state.pin_mode);
            mark_all_dirty(dirty, hub_win, popouts);
        }
        "lock_btn" => {
            state.locked = !state.locked;
            let _ = state.save_atomic(config_path);
            mark_all_dirty(dirty, hub_win, popouts);
        }
        "weekly_toggle" => {
            state.toggle_weekly_km();
            let _ = state.save_atomic(config_path);
            mark_all_dirty(dirty, hub_win, popouts);
        }
        "weekly_minus" => {
            state.step_weekly_km(-1);
            let _ = state.save_atomic(config_path);
            mark_all_dirty(dirty, hub_win, popouts);
        }
        "weekly_plus" => {
            state.step_weekly_km(1);
            let _ = state.save_atomic(config_path);
            mark_all_dirty(dirty, hub_win, popouts);
        }
        "reset_today" => {
            if reset_confirm_until.is_none() {
                *reset_confirm_until = Some(Instant::now() + Duration::from_millis(2800));
            } else {
                *reset_confirm_until = None;
                state.reset_today();
                let _ = state.save_atomic(config_path);
            }
            mark_all_dirty(dirty, hub_win, popouts);
        }
        "media_play" => {
            let _ = bg_cmd_tx.send(BgCommand::Media(MediaCommand::PlayPause));
        }
        "media_prev" => {
            let _ = bg_cmd_tx.send(BgCommand::Media(MediaCommand::Previous));
        }
        "media_next" => {
            let _ = bg_cmd_tx.send(BgCommand::Media(MediaCommand::Next));
        }
        "media_open_spotify" => {
            let _ = bg_cmd_tx.send(BgCommand::Media(MediaCommand::OpenSpotify));
        }
        "ancs_clear" => {
            if let Some(u) = ui_states.get_mut(&win) {
                u.scroll_idx = 0;
            }
            let _ = bg_cmd_tx.send(BgCommand::Ancs(AncsCommand::ClearLocal));
        }
        "focus_toggle" => {
            focus_timer.toggle_run();
            mark_all_dirty(dirty, hub_win, popouts);
        }
        "focus_reset" => {
            focus_timer.reset();
            mark_all_dirty(dirty, hub_win, popouts);
        }
        "ctrl_vol_up" => {
            let max_vol = sys_snap.max_volume_pct.max(100) as i32;
            let next_pct = (sys_snap.volume_pct as i32 + 5).clamp(0, max_vol) as u8;
            sys_snap.volume_pct = next_pct;
            sys_snap.muted = false;
            mark_all_dirty(dirty, hub_win, popouts);
            let _ = bg_cmd_tx.send(BgCommand::Volume(VolumeCommand::SetExact(next_pct)));
        }
        "ctrl_vol_down" => {
            let max_vol = sys_snap.max_volume_pct.max(100) as i32;
            let next_pct = (sys_snap.volume_pct as i32 - 5).clamp(0, max_vol) as u8;
            sys_snap.volume_pct = next_pct;
            mark_all_dirty(dirty, hub_win, popouts);
            let _ = bg_cmd_tx.send(BgCommand::Volume(VolumeCommand::SetExact(next_pct)));
        }
        "ctrl_mute" => {
            let _ = bg_cmd_tx.send(BgCommand::Volume(VolumeCommand::ToggleMute));
        }
        "ctrl_screenshot" => {
            let _ = bg_cmd_tx.send(BgCommand::Control(ControlAction::ScreenshotPortal));
        }
        "glass_style_frosted" => {
            if state.glass_style != GlassStyle::Frosted {
                state.glass_style = GlassStyle::Frosted;
                set_glass_style(state.glass_style);
                let _ = state.save_atomic(config_path);
                mark_all_dirty(dirty, hub_win, popouts);
            }
        }
        "glass_style_muelle" => {
            if state.glass_style != GlassStyle::MuelleGlass {
                state.glass_style = GlassStyle::MuelleGlass;
                set_glass_style(state.glass_style);
                let _ = state.save_atomic(config_path);
                mark_all_dirty(dirty, hub_win, popouts);
            }
        }
        "ctrl_lock_screen" => {
            let _ = bg_cmd_tx.send(BgCommand::Control(ControlAction::LockScreen));
        }
        other => {
            if let Some(k) = other.strip_prefix("open:") {
                if let Some(kind) = WidgetKind::ALL.iter().copied().find(|wk| wk.key() == k) {
                    if kind == WidgetKind::System {
                        *sys_snap = sys_sampler.sample_proc(
                            sys_snap.volume_pct,
                            sys_snap.muted,
                            sys_snap.max_volume_pct,
                        );
                    }
                    if kind == WidgetKind::Controls {
                        let _ = bg_cmd_tx.send(BgCommand::Volume(VolumeCommand::Refresh));
                    }
                    if kind == WidgetKind::Iphone {
                        let _ = bg_cmd_tx.send(BgCommand::Ancs(AncsCommand::MarkAllRead));
                    }
                    start_transition(
                        HubMode::Widget(kind), x11, state, ui_states, hub_mode, hub_anchor,
                        active_anim, pending_anim_hits, dirty, media, ancs, sys_snap, focus_timer,
                        reset_confirm_until.is_some(), wp,
                    );
                }
            } else if let Some(tid) = other.strip_prefix("task_row:") {
                state.toggle_task(tid);
                let _ = state.save_atomic(config_path);
                mark_all_dirty(dirty, hub_win, popouts);
            } else if let Some(tid) = other.strip_prefix("task_rename:") {
                if let Some(t) = state.tasks.iter().find(|t| t.id == tid) {
                    checklist_edit.editing = true;
                    checklist_edit.active_field = Some(ChecklistEditField::Rename(t.id.clone()));
                    checklist_edit.draft = t.label.clone();
                    x11.set_focus_for_typing(win, true);
                    mark_all_dirty(dirty, hub_win, popouts);
                }
            } else if let Some(tid) = other.strip_prefix("task_delete:") {
                if state.delete_task(tid) {
                    let _ = state.save_atomic(config_path);
                    if checklist_edit.active_field == Some(ChecklistEditField::Rename(tid.into())) {
                        checklist_edit.active_field = None;
                        checklist_edit.draft.clear();
                        x11.set_focus_for_typing(win, false);
                    }
                    if let Some(u) = ui_states.get_mut(&win) {
                        u.scroll_idx = u.scroll_idx.min(state.tasks.len().saturating_sub(6));
                    }
                    mark_all_dirty(dirty, hub_win, popouts);
                }
            } else if let Some(tid) = other.strip_prefix("task_minus:") {
                let delta = match tid {
                    "protein" => -25,
                    "steps" => -2,
                    "study" => -1,
                    _ => 0,
                };
                state.step_task(tid, delta);
                let _ = state.save_atomic(config_path);
                mark_all_dirty(dirty, hub_win, popouts);
            } else if let Some(tid) = other.strip_prefix("task_plus:") {
                let delta = match tid {
                    "protein" => 25,
                    "steps" => 2,
                    "study" => 1,
                    _ => 0,
                };
                state.step_task(tid, delta);
                let _ = state.save_atomic(config_path);
                mark_all_dirty(dirty, hub_win, popouts);
            } else if let Some(m) = other.strip_prefix("focus_preset:") {
                if let Ok(mins) = m.parse::<u32>() {
                    focus_timer.set_preset(mins);
                    mark_all_dirty(dirty, hub_win, popouts);
                }
            } else if let Some(uid_s) = other.strip_prefix("ancs_dismiss:") {
                if let Ok(uid) = uid_s.parse::<u32>() {
                    let _ = bg_cmd_tx.send(BgCommand::Ancs(AncsCommand::DismissOnPhone(uid)));
                }
            }
        }
    }
}

fn mark_dirty(dirty: &mut Vec<Window>, win: Window) {
    if !dirty.contains(&win) {
        dirty.push(win);
    }
}

fn mark_all_dirty(dirty: &mut Vec<Window>, hub_win: Window, popouts: &HashMap<Window, WidgetKind>) {
    mark_dirty(dirty, hub_win);
    for &pw in popouts.keys() {
        mark_dirty(dirty, pw);
    }
}
