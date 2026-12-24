//! Thin FFI shim over the vendored `gtk-layer-shell` C library (GTK3).
//!
//! Why vendored: the crates.io `gtk-layer-shell` crate is unmaintained and
//! built against GTK 0.18, while Tauri/tao on Linux use GTK 0.19. The C
//! library's ABI has been stable since 0.4, so we compile the sources into a
//! static archive in `build.rs` and call them from here with `gtk::ffi` types.

use std::ffi::{CString, c_char, c_int};
use std::os::raw::c_void;

use gdk::ffi::GdkMonitor;
use gtk::ffi::GtkWindow;

pub const LAYER_BACKGROUND: c_int = 0;
pub const LAYER_BOTTOM: c_int = 1;
pub const LAYER_TOP: c_int = 2;
pub const LAYER_OVERLAY: c_int = 3;

pub const EDGE_LEFT: c_int = 0;
pub const EDGE_RIGHT: c_int = 1;
pub const EDGE_TOP: c_int = 2;
pub const EDGE_BOTTOM: c_int = 3;

pub const KEYBOARD_NONE: c_int = 0;
pub const KEYBOARD_ON_DEMAND: c_int = 2;

unsafe extern "C" {
    fn gtk_layer_is_supported() -> c_int;
    fn gtk_layer_init_for_window(window: *mut GtkWindow);
    fn gtk_layer_set_namespace(window: *mut GtkWindow, name_space: *const c_char);
    fn gtk_layer_set_layer(window: *mut GtkWindow, layer: c_int);
    fn gtk_layer_set_monitor(window: *mut GtkWindow, monitor: *mut GdkMonitor);
    fn gtk_layer_set_anchor(window: *mut GtkWindow, edge: c_int, anchor_to_edge: c_int);
    fn gtk_layer_set_margin(window: *mut GtkWindow, edge: c_int, margin_size: c_int);
    fn gtk_layer_set_exclusive_zone(window: *mut GtkWindow, exclusive_zone: c_int);
    fn gtk_layer_set_keyboard_mode(window: *mut GtkWindow, mode: c_int);
    fn gtk_layer_auto_exclusive_zone_enable(window: *mut GtkWindow);
    fn gtk_layer_get_zwlr_layer_surface_v1(window: *mut GtkWindow) -> *mut c_void;
}

/// True when the running compositor implements `zwlr_layer_shell_v1`.
pub fn is_supported() -> bool {
    // SAFETY: the C shim performs a Wayland roundtrip; it is safe to call before
    // any window is created once GDK's default Wayland display exists.
    unsafe { gtk_layer_is_supported() != 0 }
}

/// Registers a GTK3 window as a layer surface. Must be called before the
/// window is realized/mapped (i.e. while `visible = false`).
///
/// # Safety
/// `window` must be a valid `GtkWindow*` on the main thread.
pub unsafe fn init_for_window(window: *mut GtkWindow) {
    unsafe { gtk_layer_init_for_window(window) }
}

/// # Safety
/// `window` must be a valid `GtkWindow*` already initialized for layer-shell.
pub unsafe fn set_namespace(window: *mut GtkWindow, namespace: &str) {
    if let Ok(cs) = CString::new(namespace) {
        unsafe { gtk_layer_set_namespace(window, cs.as_ptr()) }
    }
}

/// # Safety
/// `window` must be a valid `GtkWindow*` already initialized for layer-shell.
pub unsafe fn set_layer(window: *mut GtkWindow, layer: c_int) {
    unsafe { gtk_layer_set_layer(window, layer) }
}

/// # Safety
/// `window` must be a valid `GtkWindow*`.
pub unsafe fn set_monitor(window: *mut GtkWindow, monitor: *mut GdkMonitor) {
    unsafe { gtk_layer_set_monitor(window, monitor) }
}

/// # Safety
/// `window` must be a valid `GtkWindow*` already initialized for layer-shell.
pub unsafe fn set_anchor(window: *mut GtkWindow, edge: c_int, anchored: bool) {
    unsafe { gtk_layer_set_anchor(window, edge, anchored as c_int) }
}

/// # Safety
/// `window` must be a valid `GtkWindow*` already initialized for layer-shell.
pub unsafe fn set_margin(window: *mut GtkWindow, edge: c_int, margin: i32) {
    unsafe { gtk_layer_set_margin(window, edge, margin as c_int) }
}

/// # Safety
/// `window` must be a valid `GtkWindow*` already initialized for layer-shell.
pub unsafe fn set_exclusive_zone(window: *mut GtkWindow, zone: i32) {
    unsafe { gtk_layer_set_exclusive_zone(window, zone as c_int) }
}

/// # Safety
/// `window` must be a valid `GtkWindow*` already initialized for layer-shell.
pub unsafe fn set_keyboard_mode(window: *mut GtkWindow, mode: c_int) {
    unsafe { gtk_layer_set_keyboard_mode(window, mode) }
}

/// # Safety
/// `window` must be a valid `GtkWindow*` already initialized for layer-shell.
pub unsafe fn auto_exclusive_zone_enable(window: *mut GtkWindow) {
    unsafe { gtk_layer_auto_exclusive_zone_enable(window) }
}

/// # Safety
/// `window` must be a valid `GtkWindow*` already initialized for layer-shell.
pub unsafe fn has_layer_surface(window: *mut GtkWindow) -> bool {
    !unsafe { gtk_layer_get_zwlr_layer_surface_v1(window) }.is_null()
}
