use glass_assist::render::anim::{
    advance_frame_deadline, gnome_animations_enabled, AnimRect, TransitionAnim, TransitionKind,
    FRAME_INTERVAL,
};
use glass_assist::render::ball::{render_ball, BallRenderInput};
use glass_assist::render::glass::{render_without_shell, FontEngine, Hitbox};
use glass_assist::render::menu::{render_menu, MenuRenderInput, MENU_WIN_H, MENU_WIN_W};
use glass_assist::render::widgets::checklist::render_checklist;
use glass_assist::render::widgets::controls::render_controls;
use glass_assist::render::widgets::focus::render_focus;
use glass_assist::render::widgets::iphone::render_iphone;
use glass_assist::render::widgets::spotify::render_spotify;
use glass_assist::render::widgets::system::render_system;
use glass_assist::render::widgets::widget_window_size;
use glass_assist::services::ancs::{run_ancs_loop, AncsCommand, AncsSnapshot};
use glass_assist::services::controls::{
    query_volume_async, run_control_action, send_desktop_notification, ControlAction,
    SystemSampler, SystemSnapshot,
};
use glass_assist::services::mpris::{run_mpris_loop, MediaCommand, MediaSnapshot};
use glass_assist::services::tray::{run_tray_service, TrayEvent};
use glass_assist::state::{
    default_config_path, default_legacy_path, today_key, AppState, FocusTimerState, PinMode,
    WidgetKind, WindowPos,
};
use glass_assist::wallpaper::WallpaperCache;
use glass_assist::x11_window::{
    clamp_to_workarea, compute_transition_pos, UiEvent, X11Manager, BALL_GUTTER, BALL_WIN_H,
    BALL_WIN_W, HUB_GUTTER,
};
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::sync::{mpsc as std_mpsc, Arc};
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;
use tokio::sync::mpsc as tokio_mpsc;
use x11rb::protocol::xproto::Window;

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
    Volume(u8, bool),
}

enum BgCommand {
    Media(MediaCommand),
    Ancs(AncsCommand),
    Control(ControlAction),
    RefreshVolume,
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

struct WakePipe {
    read_fd: i32,
    write_fd: i32,
}

impl WakePipe {
    fn new() -> Self {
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

impl Drop for WakePipe {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.read_fd);
            libc::close(self.write_fd);
        }
    }
}

