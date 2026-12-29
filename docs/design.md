# Glass Assist — Liquid Glass Assistive Ball for Linux (Rust)

## 1. Intent & Why
Replace the ~115 MB Python prototype (`Daily Glass`) with a fast, ultra-low-RAM (**target ~15–25 MB RSS, 0% idle CPU**) native **Rust** desktop app for Zorin OS 18.2 (GNOME 46 on Wayland via XWayland).

The app behaves like **iPhone's AssistiveTouch**: at rest it is a single clean, translucent **Liquid Glass Assistive Ball** floating on the desktop. Tapping the ball opens a minimal, uncluttered iPhone-style Assistive Menu giving one-tap access to modular widgets (Daily Checklist, Spotify, iPhone 11 Notifications, Focus/Study Timer, Quick Controls, and System Pulse). Any widget can also be popped out into its own separate floating Liquid Glass card on the desktop within the same single Rust process.

## 2. Goals, Non-Goals, and Anti-Goals
**Goals:**
- **Ultra-low RAM (~15–25 MB RSS)** and **0.0% idle CPU** (event-driven redraws only; no idle animation loops).
- **Clean iPhone AssistiveTouch aesthetic** wrapped in authentic **Liquid Glass** optics (live blurred wallpaper substrate, convex edge lens refraction, specular highlights, high-contrast typography).
- **Reliable click/drag on Zorin OS** (stays in `MetaStackLayer.NORMAL` above `zorin-desktop-icons`, sticky across workspaces, hidden from taskbar/Alt+Tab, survives Show Desktop `Super+D`).
- **Six modular widgets** accessible from the Assistive Menu, each optionally detachable as a separate floating glass window:
  1. **Checklist (Daily Todo + Weekly Run)**: 6 daily habits (`100g Protein`, `10k Steps`, `Study Session 6 hrs`, `Gym`, `No Porn`, `8 hrs Sleep`), consecutive-day streak, two-step reset, and `Weekly 10 km Run` tracker. Migrates existing progress from `~/.config/daily-glass-widget/state.json`.
  2. **Spotify / Media**: Connects via Linux MPRIS over Session D-Bus (`org.mpris.MediaPlayer2.*`, preferring `spotify` if running, falling back to active media players such as Spotify Web in Chromium/Firefox). Shows scaled album art, track title, artist, progress bar, Play/Pause, Previous, Next, and an **Open Spotify** quick-launch button when no player is active.
  3. **iPhone 11 Notifications (Bluetooth BLE ANCS)**: Connects over BlueZ 5.72 System D-Bus using Apple Notification Center Service (`7905F431-B5CE-4E99-A40F-4B1E122D00D0`). Advertises ANCS solicitation, subscribes to Notification Source & Data Source GATT characteristics, fetches App Name / Title / Message via Control Point, shows a clean scrollable feed (latest 30 alerts), unread dot on the Assistive Ball, individual Dismiss (ANCS Negative Action), and Clear All. Displays crisp 3-step pairing instructions when no iPhone is connected.
  4. **Focus Timer**: Clean Pomodoro / Study Session timer (25m / 50m / 60m presets + Start/Pause/Reset). Completed study sessions automatically add time toward the `Study Session (6 hrs)` daily checklist target.
  5. **Controls**: Classic AssistiveTouch quick controls — Master Volume (`−` / `+` / Mute via `wpctl` or `pactl`), Screenshot, Lock Screen, and Pin Mode (`Desktop` vs `Float on Top`).
  6. **System**: Minimal live glance at CPU %, RAM usage, and Battery/Uptime read directly from `/proc` and `/sys` (sampled only while the System widget is visible).

**Non-Goals:**
- Replying to iPhone SMS/WhatsApp messages from Linux (iOS ANCS does not permit arbitrary text replies from third-party BLE clients).
- Spotify OAuth / playlist browsing / search (MPRIS covers playback controls + metadata + album art with zero API keys).
- Wi-Fi iPhone notification scraping (iOS sandboxes prevent third-party Wi-Fi apps from reading system notifications; BLE ANCS is the native Apple protocol).
- Heavy desktop frameworks, embedded webviews, or requiring `sudo apt install` for C GUI dev libraries.

