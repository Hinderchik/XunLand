//! Linux windowing layer: layer-shell placement (Wayland) and input shaping
//! for click-through, plus X11 fallbacks.

pub mod layer_shell;

use std::sync::Mutex;

use gtk::prelude::*;
use gtk::ffi::GtkWindow;
use tauri::WebviewWindow;
use xunland_core::DockMode;

/// Currently applied dock mode. Used to make mode changes idempotent.
static CURRENT_MODE: Mutex<Option<DockMode>> = Mutex::new(None);
/// Whether the window is currently in "click-through" (empty input region) state.
static CLICK_THROUGH: Mutex<Option<bool>> = Mutex::new(None);

/// True when GTK is running on Wayland (as opposed to X11 or Broadway).
fn is_wayland(gdk_window: &gdk::Window) -> bool {
    gdk_window.display().name().starts_with("Wayland")
        || std::env::var("WAYLAND_DISPLAY").is_ok_and(|v| !v.is_empty())
}

/// Returns the underlying `GtkWindow*` of a `gtk::ApplicationWindow`.
fn gtk_window_ptr(w: &gtk::ApplicationWindow) -> *mut GtkWindow {
    w.upcast_ref::<gtk::Window>().as_ptr()
}

/// Applies `DockMode` to the GTK3 window:
///
/// * On Wayland with layer-shell: anchors + margins, overlay layer, exclusive
///   zone = -1 (never pushes tiling windows around).
/// * On X11 or compositors without layer-shell: positions the window via
///   `move_` against the primary monitor's work area; `alwaysOnTop` +
///   `skipTaskbar` from the config keep it above other windows.
pub fn place_window(window: &WebviewWindow, mode: DockMode) -> tauri::Result<()> {
    let gtk_window = window.gtk_window().map_err(|e| {
        tracing::warn!("gtk_window unavailable: {e}");
        e
    })?;

    // Frameless GTK3 windows on Wayland get a CSD titlebar from tao; drop it so
    // there is no invisible title strip pushing the webview down.
    gtk_window.set_titlebar(None::<&gtk::Widget>);
    gtk_window.set_app_paintable(true);
    if let Some(screen) = gtk::prelude::WidgetExt::screen(&gtk_window) {
        if let Some(visual) = screen.rgba_visual() {
            gtk_window.set_visual(Some(&visual));
        }
    }

    let gdk_window = gtk::prelude::WidgetExt::window(&gtk_window);
    let wayland = gdk_window.as_ref().is_some_and(is_wayland);
    let layer_ok = wayland && layer_shell::is_supported();

    if layer_ok {
        // SAFETY: window is not realized yet (visible=false in tauri.conf.json).
        let ptr = gtk_window_ptr(&gtk_window);
        unsafe {
            layer_shell::init_for_window(ptr);
            layer_shell::set_namespace(ptr, "xunland");
            layer_shell::set_layer(ptr, layer_shell::LAYER_OVERLAY);
            layer_shell::set_exclusive_zone(ptr, -1);
            layer_shell::set_keyboard_mode(ptr, layer_shell::KEYBOARD_ON_DEMAND);
        }
        apply_layer_anchors(ptr, mode);
    } else {
        tracing::info!(
            "layer-shell недоступен (wayland={wayland}); окно позиционируется как обычное always-on-top"
        );
        reposition_x11_like(&gtk_window, mode);
    }

    gtk_window.set_keep_above(true);
    gtk_window.set_skip_taskbar_hint(true);
    gtk_window.set_skip_pager_hint(true);

    *CURRENT_MODE.lock().unwrap() = Some(mode);
    Ok(())
}

/// Configures anchor flags and margins on a layer-shell window for `mode`.
///
/// Top modes: anchor LEFT+RIGHT so the compositor centres the surface
/// horizontally, plus TOP (attached: 0 margin, floating: 8 px margin).
/// Side modes: LEFT or RIGHT edge, plus TOP+BOTTOM to centre vertically.
fn apply_layer_anchors(ptr: *mut GtkWindow, mode: DockMode) {
    use layer_shell::{EDGE_BOTTOM, EDGE_LEFT, EDGE_RIGHT, EDGE_TOP};
    let margin = mode.screen_margin();
    unsafe {
        for edge in [EDGE_LEFT, EDGE_RIGHT, EDGE_TOP, EDGE_BOTTOM] {
            layer_shell::set_anchor(ptr, edge, false);
            layer_shell::set_margin(ptr, edge, 0);
        }
        match mode {
            DockMode::FloatingTop | DockMode::DockedTop => {
                layer_shell::set_anchor(ptr, EDGE_LEFT, true);
                layer_shell::set_anchor(ptr, EDGE_RIGHT, true);
                layer_shell::set_anchor(ptr, EDGE_TOP, true);
                layer_shell::set_margin(ptr, EDGE_TOP, margin);
            }
            DockMode::DockedLeft | DockMode::FloatingLeft => {
                layer_shell::set_anchor(ptr, EDGE_LEFT, true);
                layer_shell::set_anchor(ptr, EDGE_TOP, true);
                layer_shell::set_anchor(ptr, EDGE_BOTTOM, true);
                layer_shell::set_margin(ptr, EDGE_LEFT, margin);
            }
            DockMode::DockedRight | DockMode::FloatingRight => {
                layer_shell::set_anchor(ptr, EDGE_RIGHT, true);
                layer_shell::set_anchor(ptr, EDGE_TOP, true);
                layer_shell::set_anchor(ptr, EDGE_BOTTOM, true);
                layer_shell::set_margin(ptr, EDGE_RIGHT, margin);
            }
        }
    }
}

