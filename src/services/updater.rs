use serde::Deserialize;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use tokio::sync::mpsc;

pub const BUILD_SHA: &str = env!("GLASS_ASSIST_BUILD_SHA");
pub const UPDATE_MANIFEST_URL: &str =
    "https://github.com/PATILPARTH1500/glass-assist/releases/download/latest/update.json";

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct UpdateManifest {
    pub sha: String,
    #[serde(default)]
    pub version: String,
    pub windows_url: String,
    pub linux_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateOutcome {
    UpToDate,
    SkippedDev,
    RestartingTo(String),
    Failed(String),
}

pub fn is_newer_sha(current: &str, remote: &str) -> bool {
    let cur = current.trim();
    let rem = remote.trim();
    if cur.is_empty() || cur == "dev" || rem.is_empty() || rem == "dev" {
        return false;
    }
    !cur.eq_ignore_ascii_case(rem)
}

pub fn is_valid_executable_header(bytes: &[u8]) -> bool {
    if bytes.len() < 200_000 {
        return false;
    }
    #[cfg(target_os = "windows")]
    {
        bytes.starts_with(b"MZ")
    }
    #[cfg(not(target_os = "windows"))]
    {
        bytes.starts_with(b"\x7fELF")
    }
}

pub fn should_skip_dev_binary(exe: &Path) -> bool {
    let s = exe.to_string_lossy().replace('\\', "/");
    s.contains("/target/debug/") || s.contains("/target/release/")
}

fn sidecar_path(exe: &Path, suffix: &str) -> PathBuf {
    let mut os = exe.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

/// Remove any `.old` executable left over after a Windows self-update swap.
pub fn cleanup_old_binary() {
    if let Ok(exe) = std::env::current_exe() {
        let old = sidecar_path(&exe, ".old");
        if old.exists() {
            let _ = fs::remove_file(old);
        }
        let new_tmp = sidecar_path(&exe, ".new");
        if new_tmp.exists() {
            let _ = fs::remove_file(new_tmp);
        }
    }
}

pub fn check_and_apply_update_blocking() -> UpdateOutcome {
    let Ok(exe) = std::env::current_exe() else {
        return UpdateOutcome::Failed("current_exe unavailable".into());
    };
    if should_skip_dev_binary(&exe) {
        return UpdateOutcome::SkippedDev;
    }

    let resp = match ureq::get(UPDATE_MANIFEST_URL)
        .timeout(Duration::from_secs(10))
        .call()
    {
        Ok(r) => r,
        Err(e) => return UpdateOutcome::Failed(format!("manifest fetch: {e}")),
    };
    let raw = match resp.into_string() {
        Ok(s) => s,
        Err(e) => return UpdateOutcome::Failed(format!("manifest read: {e}")),
    };
    let manifest: UpdateManifest = match serde_json::from_str(&raw) {
        Ok(m) => m,
        Err(e) => return UpdateOutcome::Failed(format!("manifest parse: {e}")),
    };

    if !is_newer_sha(BUILD_SHA, &manifest.sha) {
        return UpdateOutcome::UpToDate;
    }

    #[cfg(target_os = "windows")]
    let download_url = manifest.windows_url.as_str();
    #[cfg(not(target_os = "windows"))]
    let download_url = manifest.linux_url.as_str();

    let bin_resp = match ureq::get(download_url)
        .timeout(Duration::from_secs(60))
        .call()
    {
        Ok(r) => r,
        Err(e) => return UpdateOutcome::Failed(format!("binary fetch: {e}")),
    };
    let mut bytes = Vec::new();
    if let Err(e) = bin_resp
        .into_reader()
        .take(50 * 1024 * 1024)
        .read_to_end(&mut bytes)
    {
        return UpdateOutcome::Failed(format!("binary read: {e}"));
    }

    if !is_valid_executable_header(&bytes) {
        return UpdateOutcome::Failed("invalid executable payload".into());
    }

    let new_path = sidecar_path(&exe, ".new");
    if let Err(e) = fs::write(&new_path, &bytes) {
        return UpdateOutcome::Failed(format!("write .new: {e}"));
    }

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&new_path, fs::Permissions::from_mode(0o755));
        if let Err(e) = fs::rename(&new_path, &exe) {
            let _ = fs::remove_file(&new_path);
            return UpdateOutcome::Failed(format!("atomic replace: {e}"));
        }
    }

    #[cfg(target_os = "windows")]
    {
        let old_path = sidecar_path(&exe, ".old");
        let _ = fs::remove_file(&old_path);
        // Windows allows renaming a running .exe; we then move .new into place and relaunch.
        if let Err(e) = fs::rename(&exe, &old_path) {
            let _ = fs::remove_file(&new_path);
            return UpdateOutcome::Failed(format!("rename running exe: {e}"));
        }
        if let Err(e) = fs::rename(&new_path, &exe) {
            let _ = fs::rename(&old_path, &exe);
            let _ = fs::remove_file(&new_path);
            return UpdateOutcome::Failed(format!("install new exe: {e}"));
        }
    }

    // Spawn the updated binary; `--after-update` tells it to wait briefly for this process to exit
    if let Err(e) = Command::new(&exe).arg("--after-update").spawn() {
        return UpdateOutcome::Failed(format!("relaunch failed: {e}"));
    }

    UpdateOutcome::RestartingTo(manifest.sha)
}

