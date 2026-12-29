use image::imageops::FilterType;
use std::collections::HashMap;
use std::process::Command;
use std::time::Duration;
use tokio::sync::mpsc;
use zbus::proxy::CacheProperties;
use zbus::zvariant::{OwnedValue, Value};
use zbus::{Connection, ProxyBuilder};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MediaSnapshot {
    pub player_bus: Option<String>,
    pub player_name: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub position_secs: u64,
    pub duration_secs: u64,
    pub art_url: String,
    pub art_rgba_96: Option<(u32, u32, Vec<u8>)>,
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

pub fn clear_if_vanished(state: &mut MediaSnapshot, active_names: &[String]) {
    if let Some(ref bus) = state.player_bus {
        if !active_names.iter().any(|n| n == bus) {
            *state = MediaSnapshot::default();
        }
    }
}

pub fn open_spotify() {
    if Command::new("which").arg("spotify").output().is_ok_and(|o| o.status.success()) {
        let _ = Command::new("spotify").spawn();
        return;
    }
    if Command::new("flatpak")
        .args(["info", "com.spotify.Client"])
        .output()
        .is_ok_and(|o| o.status.success())
    {
        let _ = Command::new("flatpak").args(["run", "com.spotify.Client"]).spawn();
        return;
    }
    let _ = Command::new("xdg-open").arg("https://open.spotify.com").spawn();
}

pub async fn run_mpris_loop(
    mut cmd_rx: mpsc::UnboundedReceiver<MediaCommand>,
    on_update: impl Fn(MediaSnapshot) + Send + Sync + 'static,
) {
    let Ok(conn) = Connection::session().await else {
        return;
    };

    let mut current = MediaSnapshot::default();
    let mut cached_art: Option<(String, (u32, u32, Vec<u8>))> = None;
    let mut ticker = tokio::time::interval(Duration::from_secs(2));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            _ = ticker.tick() => {
                if let Some(next) = poll_mpris(&conn, &mut cached_art).await {
                    if next != current {
                        current = next.clone();
                        on_update(next);
                    }
                } else if current.player_bus.is_some() {
                    current = MediaSnapshot::default();
                    on_update(current.clone());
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
                                let _: Result<(), _> = proxy.call(method, &()).await;
                            }
                            tokio::time::sleep(Duration::from_millis(120)).await;
                            if let Some(next) = poll_mpris(&conn, &mut cached_art).await {
                                if next != current {
                                    current = next.clone();
                                    on_update(next);
                                }
                            } else if current.player_bus.is_some() {
                                current = MediaSnapshot::default();
                                on_update(current.clone());
                            }
                        }
                    }
                }
            }
        }
    }
}

async fn poll_mpris(
    conn: &Connection,
    cached_art: &mut Option<(String, (u32, u32, Vec<u8>))>,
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
    let bus = pick_preferred_player(&names)?;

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

    // If PlaybackStatus fails (player vanished between ListNames and query), return None immediately
    let status: String = player_proxy.get_property("PlaybackStatus").await.ok()?;
    let playing = status == "Playing";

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

    let art_rgba_96 = if art_url.is_empty() {
        None
    } else if cached_art.as_ref().is_some_and(|(u, _)| u == &art_url) {
        cached_art.as_ref().map(|(_, d)| d.clone())
    } else {
        let fetched = tokio::task::spawn_blocking({
            let url = art_url.clone();
            move || load_art_96(&url)
        })
        .await
        .ok()
        .flatten();
        if let Some(ref data) = fetched {
            *cached_art = Some((art_url.clone(), data.clone()));
        }
        fetched
    };

    Some(MediaSnapshot {
        player_bus: Some(bus),
        player_name,
        title,
        artist,
        album,
        playing,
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
        resp.into_reader().take(2 * 1024 * 1024).read_to_end(&mut buf).ok()?;
        buf
    } else {
        return None;
    };

    let img = image::load_from_memory(&bytes).ok()?;
    let resized = img.resize_to_fill(96, 96, FilterType::Triangle).to_rgba8();
    Some((resized.width(), resized.height(), resized.into_raw()))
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
    }
}
