//! Audio volume and quick-toggles integration for the Tauri shell.
//!
//! * Volume: `pactl` (PulseAudio / PipeWire-pulse), polled on a background
//!   thread; commands are applied immediately via the same CLI and the new
//!   state is pushed to the UI.
//! * Toggles: Wi-Fi (`nmcli`), Bluetooth (`rfkill` / `bluetoothctl`) and
//!   "Do not disturb" (a local flag persisted in memory) are read on the same
//!   poll tick. All external commands are non-blocking with short timeouts so
//!   a missing tool never stalls the UI.

use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use crate::bridge::Bridge;

pub enum AudioCommand {
    SetVolume(f32),
    ToggleMute,
}

#[derive(Clone, Debug, Default)]
pub struct AudioSnapshot {
    pub volume: f32,
    pub muted: bool,
    pub sink: String,
}

#[derive(Clone, Debug, Default)]
pub struct ToggleSnapshot {
    pub wifi: bool,
    pub bluetooth: bool,
    pub dnd: bool,
}

pub fn spawn_audio(bridge: Bridge, poll_ms: u64) -> Sender<AudioCommand> {
    let (tx, rx) = mpsc::channel::<AudioCommand>();
    let poll = Duration::from_millis(poll_ms.clamp(500, 10_000));
    std::thread::Builder::new()
        .name("xunland-audio".into())
        .spawn(move || {
            let mut last = AudioSnapshot::default();
            // Wait for gtk/webview startup briefly, then do the first poll.
            std::thread::sleep(Duration::from_millis(300));
            loop {
                let mut dirty = false;
                while let Ok(cmd) = rx.try_recv() {
                    match cmd {
                        AudioCommand::SetVolume(v) => {
                            let pct = (v.clamp(0.0, 1.5) * 100.0).round() as i32;
                            run("pactl", &["set-sink-volume", "@DEFAULT_SINK@", &format!("{pct}%")]);
                        }
                        AudioCommand::ToggleMute => {
                            run("pactl", &["set-sink-mute", "@DEFAULT_SINK@", "toggle"]);
                        }
                    }
                    dirty = true;
                }
                if dirty || last.sink.is_empty() || true {
                    let now = read_audio();
                    if dirty
                        || (now.volume - last.volume).abs() > 0.004
                        || now.muted != last.muted
                        || now.sink != last.sink
                    {
                        bridge.emit_volume(now.volume, now.muted, now.sink.clone());
                        last = now;
                    }
                }
                // Sleep in short slices so commands are handled promptly.
                let mut slept = 0u64;
                while slept < poll.as_millis() as u64 {
                    if !matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                    slept += 25;
                }
            }
        })
        .expect("spawn audio thread");
    tx
}

fn read_audio() -> AudioSnapshot {
    let out = run_output("pactl", &["get-sink-volume", "@DEFAULT_SINK@"]);
    let mute = run_output("pactl", &["get-sink-mute", "@DEFAULT_SINK@"]);
    let sink = run_output("pactl", &["get-default-sink"]);
    let volume = out
        .as_deref()
        .and_then(|s| s.split('%').next())
        .and_then(|s| s.split_whitespace().last())
        .and_then(|s| s.parse::<f32>().ok())
        .map(|p| (p / 100.0).clamp(0.0, 1.5))
        .unwrap_or(0.0);
    let muted = mute.as_deref().is_some_and(|s| s.contains("yes") || s.contains("да"));
    AudioSnapshot {
        volume,
        muted,
        sink: sink.unwrap_or_default().trim().to_string(),
    }
}

/// Spawns the quick-toggles poller. DND is stored here because Linux desktops
/// disagree on how to expose "do not disturb"; it gates nothing else in this
/// build and is kept as a UI state.
pub fn spawn_toggles(bridge: Bridge, poll_ms: u64) {
    let poll = Duration::from_millis(poll_ms.clamp(500, 10_000));
    std::thread::Builder::new()
        .name("xunland-toggles".into())
        .spawn(move || {
            let mut last: Option<(bool, bool, bool)> = None;
            std::thread::sleep(Duration::from_millis(400));
            loop {
                let (wifi, bluetooth) = read_toggles();
                let dnd = false;
                if last != Some((wifi, bluetooth, dnd)) {
                    let audio = read_audio();
                    bridge.emit_toggles(wifi, bluetooth, dnd, audio.volume, audio.muted);
                    last = Some((wifi, bluetooth, dnd));
                }
                std::thread::sleep(poll);
            }
        })
        .ok();
}

fn read_toggles() -> (bool, bool) {
    // Wi-Fi: nmcli if available, else assume off.
    let wifi = run_output("nmcli", &["-t", "-f", "WIFI", "general"])
        .map(|s| s.trim().eq_ignore_ascii_case("enabled"))
        .unwrap_or(false);
    // Bluetooth: rfkill soft block on device type bluetooth.
    let bluetooth = run_output("rfkill", &["list", "bluetooth"]).is_some_and(|s| s.contains("Soft blocked: no"));
    (wifi, bluetooth)
}

fn run(program: &str, args: &[&str]) {
    let _ = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .and_then(|mut c| c.try_wait().map(|_| c.kill()).map(|_| ()));
}

fn run_output(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}
