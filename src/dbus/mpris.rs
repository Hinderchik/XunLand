//! MPRIS2 media integration: player discovery, metadata, artwork + palette, controls and seek.
//!
//! Supported out of the box: Firefox / Zen, Chromium / Chrome, Spotify, mpv, VLC, Telegram
//! (any player that implements `org.mpris.MediaPlayer2.Player` on the session bus works).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc::UnboundedReceiver;
use url::Url;
use zbus::Connection;
use zbus::proxy::CacheProperties;
use zbus::zvariant::{ObjectPath, OwnedValue};

use crate::config::MediaConfig;
use crate::dbus::{value_as_i64, value_as_string, value_as_string_vec};
use crate::model::{AppEvent, Artwork, MediaCommand, MediaState, PlaybackStatus, PlayerSnapshot};
use crate::theme::{FALLBACK_ACCENT, decode_artwork, parse_hex, stable_hash};

const MPRIS_PREFIX: &str = "org.mpris.MediaPlayer2.";
const OBJECT_PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";
const ROOT_IFACE: &str = "org.mpris.MediaPlayer2";

/// Known browser/player bus-name suffixes worth polling even if they are momentarily idle.
const KNOWN: &[&str] = &[
    "firefox", "firefox.instance", "zen", "chromium", "chrome", "brave", "vivaldi", "spotify",
    "mpv", "vlc", "telegramdesktop", "telegram", "rhythmbox", "elisa", "clementine", "strawberry",
    "audacious", "celluloid", "haruna", "kdeconnect",
];

fn is_candidate(name: &str) -> bool {
    let Some(suffix) = name.strip_prefix(MPRIS_PREFIX) else {
        return false;
    };
    let low = suffix.to_ascii_lowercase();
    KNOWN.iter().any(|k| low == *k || low.starts_with(&format!("{k}.")) || low.starts_with(&format!("{k}:")))
        || !low.is_empty()
}

fn pretty_identity(bus: &str, identity: &str) -> String {
    if !identity.trim().is_empty() {
        return identity.trim().to_string();
    }
    let suffix = bus.strip_prefix(MPRIS_PREFIX).unwrap_or(bus).to_ascii_lowercase();
    for (needle, label) in [
        ("firefox", "Firefox"),
        ("zen", "Zen Browser"),
        ("chromium", "Chromium"),
        ("chrome", "Google Chrome"),
        ("brave", "Brave"),
        ("spotify", "Spotify"),
        ("mpv", "mpv"),
        ("vlc", "VLC"),
        ("telegram", "Telegram"),
    ] {
        if suffix.contains(needle) {
            return label.to_string();
        }
    }
    suffix
}

struct CachedArt {
    url: String,
    art: Artwork,
}

fn art_cache_path(cache_dir: &Path, url: &str) -> PathBuf {
    let mut h = Sha256::new();
    h.update(url.as_bytes());
    let digest = h.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(hex, "{b:02x}");
    }
    cache_dir.join("mpris-art").join(format!("{hex}.img"))
}

async fn fetch_bytes(url: &str, cache_dir: &Path) -> Option<Vec<u8>> {
    if url.trim().is_empty() {
        return None;
    }
    let path = art_cache_path(cache_dir, url);
    if let Ok(bytes) = std::fs::read(&path) {
        if !bytes.is_empty() {
            tracing::debug!("artwork cache hit: {}", path.display());
            return Some(bytes);
        }
    }
    let bytes = if let Some(rest) = url.strip_prefix("file://") {
        // file:// URLs may be percent-encoded and/or carry a host part.
        let local = Url::parse(url)
            .ok()
            .and_then(|u| u.to_file_path().ok())
            .unwrap_or_else(|| {
                PathBuf::from(
                    percent_encoding::percent_decode_str(rest)
                        .decode_utf8_lossy()
                        .into_owned(),
                )
            });
        match tokio::fs::read(&local).await {
            Ok(b) => Some(b),
            Err(e) => {
                // mpv sometimes emits `file://` with an absolute path already decoded, or bare paths.
                tracing::debug!("artwork file {} unreadable: {e}", local.display());
                if !url.starts_with("file://") {
                    tokio::fs::read(url).await.ok()
                } else {
                    None
                }
            }
        }
    } else if url.starts_with("http://") || url.starts_with("https://") {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(8))
            .user_agent("XunLand/0.1 (Linux Dynamic Island)")
            .build()
            .ok()?;
        match client.get(url).send().await {
            Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                Ok(b) => Some(b.to_vec()),
                Err(e) => {
                    tracing::debug!("artwork download body failed: {e}");
                    None
                }
            },
            Ok(resp) => {
                tracing::debug!("artwork HTTP {}", resp.status());
                None
            }
            Err(e) => {
                tracing::debug!("artwork download failed: {e}");
                None
            }
        }
    } else {
        tokio::fs::read(url).await.ok()
    };
    if let Some(b) = &bytes {
        if let Some(parent) = path.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        let _ = tokio::fs::write(&path, b).await;
    }
    bytes
}

