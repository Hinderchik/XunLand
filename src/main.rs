//! XunLand — ультра-плавный Dynamic Island для Wayland (layer-shell).

mod audio;
mod cli;
mod config;
mod dbus;
mod ipc;
mod model;
mod physics;
mod render;
mod system;
mod theme;
mod ui;
mod wm;

use std::path::Path;
use std::sync::mpsc;

use anyhow::Context;
use clap::Parser;
use gio::prelude::*;

use crate::cli::Cli;
use crate::model::{AppEvent, AudioCommand, MediaCommand, WmCommand};
use crate::ui::UiDeps;

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    // --print-config: show where the config lives and the default contents.
    if cli.print_config {
        println!("# {}", config::config_path().display());
        print!("{}", config::DEFAULT_CONFIG_TOML);
        return Ok(());
    }

    // --toggle: poke a running instance through the Unix socket and exit.
    if cli.toggle {
        match ipc::send_toggle() {
            Ok(()) => return Ok(()),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
    }

    // ------------------------------------------------------------------
    // Configuration
    // ------------------------------------------------------------------
    let config_path = cli.config.clone().unwrap_or_else(config::config_path);
    let mut cfg = config::load_or_create(&config_path)
        .with_context(|| format!("не удалось загрузить конфиг {}", config_path.display()))?;
    if let Some(side) = cli.side {
        cfg.general.side = side;
    }
    cfg = cfg.sanitized();

    // Logging (RUST_LOG=debug for details).
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("xunland=info,warn"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();

    // ------------------------------------------------------------------
    // Tokio runtime + background services
    // ------------------------------------------------------------------
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("xunland-async")
        .enable_all()
        .build()
        .context("не удалось запустить tokio runtime")?;
    let handle = rt.handle().clone();
    // Let synchronous setup construct tokio resources (e.g. `UnixListener::bind` in IPC)
    // inside the runtime context. Dropped before the blocking `block_on` below.
    let rt_entered = rt.enter();

    let (event_tx, event_rx) = mpsc::channel::<AppEvent>();

    // IPC listener for `xunland --toggle`.
    let socket_path = Path::new(ipc::SOCKET_PATH);
    let _socket_guard = match ipc::spawn_listener(socket_path, event_tx.clone(), &handle) {
        Ok(g) => Some(g),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };

    // Config hot reload.
    config::spawn_watcher(config_path.clone(), event_tx.clone());

    // PulseAudio / PipeWire-pulse.
    let (audio_tx, audio_rx) = mpsc::channel::<AudioCommand>();
    if cfg.modules.audio {
        let timeout = cfg.timing.audio_timeout_ms;
        let _ = audio::spawn_audio(event_tx.clone(), audio_rx, timeout);
    } else {
        // Keep the receiver alive (so sends from the UI never fail) but drop commands.
        drop(audio_rx);
    }

    // MPRIS media players.
    let (media_tx, media_rx) = tokio::sync::mpsc::unbounded_channel::<MediaCommand>();
    if cfg.modules.media {
        dbus::mpris::spawn_mpris(
            event_tx.clone(),
            media_rx,
            cfg.media.clone(),
            config::cache_dir(),
            cfg.timing.media_position_poll_ms,
            &handle,
        );
    } else {
        drop(media_rx);
    }

    // Window manager backend (KWin / Hyprland / Sway) — detect once before the UI starts.
    drop(rt_entered);
    let (wm_tx, wm_rx) = tokio::sync::mpsc::unbounded_channel::<WmCommand>();
    if cfg.modules.workspaces || cfg.general.hide_fullscreen {
        match rt.block_on(wm::detect(cfg.wm.backend)) {
            Some(backend) => wm::spawn_wm(backend, event_tx.clone(), wm_rx, &handle),
            None => {
                tracing::warn!("оконный менеджер не распознан: рабочие столы и fullscreen-детект отключены");
                drop(wm_rx);
            }
        }
    } else {
        drop(wm_rx);
    }

    // Hardware monitor.
    if cfg.modules.system {
        system::spawn_system(event_tx.clone(), cfg.timing.system_poll_ms, &handle);
    }
    if cfg.modules.gpu {
        system::spawn_gpu(event_tx.clone());
    }

    // UPower battery + BlueZ bluetooth.
    if cfg.modules.battery {
        dbus::upower::spawn_upower(event_tx.clone(), &handle);
    }
    if cfg.modules.bluetooth {
        dbus::bluetooth::spawn_bluetooth(&cfg.modules, event_tx.clone(), &handle);
    }

    // Freedesktop notifications (monitor or daemon mode).
    if cfg.modules.notifications {
        dbus::notifications::spawn_notifications(&cfg.notifications, event_tx.clone(), &handle);
    }

    // ------------------------------------------------------------------
    // GTK4 / libadwaita
    // ------------------------------------------------------------------
    if let Err(e) = adw::init() {
        anyhow::bail!("не удалось инициализировать GTK/libadwaita: {e}");
    }
    if !gtk4_layer_shell::is_supported() {
        anyhow::bail!(
            "композитор не поддерживает zwlr_layer_shell_v1. XunLand работает на KDE Plasma 6 (Wayland), Hyprland и Sway."
        );
    }

    let app = gtk::Application::new(
        Some("org.xunkal1.XunLand"),
        gio::ApplicationFlags::NON_UNIQUE,
    );

    let event_rx = std::cell::RefCell::new(Some(event_rx));
    let shared_cfg = cfg;

    app.connect_activate(move |app| {
        let Some(rx) = event_rx.borrow_mut().take() else {
            return;
        };
        let deps = UiDeps {
            app: app.clone(),
            config: shared_cfg.clone(),
            config_path: config_path.clone(),
            media_tx: media_tx.clone(),
            wm_tx: wm_tx.clone(),
            audio_tx: audio_tx.clone(),
        };
        let state = ui::build(deps);
        ui::install_event_pump(&state, rx);
        // Hold the UI state until the application shuts down.
        let _held = state;
    });

    let code = app.run();
    // Explicitly shut down the runtime so background tasks stop cleanly.
    rt.shutdown_timeout(std::time::Duration::from_millis(250));
    drop(_socket_guard);
    std::process::exit(code.into());
}