/// Re-applies anchors after a runtime dock-mode change. Must run on the GTK
/// main thread; Tauri's `run_on_main_thread` is used from commands.
pub fn set_dock_mode_on_main(window: &WebviewWindow, mode: DockMode) {
    let Ok(gtk_window) = window.gtk_window() else {
        return;
    };
    let ptr = gtk_window_ptr(&gtk_window);
    let works = {
        let gdk_window = gtk::prelude::WidgetExt::window(&gtk_window);
        let wayland = gdk_window.as_ref().is_some_and(is_wayland);
        wayland && layer_shell::is_supported()
    };
    if works {
        unsafe {
            if !layer_shell::has_layer_surface(ptr) {
                layer_shell::init_for_window(ptr);
                layer_shell::set_namespace(ptr, "xunland");
                layer_shell::set_layer(ptr, layer_shell::LAYER_OVERLAY);
                layer_shell::set_exclusive_zone(ptr, -1);
                layer_shell::set_keyboard_mode(ptr, layer_shell::KEYBOARD_ON_DEMAND);
            }
        }
        apply_layer_anchors(ptr, mode);
        if let Ok(mut cur) = CURRENT_MODE.lock() {
            *cur = Some(mode);
        }
    } else {
        reposition_x11_like(&gtk_window, mode);
    }
}

/// X11 / non-layer-shell fallback: place the 460x240 canvas flush to the chosen
/// edge of the primary monitor, vertically (or horizontally) centred.
fn reposition_x11_like(gtk_window: &gtk::ApplicationWindow, mode: DockMode) {
    let Some(gdk_window) = gtk::prelude::WidgetExt::window(gtk_window) else {
        return;
    };
    let display = gdk_window.display();
    let Some(monitor) = display.primary_monitor().or_else(|| display.monitor(0)) else {
        return;
    };
    let geo = monitor.geometry();
    let scale = gtk_window.scale_factor().max(1);
    let (w, h) = gtk_window.size();
    let margin = mode.screen_margin();
    let (x, y) = match mode {
        DockMode::FloatingTop | DockMode::DockedTop => {
            (geo.x() + (geo.width() - w * scale) / 2, geo.y() + margin * scale)
        }
        DockMode::DockedLeft | DockMode::FloatingLeft => {
            (geo.x() + margin * scale, geo.y() + (geo.height() - h * scale) / 2)
        }
        DockMode::DockedRight | DockMode::FloatingRight => (
            geo.x() + geo.width() - w * scale - margin * scale,
            geo.y() + (geo.height() - h * scale) / 2,
        ),
    };
    gtk_window.move_(x / scale, y / scale);
}

/// Requests a dock-mode change from any thread. Tauri/GTK require window
/// operations on the main thread.
pub fn request_dock_mode(app: &tauri::AppHandle, mode: DockMode) {
    use tauri::Manager;
    let Some(window) = app.get_webview_window("island") else {
        return;
    };
    let app = app.clone();
    let _ = app.run_on_main_thread(move || {
        set_dock_mode_on_main(&window, mode);
    });
}

/// Applies the input shape of the GTK window. `interactive = false` gives the
/// whole canvas an empty input region, so clicks fall through to the desktop.
/// `interactive = true` restores the default full input shape.
///
/// Uses `gtk_widget_input_shape_combine_region`, which GDK forwards to
/// `wl_surface_set_input_region` on Wayland and to the X shape extension on X11.
pub fn set_input_region(window: &WebviewWindow, interactive: bool) {
    let Ok(gtk_window) = window.gtk_window() else {
        return;
    };
    {
        let mut cur = CLICK_THROUGH.lock().unwrap();
        if *cur == Some(interactive) {
            return;
        }
        *cur = Some(interactive);
    }
    if interactive {
        gtk::prelude::WidgetExt::input_shape_combine_region(&gtk_window, None);
    } else {
        // 1x1 rectangle at the origin: effectively empty, so every click goes
        // through, including over the canvas region outside the island DOM.
        let region = cairo::Region::create();
        let rect = cairo::RectangleInt::new(0, 0, 1, 1);
        let _ = region.union_rectangle(&rect);
        gtk::prelude::WidgetExt::input_shape_combine_region(&gtk_window, Some(&region));
    }
}

/// Resets the cached input-shape state (used on startup).
pub fn reset_input_shape_cache() {
    *CLICK_THROUGH.lock().unwrap() = None;
}