async fn list_players(conn: &Connection) -> Vec<String> {
    let call = conn
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "ListNames",
            &(),
        )
        .await;
    let Ok(msg) = call else {
        return Vec::new();
    };
    let Ok(names) = msg.body().deserialize::<Vec<String>>() else {
        return Vec::new();
    };
    let mut out: Vec<String> = names
        .into_iter()
        .filter(|n| n.starts_with(MPRIS_PREFIX) && is_candidate(n))
        .collect();
    out.sort();
    out.dedup();
    out
}

struct PlayerProps {
    status: PlaybackStatus,
    metadata: HashMap<String, OwnedValue>,
    position_us: i64,
    can_next: bool,
    can_prev: bool,
    can_seek: bool,
    identity: String,
}

async fn get_players_props(conn: &Connection, bus: &str) -> Option<PlayerProps> {
    let proxy = zbus::proxy::Builder::<zbus::Proxy<'_>>::new(conn)
        .destination(bus)
        .path(OBJECT_PATH)
        .interface(PLAYER_IFACE)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()?;

    let status: String = proxy
        .get_property("PlaybackStatus")
        .await
        .unwrap_or_else(|_| "Stopped".into());
    let metadata: HashMap<String, OwnedValue> = proxy
        .get_property("Metadata")
        .await
        .unwrap_or_default();
    let position_us: i64 = proxy
        .get_property::<i64>("Position")
        .await
        .unwrap_or(0);
    let can_next = proxy.get_property::<bool>("CanGoNext").await.unwrap_or(false);
    let can_prev = proxy.get_property::<bool>("CanGoPrevious").await.unwrap_or(false);
    let can_seek = proxy.get_property::<bool>("CanSeek").await.unwrap_or(false);

    let identity = match proxy
        .get_property::<zbus::zvariant::OwnedValue>("Identity")
        .await
    {
        Ok(v) => value_as_string(&v).unwrap_or_default(),
        Err(_) => String::new(),
    };
    let _ = ROOT_IFACE;

    Some(PlayerProps {
        status: PlaybackStatus::parse(&status),
        metadata,
        position_us,
        can_next,
        can_prev,
        can_seek,
        identity,
    })
}

fn metadata_string(meta: &HashMap<String, OwnedValue>, keys: &[&str]) -> String {
    for key in keys {
        if let Some(v) = meta.get(*key) {
            if let Some(s) = value_as_string(v) {
                if !s.is_empty() {
                    return s;
                }
            }
            if let Some(list) = value_as_string_vec(v) {
                let joined = list.join(", ");
                if !joined.is_empty() {
                    return joined;
                }
            }
        }
    }
    String::new()
}

fn metadata_art_url(meta: &HashMap<String, OwnedValue>) -> String {
    let direct = metadata_string(meta, &["mpris:artUrl", "xesam:artUrl"]);
    if !direct.is_empty() {
        return direct;
    }
    // Some players expose artwork as raw bytes in `mpris:artUrl`-like custom fields or `image-data`.
    String::new()
}

fn metadata_length_us(meta: &HashMap<String, OwnedValue>) -> i64 {
    meta.get("mpris:length")
        .and_then(value_as_i64)
        .unwrap_or(0)
        .max(0)
}

fn metadata_track_id(meta: &HashMap<String, OwnedValue>) -> String {
    metadata_string(meta, &["mpris:trackid"])
}

fn metadata_texts(meta: &HashMap<String, OwnedValue>) -> (String, String, String) {
    let title = metadata_string(meta, &["xesam:title", "title", "xesam:url"]);
    let artist = metadata_string(meta, &["xesam:artist", "artist", "xesam:albumArtist"]);
    let album = metadata_string(meta, &["xesam:album", "album"]);
    (title, artist, album)
}

