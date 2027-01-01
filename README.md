# Glass Assist

A lightweight, pure-**Rust** iPhone AssistiveTouch–style floating **Assistive Ball** for **Linux** (GNOME / Zorin OS / X11 & XWayland) and **Windows 10/11** featuring a clean **frosted white blur** theme, **60fps VSync spring-morph transitions**, **~22 MB RAM**, and **0.0% idle CPU**.

![Glass Assist Preview](assets/preview.png)

## Highlights

- **Single Floating Assistive Ball (`64px`)** — Concentric iPhone AssistiveTouch–inspired orb with a live daily progress ring, unread iPhone notification dot, and active Spotify playback dot. Drag anywhere across single or multi-monitor setups; tap once to expand.
- **Smooth 60fps Zero-Resize Transitions** — Fixed transparent canvas with click-through (`XShape` on Linux, native `WS_EX_LAYERED` per-pixel alpha on Windows) and VSync-locked presentation (`MIT-SHM + Present` on Linux, `UpdateLayeredWindow` on Windows). Respects OS Reduced Motion settings.
- **Modular Widgets + Pop-out Desktop Cards** — Tap any tile to open it inside the hub, or click **`↗`** to detach it as an independent floating desktop card sharing the same single Rust process:
  1. **Todo / Checklist** — Track daily habits (`100g Protein`, `10k Steps`, `Study Session 6 hrs`, `Gym`, `No Porn`, `8 hrs Sleep`), consecutive-day streak counter, two-step daily reset, and a `Weekly 10 km Run` tracker (ISO week reset).
  2. **Spotify / Media** — Connects automatically to Spotify Desktop or Spotify Web (Chrome/Edge/Firefox) via **MPRIS** on Linux and **Windows SMTC** (`GlobalSystemMediaTransportControls`) on Windows — zero API keys required — with album art, track/artist, progress bar, Play/Pause, crisp Prev/Next, and **Open Spotify**.
  3. **iPhone Notifications** —
     - **Linux:** Native Apple **ANCS** over Bluetooth LE via BlueZ 5.x (no iOS app or `sudo` needed).
     - **Windows:** Mirrors iPhone alerts via **Microsoft Phone Link** & Windows Notification Center (`UserNotificationListener`).
  4. **Focus Timer** — Zero-drift `25m / 50m / 60m` countdown timer that automatically credits completed study sessions to your daily `Study Session` goal.
  5. **Controls** — Precision draggable volume slider (`0–100%`, plus `150%` over-amplification on GNOME), scroll-wheel `±2%` fine control, Mute toggle, interactive Screenshot (XDG Portal on Linux / Snipping Tool `ms-screenclip:` on Windows), Lock Screen, Float on Top / Desktop toggle, and Lock Ball drag toggle.
  6. **System** — Lightweight live CPU %, RAM usage, battery %, and uptime (`/proc` on Linux, Win32 APIs on Windows).
- **Native System Tray** — `StatusNotifierItem` + `dbusmenu` on Linux, native `Shell_NotifyIconW` tray menu on Windows (including Start on Login / Start with Windows).

## Architecture

| Layer | Linux | Windows 10 / 11 |
|---|---|---|
| **Windowing** | `x11rb` + `XShape` + `MIT-SHM` + `Present` (VSync) | Win32 `WS_EX_LAYERED` + `UpdateLayeredWindow` |
| **Rendering** | `tiny-skia` + `fontdue` (`Inter` / `JetBrains Mono`) | `tiny-skia` + `fontdue` (`Segoe UI` / `Consolas`) |
| **Wallpaper Blur** | GNOME `gsettings` 1/4-res blur cache | Win32 `SPI_GETDESKWALLPAPER` 1/4-res blur cache |
| **Spotify / Media** | D-Bus MPRIS (`zbus`) | WinRT SMTC (`GlobalSystemMediaTransportControls`) |
| **Volume & Controls** | PipeWire `wpctl`, `loginctl`, XDG Portal | Core Audio `IAudioEndpointVolume`, `LockWorkStation`, `ms-screenclip:` |
| **iPhone Alerts** | BlueZ 5.x BLE ANCS GATT | WinRT `UserNotificationListener` (via Microsoft Phone Link) |
| **System Tray** | `StatusNotifierItem` + `dbusmenu` | Win32 `Shell_NotifyIconW` + `HKCU\...\Run` autostart |

## Quick Start

### Windows 10 / 11

#### Option A: Download Pre-built `.exe` (GitHub Actions)
1. Open the [**Actions**](https://github.com/PATILPARTH1500/glass-assist/actions) tab on GitHub and click the latest green **Build & Release** run.
2. Download **`glass-assist-windows-x86_64`** and extract `glass-assist.exe`.
3. Double-click `glass-assist.exe` (no console window, no installer required). Right-click the system tray icon to toggle **Start with Windows**.

#### Option B: Build from Source on Windows
Requires [Rust (MSVC toolchain)](https://rustup.rs/):

```powershell
git clone https://github.com/PATILPARTH1500/glass-assist.git
cd glass-assist
cargo build --release
.\target\release\glass-assist.exe
```

### Linux (Zorin OS / Ubuntu / GNOME)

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

## Connecting iPhone Notifications

- **On Windows:** Pair your iPhone in **Microsoft Phone Link**, enable Notifications in Phone Link, and allow notification access in Windows Settings.
- **On Linux:** Pair your iPhone in **Settings → Bluetooth**, then on iPhone go to **Settings → Bluetooth → `(i)` next to your PC → Share System Notifications ON**.

## Testing

```bash
cargo test
```

## License

[MIT](LICENSE)
