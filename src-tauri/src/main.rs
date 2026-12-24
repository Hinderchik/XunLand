#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! XunLand — Dynamic Island for Linux desktops.
//!
//! Tauri v2 shell: a frameless transparent always-on-top window (GTK3 +
//! WebKitGTK) placed with the Wayland layer-shell protocol. All platform
//! integrations (MPRIS, PulseAudio, quick toggles) run on background threads
//! and push events to the React frontend.

use anyhow::Context;
use tauri::Manager;
use tauri::window::Color;
use xunland_app::bridge::Bridge;
use xunland_app::state::AppState;
use xunland_app::{audio, commands, config_watch, linux, media};
use xunland_core::config;

fn main() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("xunland_app=info,warn"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();

    let cfg_path = config::config_path();
    let cfg = config::load_or_create(&cfg_path)
        .with_context(|| format!("не удалось загрузить конфиг {}", cfg_path.display()))
        .unwrap_or_else(|e| {
            eprintln!("{e}");
            config::Config::default().sanitized()
        });

    let cfg_for_setup = cfg.clone();
    let path_for_setup = cfg_path.clone();

    let app = tauri::Builder::default()
        .manage(AppState::new(cfg, cfg_path))
        .invoke_handler(tauri::generate_handler![
            commands::get_bootstrap,
            commands::set_dock_mode,
            commands::set_interactive,
            commands::get_state,
            commands::media_command,
            commands::set_volume,
            commands::toggle_mute,
            commands::set_toggle,
            commands::set_prefer_compact,
        ])
        .setup(move |app| {
            let handle = app.handle().clone();
            let bridge = Bridge::new(handle.clone());
            app.manage(bridge.clone());

            let window = app
                .get_webview_window("island")
                .context("окно island не создано: проверьте tauri.conf.json")?;
            let _ = window.set_background_color(Some(Color(0, 0, 0, 0)));

            // Layer-shell placement (Wayland) or X11 fallback positioning.
            linux::place_window(&window, cfg_for_setup.dock.mode)?;
            window.show()?;

            // Background services.
            let media_tx = media::spawn_media(bridge.clone(), cfg_for_setup.media.clone(), &handle)
                .context("медиа-сервис не запустился")?;
            let audio_tx = audio::spawn_audio(bridge.clone(), cfg_for_setup.system.poll_ms);
            commands::register_channels(media_tx, audio_tx);
            audio::spawn_toggles(bridge.clone(), cfg_for_setup.system.poll_ms);

            config_watch::spawn(path_for_setup, bridge.clone());
            bridge.emit_bootstrap(&cfg_for_setup);

            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .run(tauri::generate_context!());

    if let Err(e) = app {
        eprintln!("ошибка запуска XunLand: {e}");
        std::process::exit(1);
    }
}