**Anti-Goals (what would make this feel like a failure):**
- Memory bloat (> 40 MB RSS) or continuous background CPU burn.
- Cluttered or noisy UI (too many badges, pulsing glows, cramped text, or unaligned buttons).
- Losing clicks behind `zorin-desktop-icons` or drifting window coordinates during ball ↔ menu ↔ widget transitions.

## 3. System Constraints (Verified on Machine)
- **OS/DE:** Zorin OS 18.2 (Ubuntu 24.04 Noble), GNOME Shell 46.0 on Wayland with `zorin-desktop-icons@zorinos.com` (`ding.js`) and `zorin-appindicator@zorinos.com`.
- **Displays:** Dual 1920×1080 monitors (`mon[0]` primary at `1920,0`, `mon[1]` at `0,0`).
- **Build tools:** `gcc` 13.3 and `pkg-config` installed; `libgtk-3-dev`/`libgtk-4-dev`/`libdbus-1-dev` are **not** installed. `rustup` will be installed user-locally in `~/.cargo` (no `sudo`).
- **Bluetooth:** Intel controller `1C:C1:0C:CE:7E:9D` powered on, BlueZ `5.72` with `LEAdvertisingManager1` (12 instances) and `GattManager1` accessible on System D-Bus. Verified in `/usr/share/dbus-1/system.d/bluetooth.conf`: `<policy context="default">` allows sending to `org.bluez` and `root` (`bluetoothd`) is allowed to call `org.bluez.LEAdvertisement1` back on unprivileged clients — **no `sudo` required**.
- **Desktop Portals & System Tools:** `org.freedesktop.portal.Screenshot` (v2) verified live on Session D-Bus; `wpctl`, `loginctl`, and `/usr/share/sounds/freedesktop/stereo/complete.oga` available.
- **Fonts:** System `Inter` and `JetBrains Mono` installed.

## 4. Approaches Considered
1. **Pure Rust (`x11rb` + `tiny-skia` + `fontdue` + `zbus`) — Selected**
   - Direct X11 32-bit ARGB windows over XWayland, CPU-rendered `tiny-skia` Liquid Glass surfaces, direct TTF loading via `fontdue`, and pure-Rust D-Bus (`zbus`) for MPRIS, BlueZ ANCS, and StatusNotifierItem tray.
   - **Trade-off:** Custom widget rendering/hit-testing code, in exchange for the smallest RAM footprint (~15–25 MB), zero `sudo` dependencies, instant launch, and exact Apple Liquid Glass optics.
2. **Rust `egui` (`eframe` / OpenGL) + `zbus` — Rejected**
   - Higher RAM (~45–70 MB) from GPU/OpenGL context and weaker support for transparent multi-window XWayland pop-outs with custom refractive rim shaders.
3. **Rust `gtk-rs` + Cairo + `zbus` — Rejected**
   - Requires `sudo apt install` for GTK/Pango dev headers and carries ~50–70 MB runtime overhead.

## 5. Architecture & Visual Design

### Project Layout (`/home/parth/glass-assist/`)
- `Cargo.toml` — Workspace/crate manifest (`release` profile with `opt-level = "z"` / `lto = true` / `strip = true` for small binary & fast startup).
- `src/main.rs` — App bootstrap, single-instance lock, Tokio `current_thread` runtime for async D-Bus services, and main X11 event loop.
- `src/state.rs` — Persistent JSON state (`~/.config/glass-assist/state.json`), migration from `~/.config/daily-glass-widget/state.json`, daily/weekly/streak calculations, and atomic save.
- `src/wallpaper.rs` — Reads GNOME wallpaper (`gsettings`), builds a **1/4-resolution (`480×270`)** blurred core & rim cache (~380 KB RAM instead of ~16 MB), watches for wallpaper changes, and samples exact monitor-relative slices per window.
- `src/x11_window.rs` — Pure-Rust `x11rb` 32-bit ARGB borderless transparent window manager supporting multiple windows (primary Assistive Ball/Hub + optional popped-out widget windows), `_NET_WM_STATE_STICKY`, `_NET_WM_STATE_SKIP_TASKBAR`, `_NET_WM_STATE_SKIP_PAGER`, optional `_NET_WM_STATE_ABOVE` (never `_NET_WM_STATE_BELOW`), native `_NET_WM_MOVERESIZE` dragging, and `Show Desktop` deiconify handling.
- `src/render/` — `tiny-skia` + `fontdue` Liquid Glass renderer:
  - `glass.rs`: Shared Liquid Glass slab/orb renderer (ambient shadow, refracted wallpaper core, convex edge lens rim, dark optical glaze, top specular dome, inner/outer bevel strokes, vector icons).
  - `ball.rs`: iPhone AssistiveTouch-style `64px` orb (concentric frosted rings, perimeter daily progress arc, subtle unread iPhone indicator dot, subtle active Spotify dot).
  - `menu.rs`: Clean `288×304` 2×3 AssistiveTouch glass menu with circular Liquid Glass icon tiles and 1-word labels.
  - `widgets/`: Clean individual render + hit-test modules for `checklist.rs`, `spotify.rs`, `iphone.rs`, `focus.rs`, `controls.rs`, `system.rs`.