async fn poll_once(
    conn: &Connection,
    cache_dir: &Path,
    media_cfg: &MediaConfig,
    active_id: &mut Option<String>,
    art_cache: &mut HashMap<String, CachedArt>,
) -> MediaState {
    let names = list_players(conn).await;
    let fallback = parse_hex(&media_cfg.accent_fallback).unwrap_or(FALLBACK_ACCENT);
    let mut players: Vec<PlayerSnapshot> = Vec::new();
    let now = Instant::now();

    for bus in names {
        let Some(props) = get_players_props(conn, &bus).await else {
            continue;
        };
        let track_id = metadata_track_id(&props.metadata);
        let (title, artist, album) = metadata_texts(&props.metadata);
        let art_url = metadata_art_url(&props.metadata);
        let length_us = metadata_length_us(&props.metadata);
        if title.is_empty() && artist.is_empty() && props.status != PlaybackStatus::Playing && art_url.is_empty() {
            continue;
        }

        // Artwork: reuse cached decode while URL stays the same; evict memory of old URLs.
        let art = if art_url.is_empty() {
            art_cache.remove(&bus);
            None
        } else if let Some(cached) = art_cache.get(&bus) {
            if cached.url == art_url {
                Some(cached.art.clone())
            } else {
                load_and_decode(&art_url, cache_dir, media_cfg, fallback).await
            }
        } else {
            load_and_decode(&art_url, cache_dir, media_cfg, fallback).await
        };
        if let Some(a) = &art {
            art_cache.insert(
                bus.clone(),
                CachedArt {
                    url: art_url.clone(),
                    art: a.clone(),
                },
            );
        } else {
            art_cache.remove(&bus);
        }

        players.push(PlayerSnapshot {
            id: bus.clone(),
            identity: pretty_identity(&bus, &props.identity),
            title: if title.is_empty() { "Без названия".to_string() } else { title },
            artist,
            album,
            status: props.status,
            position_us: props.position_us.max(0),
            position_at: now,
            length_us,
            track_id,
            art_url,
            art,
            can_go_next: props.can_next,
            can_go_previous: props.can_prev,
            can_seek: props.can_seek,
        });
    }

    // Stable, meaningful ordering: preferred player, then playing, then recently used, then name.
    let preferred = media_cfg.preferred_player.trim().to_ascii_lowercase();
    players.sort_by(|a, b| {
        let key = |p: &PlayerSnapshot| -> (u8, u8, String) {
            let pref = if !preferred.is_empty()
                && p.id.to_ascii_lowercase().contains(&preferred)
            {
                0
            } else {
                1
            };
            let playing = if p.status == PlaybackStatus::Playing { 0 } else { 1 };
            (pref, playing, p.identity.to_ascii_lowercase())
        };
        key(a).cmp(&key(b))
    });

    let active = if let Some(id) = active_id.as_deref() {
        players.iter().position(|p| p.id == id).unwrap_or(0)
    } else {
        0
    };
    if let Some(p) = players.get(active) {
        *active_id = Some(p.id.clone());
    } else {
        *active_id = None;
    }

    MediaState { players, active }
}

async fn load_and_decode(
    url: &str,
    cache_dir: &Path,
    media_cfg: &MediaConfig,
    fallback: [f32; 3],
) -> Option<Artwork> {
    let bytes = tokio::time::timeout(Duration::from_secs(9), fetch_bytes(url, cache_dir))
        .await
        .ok()
        .flatten()?;
    let id = stable_hash(url);
    let size = media_cfg.artwork_size.clamp(64, 512);
    // Decoding large JPEGs is CPU-bound; keep the async reactor responsive.
    tokio::task::spawn_blocking(move || decode_artwork(&bytes, size, id, fallback).ok())
        .await
        .ok()
        .flatten()
}

