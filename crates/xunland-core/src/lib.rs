//! XunLand domain model shared between the Tauri UI shell and platform backends.
//!
//! The UI talks to this crate only through serde DTOs (camelCase JSON) and
//! platform-agnostic enums. Linux-specific pieces (MPRIS, PulseAudio,
//! layer-shell) live in the application crate behind the same contract, so a
//! future Windows backend (SMTC, CoreAudio) can be dropped in without touching
//! the frontend.

pub mod config;
pub mod dock;
pub mod media;

pub use config::{Config, DockConfig};
pub use dock::DockMode;
pub use media::{MediaState, PlaybackStatus, TrackInfo, UiEvent};
