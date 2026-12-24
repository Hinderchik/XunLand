//! Shared mutable application state (config + the latest snapshots).
//!
//! `AppState` is cheap to clone (Arc inside) and can be touched from any
//! thread; GTK window operations always hop to the main thread.

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use xunland_core::config::Config;

#[derive(Default)]
struct Inner {
    config: Config,
    prefer_compact: bool,
}

#[derive(Clone)]
pub struct AppState {
    inner: Arc<RwLock<Inner>>,
    config_path: Arc<PathBuf>,
}

impl AppState {
    pub fn new(config: Config, config_path: PathBuf) -> Self {
        Self {
            inner: Arc::new(RwLock::new(Inner { config, prefer_compact: false })),
            config_path: Arc::new(config_path),
        }
    }

    pub fn config(&self) -> Config {
        self.inner.read().map(|g| g.config.clone()).unwrap_or_default()
    }

    pub fn set_config(&self, config: Config) {
        if let Ok(mut g) = self.inner.write() {
            g.config = config;
        }
    }

    pub fn config_path(&self) -> &std::path::Path {
        &self.config_path
    }

    pub fn prefer_compact(&self) -> bool {
        self.inner.read().map(|g| g.prefer_compact).unwrap_or(false)
    }

    pub fn set_prefer_compact(&self, v: bool) {
        if let Ok(mut g) = self.inner.write() {
            g.prefer_compact = v;
        }
    }
}