async fn execute_command(conn: &Connection, bus: &str, cmd: &MediaCommand, track_id: &str) -> Result<()> {
    match cmd {
        MediaCommand::PlayPause => {
            conn.call_method(Some(bus), OBJECT_PATH, Some(PLAYER_IFACE), "PlayPause", &())
                .await
                .map_err(|e| anyhow!("PlayPause: {e}"))?;
        }
        MediaCommand::Next => {
            conn.call_method(Some(bus), OBJECT_PATH, Some(PLAYER_IFACE), "Next", &())
                .await
                .map_err(|e| anyhow!("Next: {e}"))?;
        }
        MediaCommand::Previous => {
            conn.call_method(Some(bus), OBJECT_PATH, Some(PLAYER_IFACE), "Previous", &())
                .await
                .map_err(|e| anyhow!("Previous: {e}"))?;
        }
        MediaCommand::SeekTo(us) => {
            let path = if track_id.starts_with('/') {
                track_id.to_string()
            } else {
                "/org/mpris/MediaPlayer2/TrackList/NoTrack".to_string()
            };
            let path = ObjectPath::try_from(path.as_str()).map_err(|e| anyhow!("track id: {e}"))?;
            conn.call_method(
                Some(bus),
                OBJECT_PATH,
                Some(PLAYER_IFACE),
                "SetPosition",
                &(path, *us),
            )
            .await
            .map_err(|e| anyhow!("SetPosition: {e}"))?;
        }
        MediaCommand::SelectPlayer(_) => {}
    }
    Ok(())
}

/// Spawn the MPRIS polling/command task on the tokio runtime.
pub fn spawn_mpris(
    event_tx: Sender<AppEvent>,
    mut cmd_rx: UnboundedReceiver<MediaCommand>,
    media_cfg: MediaConfig,
    cache_dir: PathBuf,
    poll_ms: u64,
    handle: &tokio::runtime::Handle,
) {
    handle.spawn(async move {
        // Active player is chosen by poll_once (preferred player first, then playing, then name).
        let mut active_id: Option<String> = None;
        let mut art_cache: HashMap<String, CachedArt> = HashMap::new();
        let mut last_state: Option<MediaState> = None;
        let mut cached_snapshots: Vec<PlayerSnapshot> = Vec::new();
        let poll = Duration::from_millis(poll_ms.clamp(250, 5000));

        loop {
            let conn = match Connection::session().await {
                Ok(c) => c,
                Err(e) => {
                    tracing::warn!("MPRIS session bus unavailable: {e}");
                    let _ = event_tx.send(AppEvent::Media(MediaState::default()));
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    continue;
                }
            };

            let mut tick = tokio::time::interval(poll);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            tick.reset();

            loop {
                tokio::select! {
                    _ = tick.tick() => {
                        let state = poll_once(&conn, &cache_dir, &media_cfg, &mut active_id, &mut art_cache).await;
                        // Remember snapshots for command execution (track id / bus name).
                        cached_snapshots = state.players.clone();
                        if media_changed(last_state.as_ref(), &state) {
                            tracing::debug!("MPRIS state changed ({} players)", state.players.len());
                        }
                        last_state = Some(state.clone());
                        if event_tx.send(AppEvent::Media(state)).is_err() {
                            return;
                        }
                    }
                    cmd = cmd_rx.recv() => {
                        let Some(cmd) = cmd else { return };
                        match &cmd {
                            MediaCommand::SelectPlayer(id) => {
                                active_id = Some(id.clone());
                                let state = poll_once(&conn, &cache_dir, &media_cfg, &mut active_id, &mut art_cache).await;
                                cached_snapshots = state.players.clone();
                                last_state = Some(state.clone());
                                let _ = event_tx.send(AppEvent::Media(state));
                            }
                            _ => {
                                let target: Option<PlayerSnapshot> = active_id
                                    .as_deref()
                                    .and_then(|id| cached_snapshots.iter().find(|p| p.id == id).cloned())
                                    .or_else(|| cached_snapshots.first().cloned());
                                if let Some(p) = target {
                                    if let Err(e) = execute_command(&conn, &p.id, &cmd, &p.track_id).await {
                                        tracing::warn!("MPRIS command failed for {}: {e}", p.id);
                                    }
                                    // Re-read soon so the UI reflects the new state without waiting a full poll.
                                    let state = poll_once(&conn, &cache_dir, &media_cfg, &mut active_id, &mut art_cache).await;
                                    cached_snapshots = state.players.clone();
                                    last_state = Some(state.clone());
                                    let _ = event_tx.send(AppEvent::Media(state));
                                }
                            }
                        }
                    }
                }
            }
        }
    });
}

fn media_changed(prev: Option<&MediaState>, next: &MediaState) -> bool {
    let Some(prev) = prev else { return true };
    if prev.active != next.active || prev.players.len() != next.players.len() {
        return true;
    }
    prev.players.iter().zip(next.players.iter()).any(|(a, b)| {
        a.id != b.id
            || a.status != b.status
            || a.title != b.title
            || a.artist != b.artist
            || a.track_id != b.track_id
            || a.art_url != b.art_url
            || a.length_us != b.length_us
    })
}
