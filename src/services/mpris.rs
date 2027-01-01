use image::imageops::FilterType;
use std::process::Command;
use tokio::sync::mpsc;

#[derive(Debug, Clone, PartialEq)]
pub struct MediaSnapshot {
    pub player_bus: Option<String>,
    pub player_name: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub can_go_next: bool,
    pub can_go_prev: bool,
    pub position_secs: u64,
    pub duration_secs: u64,
    pub art_url: String,
    pub art_rgba_96: Option<(u32, u32, Vec<u8>)>,
}

impl Default for MediaSnapshot {
    fn default() -> Self {
        Self {
            player_bus: None,
            player_name: String::new(),
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            playing: false,
            can_go_next: true,
            can_go_prev: true,
            position_secs: 0,
            duration_secs: 0,
            art_url: String::new(),
            art_rgba_96: None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum MediaCommand {
    PlayPause,
    Next,
    Previous,
    OpenSpotify,
}

pub fn pick_preferred_player(names: &[String]) -> Option<String> {
    let mpris: Vec<&String> = names
        .iter()
        .filter(|n| n.starts_with("org.mpris.MediaPlayer2."))
        .collect();
    if let Some(sp) = mpris.iter().find(|n| n.to_lowercase().contains("spotify")) {
        return Some((*sp).clone());
    }
    mpris.first().map(|s| (*s).clone())
}

/// Prefer Spotify first; otherwise prefer an actively playing player over a paused/stopped one.
pub fn pick_best_player_with_status(candidates: &[(String, bool)]) -> Option<String> {
    if let Some((sp, _)) = candidates
        .iter()
        .find(|(n, playing)| n.to_lowercase().contains("spotify") && *playing)
    {
        return Some(sp.clone());
    }
    if let Some((sp, _)) = candidates
        .iter()
        .find(|(n, _)| n.to_lowercase().contains("spotify"))
    {
        return Some(sp.clone());
    }
    if let Some((playing_bus, _)) = candidates.iter().find(|(_, playing)| *playing) {
        return Some(playing_bus.clone());
    }
    candidates.first().map(|(n, _)| n.clone())
}

pub fn clear_if_vanished(state: &mut MediaSnapshot, active_names: &[String]) {
    if let Some(ref bus) = state.player_bus {
        if !active_names.iter().any(|n| n == bus) {
            *state = MediaSnapshot::default();
        }
    }
}

#[cfg(target_os = "linux")]
pub fn open_spotify() {
    if Command::new("which")
        .arg("spotify")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        let _ = Command::new("spotify").spawn();
        return;
    }
    if Command::new("flatpak")
        .args(["info", "com.spotify.Client"])
        .output()
        .is_ok_and(|o| o.status.success())
    {
        let _ = Command::new("flatpak")
            .args(["run", "com.spotify.Client"])
            .spawn();
        return;
    }
    let _ = Command::new("xdg-open")
        .arg("https://open.spotify.com")
        .spawn();
}

#[cfg(target_os = "windows")]
pub fn open_spotify() {
    if let Ok(appdata) = std::env::var("APPDATA") {
        let exe = std::path::PathBuf::from(appdata).join("Spotify\\Spotify.exe");
        if exe.is_file() {
            let _ = Command::new(exe).spawn();
            return;
        }
    }
    if Command::new("cmd")
        .args(["/C", "start", "", "spotify:"])
        .spawn()
        .is_ok()
    {
        return;
    }
    let _ = Command::new("cmd")
        .args(["/C", "start", "", "https://open.spotify.com"])
        .spawn();
}

#[cfg(target_os = "linux")]
mod linux_impl {
    use super::*;
    use std::collections::{HashMap, VecDeque};
    use std::time::{Duration, Instant};
    use zbus::proxy::CacheProperties;
    use zbus::zvariant::{OwnedValue, Value};
    use zbus::{Connection, ProxyBuilder};

    pub async fn run_mpris_loop(
        mut cmd_rx: mpsc::UnboundedReceiver<MediaCommand>,
        on_update: impl Fn(MediaSnapshot) + Send + Sync + 'static,
    ) {
        let Ok(conn) = Connection::session().await else {
            return;
        };

        let mut current = MediaSnapshot::default();
        let mut cached_art: Option<(String, (u32, u32, Vec<u8>))> = None;
        let mut art_inflight_url: Option<String> = None;
        let (art_tx, mut art_rx) =
            mpsc::unbounded_channel::<(String, Option<(u32, u32, Vec<u8>)>)>();

        let mut ticker = tokio::time::interval(Duration::from_secs(2));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut refresh_deadlines: VecDeque<Instant> = VecDeque::new();

        loop {
            let next_refresh = refresh_deadlines.front().copied();
            let refresh_sleep = async {
                match next_refresh {
                    Some(deadline) => {
                        let wait = deadline.saturating_duration_since(Instant::now());
                        tokio::time::sleep(wait).await;
                    }
                    None => std::future::pending::<()>().await,
                }
            };

            tokio::select! {
                _ = ticker.tick() => {
                    refresh_state(
                        &conn,
                        &mut current,
                        &cached_art,
                        &mut art_inflight_url,
                        &art_tx,
                        &on_update,
                    ).await;
                }
                _ = refresh_sleep => {
                    refresh_deadlines.pop_front();
                    let prev_key = (current.title.clone(), current.playing, current.position_secs);
                    refresh_state(
                        &conn,
                        &mut current,
                        &cached_art,
                        &mut art_inflight_url,
                        &art_tx,
                        &on_update,
                    ).await;
                    let next_key = (current.title.clone(), current.playing, current.position_secs);
                    if next_key.0 != prev_key.0 || next_key.1 != prev_key.1 {
                        refresh_deadlines.clear();
                    }
                }
                Some((url, data)) = art_rx.recv() => {
                    if art_inflight_url.as_deref() == Some(url.as_str()) {
                        art_inflight_url = None;
                    }
                    if let Some(rgba) = data {
                        cached_art = Some((url.clone(), rgba.clone()));
                        if current.art_url == url {
                            current.art_rgba_96 = Some(rgba);
                            on_update(current.clone());
                        }
                    }
                }
                Some(cmd) = cmd_rx.recv() => {
                    match cmd {
                        MediaCommand::OpenSpotify => {
                            tokio::task::spawn_blocking(open_spotify);
                        }
                        MediaCommand::PlayPause | MediaCommand::Next | MediaCommand::Previous => {
                            if let Some(ref bus) = current.player_bus {
                                let method = match cmd {
                                    MediaCommand::PlayPause => "PlayPause",
                                    MediaCommand::Next => "Next",
                                    MediaCommand::Previous => "Previous",
                                    _ => unreachable!(),
                                };
                                if let Ok(proxy) = ProxyBuilder::<zbus::Proxy<'_>>::new(&conn)
                                    .destination(bus.as_str())
                                    .unwrap()
                                    .path("/org/mpris/MediaPlayer2")
                                    .unwrap()
                                    .interface("org.mpris.MediaPlayer2.Player")
                                    .unwrap()
                                    .cache_properties(CacheProperties::No)
                                    .build()
                                    .await
                                {
                                    if let Err(e) = proxy.call::<_, _, ()>(method, &()).await {
                                        eprintln!("[glass-assist][mpris] {method} on {bus} failed: {e}");
                                    }
                                }
                                let now = Instant::now();
                                refresh_deadlines.clear();
                                refresh_deadlines.push_back(now + Duration::from_millis(120));
                                refresh_deadlines.push_back(now + Duration::from_millis(450));
                                refresh_deadlines.push_back(now + Duration::from_millis(900));
                            }
                        }
                    }
                }
            }
        }
    }

    async fn refresh_state(
        conn: &Connection,
        current: &mut MediaSnapshot,
        cached_art: &Option<(String, (u32, u32, Vec<u8>))>,
        art_inflight_url: &mut Option<String>,
        art_tx: &mpsc::UnboundedSender<(String, Option<(u32, u32, Vec<u8>)>)>,
        on_update: &(impl Fn(MediaSnapshot) + Send + Sync + 'static),
    ) {
        if let Some(mut next) = poll_mpris_fast(conn, cached_art).await {
            if !next.art_url.is_empty()
                && next.art_rgba_96.is_none()
                && art_inflight_url.as_deref() != Some(next.art_url.as_str())
            {
                let url = next.art_url.clone();
                *art_inflight_url = Some(url.clone());
                let tx = art_tx.clone();
                tokio::spawn(async move {
                    let fetched = tokio::task::spawn_blocking({
                        let u = url.clone();
                        move || load_art_96(&u)
                    })
                    .await
                    .ok()
                    .flatten();
                    let _ = tx.send((url, fetched));
                });
                if current.art_url == next.art_url {
                    next.art_rgba_96 = current.art_rgba_96.clone();
                }
            }
            if next != *current {
                *current = next.clone();
                on_update(next);
            }
        } else if current.player_bus.is_some() {
            *current = MediaSnapshot::default();
            on_update(current.clone());
        }
    }

    async fn poll_mpris_fast(
        conn: &Connection,
        cached_art: &Option<(String, (u32, u32, Vec<u8>))>,
    ) -> Option<MediaSnapshot> {
        let dbus = ProxyBuilder::<zbus::Proxy<'_>>::new(conn)
            .destination("org.freedesktop.DBus")
            .ok()?
            .path("/org/freedesktop/DBus")
            .ok()?
            .interface("org.freedesktop.DBus")
            .ok()?
            .cache_properties(CacheProperties::No)
            .build()
            .await
            .ok()?;
        let names: Vec<String> = dbus.call("ListNames", &()).await.ok()?;
        let mpris_names: Vec<String> = names
            .into_iter()
            .filter(|n| n.starts_with("org.mpris.MediaPlayer2."))
            .collect();
        if mpris_names.is_empty() {
            return None;
        }

        let bus = if mpris_names.len() == 1 {
            mpris_names[0].clone()
        } else {
            let mut candidates = Vec::with_capacity(mpris_names.len());
            for name in &mpris_names {
                let playing = if let Ok(p) = ProxyBuilder::<zbus::Proxy<'_>>::new(conn)
                    .destination(name.as_str())
                    .and_then(|b| b.path("/org/mpris/MediaPlayer2"))
                    .and_then(|b| b.interface("org.mpris.MediaPlayer2.Player"))
                {
                    if let Ok(pr) = p.cache_properties(CacheProperties::No).build().await {
                        pr.get_property::<String>("PlaybackStatus")
                            .await
                            .is_ok_and(|s| s == "Playing")
                    } else {
                        false
                    }
                } else {
                    false
                };
                candidates.push((name.clone(), playing));
            }
            pick_best_player_with_status(&candidates)?
        };

        let player_proxy = ProxyBuilder::<zbus::Proxy<'_>>::new(conn)
            .destination(bus.as_str())
            .ok()?
            .path("/org/mpris/MediaPlayer2")
            .ok()?
            .interface("org.mpris.MediaPlayer2.Player")
            .ok()?
            .cache_properties(CacheProperties::No)
            .build()
            .await
            .ok()?;

        let status: String = player_proxy.get_property("PlaybackStatus").await.ok()?;
        let playing = status == "Playing";

        let can_go_next: bool = player_proxy.get_property("CanGoNext").await.unwrap_or(true);
        let can_go_prev: bool = player_proxy.get_property("CanGoPrevious").await.unwrap_or(true);
        let pos_us: i64 = player_proxy.get_property("Position").await.unwrap_or(0);
        let meta: HashMap<String, OwnedValue> = player_proxy.get_property("Metadata").await.ok()?;

        let title = extract_string(&meta, "xesam:title").unwrap_or_default();
        let album = extract_string(&meta, "xesam:album").unwrap_or_default();
        let artist = extract_artist(&meta).unwrap_or_default();
        let art_url = extract_string(&meta, "mpris:artUrl").unwrap_or_default();
        let dur_us = extract_u64(&meta, "mpris:length").unwrap_or(0);

        let root_proxy = ProxyBuilder::<zbus::Proxy<'_>>::new(conn)
            .destination(bus.as_str())
            .ok()
            .and_then(|b| b.path("/org/mpris/MediaPlayer2").ok())
            .and_then(|b| b.interface("org.mpris.MediaPlayer2").ok())
            .map(|b| b.cache_properties(CacheProperties::No));
        let identity = if let Some(b) = root_proxy {
            if let Ok(rp) = b.build().await {
                rp.get_property::<String>("Identity").await.ok()
            } else {
                None
            }
        } else {
            None
        };
        let player_name = identity.unwrap_or_else(|| {
            bus.strip_prefix("org.mpris.MediaPlayer2.")
                .unwrap_or("Media")
                .split('.')
                .next()
                .unwrap_or("Media")
                .to_string()
        });

        let art_rgba_96 = if !art_url.is_empty()
            && cached_art.as_ref().is_some_and(|(u, _)| u == &art_url)
        {
            cached_art.as_ref().map(|(_, d)| d.clone())
        } else {
            None
        };

        Some(MediaSnapshot {
            player_bus: Some(bus),
            player_name,
            title,
            artist,
            album,
            playing,
            can_go_next,
            can_go_prev,
            position_secs: (pos_us.max(0) as u64) / 1_000_000,
            duration_secs: dur_us / 1_000_000,
            art_url,
            art_rgba_96,
        })
    }

    fn extract_string(meta: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
        let val = meta.get(key)?;
        match &**val {
            Value::Str(s) => Some(s.to_string()),
            _ => None,
        }
    }

    fn extract_artist(meta: &HashMap<String, OwnedValue>) -> Option<String> {
        let val = meta.get("xesam:artist")?;
        match &**val {
            Value::Array(arr) => {
                let parts: Vec<String> = arr
                    .iter()
                    .filter_map(|v| match v {
                        Value::Str(s) => Some(s.to_string()),
                        _ => None,
                    })
                    .collect();
                if parts.is_empty() {
                    None
                } else {
                    Some(parts.join(", "))
                }
            }
            Value::Str(s) => Some(s.to_string()),
            _ => None,
        }
    }

    fn extract_u64(meta: &HashMap<String, OwnedValue>, key: &str) -> Option<u64> {
        let val = meta.get(key)?;
        match &**val {
            Value::I64(n) if *n >= 0 => Some(*n as u64),
            Value::U64(n) => Some(*n),
            Value::I32(n) if *n >= 0 => Some(*n as u64),
            Value::U32(n) => Some(*n as u64),
            _ => None,
        }
    }

    fn load_art_96(url: &str) -> Option<(u32, u32, Vec<u8>)> {
        let bytes = if let Some(path) = url.strip_prefix("file://") {
            std::fs::read(path).ok()?
        } else if url.starts_with("http://") || url.starts_with("https://") {
            let resp = ureq::get(url).timeout(Duration::from_secs(3)).call().ok()?;
            let mut buf = Vec::new();
            use std::io::Read;
            resp.into_reader()
                .take(2 * 1024 * 1024)
                .read_to_end(&mut buf)
                .ok()?;
            buf
        } else {
            return None;
        };

        let img = image::load_from_memory(&bytes).ok()?;
        let resized = img.resize_to_fill(96, 96, FilterType::Triangle).to_rgba8();
        Some((resized.width(), resized.height(), resized.into_raw()))
    }
}

#[cfg(target_os = "windows")]
mod win_impl {
    use super::*;
    use std::collections::VecDeque;
    use std::time::{Duration, Instant};
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession,
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    };
    use windows::Storage::Streams::DataReader;

    fn friendly_win_player_name(aumid: &str) -> String {
        let low = aumid.to_lowercase();
        if low.contains("spotify") {
            "Spotify".into()
        } else if low.contains("chrome") {
            "Chrome".into()
        } else if low.contains("msedge") || low.contains("edge") {
            "Edge".into()
        } else if low.contains("firefox") {
            "Firefox".into()
        } else if low.contains("applemusic") {
            "Apple Music".into()
        } else {
            aumid
                .rsplit(['\\', '!', '.'])
                .find(|s| !s.is_empty() && !s.eq_ignore_ascii_case("exe"))
                .unwrap_or("Media")
                .to_string()
        }
    }

    fn pick_smtc_session(
        mgr: &GlobalSystemMediaTransportControlsSessionManager,
    ) -> Option<GlobalSystemMediaTransportControlsSession> {
        let sessions = mgr.GetSessions().ok()?;
        let count = sessions.Size().ok()?;
        let mut list = Vec::new();
        let mut names = Vec::new();
        for i in 0..count {
            if let Ok(s) = sessions.GetAt(i) {
                let id = s
                    .SourceAppUserModelId()
                    .map(|h| h.to_string())
                    .unwrap_or_default();
                let playing = s
                    .GetPlaybackInfo()
                    .and_then(|p| p.PlaybackStatus())
                    .is_ok_and(|st| {
                        st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing
                    });
                names.push((id, playing));
                list.push(s);
            }
        }
        let chosen_id = pick_best_player_with_status(&names)?;
        names
            .iter()
            .position(|(id, _)| id == &chosen_id)
            .and_then(|idx| list.into_iter().nth(idx))
    }

    fn poll_smtc_blocking(
        prev_art_key: &str,
        prev_art: Option<(u32, u32, Vec<u8>)>,
    ) -> Option<MediaSnapshot> {
        let mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
            .ok()?
            .get()
            .ok()?;
        let session = pick_smtc_session(&mgr)?;
        let aumid = session
            .SourceAppUserModelId()
            .map(|h| h.to_string())
            .unwrap_or_else(|_| "Media".into());
        let player_name = friendly_win_player_name(&aumid);

        let pb = session.GetPlaybackInfo().ok()?;
        let playing = pb.PlaybackStatus().is_ok_and(|st| {
            st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing
        });
        let (can_go_next, can_go_prev) = pb
            .Controls()
            .map(|c| {
                (
                    c.IsNextEnabled().unwrap_or(true),
                    c.IsPreviousEnabled().unwrap_or(true),
                )
            })
            .unwrap_or((true, true));

        let props = session.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
        let title = props.Title().map(|h| h.to_string()).unwrap_or_default();
        let artist = props.Artist().map(|h| h.to_string()).unwrap_or_default();
        let album = props.AlbumTitle().map(|h| h.to_string()).unwrap_or_default();

        let (position_secs, duration_secs) = session
            .GetTimelineProperties()
            .map(|tl| {
                let pos = tl.Position().map(|t| (t.Duration.max(0) as u64) / 10_000_000).unwrap_or(0);
                let dur = tl.EndTime().map(|t| (t.Duration.max(0) as u64) / 10_000_000).unwrap_or(0);
                (pos, dur)
            })
            .unwrap_or((0, 0));

        let art_key = format!("{aumid}|{title}|{artist}");
        let art_rgba_96 = if art_key == prev_art_key && prev_art.is_some() {
            prev_art
        } else {
            props.Thumbnail().ok().and_then(|thumb_ref| {
                let stream = thumb_ref.OpenReadAsync().ok()?.get().ok()?;
                let size = stream.Size().ok()?.min(2 * 1024 * 1024) as u32;
                if size == 0 {
                    return None;
                }
                let reader = DataReader::CreateDataReader(&stream).ok()?;
                let loaded = reader.LoadAsync(size).ok()?.get().ok()?;
                let mut buf = vec![0u8; loaded as usize];
                reader.ReadBytes(&mut buf).ok()?;
                let img = image::load_from_memory(&buf).ok()?;
                let resized = img.resize_to_fill(96, 96, FilterType::Triangle).to_rgba8();
                Some((resized.width(), resized.height(), resized.into_raw()))
            })
        };

        Some(MediaSnapshot {
            player_bus: Some(aumid),
            player_name,
            title,
            artist,
            album,
            playing,
            can_go_next,
            can_go_prev,
            position_secs,
            duration_secs,
            art_url: art_key,
            art_rgba_96,
        })
    }

    fn send_smtc_command_blocking(cmd: MediaCommand) {
        let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
            return;
        };
        let Ok(mgr) = op.get() else {
            return;
        };
        let Some(session) = pick_smtc_session(&mgr) else {
            return;
        };
        match cmd {
            MediaCommand::PlayPause => {
                if let Ok(a) = session.TryTogglePlayPauseAsync() {
                    let _ = a.get();
                }
            }
            MediaCommand::Next => {
                if let Ok(a) = session.TrySkipNextAsync() {
                    let _ = a.get();
                }
            }
            MediaCommand::Previous => {
                if let Ok(a) = session.TrySkipPreviousAsync() {
                    let _ = a.get();
                }
            }
            MediaCommand::OpenSpotify => open_spotify(),
        }
    }

    pub async fn run_mpris_loop(
        mut cmd_rx: mpsc::UnboundedReceiver<MediaCommand>,
        on_update: impl Fn(MediaSnapshot) + Send + Sync + 'static,
    ) {
        let mut current = MediaSnapshot::default();
        let mut ticker = tokio::time::interval(Duration::from_secs(2));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut refresh_deadlines: VecDeque<Instant> = VecDeque::new();

        loop {
            let next_refresh = refresh_deadlines.front().copied();
            let refresh_sleep = async {
                match next_refresh {
                    Some(deadline) => {
                        tokio::time::sleep(deadline.saturating_duration_since(Instant::now())).await;
                    }
                    None => std::future::pending::<()>().await,
                }
            };

            tokio::select! {
                _ = ticker.tick() => {
                    let key = current.art_url.clone();
                    let art = current.art_rgba_96.clone();
                    let res = tokio::task::spawn_blocking(move || poll_smtc_blocking(&key, art))
                        .await
                        .ok()
                        .flatten();
                    match res {
                        Some(next) if next != current => {
                            current = next.clone();
                            on_update(next);
                        }
                        None if current.player_bus.is_some() => {
                            current = MediaSnapshot::default();
                            on_update(current.clone());
                        }
                        _ => {}
                    }
                }
                _ = refresh_sleep => {
                    refresh_deadlines.pop_front();
                    let prev_key = (current.title.clone(), current.playing);
                    let key = current.art_url.clone();
                    let art = current.art_rgba_96.clone();
                    let res = tokio::task::spawn_blocking(move || poll_smtc_blocking(&key, art))
                        .await
                        .ok()
                        .flatten();
                    if let Some(next) = res {
                        if next != current {
                            current = next.clone();
                            on_update(next);
                        }
                        if (current.title.clone(), current.playing) != prev_key {
                            refresh_deadlines.clear();
                        }
                    }
                }
                Some(cmd) = cmd_rx.recv() => {
                    match cmd {
                        MediaCommand::OpenSpotify => {
                            tokio::task::spawn_blocking(open_spotify);
                        }
                        other => {
                            let _ = tokio::task::spawn_blocking(move || send_smtc_command_blocking(other)).await;
                            let now = Instant::now();
                            refresh_deadlines.clear();
                            refresh_deadlines.push_back(now + Duration::from_millis(120));
                            refresh_deadlines.push_back(now + Duration::from_millis(450));
                            refresh_deadlines.push_back(now + Duration::from_millis(900));
                        }
                    }
                }
            }
        }
    }
}

pub async fn run_mpris_loop(
    cmd_rx: mpsc::UnboundedReceiver<MediaCommand>,
    on_update: impl Fn(MediaSnapshot) + Send + Sync + 'static,
) {
    #[cfg(target_os = "linux")]
    linux_impl::run_mpris_loop(cmd_rx, on_update).await;

    #[cfg(target_os = "windows")]
    win_impl::run_mpris_loop(cmd_rx, on_update).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_player_priority_prefers_spotify_over_chromium() {
        let names = vec![
            "org.mpris.MediaPlayer2.chromium.instance20741".to_string(),
            "org.mpris.MediaPlayer2.spotify".to_string(),
        ];
        assert_eq!(
            pick_preferred_player(&names).as_deref(),
            Some("org.mpris.MediaPlayer2.spotify")
        );
    }

    #[test]
    fn test_best_player_prefers_actively_playing_when_no_spotify() {
        let candidates = vec![
            ("org.mpris.MediaPlayer2.vlc".to_string(), false),
            ("org.mpris.MediaPlayer2.chromium.instance1".to_string(), true),
        ];
        assert_eq!(
            pick_best_player_with_status(&candidates).as_deref(),
            Some("org.mpris.MediaPlayer2.chromium.instance1")
        );
    }

    #[test]
    fn test_mpris_reset_on_player_disconnect() {
        let mut snap = MediaSnapshot {
            player_bus: Some("org.mpris.MediaPlayer2.spotify".into()),
            player_name: "Spotify".into(),
            title: "Starboy".into(),
            playing: true,
            ..Default::default()
        };
        clear_if_vanished(&mut snap, &[]);
        assert!(snap.player_bus.is_none());
        assert!(!snap.playing);
        assert!(snap.title.is_empty());
        assert!(snap.can_go_next && snap.can_go_prev);
    }
}