fn acquire_single_instance_lock() -> Option<std::fs::File> {
    let uid = unsafe { libc::getuid() };
    let path = format!("/tmp/glass-assist-{uid}.lock");
    let file = OpenOptions::new().create(true).write(true).open(path).ok()?;
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc == 0 {
        Some(file)
    } else {
        None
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

fn toggle_autostart_file() {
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

fn main() {
    let _lock = match acquire_single_instance_lock() {
        Some(f) => f,
        None => {
            eprintln!("[glass-assist] Already running.");
            return;
        }
    };

    let config_path = default_config_path();
    let legacy_path = default_legacy_path();
    let mut state = AppState::load_or_migrate(&config_path, &legacy_path);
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
    let init_pos = state.ball_pos.unwrap_or_else(|| {
        let pm = x11.primary_monitor;
        WindowPos {
            x: pm.x + pm.w - BALL_WIN_W - 22,
            y: pm.y + 36,
        }
    });
    let init_mon = x11.monitor_for_point(init_pos.x, init_pos.y);
    let (ix, iy) = clamp_to_workarea(init_pos.x, init_pos.y, BALL_WIN_W, BALL_WIN_H, init_mon);
    state.ball_pos = Some(WindowPos { x: ix, y: iy });
    let _ = state.save_atomic(&config_path);

    let hub_win = match x11.create_window(
        "Glass Assist",
        ix,
        iy,
        BALL_WIN_W as u16,
        BALL_WIN_H as u16,
        state.pin_mode,
    ) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("[glass-assist] Failed to create hub window: {e}");
            return;
        }
    };

    let wake = Arc::new(WakePipe::new());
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

            let ev_v0 = bg_ev_tx.clone();
            let w_v0 = Arc::clone(&wake_bg);
            tokio::spawn(async move {
                let (vol, muted) = query_volume_async().await;
                let _ = ev_v0.send(BgEvent::Volume(vol, muted));
                w_v0.wake();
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
                        let ev_c = bg_ev_tx.clone();
                        let w_c = Arc::clone(&wake_bg);
                        tokio::spawn(async move {
                            if let Some((vol, muted)) = run_control_action(ca).await {
                                let _ = ev_c.send(BgEvent::Volume(vol, muted));
                                w_c.wake();
                            }
                        });
                    }
                    BgCommand::RefreshVolume => {
                        let ev_v = bg_ev_tx.clone();
                        let w_v = Arc::clone(&wake_bg);
                        tokio::spawn(async move {
                            let (vol, muted) = query_volume_async().await;
                            let _ = ev_v.send(BgEvent::Volume(vol, muted));
                            w_v.wake();
                        });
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
    let mut sys_snap: SystemSnapshot = sys_sampler.sample_proc(50, false);
    let mut focus_timer = FocusTimerState::default();

    let mut ui_states: HashMap<Window, WindowUiState> = HashMap::new();
    ui_states.insert(hub_win, WindowUiState::new());
    let mut popouts: HashMap<Window, WidgetKind> = HashMap::new();

    let mut ball_anchor_pos: Option<WindowPos> = Some(WindowPos { x: ix, y: iy });
    let mut expanded_dragged = false;
    let mut ball_press_root: Option<(i32, i32)> = None;
    let mut ball_drag_started = false;

    let mut last_hub_pm: Option<Pixmap> = None;
    let mut active_anim: Option<TransitionAnim> = None;
    let mut pending_anim_hits: Option<Vec<Hitbox>> = None;

    let mut reset_confirm_until: Option<Instant> = None;
    let mut pending_move_assert: Option<(Instant, Window, i32, i32)> = None;
    let mut last_sys_sample = Instant::now();
    let mut last_day_key = today_key();
    let mut last_wp_check = Instant::now();
    let mut dirty_windows: Vec<Window> = vec![hub_win];
    let mut should_quit = false;

    let mut start_transition = |next_mode: HubMode,
                                x11: &mut X11Manager,
                                state: &mut AppState,
                                ui_states: &mut HashMap<Window, WindowUiState>,
                                hub_mode: &mut HubMode,
                                ball_anchor_pos: &mut Option<WindowPos>,
                                expanded_dragged: &mut bool,
                                last_hub_pm: &mut Option<Pixmap>,
                                active_anim: &mut Option<TransitionAnim>,
                                pending_anim_hits: &mut Option<Vec<Hitbox>>,
                                pending_move_assert: &mut Option<(Instant, Window, i32, i32)>,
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

        // If interrupting a running animation, start smoothly from its current visual rect
        let (cur_x, cur_y, interrupt_rect) = if let Some(prev_anim) = active_anim.take() {
            let now = Instant::now();
            let rect_in_prev_stage = prev_anim.current_rect(now);
            let abs_rect = AnimRect {
                x: prev_anim.stage_win_x as f32 + rect_in_prev_stage.x,
                y: prev_anim.stage_win_y as f32 + rect_in_prev_stage.y,
                w: rect_in_prev_stage.w,
                h: rect_in_prev_stage.h,
                r: rect_in_prev_stage.r,
            };
            (prev_anim.target_win_x, prev_anim.target_win_y, Some(abs_rect))
        } else {
            let (qx, qy) = x11.query_window_pos(hub_win).unwrap_or_else(|| {
                let p = state.ball_pos.unwrap_or(WindowPos { x: 100, y: 100 });
                (p.x, p.y)
            });
            (qx, qy, None)
        };

        if prev_mode == HubMode::Ball {
            *ball_anchor_pos = Some(WindowPos { x: cur_x, y: cur_y });
            *expanded_dragged = false;
        }

        let mon = x11.monitor_for_point(cur_x + cur_w / 2, cur_y + 40);
        let (nx, ny) = if next_mode == HubMode::Ball && !*expanded_dragged {
            if let Some(anchor) = *ball_anchor_pos {
                let amon = x11.monitor_for_point(anchor.x + BALL_WIN_W / 2, anchor.y + BALL_WIN_H / 2);
                clamp_to_workarea(anchor.x, anchor.y, BALL_WIN_W, BALL_WIN_H, amon)
            } else {
                compute_transition_pos(cur_x, cur_y, cur_w, cur_gutter, next_w, next_h, next_gutter, mon)
            }
        } else {
            compute_transition_pos(cur_x, cur_y, cur_w, cur_gutter, next_w, next_h, next_gutter, mon)
        };

        *hub_mode = next_mode;
        if next_mode == HubMode::Ball {
            *ball_anchor_pos = Some(WindowPos { x: nx, y: ny });
            *expanded_dragged = false;
            state.ball_pos = Some(WindowPos { x: nx, y: ny });
            let _ = state.save_atomic(&config_path);
        }

        let prev_scroll = ui_states.get(&hub_win).map(|u| u.scroll_idx).unwrap_or(0);
        if let Some(u) = ui_states.get_mut(&hub_win) {
            u.hover_id = None;
            u.pressed_id = None;
            u.pointer = None;
            u.scroll_idx = 0;
        }

        // Pre-render the resting target snapshot + hitboxes once
        let target_mon = x11.monitor_for_point(nx + next_w / 2, ny + next_h / 2);
        let (to_pm, to_hits) = render_hub_mode(
            next_mode,
            &fonts,
            wp,
            state,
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
            (nx - target_mon.x) as f32,
            (ny - target_mon.y) as f32,
        );

        let kind = match (prev_mode, next_mode) {
            (HubMode::Ball, _) => TransitionKind::ExpandFromBall,
            (_, HubMode::Ball) => TransitionKind::CollapseToBall,
            (HubMode::Menu, HubMode::Widget(_)) => TransitionKind::SlideForward,
            _ => TransitionKind::SlideBack,
        };

        if animations_enabled {
            let stage_x = cur_x.min(nx);
            let stage_y = cur_y.min(ny);
            let stage_r = (cur_x + cur_w).max(nx + next_w);
            let stage_b = (cur_y + cur_h).max(ny + next_h);
            let stage_w = (stage_r - stage_x).max(1);
            let stage_h = (stage_b - stage_y).max(1);

            let from_off = ((cur_x - stage_x) as f32, (cur_y - stage_y) as f32);
            let to_off = ((nx - stage_x) as f32, (ny - stage_y) as f32);

            let from_rect = if let Some(abs_r) = interrupt_rect {
                AnimRect {
                    x: abs_r.x - stage_x as f32,
                    y: abs_r.y - stage_y as f32,
                    w: abs_r.w,
                    h: abs_r.h,
                    r: abs_r.r,
                }
            } else {
                AnimRect {
                    x: from_off.0 + cur_gutter as f32,
                    y: from_off.1 + cur_gutter as f32,
                    w: (cur_w - cur_gutter * 2) as f32,
                    h: (cur_h - cur_gutter * 2) as f32,
                    r: hub_radius(prev_mode),
                }
            };
            let to_rect = AnimRect {
                x: to_off.0 + next_gutter as f32,
                y: to_off.1 + next_gutter as f32,
                w: (next_w - next_gutter * 2) as f32,
                h: (next_h - next_gutter * 2) as f32,
                r: hub_radius(next_mode),
            };

            // Render pure foreground layers (no slab/shadow) so the single morphing shell never double-blends
            let (from_content, _) = render_without_shell(|| {
                render_hub_mode(
                    prev_mode,
                    &fonts,
                    wp,
                    state,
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
                TransitionKind::ExpandFromBall => 270,
                TransitionKind::CollapseToBall => 240,
                TransitionKind::SlideForward | TransitionKind::SlideBack => 255,
            };

            let stage_mon = x11.monitor_for_point(stage_x + stage_w / 2, stage_y + stage_h / 2);
            let mut anim = TransitionAnim::new(
                kind,
                from_content,
                to_content,
                to_pm,
                from_rect,
                to_rect,
                from_off,
                to_off,
                stage_w as u32,
                stage_h as u32,
                stage_x,
                stage_y,
                nx,
                ny,
                next_w as u16,
                next_h as u16,
                Duration::from_millis(duration_ms),
                wp,
                (stage_x - stage_mon.x) as f32,
                (stage_y - stage_mon.y) as f32,
            );

            // Resize/position stage atomically ONLY if stage differs from current window geometry
            let cur_win_differs = x11
                .windows
                .get(&hub_win)
                .map(|mw| {
                    mw.x != stage_x
                        || mw.y != stage_y
                        || mw.w != stage_w as u16
                        || mw.h != stage_h as u16
                })
                .unwrap_or(true);
            if cur_win_differs {
                x11.configure_geometry(hub_win, stage_x, stage_y, stage_w as u16, stage_h as u16);
            }

            // Immediately draw frame 0 so the window is never blank while the clock starts
            let start_now = Instant::now();
            anim.started_at = start_now;
            anim.render_into_buffer(start_now);
            x11.blit_pixmap(hub_win, anim.current_frame());
            anim.next_frame_at = start_now + FRAME_INTERVAL;

            *pending_anim_hits = Some(to_hits);
            *active_anim = Some(anim);
            *pending_move_assert = None;
            return;
        }

        // Reduced-motion / instant path
        x11.configure_geometry(hub_win, nx, ny, next_w as u16, next_h as u16);
        *pending_move_assert = None;
        if let Some(u) = ui_states.get_mut(&hub_win) {
            u.hitboxes = to_hits;
        }
        *last_hub_pm = Some(to_pm);
        mark_dirty(dirty, hub_win);
    };

    while !should_quit {
        // 1. Advance active 60fps morph transition strictly on fixed 16.67ms cadence
        if let Some(mut anim) = active_anim.take() {
            let now = Instant::now();
            let hub_exposed = dirty_windows.contains(&hub_win);
            if now >= anim.next_frame_at {
                let finished = anim.render_into_buffer(now);
                if finished {
                    let needs_resize = anim.stage_w != anim.target_win_w as u32
                        || anim.stage_h != anim.target_win_h as u32
                        || anim.stage_win_x != anim.target_win_x
                        || anim.stage_win_y != anim.target_win_y;
                    let tx = anim.target_win_x;
                    let ty = anim.target_win_y;
                    let tw = anim.target_win_w;
                    let th = anim.target_win_h;
                    let final_pm = anim.into_target_pm();
                    if needs_resize {
                        x11.configure_geometry(hub_win, tx, ty, tw, th);
                    }
                    if let Some(hits) = pending_anim_hits.take() {
                        if let Some(u) = ui_states.get_mut(&hub_win) {
                            u.hitboxes = hits;
                        }
                    }
                    x11.blit_pixmap(hub_win, &final_pm);
                    last_hub_pm = Some(final_pm);
                } else {
                    x11.blit_pixmap(hub_win, anim.current_frame());
                    anim.next_frame_at = advance_frame_deadline(anim.next_frame_at, Instant::now());
                    active_anim = Some(anim);
                }
            } else {
                if hub_exposed {
                    // Re-blit already-rendered current frame on X11 Expose without jittering cadence
                    x11.blit_pixmap(hub_win, anim.current_frame());
                }
                active_anim = Some(anim);
            }
            // Clear hub from static dirty queue while animation owns hub drawing
            dirty_windows.retain(|&w| w != hub_win);
        }

        for win in dirty_windows.drain(..) {
            let Some(mw) = x11.windows.get(&win) else {
                continue;
            };
            let mon = x11.monitor_for_point(mw.x + mw.w as i32 / 2, mw.y + mw.h as i32 / 2);
            let win_rel_x = (mw.x - mon.x) as f32;
            let win_rel_y = (mw.y - mon.y) as f32;
            let u = ui_states.entry(win).or_insert_with(WindowUiState::new);
            let hover_ref = u.hover_id.as_deref();
            let press_ref = u.pressed_id.as_deref();

            let (pm, hits) = if win == hub_win {
                let res = render_hub_mode(
                    hub_mode,
                    &fonts,
                    &wp,
                    &state,
                    &media,
                    &ancs,
                    &sys_snap,
                    &focus_timer,
                    reset_confirm_until.is_some(),
                    u.scroll_idx,
                    hover_ref,
                    press_ref,
                    u.pointer,
                    ball_drag_started,
                    win_rel_x,
                    win_rel_y,
                );
                last_hub_pm = Some(res.0.clone());
                res
            } else if let Some(&kind) = popouts.get(&win) {
                render_widget_kind(
                    kind,
                    true,
                    &fonts,
                    &wp,
                    &state,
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

        // 2. Adaptive poll timeout (16ms = 60fps ONLY during active transition; 30s = 0.0% idle CPU!)
        let sys_visible = hub_mode == HubMode::Widget(WidgetKind::System)
            || popouts.values().any(|k| *k == WidgetKind::System);

        let timeout_ms: i32 = if let Some(ref anim) = active_anim {
            let rem = anim
                .next_frame_at
                .saturating_duration_since(Instant::now())
                .as_millis() as i32;
            rem.clamp(1, 17)
        } else if let Some((when, _, _, _)) = pending_move_assert {
            when.saturating_duration_since(Instant::now())
                .as_millis()
                .clamp(5, 45) as i32
        } else if focus_timer.running || reset_confirm_until.is_some() {
            250
        } else if sys_visible {
            2000
        } else {
            30_000
        };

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

        // 3. Process timers & periodic checks
        let now = Instant::now();
        if let Some((when, win, tx, ty)) = pending_move_assert {
            if now >= when {
                pending_move_assert = None;
                x11.move_window(win, tx, ty);
                mark_dirty(&mut dirty_windows, win);
            }
        }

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
            sys_snap = sys_sampler.sample_proc(sys_snap.volume_pct, sys_snap.muted);
            mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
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

        // 4. Drain background D-Bus events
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
                BgEvent::Volume(vol, muted) => {
                    sys_snap.volume_pct = vol;
                    sys_snap.muted = muted;
                    mark_all_dirty(&mut dirty_windows, hub_win, &popouts);
                }
                BgEvent::Tray(TrayEvent::ToggleMenu) => {
                    let next = if hub_mode == HubMode::Ball {
                        HubMode::Menu
                    } else {
                        HubMode::Ball
                    };
                    start_transition(
                        next, &mut x11, &mut state, &mut ui_states, &mut hub_mode,
                        &mut ball_anchor_pos, &mut expanded_dragged, &mut last_hub_pm,
                        &mut active_anim, &mut pending_anim_hits, &mut pending_move_assert,
                        &mut dirty_windows, &media, &ancs, &sys_snap, &focus_timer,
                        reset_confirm_until.is_some(), &wp,
                    );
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
                    let (w, _, _) = hub_dims(hub_mode);
                    let rx = pm.x + pm.w - w - 22;
                    let ry = pm.y + 36;
                    x11.move_window(hub_win, rx, ry);
                    if hub_mode == HubMode::Ball {
                        ball_anchor_pos = Some(WindowPos { x: rx, y: ry });
                        state.ball_pos = Some(WindowPos { x: rx, y: ry });
                        let _ = state.save_atomic(&config_path);
                    } else {
                        expanded_dragged = true;
                    }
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

        // 5. Drain X11 UI events (skip synchronous pos roundtrip during 60fps animation)
        for ev in x11.drain_events(active_anim.is_some()) {
            match ev {
                UiEvent::Expose { win } => mark_dirty(&mut dirty_windows, win),
                UiEvent::Configure { win, x, y, .. } => {
                    if pending_move_assert.is_none() && active_anim.is_none() {
                        if win == hub_win && hub_mode == HubMode::Ball {
                            if state.ball_pos != Some(WindowPos { x, y }) {
                                ball_anchor_pos = Some(WindowPos { x, y });
                                state.ball_pos = Some(WindowPos { x, y });
                                let _ = state.save_atomic(&config_path);
                            }
                        } else if win == hub_win && hub_mode != HubMode::Ball {
                            expanded_dragged = true;
                        } else if let Some(&kind) = popouts.get(&win) {
                            let key = kind.key().to_string();
                            if state.popout_positions.get(&key) != Some(&WindowPos { x, y }) {
                                state.popout_positions.insert(key, WindowPos { x, y });
                                let _ = state.save_atomic(&config_path);
                            }
                        }
                    }
                    mark_dirty(&mut dirty_windows, win);
                }
                UiEvent::Motion {
                    win,
                    x,
                    y,
                    root_x,
                    root_y,
                } => {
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
                        // Only redraw on hover target change (massive CPU reduction!)
                        if changed {
                            mark_dirty(&mut dirty_windows, win);
                        }
                    }
                }
                UiEvent::Leave { win } => {
                    if let Some(u) = ui_states.get_mut(&win) {
                        if u.hover_id.is_some() {
                            u.hover_id = None;
                            u.pointer = None;
                            mark_dirty(&mut dirty_windows, win);
                        }
                    }
                }
                UiEvent::KeyEscape { win } => {
                    if win == hub_win && hub_mode != HubMode::Ball {
                        start_transition(
                            HubMode::Ball, &mut x11, &mut state, &mut ui_states, &mut hub_mode,
                            &mut ball_anchor_pos, &mut expanded_dragged, &mut last_hub_pm,
                            &mut active_anim, &mut pending_anim_hits, &mut pending_move_assert,
                            &mut dirty_windows, &media, &ancs, &sys_snap, &focus_timer,
                            reset_confirm_until.is_some(), &wp,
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
                        }
                        continue;
                    }
                    if button != 1 {
                        continue;
                    }
                    let hid = ui_states.get(&win).and_then(|u| u.hit_test(x, y));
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
                        mark_dirty(&mut dirty_windows, win);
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
                                HubMode::Menu, &mut x11, &mut state, &mut ui_states, &mut hub_mode,
                                &mut ball_anchor_pos, &mut expanded_dragged, &mut last_hub_pm,
                                &mut active_anim, &mut pending_anim_hits, &mut pending_move_assert,
                                &mut dirty_windows, &media, &ancs, &sys_snap, &focus_timer,
                                reset_confirm_until.is_some(), &wp,
                            );
                        } else {
                            mark_dirty(&mut dirty_windows, win);
                        }
                        continue;
                    }

                    let target = ui_states.get_mut(&win).and_then(|u| u.pressed_id.take());
                    let hit_now = ui_states.get(&win).and_then(|u| u.hit_test(x, y));
                    mark_dirty(&mut dirty_windows, win);

                    if let (Some(t), Some(h)) = (target, hit_now) {
                        if t != h {
                            continue;
                        }
                        handle_action(
                            &t,
                            win,
                            hub_win,
                            &mut hub_mode,
                            &mut x11,
                            &mut state,
                            &config_path,
                            &mut ui_states,
                            &mut popouts,
                            &mut focus_timer,
                            &mut sys_sampler,
                            &mut sys_snap,
                            &mut reset_confirm_until,
                            &bg_cmd_tx,
                            &mut start_transition,
                            &mut ball_anchor_pos,
                            &mut expanded_dragged,
                            &mut last_hub_pm,
                            &mut active_anim,
                            &mut pending_anim_hits,
                            &mut pending_move_assert,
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
                daily_total: 6,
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
                daily_total: 6,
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
            kind, false, fonts, wp, state, media, ancs, sys_snap, focus_timer,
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
            fonts, wp, state, reset_confirming, is_popout, hover_id, pressed_id, pointer, win_rel_x, win_rel_y,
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
            fonts, wp, sys_snap, state.pin_mode, state.locked, is_popout, hover_id, pressed_id, pointer, win_rel_x, win_rel_y,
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
    x11: &mut X11Manager,
    state: &mut AppState,
    config_path: &std::path::Path,
    ui_states: &mut HashMap<Window, WindowUiState>,
    popouts: &mut HashMap<Window, WidgetKind>,
    focus_timer: &mut FocusTimerState,
    sys_sampler: &mut SystemSampler,
    sys_snap: &mut SystemSnapshot,
    reset_confirm_until: &mut Option<Instant>,
    bg_cmd_tx: &tokio_mpsc::UnboundedSender<BgCommand>,
    start_transition: &mut F,
    ball_anchor_pos: &mut Option<WindowPos>,
    expanded_dragged: &mut bool,
    last_hub_pm: &mut Option<Pixmap>,
    active_anim: &mut Option<TransitionAnim>,
    pending_anim_hits: &mut Option<Vec<Hitbox>>,
    pending_move_assert: &mut Option<(Instant, Window, i32, i32)>,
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
        &mut Option<WindowPos>,
        &mut bool,
        &mut Option<Pixmap>,
        &mut Option<TransitionAnim>,
        &mut Option<Vec<Hitbox>>,
        &mut Option<(Instant, Window, i32, i32)>,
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
            start_transition(
                HubMode::Ball, x11, state, ui_states, hub_mode, ball_anchor_pos,
                expanded_dragged, last_hub_pm, active_anim, pending_anim_hits,
                pending_move_assert, dirty, media, ancs, sys_snap, focus_timer,
                reset_confirm_until.is_some(), wp,
            );
        }
        "back_menu" if win == hub_win => {
            start_transition(
                HubMode::Menu, x11, state, ui_states, hub_mode, ball_anchor_pos,
                expanded_dragged, last_hub_pm, active_anim, pending_anim_hits,
                pending_move_assert, dirty, media, ancs, sys_snap, focus_timer,
                reset_confirm_until.is_some(), wp,
            );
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
                    HubMode::Ball, x11, state, ui_states, hub_mode, ball_anchor_pos,
                    expanded_dragged, last_hub_pm, active_anim, pending_anim_hits,
                    pending_move_assert, dirty, media, ancs, sys_snap, focus_timer,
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
            let _ = bg_cmd_tx.send(BgCommand::Control(ControlAction::VolumeDelta(5)));
        }
        "ctrl_vol_down" => {
            let _ = bg_cmd_tx.send(BgCommand::Control(ControlAction::VolumeDelta(-5)));
        }
        "ctrl_mute" => {
            let _ = bg_cmd_tx.send(BgCommand::Control(ControlAction::ToggleMute));
        }
        "ctrl_screenshot" => {
            let _ = bg_cmd_tx.send(BgCommand::Control(ControlAction::ScreenshotPortal));
        }
        "ctrl_lock_screen" => {
            let _ = bg_cmd_tx.send(BgCommand::Control(ControlAction::LockScreen));
        }
        other => {
            if let Some(k) = other.strip_prefix("open:") {
                if let Some(kind) = WidgetKind::ALL.iter().copied().find(|wk| wk.key() == k) {
                    if kind == WidgetKind::System {
                        *sys_snap = sys_sampler.sample_proc(sys_snap.volume_pct, sys_snap.muted);
                    }
                    if kind == WidgetKind::Controls {
                        let _ = bg_cmd_tx.send(BgCommand::RefreshVolume);
                    }
                    if kind == WidgetKind::Iphone {
                        let _ = bg_cmd_tx.send(BgCommand::Ancs(AncsCommand::MarkAllRead));
                    }
                    start_transition(
                        HubMode::Widget(kind), x11, state, ui_states, hub_mode, ball_anchor_pos,
                        expanded_dragged, last_hub_pm, active_anim, pending_anim_hits,
                        pending_move_assert, dirty, media, ancs, sys_snap, focus_timer,
                        reset_confirm_until.is_some(), wp,
                    );
                }
            } else if let Some(tid) = other.strip_prefix("task_row:") {
                state.toggle_task(tid);
                let _ = state.save_atomic(config_path);
                mark_all_dirty(dirty, hub_win, popouts);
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
