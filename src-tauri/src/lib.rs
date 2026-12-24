//! XunLand Tauri application library.
//!
//! The binary entry point (`main.rs`) calls [`run`]. Keeping the wiring in a
//! library module lets integration tests drive the pure helpers (dock anchors,
//! palette, config) without starting a GUI.

pub mod audio;
pub mod bridge;
pub mod commands;
pub mod config_watch;
pub mod linux;
pub mod media;
pub mod state;

pub use bridge::Bridge;
pub use state::AppState;
