use std::collections::HashMap;
use std::fs;
use std::process::Command;
use tokio::sync::mpsc;
use zbus::zvariant::Value;
use zbus::{Connection, Proxy};

#[derive(Debug, Clone)]
pub struct SystemSnapshot {
    pub cpu_pct: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub battery_pct: Option<u8>,
    pub uptime_str: String,
    pub volume_pct: u8,
    pub muted: bool,
    pub max_volume_pct: u8,
}

impl Default for SystemSnapshot {
    fn default() -> Self {
        Self {
            cpu_pct: 0.0,
            ram_used_gb: 0.0,
            ram_total_gb: 0.0,
            battery_pct: None,
            uptime_str: String::new(),
            volume_pct: 50,
            muted: false,
            max_volume_pct: 100,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum ControlAction {
    VolumeDelta(i32),
    SetVolume(u8),
    ToggleMute,
    ScreenshotPortal,
    LockScreen,
}

#[derive(Debug, Clone, Copy)]
pub enum VolumeCommand {
    Refresh,
    Delta(i32),
    SetExact(u8),
    ToggleMute,
}

/// Convert a pointer X coordinate over a slider track `[bar_x, bar_x + bar_w]`
/// into an exact clamped volume percentage `0..=max_pct`.
pub fn slider_x_to_volume_pct(x: f32, bar_x: f32, bar_w: f32, max_pct: u8) -> u8 {
    if bar_w <= 1.0 {
        return 0;
    }
    let frac = ((x - bar_x) / bar_w).clamp(0.0, 1.0);
    (frac * max_pct as f32).round().clamp(0.0, max_pct as f32) as u8
}

/// Parse `wpctl get-volume @DEFAULT_AUDIO_SINK@` output (e.g. `Volume: 0.83` or `Volume: 0.40 [MUTED]`).
pub fn parse_wpctl_volume(output: &str) -> Option<(u8, bool)> {
    let line = output.lines().next()?.trim();
    let muted = line.contains("MUTED");
    let raw = line.split_whitespace().nth(1)?.parse::<f32>().ok()?;
    let pct = (raw * 100.0).round().clamp(0.0, 150.0) as u8;
    Some((pct, muted))
}

pub fn query_max_volume_pct() -> u8 {
    let Ok(out) = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.sound", "allow-volume-above-100-percent"])
        .output()
    else {
        return 100;
    };
    if out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "true" {
        150
    } else {
        100
    }
}

pub fn parse_proc_meminfo(content: &str) -> (f32, f32) {
    let mut total_kb = 0u64;
    let mut avail_kb = 0u64;
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kb = rest.split_whitespace().next().and_then(|s| s.parse().ok()).unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail_kb = rest.split_whitespace().next().and_then(|s| s.parse().ok()).unwrap_or(0);
        }
    }
    let total_gb = total_kb as f32 / (1024.0 * 1024.0);
    let used_gb = total_kb.saturating_sub(avail_kb) as f32 / (1024.0 * 1024.0);
    (used_gb, total_gb)
}

pub fn parse_proc_stat_cpu(content: &str) -> Option<(u64, u64)> {
    let first = content.lines().next()?;
    let mut parts = first.split_whitespace();
    if parts.next()? != "cpu" {
        return None;
    }
    let vals: Vec<u64> = parts.filter_map(|s| s.parse::<u64>().ok()).collect();
    if vals.len() < 4 {
        return None;
    }
    let total: u64 = vals.iter().sum();
    let idle = vals[3] + vals.get(4).copied().unwrap_or(0);
    Some((total, idle))
}

pub struct SystemSampler {
    prev_cpu: Option<(u64, u64)>,
}

impl SystemSampler {
    pub fn new() -> Self {
        let prev = fs::read_to_string("/proc/stat")
            .ok()
            .and_then(|s| parse_proc_stat_cpu(&s));
        Self { prev_cpu: prev }
    }

