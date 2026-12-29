# Glass Assist (Rust Liquid Glass Assistive Ball) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build `glass-assist`, a native Rust Liquid Glass Assistive Ball desktop app (~16–24 MB RAM, 0.0% idle CPU) for Zorin OS 18.2 with an iPhone AssistiveTouch menu, Daily Todo Checklist, Spotify MPRIS controller, iPhone 11 Bluetooth ANCS notifications, Focus Timer, Quick Controls, System Pulse, and optional pop-out desktop windows.

**Architecture:** Single stripped LTO Rust binary (`x11rb` 32-bit ARGB windows over XWayland + `tiny-skia` Liquid Glass renderer + `fontdue` direct TTF typography + `zbus` on a `tokio` `current_thread` runtime for MPRIS, BlueZ 5.72 BLE ANCS, XDG Screenshot Portal, Desktop Notifications, and StatusNotifierItem tray). Wallpaper blur cache is stored at 1/4 resolution (`480×270`) to keep RSS ~5× lower than Python.

**Tech Stack:** Rust (stable via user-local `rustup`), `x11rb`, `tiny-skia`, `fontdue`, `image`, `zbus`, `tokio` (`current_thread`), `serde`/`serde_json`, `chrono`.

**Spec:** `/home/parth/glass-assist/docs/design.md`

## Global Constraints
- Target RSS ~16–24 MB and `0.0%` idle CPU (event-driven redraws only).
- Zero `sudo apt` dependencies — user-local `rustup` only; pure-Rust X11 (`x11rb`) and D-Bus (`zbus`).
- Never set `_NET_WM_STATE_BELOW` (stays in `MetaStackLayer.NORMAL` above `zorin-desktop-icons` so all clicks work; Ball/Hub defaults to `_NET_WM_STATE_ABOVE`, popped-out cards default to Desktop layer).
- Always sticky (`_NET_WM_STATE_STICKY`), hidden from taskbar/pager (`_NET_WM_STATE_SKIP_TASKBAR`, `_NET_WM_STATE_SKIP_PAGER`), auto-deiconify on Show Desktop (`Super+D`).
- Zero coordinate drift across Ball ↔ Assistive Menu ↔ Widget transitions; clamp all expanded windows inside monitor workarea.
- Clean iPhone AssistiveTouch–inspired Liquid Glass aesthetic; no cluttered badges or idle pulsing loops.

## Review Focus
1. **Corrupt or legacy `state.json`:** Missing fields or float vs int `study` values from legacy `~/.config/daily-glass-widget/state.json` must migrate cleanly without crashing or wiping history (pinned in Task 2).
2. **ANCS binary packet framing:** Malformed/truncated BLE ANCS Notification Source (< 8 bytes) or multi-packet Data Source responses must never panic and must assemble attributes accurately (pinned in Task 6).
3. **MPRIS player disappearing mid-playback:** When Spotify or Chromium closes, `MprisState` must cleanly reset to idle (`Open Spotify` button shown) without panicking or leaking D-Bus tasks (pinned in Task 5).
4. **Window collapse/expand near monitor edges:** Expanding the Assistive Menu or Checklist from an orb dragged to `(0, 0)` or `(3830, 1070)` on dual 1920×1080 monitors must clamp fully inside the active monitor's workarea with zero drift (pinned in Task 4).
5. **Non-Latin / emoji characters in iPhone notifications & Spotify titles:** Passing emoji/Devanagari strings to the `fontdue` renderer must never panic or produce zero-width crashes, rendering cleanly with fallback glyphs or safe omission (pinned in Task 3).

---

### Task 1: Toolchain & Cargo Project Bootstrap

**Files:**
- Create: `/home/parth/glass-assist/Cargo.toml`
- Create: `/home/parth/glass-assist/src/main.rs`
- Create: `/home/parth/glass-assist/src/lib.rs`

**Interfaces:**
- Produces: Compilable Rust crate `glass-assist` with release LTO profile and verified `cargo test` pipeline.

- [ ] **Step 1:** Install user-local Rust stable toolchain via `rustup` (`curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable --profile minimal`) if `cargo` is missing, and verify `cargo --version` & `rustc --version`.
- [ ] **Step 2:** Create `/home/parth/glass-assist/Cargo.toml` with dependencies (`x11rb`, `tiny-skia`, `fontdue`, `image` with jpeg/png/webp default-features=false, `zbus`, `tokio` with `rt,sync,time,macros`, `serde`, `serde_json`, `chrono`, `libc`) and `[profile.release]` (`opt-level = "z"`, `lto = true`, `codegen-units = 1`, `strip = true`).
- [ ] **Step 3:** Create minimal `src/lib.rs` and `src/main.rs` and run `cargo test` to verify all dependencies resolve and compile cleanly.

