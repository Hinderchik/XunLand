//! MPRIS media integration.
//!
//! Runs on a dedicated OS thread using the synchronous `mpris` crate (dbus-rs
//! client): polls the active player, downloads and resizes album art, extracts
//! the dominant accent colour and pushes `UiEvent::Media` snapshots to the UI.
//! Player commands arrive over a std channel.

use std::io::Read;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use mpris::{PlaybackStatus as MprisStatus, Player, PlayerFinder};
use tauri::AppHandle;
use xunland_core::config::MediaConfig;
use xunland_core::media::{MediaState, PlaybackStatus, TrackInfo};

use crate::bridge::Bridge;

pub enum MediaCommand {
    Next,
    Previous,
    PlayPause,
    SeekTo(i64),
    /// Switch to the next running player (invoked from the output/mode button).
    CyclePlayer,
}

#[derive(Clone)]
struct ArtCache {
    data_url: String,
    accent: [u8; 3],
}

struct State {
    finder: Option<PlayerFinder>,
    preferred: String,
    artwork_size: u32,
    fallback_accent: [u8; 3],
    /// Key of the last emitted snapshot (without the position).
    last_key: Option<String>,
    art: Option<ArtCache>,
    /// Key of the track the cached artwork belongs to.
    art_key: String,
}

impl State {
    fn pick_player(&self) -> Option<Player> {
        let finder = self.finder.as_ref()?;
        if !self.preferred.is_empty() {
            if let Ok(p) = finder.find_by_name(&self.preferred) {
                return Some(p);
            }
            if let Ok(all) = finder.find_all() {
                for p in all {
                    if p.bus_name_trimmed()
                        .to_lowercase()
                        .contains(&self.preferred.to_lowercase())
                    {
                        return Some(p);
                    }
                }
            }
        }
        finder.find_active().ok()
    }
}

pub fn spawn_media(bridge: Bridge, cfg: MediaConfig, _app: &AppHandle) -> anyhow::Result<Sender<MediaCommand>> {
    let (tx, rx) = mpsc::channel::<MediaCommand>();
    let fallback_accent = parse_hex(&cfg.accent_fallback).unwrap_or([120, 140, 255]);
    let preferred = cfg.preferred_player.clone();
    let artwork_size = cfg.artwork_size;
    let poll = Duration::from_millis(cfg.position_poll_ms.max(250));
    std::thread::Builder::new()
        .name("xunland-media".into())
        .spawn(move || {
            // `PlayerFinder`/`Player` hold Rc internally, so create them on
            // the thread that uses them.
            let state = State {
                finder: PlayerFinder::new().ok(),
                preferred,
                artwork_size,
                fallback_accent,
                last_key: None,
                art: None,
                art_key: String::new(),
            };
            media_loop(bridge, rx, state, poll);
        })
        .expect("spawn media thread");
    Ok(tx)
}