    /// Pure `/proc` and `/sys` sample — zero subprocesses, safe for the main UI thread.
    pub fn sample_proc(&mut self, prev_vol: u8, prev_muted: bool, max_vol: u8) -> SystemSnapshot {
        let cpu_pct = if let Ok(raw) = fs::read_to_string("/proc/stat") {
            if let Some((tot, idle)) = parse_proc_stat_cpu(&raw) {
                let pct = if let Some((pt, pi)) = self.prev_cpu {
                    let dt = tot.saturating_sub(pt);
                    let di = idle.saturating_sub(pi);
                    if dt > 0 {
                        ((dt.saturating_sub(di)) as f32 / dt as f32 * 100.0).clamp(0.0, 100.0)
                    } else {
                        0.0
                    }
                } else {
                    0.0
                };
                self.prev_cpu = Some((tot, idle));
                pct
            } else {
                0.0
            }
        } else {
            0.0
        };

        let (ram_used_gb, ram_total_gb) = fs::read_to_string("/proc/meminfo")
            .map(|s| parse_proc_meminfo(&s))
            .unwrap_or((0.0, 0.0));

        let battery_pct = read_battery_pct();
        let uptime_str = read_uptime_str();

        SystemSnapshot {
            cpu_pct,
            ram_used_gb,
            ram_total_gb,
            battery_pct,
            uptime_str,
            volume_pct: prev_vol,
            muted: prev_muted,
            max_volume_pct: max_vol,
        }
    }
}

fn read_battery_pct() -> Option<u8> {
    let entries = fs::read_dir("/sys/class/power_supply").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("BAT") {
            let cap_path = entry.path().join("capacity");
            if let Ok(s) = fs::read_to_string(cap_path) {
                if let Ok(v) = s.trim().parse::<u8>() {
                    return Some(v.min(100));
                }
            }
        }
    }
    None
}

fn read_uptime_str() -> String {
    let Ok(raw) = fs::read_to_string("/proc/uptime") else {
        return "—".into();
    };
    let secs = raw
        .split_whitespace()
        .next()
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0) as u64;
    let hours = secs / 3600;
    let mins = (secs % 3600) / 60;
    if hours > 0 {
        format!("{hours}h {mins:02}m")
    } else {
        format!("{mins}m")
    }
}

pub fn read_volume() -> (u8, bool) {
    if let Ok(out) = Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout);
            if let Some(parsed) = parse_wpctl_volume(&s) {
                return parsed;
            }
        }
    }
    (50, false)
}

fn apply_volume_exact(pct: u8, max_pct: u8) -> (u8, bool) {
    let clamped = pct.min(max_pct);
    let val = format!("{:.2}", clamped as f32 / 100.0);
    let limit = format!("{:.2}", max_pct as f32 / 100.0);
    if clamped > 0 {
        let _ = Command::new("wpctl")
            .args(["set-mute", "@DEFAULT_AUDIO_SINK@", "0"])
            .status();
    }
    let _ = Command::new("wpctl")
        .args(["set-volume", "-l", &limit, "@DEFAULT_AUDIO_SINK@", &val])
        .status();
    read_volume()
}

/// Serialized volume worker: eliminates concurrent `wpctl` races on rapid clicks
/// and coalesces high-rate slider drags into the latest exact target percentage.
pub async fn run_volume_worker(
    mut rx: mpsc::UnboundedReceiver<VolumeCommand>,
    on_update: impl Fn(u8, bool, u8) + Send + Sync + 'static,
) {
    let max_vol = tokio::task::spawn_blocking(query_max_volume_pct)
        .await
        .unwrap_or(100);
    let (v0, m0) = tokio::task::spawn_blocking(read_volume)
        .await
        .unwrap_or((50, false));
    let mut max_pct = max_vol.max(if v0 > 100 { 150 } else { 100 });
    on_update(v0, m0, max_pct);

    while let Some(first) = rx.recv().await {
        // Coalesce burst of queued commands (e.g. slider drag or rapid +/- taps)
        let mut pending = first;
        let mut acc_delta: i32 = match first {
            VolumeCommand::Delta(d) => d,
            _ => 0,
        };
        let mut saw_non_delta = !matches!(first, VolumeCommand::Delta(_));

        while let Ok(next) = rx.try_recv() {
            match next {
                VolumeCommand::Delta(d) if !saw_non_delta => {
                    acc_delta += d;
                    pending = VolumeCommand::Delta(acc_delta);
                }
                VolumeCommand::SetExact(p) => {
                    saw_non_delta = true;
                    pending = VolumeCommand::SetExact(p);
                }
                VolumeCommand::ToggleMute => {
                    saw_non_delta = true;
                    pending = VolumeCommand::ToggleMute;
                }
                VolumeCommand::Refresh => {
                    if !saw_non_delta && acc_delta == 0 {
                        pending = VolumeCommand::Refresh;
                    }
                }
                VolumeCommand::Delta(d) => {
                    acc_delta = d;
                    saw_non_delta = false;
                    pending = VolumeCommand::Delta(d);
                }
            }
        }

        let (vol, muted, new_max) = tokio::task::spawn_blocking(move || match pending {
            VolumeCommand::Refresh => {
                let m = query_max_volume_pct();
                let (v, mu) = read_volume();
                (v, mu, m.max(if v > 100 { 150 } else { 100 }))
            }
            VolumeCommand::SetExact(target) => {
                let (v, mu) = apply_volume_exact(target, max_pct);
                (v, mu, max_pct)
            }
            VolumeCommand::Delta(delta) => {
                let (cur, _was_muted) = read_volume();
                let target = (cur as i32 + delta).clamp(0, max_pct as i32) as u8;
                let (v, mu) = apply_volume_exact(target, max_pct);
                (v, mu, max_pct)
            }
            VolumeCommand::ToggleMute => {
                let _ = Command::new("wpctl")
                    .args(["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"])
                    .status();
                let (v, mu) = read_volume();
                (v, mu, max_pct)
            }
        })
        .await
        .unwrap_or((50, false, max_pct));

        max_pct = new_max;
        on_update(vol, muted, max_pct);
    }
}