- `src/services/`:
  - `mpris.rs`: Pure-Rust `zbus` MPRIS client (`org.mpris.MediaPlayer2.*`), player preference (`spotify` first), track/artist/status/position polling on change, and `96×96` album art fetcher.
  - `ancs.rs`: Pure-Rust `zbus` BlueZ 5.72 BLE ANCS client (LE Advertisement solicitation + GATT Notification Source / Data Source / Control Point + friendly iOS bundle-ID mapping for WhatsApp, Messages, Phone, Instagram, Mail, Calendar, Telegram, Discord, etc.).
  - `controls.rs`: Volume (`wpctl`/`pactl`), screenshot, lock screen, and `/proc` + `/sys` lightweight system metrics.
  - `tray.rs`: Pure-Rust `zbus` `org.kde.StatusNotifierItem` tray icon for Zorin taskbar (Open/Collapse Ball, Pin Mode, Lock Position, Reset Position, Autostart, Quit).

### Interaction & Window Transitions
- **Ball (`92×92` window, `64px` orb):**
  - Click (drag ≤ 5 px) → opens **Assistive Menu** (`316×332` window, `272×288` glass slab), anchored cleanly to the ball's corner and clamped inside monitor workarea (zero drift on round-trip).
  - Drag (> 5 px, when unlocked) → moves ball smoothly via `_NET_WM_MOVERESIZE` and updates live wallpaper refraction.
