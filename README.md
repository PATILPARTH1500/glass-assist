# Glass Assist

A lightweight, pure-**Rust** iPhone AssistiveTouch–style floating **Assistive Ball** for Linux desktops (GNOME / Zorin OS / X11 & XWayland) featuring a clean **frosted white blur** theme, **60fps spring-morph transitions**, **~20 MB RAM**, and **0.0% idle CPU**.

![Glass Assist Preview](assets/preview.png)

## Highlights

- **Single Floating Assistive Ball (`64px`)** — Concentric iPhone AssistiveTouch–inspired orb with a live daily progress ring, unread iPhone notification dot, and active Spotify playback dot. Drag anywhere across single or multi-monitor setups; tap once to expand.
- **Smooth 60fps Transitions** — Spring-morph opening from the `64px` orb into the 2×3 Assistive Menu and directional slide transitions between features, rendered on a single transparent stage for zero X11 resize flicker. Automatically respects GNOME's `enable-animations` (Reduced Motion) setting.
- **Modular Widgets + Pop-out Desktop Cards** — Tap any tile to open it inside the hub, or click **`↗`** to detach it as an independent floating desktop card sharing the same single Rust process:
  1. **Todo / Checklist** — Track daily habits (`100g Protein`, `10k Steps`, `Study Session 6 hrs`, `Gym`, `No Porn`, `8 hrs Sleep`), consecutive-day streak counter, two-step daily reset, and a `Weekly 10 km Run` tracker (ISO week reset).
  2. **Spotify / Media** — Connects automatically to Spotify Desktop or Spotify Web (Chrome/Firefox) over Linux **MPRIS** (zero API keys) with album art, track/artist, progress bar, Play/Pause, Prev/Next, and an **Open Spotify** quick launch button.
  3. **iPhone Notifications (Bluetooth BLE ANCS)** — Receives live notifications directly from an iPhone (e.g. WhatsApp, Messages, Phone, Instagram, Mail) over Apple's built-in **ANCS** GATT service via BlueZ 5.x (no iOS app or `sudo` needed). Supports multi-packet BLE MTU reassembly, scroll wheel browsing, individual dismiss on iPhone, and local feed clear.
  4. **Focus Timer** — Zero-drift `25m / 50m / 60m` countdown timer that automatically credits completed study sessions to your daily `Study Session` goal and triggers a desktop notification.
  5. **Controls** — Master volume (`−` / `+` / Mute via PipeWire `wpctl`), interactive GNOME Screenshot (via XDG Desktop Portal), Lock Screen (`loginctl`), Float on Top / Desktop layer toggle, and Lock Ball drag toggle.
  6. **System** — Lightweight live CPU %, RAM usage, battery %, and uptime read directly from `/proc` and `/sys`.
- **Native System Tray (`StatusNotifierItem` + `dbusmenu`)** — Quick access to Open/Collapse Ball, Pin Mode, Lock Position, Reset Position, Start on Login, and Quit.

## Performance Footprint

Measured on Zorin OS 18.2 (GNOME Shell 46, Wayland/XWayland, dual 1920×1080 monitors):

| Metric | Value |
|---|---|
| Memory (cgroup / RSS) | **~20 MB** (`0.3%` system RAM) |
| Idle CPU | **0.0%** (event-driven `poll()` loop) |
| Startup CPU Time | **~78 ms** |
| Release Binary Size | **~4.1 MB** (stripped LTO) |
| External C GUI Deps | **None** (zero GTK/Qt/Electron) |

## Architecture

Built 100% in pure Rust to minimize memory overhead and eliminate `sudo apt` GUI build dependencies:

- **Windowing:** [`x11rb`](https://crates.io/crates/x11rb) (32-bit ARGB borderless transparent windows, RandR multi-monitor + `_NET_WORKAREA` clamping, `_NET_WM_MOVERESIZE` native dragging)
- **Rendering & Typography:** [`tiny-skia`](https://crates.io/crates/tiny-skia) + [`fontdue`](https://crates.io/crates/fontdue) (loads system `Inter` & `JetBrains Mono` directly with lazy script fallback for non-Latin text like Devanagari)
- **Frosted Wallpaper Blur:** 1/4-resolution (`480×270`, ~380 KB) live GNOME wallpaper Gaussian blur cache sampled per window coordinate
- **System Integrations:** [`zbus`](https://crates.io/crates/zbus) on a single-threaded `tokio` `current_thread` runtime for MPRIS, BlueZ BLE ANCS, XDG Screenshot Portal, Desktop Notifications, and `StatusNotifierItem` tray

## Quick Start

### Prerequisites
- Linux desktop with X11 or XWayland (tested on Zorin OS 18.2 / Ubuntu 24.04 GNOME 46)
- Rust toolchain (`rustup` / `cargo`, no `sudo` required)
- Optional runtime tools already present on GNOME/PipeWire desktops: `wpctl`, `loginctl`, `gsettings`, `bluez` 5.x

### Build & Install

```bash
git clone https://github.com/PATILPARTH1500/glass-assist.git
cd glass-assist
chmod +x install.sh
./install.sh
```

Or run directly with Cargo:

```bash
cargo run --release
```

### Connecting iPhone Notifications (Bluetooth ANCS)

iOS sandboxes third-party Wi-Fi apps from reading system notifications, so Glass Assist uses Apple's native **ANCS** protocol over Bluetooth Low Energy:

1. Open **Settings → Bluetooth** on your Linux PC and pair your iPhone.
2. On your iPhone, go to **Settings → Bluetooth**, tap the **`(i)`** button next to your PC's name.
3. Toggle **Share System Notifications** **ON**.
4. Live alerts will automatically stream into the **iPhone** widget in Glass Assist (no iPhone app required).

## Testing

```bash
cargo test
```

## License

[MIT](LICENSE)
