//! PipeWire / PulseAudio integration through `libpulse-binding`.
//!
//! Runs on a dedicated OS thread with the standard poll mainloop (the crate's
//! mainloop is `Rc`-based and not `Send`). UI commands arrive over a std channel.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use libpulse_binding as pulse;
use pulse::callbacks::ListResult;
use pulse::context::introspect::{ServerInfo, SinkInfo, SourceInfo};
use pulse::context::{Context, FlagSet, State};
use pulse::mainloop::standard::{IterateResult, Mainloop};
use pulse::volume::{ChannelVolumes, Volume, VolumeLinear};

use crate::model::{AppEvent, AudioCommand, AudioState};

struct PulseSession {
    ml: Mainloop,
    ctx: Context,
    sink_name: String,
    source_name: String,
    state: AudioState,
}

fn iterate_until(ml: &mut Mainloop, done: &AtomicBool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if done.load(Ordering::SeqCst) {
            return true;
        }
        match ml.iterate(false) {
            IterateResult::Success(n) => {
                if n == 0 {
                    if Instant::now() >= deadline {
                        return false;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            IterateResult::Quit(_) | IterateResult::Err(_) => return false,
        }
    }
}

impl PulseSession {
    fn connect(event_tx: &Sender<AppEvent>) -> Option<Self> {
        let mut ml = Mainloop::new()?;
        let mut ctx = Context::new(&ml, "xunland")?;
        ctx.connect(None, FlagSet::empty(), None);
        let deadline = Instant::now() + Duration::from_secs(3);
        while ctx.get_state() != State::Ready {
            let state = ctx.get_state();
            if matches!(state, State::Failed | State::Terminated) {
                tracing::debug!("PulseAudio connection failed ({state:?})");
                return None;
            }
            if Instant::now() >= deadline {
                tracing::debug!("PulseAudio connection timed out");
                return None;
            }
            match ml.iterate(true) {
                IterateResult::Success(_) => {}
                IterateResult::Quit(_) | IterateResult::Err(_) => return None,
            }
        }
        Some(Self {
            ml,
            ctx,
            sink_name: String::new(),
            source_name: String::new(),
            state: AudioState::default(),
        })
    }

    fn refresh(&mut self, event_tx: &Sender<AppEvent>) {
        // 1. Server info -> default sink/source names.
        let names: Arc<Mutex<(String, String)>> = Arc::new(Mutex::new((String::new(), String::new())));
        let done = Arc::new(AtomicBool::new(false));
        {
            let names = names.clone();
            let done = done.clone();
            let _op = self.ctx.introspect().get_server_info(move |info: &ServerInfo| {
                if let Ok(mut n) = names.lock() {
                    n.0 = info.default_sink_name.as_ref().map(|s| s.to_string()).unwrap_or_default();
                    n.1 = info.default_source_name.as_ref().map(|s| s.to_string()).unwrap_or_default();
                }
                done.store(true, Ordering::SeqCst);
            });
        }
        iterate_until(&mut self.ml, &done, Duration::from_millis(700));
        if let Ok(n) = names.lock() {
            self.sink_name = n.0.clone();
            self.source_name = n.1.clone();
        }
        self.state.sink_name = self.sink_name.clone();
        if self.sink_name.is_empty() {
            let _ = event_tx.send(AppEvent::Audio(self.state.clone()));
            return;
        }

        // 2. Default sink -> volume, mute, human readable description.
        let next = Arc::new(Mutex::new(self.state.clone()));
        let done = Arc::new(AtomicBool::new(false));
        {
            let next = next.clone();
            let done = done.clone();
            let sink = self.sink_name.clone();
            let mut intro = self.ctx.introspect();
            let _op = intro.get_sink_info_by_name(&sink, move |res: ListResult<&SinkInfo>| {
                if let ListResult::Item(info) = res {
                    if let Ok(mut s) = next.lock() {
                        let lin: VolumeLinear = info.volume.avg().into();
                        s.volume = lin.0.clamp(0.0, 1.5) as f32;
                        s.muted = info.mute;
                        s.sink_name = info.name.as_ref().map(|x| x.to_string()).unwrap_or_default();
                        s.sink_desc = info
                            .description
                            .as_ref()
                            .map(|x| x.to_string())
                            .unwrap_or_else(|| "Аудиовыход".into());
                    }
                }
                done.store(true, Ordering::SeqCst);
            });
        }
        iterate_until(&mut self.ml, &done, Duration::from_millis(700));

        // 3. Default source (microphone) -> volume/mute/description.
        if !self.source_name.is_empty() {
            let done = Arc::new(AtomicBool::new(false));
            let next = next.clone();
            let done_cb = done.clone();
            let source = self.source_name.clone();
            let mut intro = self.ctx.introspect();
            let _op = intro.get_source_info_by_name(&source, move |res: ListResult<&SourceInfo>| {
                if let ListResult::Item(info) = res {
                    if let Ok(mut s) = next.lock() {
                        let lin: VolumeLinear = info.volume.avg().into();
                        s.mic_volume = lin.0.clamp(0.0, 1.5) as f32;
                        s.mic_muted = info.mute;
                        s.source_desc = info
                            .description
                            .as_ref()
                            .map(|x| x.to_string())
                            .unwrap_or_else(|| "Микрофон".into());
                    }
                }
                done_cb.store(true, Ordering::SeqCst);
            });
            iterate_until(&mut self.ml, &done, Duration::from_millis(700));
        }

        if let Ok(s) = next.lock() {
            self.state = s.clone();
            let _ = event_tx.send(AppEvent::Audio(s.clone()));
        }
    }

    fn stereo(level: f32) -> ChannelVolumes {
        let mut cv = ChannelVolumes::default();
        cv.set(2, Volume::from(VolumeLinear(level.clamp(0.0, 1.0) as f64)));
        cv
    }

    fn handle_command(&mut self, cmd: AudioCommand) {
        let mut intro = self.ctx.introspect();
        match cmd {
            AudioCommand::SetVolume(v) => {
                if !self.sink_name.is_empty() {
                    let cv = Self::stereo(v);
                    let _op = intro.set_sink_volume_by_name(&self.sink_name, &cv, None);
                }
            }
            AudioCommand::ToggleMute => {
                if !self.sink_name.is_empty() {
                    let _op = intro.set_sink_mute_by_name(&self.sink_name, !self.state.muted, None);
                }
            }
            AudioCommand::SetMicVolume(v) => {
                if !self.source_name.is_empty() {
                    let cv = Self::stereo(v);
                    let _op = intro.set_source_volume_by_name(&self.source_name, &cv, None);
                }
            }
            AudioCommand::ToggleMicMute => {
                if !self.source_name.is_empty() {
                    let _op = intro.set_source_mute_by_name(&self.source_name, !self.state.mic_muted, None);
                }
            }
        }
        // Let the daemon process the request, then immediately re-read the state.
        let done = Arc::new(AtomicBool::new(false));
        iterate_until(&mut self.ml, &done, Duration::from_millis(60));
    }

    fn is_alive(&self) -> bool {
        matches!(self.ctx.get_state(), State::Ready)
    }
}

/// Spawn the PulseAudio/pipewire-pulse thread. Reconnects automatically if the sound server restarts.
pub fn spawn_audio(
    event_tx: Sender<AppEvent>,
    cmd_rx: Receiver<AudioCommand>,
    initial_timeout_ms: u64,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("xunland-audio".into())
        .spawn(move || {
            let poll = Duration::from_millis(700);
            let mut last_refresh = Instant::now() - poll;
            loop {
                let Some(mut session) = PulseSession::connect(&event_tx) else {
                    // Drain any commands so senders never block, then retry.
                    while cmd_rx.try_recv().is_ok() {}
                    std::thread::sleep(Duration::from_millis(2500));
                    continue;
                };
                let mut dirty = true;
                loop {
                    let mut got_cmd = false;
                    while let Ok(cmd) = cmd_rx.try_recv() {
                        session.handle_command(cmd);
                        got_cmd = true;
                    }
                    if got_cmd {
                        dirty = true;
                    }
                    if dirty || last_refresh.elapsed() >= poll {
                        session.refresh(&event_tx);
                        last_refresh = Instant::now();
                        dirty = false;
                    }
                    // Dispatch daemon events (volume keys, device switches) promptly.
                    match session.ml.iterate(false) {
                        IterateResult::Success(n) => {
                            if n == 0 {
                                std::thread::sleep(Duration::from_millis(15));
                            }
                        }
                        _ => break,
                    }
                    if !session.is_alive() {
                        break;
                    }
                    // A poll tick also re-reads properties, so external volume changes show up
                    // within ~0.7 s. The timeout value belongs to the OSD animation in the UI.
                    let _ = initial_timeout_ms;
                }
                tracing::debug!("PulseAudio session ended, reconnecting");
                std::thread::sleep(Duration::from_millis(1000));
            }
        })
        .expect("spawn audio thread")
}