---

### Task 2: State Model, Legacy Migration, Streak & Focus Timer Logic

**Files:**
- Create: `/home/parth/glass-assist/src/state.rs`
- Modify: `/home/parth/glass-assist/src/lib.rs`

**Interfaces:**
- Produces: `AppState`, `DayProgress`, `FocusTimerState`, `WidgetKind` (`Checklist`, `Spotify`, `Iphone`, `Focus`, `Controls`, `System`), `PinMode`, `AppState::load_or_migrate(config_path, legacy_path)`, `AppState::save_atomic(path)`, `AppState::toggle_task(id)`, `AppState::step_task(id, delta)`, `AppState::credit_study_minutes(mins)`, `AppState::step_weekly_km(delta)`, `AppState::reset_today()`, `AppState::daily_completed_count()`, `AppState::compute_streak()`.

- [ ] **Step 1:** Write failing unit tests in `src/state.rs` covering:
  - `test_legacy_migration_preserves_days_weeks_and_positions` (loads legacy `~/.config/daily-glass-widget/state.json` schema with int/float `study`)
  - `test_corrupt_state_falls_back_cleanly`
  - `test_daily_tasks_steppers_toggle_and_streak` (6/6 daily completion across consecutive days)
  - `test_focus_timer_credits_study_hours_and_caps_completion` (`25m` -> `+0.42h`, `60m` -> `+1.0h`)
  - `test_reset_today_keeps_history_and_weekly_run`
- [ ] **Step 2:** Run `cargo test state::` and verify tests fail before implementation.
- [ ] **Step 3:** Implement `src/state.rs` with atomic temp-file + rename persistence and one-time migration.
- [ ] **Step 4:** Run `cargo test state::` and verify all tests pass.

---

### Task 3: Low-RAM Wallpaper Refraction Cache & `tiny-skia` + `fontdue` Liquid Glass Engine

**Files:**
- Create: `/home/parth/glass-assist/src/wallpaper.rs`
- Create: `/home/parth/glass-assist/src/render/mod.rs`
- Create: `/home/parth/glass-assist/src/render/glass.rs`
- Create: `/home/parth/glass-assist/src/render/icons.rs`
- Create: `/home/parth/glass-assist/src/render/ball.rs`
- Create: `/home/parth/glass-assist/src/render/menu.rs`

**Interfaces:**
- Consumes: `AppState`, `WidgetKind` from Task 2.
- Produces:
  - `WallpaperCache::load_from_gnome(mon_w, mon_h)` (~380 KB 1/4-res core + rim RGB buffers) and `WallpaperCache::sample_slice(...)`.
  - `FontEngine::new()` (loads `Inter` Regular/SemiBold and `JetBrains Mono` SemiBold via `fc-match` with safe missing-glyph/emoji handling) and `FontEngine::draw_text(...)` / `measure_text(...)`.
  - `Hitbox { id: String, x: f32, y: f32, w: f32, h: f32 }`.
  - `render_ball(...) -> (Pixmap, Vec<Hitbox>)` (authentic iPhone AssistiveTouch concentric glass orb + perimeter daily progress arc + unread iPhone dot + playing dot).
  - `render_menu(...) -> (Pixmap, Vec<Hitbox>)` (clean 2×3 AssistiveTouch Liquid Glass menu with circular tiles).

- [ ] **Step 1:** Write failing unit tests in `src/wallpaper.rs` and `src/render/glass.rs`:
  - `test_wallpaper_cache_uses_quarter_res_under_1mb`
  - `test_font_engine_handles_emojis_and_non_latin_without_panic`
  - `test_ball_and_menu_render_hitboxes_and_non_empty_alpha`
- [ ] **Step 2:** Run `cargo test render::` and `cargo test wallpaper::` to verify failure.
- [ ] **Step 3:** Implement `wallpaper.rs`, `render/glass.rs`, `render/icons.rs`, `render/ball.rs`, and `render/menu.rs` (including crisp premultiplied ARGB pixel output ready for X11 32-bit `PutImage`).
- [ ] **Step 4:** Run `cargo test` and verify all render/wallpaper tests pass, plus render a preview PNG of the Rust Assistive Ball + Assistive Menu over the real wallpaper and visually inspect via `read_file`.

