# Glass Assist

A lightweight, pure-**Rust** iPhone AssistiveTouch–style floating **Assistive Ball** for **Linux** (GNOME / Zorin OS / X11 & XWayland) and **Windows 10/11** featuring a clean **frosted white blur** theme plus an optional **Muelle Glass** crystal effect (inspired by [crafter-station/Muelle](https://github.com/crafter-station/Muelle)), **60fps VSync spring-morph transitions**, **~22 MB RAM**, and **0.0% idle CPU**.

![Glass Assist Preview](assets/preview.png)

## Highlights

- **Single Floating Assistive Ball (`64px`)** — Concentric iPhone AssistiveTouch–inspired orb with a live daily progress ring, unread iPhone notification dot, and active Spotify playback dot. Drag anywhere across single or multi-monitor setups; tap once to expand.
- **Smooth 60fps Zero-Resize Transitions** — Fixed transparent canvas with click-through (`XShape` on Linux, native `WS_EX_LAYERED` per-pixel alpha on Windows) and VSync-locked presentation (`MIT-SHM + Present` on Linux, `UpdateLayeredWindow` on Windows). Respects OS Reduced Motion settings.
- **Modular Widgets + Pop-out Desktop Cards** — Tap any tile to open it inside the hub, or click **`↗`** to detach it as an independent floating desktop card sharing the same single Rust process:
  1. **Editable Todo / Checklist** — Track daily habits (`100g Protein`, `10k Steps`, `Study Session 6 hrs`, `Gym`, `No Porn`, `8 hrs Sleep`), consecutive-day streak counter, two-step daily reset, and a `Weekly 10 km Run` tracker. Click **Edit** anytime to **add**, **rename inline**, or **delete** custom tasks (with scroll support).
  2. **Spotify / Media** — Connects automatically to Spotify Desktop or Spotify Web (Chrome/Edge/Firefox) via **MPRIS** on Linux and **Windows SMTC** (`GlobalSystemMediaTransportControls`) on Windows — zero API keys required — with album art, track/artist, progress bar, Play/Pause, crisp Prev/Next, and **Open Spotify**.
  3. **iPhone Notifications** —
     - **Linux:** Native Apple **ANCS** over Bluetooth LE via BlueZ 5.x (no iOS app or `sudo` needed).
     - **Windows:** Mirrors iPhone alerts via **Microsoft Phone Link** & Windows Notification Center (`UserNotificationListener`).
  4. **Focus Timer** — Zero-drift `25m / 50m / 60m` countdown timer that automatically credits completed study sessions to your daily `Study Session` goal.
  5. **Controls** — Precision draggable volume slider (`0–100%`, plus `150%` over-amplification on GNOME), scroll-wheel `±2%` fine control, Mute toggle, interactive Screenshot (XDG Portal on Linux / Snipping Tool `ms-screenclip:` on Windows), Lock Screen, Float on Top / Desktop toggle, Lock Ball drag toggle, and an optional **Glass Effect** switcher (**Frosted White** vs **Muelle Glass**).
  6. **System** — Lightweight live CPU %, RAM usage, battery %, and uptime (`/proc` on Linux, Win32 APIs on Windows).
- **Automatic Over-The-Air Updates** — Every push to `main` publishes a rolling [`latest`](https://github.com/PATILPARTH1500/glass-assist/releases/tag/latest) release; installed apps automatically check, download, swap, and relaunch in the background (or on demand via tray → **Check for Updates**).
- **Native System Tray** — `StatusNotifierItem` + `dbusmenu` on Linux, native `Shell_NotifyIconW` tray menu on Windows (including Start on Login / Start with Windows and Check for Updates).

---

## Installation Guide

### Windows 10 / 11

#### Option 1: Download Pre-built `glass-assist.exe` (Recommended — No Rust Required)

1. Download **`glass-assist-windows-x86_64.exe`** directly:
   - Direct link: https://github.com/PATILPARTH1500/glass-assist/releases/download/latest/glass-assist-windows-x86_64.exe
   - Or open the [**Latest Release**](https://github.com/PATILPARTH1500/glass-assist/releases/tag/latest) page (auto-updated on every push to `main`).
2. Move it to a permanent folder, for example:
   ```powershell
   %LOCALAPPDATA%\GlassAssist\glass-assist.exe
   ```
3. Double-click **`glass-assist.exe`** to launch it (it runs silently with no console window and places the floating Assistive Ball in the top-right corner).
   > If Windows SmartScreen prompts because the binary is unsigned, click **More info → Run anyway**.
4. **Automatic Updates:** Once installed, Glass Assist checks for new builds automatically on startup and every 15 minutes (or via tray → **Check for Updates**) and updates itself in place.
5. **Start with Windows (optional):** Right-click the **Glass Assist** icon in the Windows system tray and click **Toggle Start with Windows** (adds/removes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\GlassAssist`).

#### Option 2: Build from Source on Windows

**Prerequisites:**
- [Git for Windows](https://git-scm.com/download/win)
- [Rustup (MSVC toolchain)](https://rustup.rs/) with **Visual Studio C++ Build Tools** (Desktop development with C++)

**Build & Run (PowerShell):**

```powershell
git clone https://github.com/PATILPARTH1500/glass-assist.git
cd glass-assist
cargo build --release
.\target\release\glass-assist.exe
```

**Data & Uninstall (Windows):**
- State & checklist data are saved automatically to `%APPDATA%\glass-assist\state.json`.
- To uninstall: right-click the tray icon → **Toggle Start with Windows** (if enabled) → **Quit Glass Assist**, then delete `glass-assist.exe` and (optionally) `%APPDATA%\glass-assist`.

---

### Linux (Zorin OS / Ubuntu / GNOME — X11 & XWayland)

**Prerequisites:**
- Linux desktop running **X11** or **Wayland with XWayland** (tested on Zorin OS 18.2 / Ubuntu 24.04 GNOME 46)
- Zero C GUI dependencies (`sudo apt` is **not** required for GTK/Qt/Electron)
- Optional runtime tools already installed on GNOME/PipeWire desktops: `wpctl`, `loginctl`, `gsettings`, `bluez` 5.x

#### Option 1: One-Command Build & Install from Source (Recommended)

1. Install the Rust toolchain (user-local, no `sudo` needed) if you don't already have it:
   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
   source "$HOME/.cargo/env"
   ```
2. Clone the repository and run [`install.sh`](install.sh):
   ```bash
   git clone https://github.com/PATILPARTH1500/glass-assist.git
   cd glass-assist
   chmod +x install.sh
   ./install.sh
   ```
   This builds the stripped LTO release binary and installs:
   - Binary: `~/.local/bin/glass-assist`
   - App menu entry: `~/.local/share/applications/glass-assist.desktop`
   - Login autostart entry: `~/.config/autostart/glass-assist.desktop`
3. Launch Glass Assist:
   ```bash
   ~/.local/bin/glass-assist &
   ```
   Or start it in the background managed by `systemd --user`:
   ```bash
   systemd-run --user --unit=glass-assist --collect ~/.local/bin/glass-assist
   ```

#### Option 2: Download Pre-built Linux Binary (Latest Release)

1. Download **`glass-assist-linux-x86_64`** directly from the [**Latest Release**](https://github.com/PATILPARTH1500/glass-assist/releases/tag/latest):
   ```bash
   curl -fsSL https://github.com/PATILPARTH1500/glass-assist/releases/download/latest/glass-assist-linux-x86_64 \
     -o ~/.local/bin/glass-assist
   chmod +x ~/.local/bin/glass-assist
   ~/.local/bin/glass-assist &
   ```

#### Option 3: Run Directly with Cargo

```bash
git clone https://github.com/PATILPARTH1500/glass-assist.git
cd glass-assist
cargo run --release
```

**Data & Uninstall (Linux):**
- State & checklist data are saved automatically to `~/.config/glass-assist/state.json`.
- To uninstall:
  ```bash
  systemctl --user stop glass-assist.service 2>/dev/null || pkill glass-assist || true
  rm -f ~/.local/bin/glass-assist \
        ~/.local/share/applications/glass-assist.desktop \
        ~/.config/autostart/glass-assist.desktop
  # Optional: remove saved checklist history
  rm -rf ~/.config/glass-assist
  ```

---

## Connecting iPhone Notifications

### On Windows 10 / 11 (via Microsoft Phone Link)
1. Open **Microsoft Phone Link** on Windows and pair your iPhone.
2. In Phone Link settings, enable **Notifications**.
3. In Windows **Settings → System → Notifications**, ensure notifications are enabled.
4. Incoming iPhone alerts and Windows notifications will appear inside the **iPhone** widget in Glass Assist.

### On Linux (Native Bluetooth LE ANCS — No iOS App Required)
iOS sandboxes third-party Wi-Fi apps from reading system notifications, so Glass Assist uses Apple's native **ANCS** GATT service over Bluetooth Low Energy:
1. Open **Settings → Bluetooth** on your Linux PC and pair your iPhone.
2. On your iPhone, go to **Settings → Bluetooth** and tap the **`(i)`** button next to your PC's name.
3. Toggle **Share System Notifications** **ON**.
4. Live alerts will automatically stream into the **iPhone** widget in Glass Assist.

---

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

## Testing

```bash
cargo test
```

## License

[MIT](LICENSE)