pub async fn run_control_action(action: ControlAction) -> Option<(u8, bool)> {
    match action {
        ControlAction::LockScreen => {
            let _ = tokio::task::spawn_blocking(|| {
                let _ = Command::new("loginctl").arg("lock-session").spawn();
            })
            .await;
            None
        }
        ControlAction::ScreenshotPortal => {
            let _ = trigger_screenshot_portal().await;
            None
        }
        ControlAction::VolumeDelta(_) | ControlAction::SetVolume(_) | ControlAction::ToggleMute => {
            None
        }
    }
}

pub async fn query_volume_async() -> (u8, bool) {
    tokio::task::spawn_blocking(read_volume)
        .await
        .unwrap_or((50, false))
}

async fn trigger_screenshot_portal() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let conn = Connection::session().await?;
    let proxy = Proxy::new(
        &conn,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Screenshot",
    )
    .await?;
    let mut opts: HashMap<&str, Value<'_>> = HashMap::new();
    opts.insert("interactive", Value::Bool(true));
    let _: zbus::zvariant::OwnedObjectPath = proxy.call("Screenshot", &("", opts)).await?;
    Ok(())
}

pub async fn send_desktop_notification(title: &str, body: &str) {
    let Ok(conn) = Connection::session().await else {
        return;
    };
    let Ok(proxy) = Proxy::new(
        &conn,
        "org.freedesktop.Notifications",
        "/org/freedesktop/Notifications",
        "org.freedesktop.Notifications",
    )
    .await
    else {
        return;
    };
    let actions: Vec<&str> = Vec::new();
    let hints: HashMap<&str, Value<'_>> = HashMap::new();
    let _: Result<u32, _> = proxy
        .call(
            "Notify",
            &("Glass Assist", 0u32, "emblem-default", title, body, actions, hints, 5000i32),
        )
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_proc_meminfo_and_stat_parser() {
        let mem = "MemTotal:       16384000 kB\nMemFree:         2000000 kB\nMemAvailable:    8192000 kB\n";
        let (used, total) = parse_proc_meminfo(mem);
        assert!((total - 15.625).abs() < 0.05, "total={total}");
        assert!((used - 7.8125).abs() < 0.05, "used={used}");

        let stat = "cpu  100 20 30 850 0 0 0 0 0 0\ncpu0 50 10 15 425\n";
        let (total_jiffies, idle_jiffies) = parse_proc_stat_cpu(stat).unwrap();
        assert_eq!(total_jiffies, 1000);
        assert_eq!(idle_jiffies, 850);
    }

    #[test]
    fn test_wpctl_volume_parser_handles_normal_muted_and_overamp() {
        assert_eq!(parse_wpctl_volume("Volume: 0.83\n"), Some((83, false)));
        assert_eq!(parse_wpctl_volume("Volume: 0.40 [MUTED]\n"), Some((40, true)));
        assert_eq!(parse_wpctl_volume("Volume: 1.50\n"), Some((150, false)));
        assert_eq!(parse_wpctl_volume("Volume: 1.53\n"), Some((150, false)));
        assert_eq!(parse_wpctl_volume("Volume: 0.00\n"), Some((0, false)));
    }

    #[test]
    fn test_slider_x_to_volume_pct_is_pixel_accurate() {
        assert_eq!(slider_x_to_volume_pct(48.0, 48.0, 264.0, 100), 0);
        assert_eq!(slider_x_to_volume_pct(180.0, 48.0, 264.0, 100), 50);
        assert_eq!(slider_x_to_volume_pct(312.0, 48.0, 264.0, 100), 100);
        // Over-amplification (150% max): 2/3 along bar = 100%
        assert_eq!(slider_x_to_volume_pct(48.0 + 176.0, 48.0, 264.0, 150), 100);
        assert_eq!(slider_x_to_volume_pct(48.0 + 264.0, 48.0, 264.0, 150), 150);
        // Clamping beyond track edges
        assert_eq!(slider_x_to_volume_pct(0.0, 48.0, 264.0, 100), 0);
        assert_eq!(slider_x_to_volume_pct(999.0, 48.0, 264.0, 150), 150);
    }
}