---

### Task 4: Pure-Rust X11 Multi-Window Manager (`x11rb`) with Zero-Drift Anchoring

**Files:**
- Create: `/home/parth/glass-assist/src/x11_window.rs`

**Interfaces:**
- Consumes: `Pixmap` from Task 3, `PinMode` from Task 2.
- Produces: `MonitorRect`, `AnchorGeometry`, `clamp_to_workarea(x, y, w, h, wa)`, `compute_transition_pos(...)`, `X11Manager` managing the primary Ball/Hub window plus independent popped-out widget windows (32-bit ARGB visual, borderless Motif hints, `_NET_WM_STATE_STICKY`/`SKIP_TASKBAR`/`SKIP_PAGER`/optional `ABOVE`, never `BELOW`, `_NET_WM_MOVERESIZE` dragging, `Show Desktop` deiconify, `PutImage` blit, non-blocking poll fd).

- [ ] **Step 1:** Write failing unit tests in `src/x11_window.rs`:
  - `test_roundtrip_ball_menu_widget_zero_drift`
  - `test_expand_clamps_cleanly_on_dual_monitor_edges`
- [ ] **Step 2:** Run `cargo test x11_window::` to verify failure.
- [ ] **Step 3:** Implement `src/x11_window.rs` using `x11rb::rust_connection::RustConnection` (pure Rust, zero `libX11` needed) with RandR monitor query (`x11rb::protocol::randr`) and `_NET_WORKAREA` fallback.
- [ ] **Step 4:** Run `cargo test x11_window::` and verify pass.

---

### Task 5: Spotify / Media MPRIS & System Controls Services (`zbus`)

**Files:**
- Create: `/home/parth/glass-assist/src/services/mod.rs`
- Create: `/home/parth/glass-assist/src/services/mpris.rs`
- Create: `/home/parth/glass-assist/src/services/controls.rs`

**Interfaces:**
- Produces:
  - `MediaSnapshot { player_name, title, artist, album, playing, position_secs, duration_secs, art_rgba_96: Option<Vec<u8>> }`
  - `MediaCommand` (`PlayPause`, `Next`, `Previous`, `OpenSpotify`)
  - `spawn_mpris_service(tx)` (pure-Rust `zbus` watching `org.mpris.MediaPlayer2.*`, prioritizing `spotify`, handling player vanish cleanly, scaling album art to `96×96`).
  - `SystemSnapshot { cpu_pct, ram_used_gb, ram_total_gb, battery_pct, uptime_str, volume_pct, muted }`
  - `ControlAction` (`VolumeDelta`, `ToggleMute`, `ScreenshotPortal`, `LockScreen`, `TogglePin`, `ToggleLock`) using `wpctl`, `loginctl`, and `org.freedesktop.portal.Screenshot` (`interactive=true`) via `zbus`, plus `send_desktop_notification(title, body)` via `org.freedesktop.Notifications`.

- [ ] **Step 1:** Write failing unit tests in `src/services/mpris.rs` and `src/services/controls.rs`:
  - `test_player_priority_prefers_spotify_over_chromium`
  - `test_mpris_reset_on_player_disconnect`
  - `test_proc_meminfo_and_stat_parser`
- [ ] **Step 2:** Run `cargo test services::` to verify failure.
- [ ] **Step 3:** Implement `src/services/mpris.rs` and `src/services/controls.rs`.
- [ ] **Step 4:** Run `cargo test services::` and verify pass.

---

### Task 6: iPhone 11 Bluetooth BLE ANCS Notification Service (`zbus` + BlueZ 5.72)

**Files:**
- Create: `/home/parth/glass-assist/src/services/ancs.rs`

**Interfaces:**
- Produces:
  - `PhoneNotification { uid: u32, app_name: String, title: String, subtitle: String, message: String, timestamp: String, unread: bool }`
  - `AncsStatus` (`Disconnected`, `Advertising`, `Connected { device_name: String }`, `Error(String)`)
  - `AncsCommand` (`DismissOnPhone(u32)`, `ClearLocal`, `MarkAllRead`)
  - `parse_notification_source(bytes: &[u8]) -> Option<AncsEvent>`, `parse_data_source(bytes: &[u8]) -> Option<(u32, Vec<(u8, String)>)>`, `friendly_ios_app_name(bundle_id: &str) -> String`, and `spawn_ancs_service(tx)` registering BLE `LEAdvertisement1` with `SolicitUUIDs = ["7905F431-B5CE-4E99-A40F-4B1E122D00D0"]` and subscribing to ANCS Notification Source / Data Source / Control Point over BlueZ System D-Bus.

