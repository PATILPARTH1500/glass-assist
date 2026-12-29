use std::collections::HashMap;
use std::fs;
use std::process::Command;
use zbus::zvariant::Value;
use zbus::{Connection, Proxy};

#[derive(Debug, Clone, Default)]
pub struct SystemSnapshot {
    pub cpu_pct: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub battery_pct: Option<u8>,
    pub uptime_str: String,
    pub volume_pct: u8,
    pub muted: bool,
}

#[derive(Debug, Clone, Copy)]
pub enum ControlAction {
    VolumeDelta(i32),
    ToggleMute,
    ScreenshotPortal,
    LockScreen,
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
    pub fn sample_proc(&mut self, prev_vol: u8, prev_muted: bool) -> SystemSnapshot {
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
            let muted = s.contains("MUTED");
            let vol = s
                .split_whitespace()
                .nth(1)
                .and_then(|v| v.parse::<f32>().ok())
                .map(|v| (v * 100.0).round().clamp(0.0, 150.0) as u8)
                .unwrap_or(50);
            return (vol, muted);
        }
    }
    (50, false)
}

pub async fn run_control_action(action: ControlAction) -> Option<(u8, bool)> {
    match action {
        ControlAction::VolumeDelta(delta) => {
            let arg = if delta >= 0 {
                format!("{}%+", delta)
            } else {
                format!("{}%-", -delta)
            };
            tokio::task::spawn_blocking(move || {
                let _ = Command::new("wpctl")
                    .args(["set-volume", "-l", "1.0", "@DEFAULT_AUDIO_SINK@", &arg])
                    .status();
                read_volume()
            })
            .await
            .ok()
        }
        ControlAction::ToggleMute => tokio::task::spawn_blocking(|| {
            let _ = Command::new("wpctl")
                .args(["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"])
                .status();
            read_volume()
        })
        .await
        .ok(),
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
}