fn media_loop(bridge: Bridge, rx: Receiver<MediaCommand>, mut state: State, poll: Duration) {
    let mut last_pos_poll = Instant::now() - poll;
    let mut pending: Option<MediaCommand> = None;

    loop {
        // Handle any commands that arrived while sleeping.
        let mut cmd = pending.take();
        loop {
            match rx.try_recv() {
                Ok(next) => {
                    if cmd.is_some() {
                        handle_command(&mut state, cmd.take().unwrap());
                    }
                    cmd = Some(next);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        if let Some(c) = cmd {
            handle_command(&mut state, c);
        }

        let need_pos = last_pos_poll.elapsed() >= poll;
        let snapshot = poll_player(&mut state, need_pos);
        if need_pos {
            last_pos_poll = Instant::now();
        }
        if let Some(snap) = snapshot {
            bridge.emit_media(snap);
        }

        // Sleep in short slices so commands are handled promptly.
        for _ in 0..10 {
            match rx.try_recv() {
                Ok(c) => {
                    pending = Some(c);
                    break;
                }
                Err(TryRecvError::Empty) => std::thread::sleep(Duration::from_millis(20)),
                Err(TryRecvError::Disconnected) => return,
            }
        }
    }
}

fn handle_command(state: &mut State, cmd: MediaCommand) {
    match cmd {
        MediaCommand::CyclePlayer => {
            cycle_player(state);
            // Force a fresh snapshot on the next tick.
            state.last_key = None;
            return;
        }
        _ => {}
    }
    let Some(player) = state.pick_player() else {
        return;
    };
    let res = match cmd {
        MediaCommand::Next => player.next(),
        MediaCommand::Previous => player.previous(),
        MediaCommand::PlayPause => player.play_pause(),
        MediaCommand::SeekTo(us) => {
            seek_to(&player, us.max(0) as u64);
            Ok(())
        }
        MediaCommand::CyclePlayer => Ok(()),
    };
    if let Err(e) = res {
        tracing::debug!("media command failed: {e}");
    }
}

/// Seeks through the standard MPRIS `Seek` method, which works for players
/// that do not expose a track id (`SetPosition` needs one).
fn seek_to(player: &Player, position_us: u64) {
    let res = (|| -> Result<(), mpris::DBusError> {
        let current = player.get_position_in_microseconds().unwrap_or(0);
        let offset = position_us as i64 - current as i64;
        player.seek(offset)
    })();
    if let Err(e) = res {
        tracing::debug!("seek failed: {e}");
    }
}

fn cycle_player(state: &mut State) {
    let Some(finder) = state.finder.as_ref() else { return };
    let Ok(players) = finder.find_all() else { return };
    if players.is_empty() {
        return;
    }
    let names: Vec<String> = players.iter().map(|p| p.bus_name_trimmed().to_string()).collect();
    let cur = names
        .iter()
        .position(|n| n.eq_ignore_ascii_case(&state.preferred))
        .unwrap_or(0);
    state.preferred = names[(cur + 1) % names.len()].clone();
}

fn poll_player(state: &mut State, need_pos: bool) -> Option<MediaState> {
    let player = state.pick_player()?;
    let meta = player.get_metadata().ok()?;
    let status = player.get_playback_status().ok()?;
    let title = meta.title().unwrap_or("").to_string();
    let artist = meta.artists().map(|v| v.join(", ")).unwrap_or_default();
    let album = meta.album_name().unwrap_or("").to_string();
    let length_us = meta.length_in_microseconds().unwrap_or(0) as i64;
    let art_url = meta.art_url().unwrap_or("").to_string();
    let can_next = player.can_go_next().unwrap_or(false);
    let can_prev = player.can_go_previous().unwrap_or(false);
    let can_seek = player.can_seek().unwrap_or(false);

    let key = format!(
        "{}|{}|{}|{}|{:?}|{}|{}|{can_next}|{can_prev}|{can_seek}",
        player.bus_name(),
        title,
        artist,
        album,
        status,
        length_us,
        art_url
    );

    // Re-read artwork only when the track (or the configured size) changed.
    if state.art_key != key {
        state.art = if art_url.is_empty() {
            None
        } else {
            load_art(&art_url, state.artwork_size)
        };
        state.art_key = key.clone();
    }

    if state.last_key.as_deref() == Some(key.as_str()) && !need_pos {
        return None;
    }
    state.last_key = Some(key);

    let (art_data_url, accent_rgb) = match &state.art {
        Some(art) => (art.data_url.clone(), art.accent),
        None => (String::new(), state.fallback_accent),
    };

    let position_us = player
        .get_position_in_microseconds()
        .map(|v| v as i64)
        .unwrap_or(0);

    let track = TrackInfo {
        player: player.bus_name().to_string(),
        identity: player.identity().to_string(),
        title,
        artist,
        album,
        status: match status {
            MprisStatus::Playing => PlaybackStatus::Playing,
            MprisStatus::Paused => PlaybackStatus::Paused,
            MprisStatus::Stopped => PlaybackStatus::Stopped,
        },
        position_us,
        length_us,
        can_next,
        can_prev,
        can_seek,
        art_data_url,
        accent_rgb,
    };

    Some(MediaState { track: Some(track), has_player: true })
}

/// Download (http/https) or decode (file://) artwork, resize it and extract a
/// dominant colour. `None` when the artwork is unavailable.
fn load_art(url: &str, size: u32) -> Option<ArtCache> {
    let bytes = if let Some(path) = url.strip_prefix("file://") {
        std::fs::read(percent_decode(path)).ok()?
    } else if url.starts_with("http://") || url.starts_with("https://") {
        let resp = ureq::get(url).call().ok()?;
        let mut buf = Vec::new();
        resp.into_body()
            .into_reader()
            .take(8 * 1024 * 1024)
            .read_to_end(&mut buf)
            .ok()?;
        buf
    } else {
        return None;
    };

    let img = image::load_from_memory(&bytes).ok()?;
    let thumb = img.thumbnail(size.max(32), size.max(32)).to_rgba8();
    let (w, h) = thumb.dimensions();
    let accent = palette_from_rgba(&thumb, [120, 140, 255]);

    let mut png_bytes = Vec::new();
    {
        let mut cursor = std::io::Cursor::new(&mut png_bytes);
        let enc = image::codecs::png::PngEncoder::new(&mut cursor);
        use image::ImageEncoder;
        enc.write_image(thumb.as_raw(), w, h, image::ExtendedColorType::Rgba8).ok()?;
    }
    let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &png_bytes);
    let data_url = format!("data:image/png;base64,{b64}");
    Some(ArtCache { data_url, accent })
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push(((h << 4) | l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_hex(hex: &str) -> Option<[u8; 3]> {
    let h = hex.trim().trim_start_matches('#');
    let parse = |s: &str| u8::from_str_radix(s, 16).ok();
    match h.len() {
        6 => Some([parse(&h[0..2])?, parse(&h[2..4])?, parse(&h[4..6])?]),
        _ => None,
    }
}

/// Saturation-weighted colour buckets: picks a readable dominant accent.
pub fn palette_from_rgba(rgba: &image::RgbaImage, fallback: [u8; 3]) -> [u8; 3] {
    use std::collections::HashMap;
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return fallback;
    }
    let step = ((w.max(h) / 32).max(1)) as usize;
    let mut buckets: HashMap<(u8, u8, u8), (f64, f64, f64, f64)> = HashMap::new();
    for y in (0..h).step_by(step) {
        for x in (0..w).step_by(step) {
            let p = rgba.get_pixel(x, y).0;
            if p[3] < 100 {
                continue;
            }
            let (r, g, b) = (p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0);
            let mx = r.max(g).max(b);
            let mn = r.min(g).min(b);
            let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let sat = if mx > 0.001 { (mx - mn) / mx } else { 0.0 };
            let mid = (1.0 - (lum - 0.48).abs() * 1.5).clamp(0.08, 1.0);
            let weight = ((sat * 0.85 + 0.15) * mid).powf(1.4) as f64 + 0.001;
            let key = (p[0] / 24, p[1] / 24, p[2] / 24);
            let e = buckets.entry(key).or_insert((0.0, 0.0, 0.0, 0.0));
            e.0 += r as f64 * weight;
            e.1 += g as f64 * weight;
            e.2 += b as f64 * weight;
            e.3 += weight;
        }
    }
    let mut scored: Vec<(f64, [f32; 3])> = buckets
        .into_values()
        .filter(|(_, _, _, w)| *w > 0.0)
        .map(|(r, g, b, w)| (w.sqrt(), [(r / w) as f32, (g / w) as f32, (b / w) as f32]))
        .collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    for (_, c) in scored {
        // Normalise very dark picks so the accent stays readable on obsidian.
        let lum = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let c = if lum < 0.16 {
            [c[0] * 0.75 + 0.25, c[1] * 0.75 + 0.25, c[2] * 0.75 + 0.25]
        } else {
            c
        };
        let rgb = [
            (c[0].clamp(0.0, 1.0) * 255.0) as u8,
            (c[1].clamp(0.0, 1.0) * 255.0) as u8,
            (c[2].clamp(0.0, 1.0) * 255.0) as u8,
        ];
        if rgb.iter().map(|v| *v as u32).sum::<u32>() > 150 {
            return rgb;
        }
    }
    fallback
}