- [ ] **Step 1:** Write failing unit tests in `src/services/ancs.rs`:
  - `test_parse_notification_source_valid_and_truncated`
  - `test_parse_data_source_multi_attribute_packet`
  - `test_preexisting_flag_does_not_mark_unread`
  - `test_friendly_bundle_id_mapping` (`net.whatsapp.WhatsApp` -> `WhatsApp`, `com.apple.MobileSMS` -> `Messages`, etc.)
- [ ] **Step 2:** Run `cargo test services::ancs::` to verify failure.
- [ ] **Step 3:** Implement `src/services/ancs.rs` with resilient reconnect handling and ring buffer (max 30 alerts).
- [ ] **Step 4:** Run `cargo test services::ancs::` and verify pass.

---

### Task 7: All 6 Modular Widget Renderers + Pure-Rust Zorin Tray + App Wiring

**Files:**
- Create: `/home/parth/glass-assist/src/render/widgets/mod.rs`
- Create: `/home/parth/glass-assist/src/render/widgets/checklist.rs`
- Create: `/home/parth/glass-assist/src/render/widgets/spotify.rs`
- Create: `/home/parth/glass-assist/src/render/widgets/iphone.rs`
- Create: `/home/parth/glass-assist/src/render/widgets/focus.rs`
- Create: `/home/parth/glass-assist/src/render/widgets/controls.rs`
- Create: `/home/parth/glass-assist/src/render/widgets/system.rs`
- Create: `/home/parth/glass-assist/src/services/tray.rs`
- Modify: `/home/parth/glass-assist/src/main.rs`

**Interfaces:**
- Consumes: Tasks 2–6.
- Produces: Complete `glass-assist` binary with shared Liquid Glass widget chrome (`← Back`, `↗ Pop-out` / `× Close`, `⊖ Ball`), all 6 interactive widgets, wheel-scroll support for iPhone notifications, Focus Timer tick (1s timer only while running!), StatusNotifierItem tray menu, and eventfd/pipe wakeup for `0.0%` idle CPU.

- [ ] **Step 1:** Implement all 6 widget render/hit-test modules under `src/render/widgets/` and `src/services/tray.rs`.
- [ ] **Step 2:** Wire the full event loop in `src/main.rs` (single-instance lock, Tokio `current_thread` background thread, wakeup channel to `x11rb` poll loop, pop-out window lifecycle, midnight rollover, wallpaper change watcher).
- [ ] **Step 3:** Build release binary (`cargo build --release`), run full test suite (`cargo test`), and generate visual composite preview PNGs of the Assistive Ball, Assistive Menu, Checklist, Spotify, iPhone 11, and Focus widgets to inspect pixel-for-pixel via `read_file`.

---

### Task 8: Cutover, Installation & Live Verification (RAM, CPU, Clicks, Services)

**Files:**
- Install: `/home/parth/.local/bin/glass-assist`
- Create: `/home/parth/.local/share/applications/glass-assist.desktop`
- Create: `/home/parth/.config/autostart/glass-assist.desktop`
- Remove: `/home/parth/.config/autostart/daily-glass-widget.desktop` (clean cutover from Python prototype)

- [ ] **Step 1:** Stop `daily-glass-widget.service`, install stripped release binary to `/home/parth/.local/bin/glass-assist`, create `.desktop` & autostart entries, and verify automatic migration of `~/.config/daily-glass-widget/state.json` → `~/.config/glass-assist/state.json`.
- [ ] **Step 2:** Launch `glass-assist` under `systemd --user` (`glass-assist.service`).
- [ ] **Step 3:** Verify live metrics and behavior:
  - `ps` / `systemctl --user status`: confirm **RSS (~16–25 MB)** and **`0.0%` idle CPU**
  - `xprop` / `xwininfo`: confirm 32-bit RGBA depth, `_NET_WM_STATE_STICKY`, `_NET_WM_STATE_SKIP_TASKBAR`, `_NET_WM_STATE_SKIP_PAGER`, `_NET_WM_STATE_ABOVE`, and **NO `_NET_WM_STATE_BELOW`**
  - Verify live MPRIS detection (active Chromium/Spotify player), BlueZ ANCS advertisement registration (`ActiveInstances` > 0 or cleanly logged), and Zorin tray registration.