pub async fn run_updater_loop(
    mut trigger_rx: mpsc::UnboundedReceiver<()>,
    on_restart: impl Fn(String) + Send + Sync + 'static,
) {
    // Wait briefly after startup so initial UI & services settle
    tokio::time::sleep(Duration::from_secs(12)).await;

    let mut ticker = tokio::time::interval(Duration::from_secs(15 * 60));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            _ = ticker.tick() => {
                let res = tokio::task::spawn_blocking(check_and_apply_update_blocking)
                    .await
                    .unwrap_or(UpdateOutcome::UpToDate);
                if let UpdateOutcome::RestartingTo(sha) = res {
                    on_restart(sha);
                    return;
                }
            }
            Some(()) = trigger_rx.recv() => {
                let res = tokio::task::spawn_blocking(check_and_apply_update_blocking)
                    .await
                    .unwrap_or(UpdateOutcome::UpToDate);
                if let UpdateOutcome::RestartingTo(sha) = res {
                    on_restart(sha);
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_newer_sha_ignores_dev_and_same_sha() {
        assert!(!is_newer_sha("dev", "abc123456789"));
        assert!(!is_newer_sha("abc123456789", "abc123456789"));
        assert!(!is_newer_sha("abc123456789", ""));
        assert!(is_newer_sha("abc123456789", "def987654321"));
    }

    #[test]
    fn test_should_skip_dev_binary_paths() {
        assert!(should_skip_dev_binary(Path::new("/home/u/repo/target/release/glass-assist")));
        assert!(should_skip_dev_binary(Path::new(r"C:\repo\target\debug\glass-assist.exe")));
        assert!(!should_skip_dev_binary(Path::new("/home/u/.local/bin/glass-assist")));
        assert!(!should_skip_dev_binary(Path::new(r"C:\Users\u\AppData\Local\GlassAssist\glass-assist.exe")));
    }

    #[test]
    fn test_valid_executable_header_checks_magic_and_size() {
        assert!(!is_valid_executable_header(b"<html>404</html>"));
        let mut fake = vec![0u8; 250_000];
        #[cfg(target_os = "windows")]
        {
            fake[0] = b'M';
            fake[1] = b'Z';
        }
        #[cfg(not(target_os = "windows"))]
        {
            fake[0..4].copy_from_slice(b"\x7fELF");
        }
        assert!(is_valid_executable_header(&fake));
    }
}