- **Assistive Menu (`272×288` glass slab):**
  - Tap any of the 6 circular glass tiles → transitions in-place to that widget view (`364×460` max, sized tightly to each widget's content so every widget feels clean and uncluttered).
  - Tap `⊖` or press `Esc` → collapses back to the single Assistive Ball at its anchored position.
- **Widget View (inside Hub or Popped Out):**
  - Header shows: `←` Back to Menu (hub only), Widget Title, `↗` Pop-out as separate floating glass card (hub only) / `×` Close (pop-out only), and `⊖` Collapse to Ball (hub only).
  - Popped-out widgets live as independent transparent X11 windows in the same process, share live state (e.g., completing a Focus Timer block updates Checklist immediately across both hub and popped-out Checklist), and remember their desktop coordinates.

### RAM Budget Strategy
| Component | Target Memory | How Achieved |
|---|---|---|
| Wallpaper blur cache | ~0.8 MB | 1/4-res `480×270` core + rim buffers instead of full 1080p RGBA |
| Fonts (`Inter`, `JetBrains Mono`) | ~1.5 MB | Load only 2–3 TTF faces via `fontdue` (no full system font DB) |
| Window pixel buffers | ~1.5 MB | Single active hub buffer (`~380×500×4` ≈ 0.76 MB; orb `92×92×4` ≈ 33 KB) |
| Album art cache | ~0.1 MB | Resize cover art to `96×96` RGBA max |
| Rust binary + Tokio `current_thread` + `zbus` | ~12–18 MB | Single-threaded async runtime, stripped LTO release build |
| **Total RSS** | **~16–24 MB** | ~5× lower than Python GTK/Pillow (~115 MB) |

### Data Model, Migration & Behavioral Semantics (Resolved)
- **Legacy migration (one-time):** On startup, if `~/.config/glass-assist/state.json` does not exist and `~/.config/daily-glass-widget/state.json` exists, migrate `days`, `weeks`, `locked`, `pinMode`, and positions once. Legacy schema:
  `{"days": {"YYYY-MM-DD": {"protein": number, "steps": number, "study": number, "gym": bool, "noporn": bool, "sleep": bool}}, "weeks": {"YYYY-Www": number}, "x": int, "y": int, "orbX": int, "orbY": int, "collapsed": bool, "locked": bool, "pinMode": "desktop"|"top"}`.
- **Checklist semantics:**
  - Metered daily tasks: `protein` (`0..100g`, step `25g`), `steps` (`0..10k`, step `2k`), `study` (`0..6.0h` float, step `1.0h`, also manually toggleable/adjustable via row click or `−`/`+1h`).
  - Binary daily tasks: `gym`, `noporn`, `sleep`.
  - Weekly goal: `Weekly 10 km Run` (`0..10 km`, `−`/`+1 km` stepper + row toggle), resets Monday 00:00 local time (ISO week `YYYY-Www`).
  - Streak & reset: Day counts toward streak when all 6/6 daily goals are complete; local midnight rollover; two-step `Reset today` clears **only** `days[today]`, leaving past history, streaks, and `weeks[week]` intact.
- **iPhone 11 BLE ANCS (Builder calls):**
  - Pairing uses GNOME's built-in Bluetooth settings (never registers a conflicting `org.bluez.Agent1`).
  - ANCS solicitation advertisement (`7905F431-B5CE-4E99-A40F-4B1E122D00D0`) runs whenever no ANCS iPhone is currently connected so paired iPhone 11 auto-reconnects seamlessly.
  - Notification feed is session-only (ring buffer of 30); `PreExisting` alerts on connect populate the feed silently without lighting the ball's unread dot.
  - Individual `×` dismiss sends ANCS Negative Action (dismisses on iPhone); **Clear All** clears only the local Linux feed (non-destructive on the phone).
- **Focus Timer (Builder calls):**
  - Single-phase countdown (`25m` / `50m` / `60m` presets + Start/Pause/Reset); reaching `00:00` credits exact hours (`+0.42h` / `+0.83h` / `+1.0h`, capped display at `6h`) to today's `study` goal and sends a desktop notification via `org.freedesktop.Notifications` (`zbus`).
- **Screenshot & Controls (Builder calls):**
  - **Screenshot** invokes `org.freedesktop.portal.Screenshot` (`interactive=true`) via `zbus`, opening GNOME 46's native interactive capture UI cleanly on Wayland.
  - **Volume** uses `wpctl` (`@DEFAULT_AUDIO_SINK@`); **Lock Screen** uses `loginctl lock-session`.
- **Startup, Pin Mode & Text Fallback (Builder calls):**
  - Always launches cleanly as the **single Assistive Ball** (saving pop-out positions for when reopened) so boot RAM stays minimal (~16–24 MB).
  - Default Pin Mode: **Float on Top** (`_NET_WM_STATE_ABOVE`) for the Assistive Ball & Hub (just like iPhone AssistiveTouch, always reachable over open apps), while popped-out desktop widgets default to the **Desktop** layer (above `zorin-desktop-icons`, below normal apps); Pin Mode toggle in Controls/Tray switches the Ball/Hub between Float on Top and Desktop layer.
  - Font rendering uses `fontdue` with system `Inter` + `JetBrains Mono` (and lazy-loads a single system fallback font only if non-Latin characters appear, replacing unsupported color emojis cleanly without bloating RAM).

## 6. Installation & Cutover
- Binary installed to `/home/parth/.local/bin/glass-assist`.
- Replaces Python prototype autostart/launcher cleanly (`~/.config/autostart/glass-assist.desktop`, `~/.local/share/applications/glass-assist.desktop`) and stops `daily-glass-widget.service`.
- Preserves/migrates existing daily & weekly checklist data from `~/.config/daily-glass-widget/state.json`.

## 7. Left to the Builder
- Exact Rust crate versions compatible with current crates.io & Rust stable.
- Exact `tiny-skia` shadow blur radius & specular gradient stops matching the approved Liquid Glass look.
- Exact scroll offset mechanics for the iPhone notifications feed and exact bundle-ID display name table.
- Internal channel/event wiring between the `zbus` async tasks and the `x11rb` UI loop (e.g., wakeup pipe/eventfd so idle CPU stays at `0.0%`).
