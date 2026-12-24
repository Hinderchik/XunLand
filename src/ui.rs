//! GTK4 layer-shell window, input controllers, spring animation and event pump.
//!
//! The window is a fixed-size transparent layer surface (see [`WINDOW_SIZE`]).
//! The capsule geometry itself is animated in Cairo and the Wayland input
//! region is updated every frame, so the compositor never has to resize the
//! surface and the island stays click-through outside the capsule/bubble.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use gdk::prelude::*;
use gtk::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use tokio::sync::mpsc::UnboundedSender;

use crate::config::{self, Config, Side};
use crate::model::{
    AppEvent, AudioCommand, AudioState, BatteryInfo, BtDevice, GpuSnapshot, MediaCommand,
    MediaState, NotificationItem, SystemSnapshot, WmCommand, WmSnapshot,
};
use crate::physics::{ScalarSpring, Spring};
use crate::render::{Action, Layout, MenuAction, Rect};

/// Maximum length (along the edge) of the expanded dashboard card.
pub(crate) const EXPANDED_LENGTH: f64 = 560.0;
/// Transparent padding around the capsule for the soft drop shadow and overshoot.
pub(crate) const SHADOW_PAD: f64 = 44.0;
/// Fixed logical size of the square layer-shell surface. Large enough for any
/// configuration (all edges, all rotations, 200 px margins, maximum card size).
pub(crate) const WINDOW_SIZE: f64 = 800.0;

/// Returns `(content_w, content_h, physical_w, physical_h)` for the current config.
///
/// The logical canvas is placed flush with the configured screen edge inside
/// the fixed square window, so the animated capsule stays glued to that edge.
pub(crate) fn canvas_metrics(cfg: &Config) -> (f64, f64, f64, f64) {
    let g = &cfg.geometry;
    let margin = cfg.general.margin as f64;
    let bubble_extent = g.collapsed_length / 2.0 + g.bubble_gap + g.bubble_size + 8.0;
    let along = EXPANDED_LENGTH
        .max(2.0 * bubble_extent)
        .max(g.collapsed_length + 24.0)
        + 2.0 * SHADOW_PAD;
    let perp = margin + g.expanded_thickness + 2.0 * SHADOW_PAD;
    let (cw, ch) = if cfg.general.side.is_vertical() {
        (perp, along)
    } else {
        (along, perp)
    };
    (cw, ch, WINDOW_SIZE, WINDOW_SIZE)
}

/// Physical centre of the (possibly rotated) logical canvas inside the window.
pub(crate) fn bbox_center(cfg: &Config) -> (f64, f64) {
    let (cw, ch, _, _) = canvas_metrics(cfg);
    let rot = cfg.general.rotation;
    let (pw, ph) = if matches!(rot, 90 | 270) {
        (ch, cw)
    } else {
        (cw, ch)
    };
    let s = WINDOW_SIZE;
    let (ox, oy) = match cfg.general.side {
        Side::Left => (0.0, (s - ph) / 2.0),
        Side::Right => (s - pw, (s - ph) / 2.0),
        Side::Top => ((s - pw) / 2.0, 0.0),
        Side::Bottom => ((s - pw) / 2.0, s - ph),
    };
    (ox + pw / 2.0, oy + ph / 2.0)
}

// ---------------------------------------------------------------------------
// Local UI state
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub(crate) enum OsdKind {
    Volume,
    Mic,
    Toast(String),
}

#[derive(Clone, Debug)]
pub(crate) struct Osd {
    pub(crate) kind: OsdKind,
    pub(crate) updated_at: Instant,
    pub(crate) until: Instant,
}

pub(crate) struct TimerState {
    pub(crate) duration: f64,
    pub(crate) remaining: f64,
    pub(crate) running: bool,
    deadline: Option<Instant>,
}

pub(crate) struct StopwatchState {
    pub(crate) running: bool,
    pub(crate) elapsed: f64,
    base: f64,
    started_at: Option<Instant>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragKind {
    Seek,
    Volume,
    Mic,
}

pub struct UiDeps {
    pub app: gtk::Application,
    pub config: Config,
    pub config_path: PathBuf,
    pub media_tx: UnboundedSender<MediaCommand>,
    pub wm_tx: UnboundedSender<WmCommand>,
    pub audio_tx: mpsc::Sender<AudioCommand>,
}

/// Everything the UI thread owns. Fields used by `render.rs` are `pub(crate)`.
pub struct UiState {
    pub(crate) config: Config,
    config_path: PathBuf,

    // GTK objects
    pub(crate) window: gtk::ApplicationWindow,
    pub(crate) area: gtk::DrawingArea,
    app: gtk::Application,

    // Service command channels
    media_tx: UnboundedSender<MediaCommand>,
    wm_tx: UnboundedSender<WmCommand>,
    audio_tx: mpsc::Sender<AudioCommand>,

    // Springs
    pub(crate) length: Spring,
    pub(crate) thickness: Spring,
    pub(crate) radius: Spring,
    pub(crate) content: ScalarSpring,
    pub(crate) bubble: ScalarSpring,
    hover_spring: ScalarSpring,

    // Behaviour / interaction
    pub(crate) hidden: bool,
    expanded: bool,
    pub(crate) menu_open: bool,
    pointer_inside: bool,
    pub(crate) pointer: Option<(f64, f64)>,
    pub(crate) seek_preview: Option<i64>,
    dragging: Option<(DragKind, Rect)>,
    scroll_acc: f64,
    last_region: Option<Vec<(i32, i32, i32, i32)>>,
    last_geom: Option<(Side, u16, i32, bool)>,

    pub(crate) layout: Rc<RefCell<Layout>>,
    pub(crate) art_cache: HashMap<u64, gtk::cairo::ImageSurface>,

    // Live data
    pub(crate) time: f64,
    pub(crate) media: MediaState,
    pub(crate) wm: WmSnapshot,
    pub(crate) audio: AudioState,
    audio_seen: bool,
    pub(crate) system: SystemSnapshot,
    pub(crate) gpu: Option<GpuSnapshot>,
    pub(crate) battery: Option<BatteryInfo>,
    pub(crate) bluetooth: Vec<BtDevice>,
    pub(crate) notifications: Vec<NotificationItem>,
    pub(crate) shelf: Vec<gio::File>,

    pub(crate) osd: Option<Osd>,
    pub(crate) timer: TimerState,
    pub(crate) stopwatch: StopwatchState,

    last_tick: Instant,
}

impl UiState {
    fn new(deps: UiDeps, window: gtk::ApplicationWindow, area: gtk::DrawingArea) -> Self {
        let g = &deps.config.geometry;
        let mut content = ScalarSpring::new(0.0);
        content.spring.snap(0.0);
        let mut bubble = ScalarSpring::new(0.0);
        bubble.spring.snap(0.0);
        Self {
            config_path: deps.config_path,
            length: Spring::new(g.collapsed_length),
            thickness: Spring::new(g.collapsed_thickness),
            radius: Spring::new(g.collapsed_thickness / 2.0),
            content,
            bubble,
            hover_spring: ScalarSpring::new(0.0),
            config: deps.config,
            window,
            area,
            app: deps.app,
            media_tx: deps.media_tx,
            wm_tx: deps.wm_tx,
            audio_tx: deps.audio_tx,
            hidden: false,
            expanded: false,
            menu_open: false,
            pointer_inside: false,
            pointer: None,
            seek_preview: None,
            dragging: None,
            scroll_acc: 0.0,
            last_region: None,
            last_geom: None,
            layout: Rc::new(RefCell::new(Layout::default())),
            art_cache: HashMap::new(),
            time: 0.0,
            media: MediaState::default(),
            wm: WmSnapshot::default(),
            audio: AudioState::default(),
            audio_seen: false,
            system: SystemSnapshot::default(),
            gpu: None,
            battery: None,
            bluetooth: Vec::new(),
            notifications: Vec::new(),
            shelf: Vec::new(),
            osd: None,
            timer: TimerState {
                duration: 300.0,
                remaining: 300.0,
                running: false,
                deadline: None,
            },
            stopwatch: StopwatchState {
                running: false,
                elapsed: 0.0,
                base: 0.0,
                started_at: None,
            },
            last_tick: Instant::now(),
        }
    }

    pub(crate) fn osd_alpha(&self) -> f64 {
        let Some(osd) = &self.osd else {
            return 1.0;
        };
        let now = Instant::now();
        if now >= osd.until {
            return 0.0;
        }
        let total = osd
            .until
            .saturating_duration_since(osd.updated_at)
            .as_secs_f64()
            .max(0.001);
        let remain = osd.until.saturating_duration_since(now).as_secs_f64();
        let elapsed = total - remain;
        let fade_in = (elapsed / 0.12).clamp(0.0, 1.0);
        let fade_out = (remain / 0.30).clamp(0.0, 1.0);
        fade_in.min(fade_out).clamp(0.0, 1.0)
    }

    // -----------------------------------------------------------------------
    // Geometry
    // -----------------------------------------------------------------------

    /// Pick the monitor by connector name, falling back to the first monitor.
    fn pick_monitor(&self) -> Option<gdk::Monitor> {
        let display = self.area.display();
        let model = display.monitors();
        let n = model.n_items();
        let want = self.config.general.monitor.trim().to_ascii_lowercase();
        let mut first: Option<gdk::Monitor> = None;
        for i in 0..n {
            let Some(obj) = model.item(i) else { continue };
            let Ok(mon) = obj.downcast::<gdk::Monitor>() else {
                continue;
            };
            if !want.is_empty() {
                if let Some(c) = mon.connector() {
                    let c = c.to_ascii_lowercase();
                    if c == want || c.contains(&want) {
                        return Some(mon);
                    }
                }
            }
            if first.is_none() {
                first = Some(mon);
            }
        }
        first
    }

    /// Apply anchors (and the monitor on first call) to the layer surface.
    /// The surface is a fixed square so runtime config reloads never need a resize.
    fn apply_geometry(&mut self) {
        let side = self.config.general.side;
        let rot = self.config.general.rotation;
        let margin = self.config.general.margin;
        let blur = self.config.general.blur;
        let key = (side, rot, margin, blur);
        let realized = self.window.is_realized();
        if self.last_geom == Some(key) && realized {
            return;
        }
        if !realized {
            if let Some(mon) = self.pick_monitor() {
                self.window.set_monitor(Some(&mon));
            }
        }
        let anchors: [(Edge, bool); 4] = match side {
            Side::Left => [
                (Edge::Left, true),
                (Edge::Right, false),
                (Edge::Top, true),
                (Edge::Bottom, true),
            ],
            Side::Right => [
                (Edge::Left, false),
                (Edge::Right, true),
                (Edge::Top, true),
                (Edge::Bottom, true),
            ],
            Side::Top => [
                (Edge::Left, true),
                (Edge::Right, true),
                (Edge::Top, true),
                (Edge::Bottom, false),
            ],
            Side::Bottom => [
                (Edge::Left, true),
                (Edge::Right, true),
                (Edge::Top, false),
                (Edge::Bottom, true),
            ],
        };
        for (edge, on) in anchors {
            self.window.set_anchor(edge, on);
            self.window.set_margin(edge, 0);
        }
        self.last_geom = Some(key);
        self.last_region = None;
    }

    fn physical_to_logical(&self, px: f64, py: f64) -> (f64, f64) {
        let (cw, ch, _, _) = canvas_metrics(&self.config);
        let (bx, by) = bbox_center(&self.config);
        let dx = px - bx;
        let dy = py - by;
        let (rx, ry) = match self.config.general.rotation {
            90 => (dy, -dx),
            180 => (-dx, -dy),
            270 => (-dy, dx),
            _ => (dx, dy),
        };
        (rx + cw / 2.0, ry + ch / 2.0)
    }

    fn logical_to_physical(&self, lx: f64, ly: f64) -> (f64, f64) {
        let (cw, ch, _, _) = canvas_metrics(&self.config);
        let (bx, by) = bbox_center(&self.config);
        let dx = lx - cw / 2.0;
        let dy = ly - ch / 2.0;
        let (rx, ry) = match self.config.general.rotation {
            90 => (-dy, dx),
            180 => (-dx, -dy),
            270 => (dy, -dx),
            _ => (dx, dy),
        };
        (bx + rx, by + ry)
    }

    fn physical_rect(&self, r: &Rect) -> (i32, i32, i32, i32) {
        let corners = [
            (r.x, r.y),
            (r.x + r.w, r.y),
            (r.x, r.y + r.h),
            (r.x + r.w, r.y + r.h),
        ];
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for (lx, ly) in corners {
            let (px, py) = self.logical_to_physical(lx, ly);
            min_x = min_x.min(px);
            min_y = min_y.min(py);
            max_x = max_x.max(px);
            max_y = max_y.max(py);
        }
        let x = min_x.floor() as i32;
        let y = min_y.floor() as i32;
        let w = (max_x.ceil() as i32 - x).max(0);
        let h = (max_y.ceil() as i32 - y).max(0);
        (x, y, w, h)
    }

    fn build_input_region(&self, lay: &Layout) -> gtk::cairo::Region {
        let region = gtk::cairo::Region::create();
        let mut add = |r: &Rect| {
            if r.w <= 0.5 || r.h <= 0.5 {
                return;
            }
            let (x, y, w, h) = self.physical_rect(r);
            if w <= 0 || h <= 0 {
                return;
            }
            // Keep the region inside the surface even during spring overshoot.
            let x = x.clamp(0, WINDOW_SIZE as i32);
            let y = y.clamp(0, WINDOW_SIZE as i32);
            let w = w.min(WINDOW_SIZE as i32 - x);
            let h = h.min(WINDOW_SIZE as i32 - y);
            if w > 0 && h > 0 {
                let _ = region.union_rectangle(&gtk::cairo::RectangleInt::new(x, y, w, h));
            }
        };
        add(&lay.capsule);
        if lay.has_bubble {
            add(&lay.bubble);
        }
        region
    }

    fn apply_input_region(&mut self, region: gtk::cairo::Region) {
        let Some(surface) = self.window.surface() else {
            return;
        };
        let mut key = Vec::with_capacity(region.num_rectangles() as usize);
        for i in 0..region.num_rectangles() {
            let r = region.rectangle(i);
            key.push((r.x(), r.y(), r.width(), r.height()));
        }
        if self.last_region.as_ref() == Some(&key) {
            return;
        }
        surface.set_input_region(Some(&region));
        self.last_region = Some(key);
    }

    // -----------------------------------------------------------------------
    // Events from background services
    // -----------------------------------------------------------------------

    pub fn handle_event(&mut self, event: AppEvent) {
        match event {
            AppEvent::Config(cfg) => self.apply_config(cfg),
            AppEvent::ConfigError(msg) => self.show_toast(msg),
            AppEvent::Toggle => self.toggle_expanded(),
            AppEvent::Media(state) => {
                let changed = match (self.media.active(), state.active()) {
                    (Some(a), Some(b)) => a.id != b.id || a.track_id != b.track_id,
                    (None, Some(_)) | (Some(_), None) => true,
                    (None, None) => false,
                };
                if changed {
                    self.seek_preview = None;
                    if !matches!(self.dragging, Some((DragKind::Seek, _))) {
                        self.dragging = None;
                    }
                }
                self.media = state;
            }
            AppEvent::Wm(snap) => self.wm = snap,
            AppEvent::Audio(state) => self.handle_audio(state),
            AppEvent::System(s) => self.system = s,
            AppEvent::Gpu(g) => self.gpu = g,
            AppEvent::Battery(b) => self.battery = b,
            AppEvent::Bluetooth(list) => self.bluetooth = list,
            AppEvent::Notification(item) => self.add_notification(item),
            AppEvent::DismissNotification(id) => self.dismiss_notification(id),
        }
    }

    fn apply_config(&mut self, mut cfg: Config) {
        cfg = cfg.sanitized();
        let old = self.config.clone();
        let side_changed = old.general.side != cfg.general.side;
        self.config = cfg;
        if side_changed {
            // The capsule changes orientation; start cleanly from the collapsed state.
            self.expanded = false;
            self.menu_open = false;
            self.dragging = None;
            self.seek_preview = None;
            self.snap_collapsed();
        }
        if old.general.side != self.config.general.side
            || old.general.rotation != self.config.general.rotation
            || old.general.margin != self.config.general.margin
            || old.general.monitor != self.config.general.monitor
            || old.general.blur != self.config.general.blur
            || old.geometry != self.config.geometry
        {
            self.apply_geometry();
        }
        let max = self.config.notifications.max_visible.max(1);
        if self.notifications.len() > max {
            self.notifications.truncate(max);
        }
    }

    fn snap_collapsed(&mut self) {
        let g = &self.config.geometry;
        self.length.snap(g.collapsed_length);
        self.thickness.snap(g.collapsed_thickness);
        self.radius.snap(g.collapsed_thickness / 2.0);
        self.content.spring.snap(0.0);
        self.bubble.spring.snap(0.0);
        self.hover_spring.spring.snap(0.0);
    }

    fn handle_audio(&mut self, state: AudioState) {
        let prev = self.audio.clone();
        let first = !self.audio_seen;
        self.audio = state;
        self.audio_seen = true;
        if first {
            return;
        }
        let out_changed =
            (prev.volume - self.audio.volume).abs() > 1e-4 || prev.muted != self.audio.muted;
        let mic_changed = (prev.mic_volume - self.audio.mic_volume).abs() > 1e-4
            || prev.mic_muted != self.audio.mic_muted;
        if out_changed || mic_changed {
            let kind = if mic_changed && !out_changed {
                OsdKind::Mic
            } else {
                OsdKind::Volume
            };
            self.show_volume_osd(kind);
        }
    }

    fn show_volume_osd(&mut self, kind: OsdKind) {
        let now = Instant::now();
        let ttl = Duration::from_millis(self.config.timing.audio_timeout_ms.clamp(600, 15000));
        self.osd = Some(Osd {
            kind,
            updated_at: now,
            until: now + ttl,
        });
    }

    pub fn show_toast(&mut self, msg: impl Into<String>) {
        let now = Instant::now();
        let ttl = Duration::from_millis(self.config.timing.osd_timeout_ms.max(1200));
        self.osd = Some(Osd {
            kind: OsdKind::Toast(msg.into()),
            updated_at: now,
            until: now + ttl,
        });
    }

    fn add_notification(&mut self, mut item: NotificationItem) {
        let cfg = &self.config.notifications;
        let ttl_ms: Option<u64> = if !cfg.respect_timeout {
            Some(self.config.timing.notification_timeout_ms)
        } else if item.urgency >= 2 || item.timeout_ms == 0 {
            None
        } else if item.timeout_ms > 0 {
            Some(item.timeout_ms as u64)
        } else {
            Some(self.config.timing.notification_timeout_ms)
        };
        item.expires_at = ttl_ms.map(|ms| Instant::now() + Duration::from_millis(ms));
        self.notifications.retain(|n| n.id != item.id);
        self.notifications.insert(0, item);
        let max = self.config.notifications.max_visible.max(1);
        self.notifications.truncate(max);
    }

    fn dismiss_notification(&mut self, id: u32) {
        self.notifications.retain(|n| n.id != id);
    }

    fn bubble_activity(&self) -> bool {
        if !self.notifications.is_empty() {
            return true;
        }
        if self.timer.running
            || (self.timer.remaining > 0.0 && self.timer.remaining < self.timer.duration - 0.05)
        {
            return true;
        }
        if self
            .media
            .active()
            .is_some_and(|p| p.status == crate::model::PlaybackStatus::Playing)
        {
            return true;
        }
        !self.shelf.is_empty()
    }

    // -----------------------------------------------------------------------
    // Per-frame simulation
    // -----------------------------------------------------------------------

    fn toggle_expanded(&mut self) {
        if self.hidden {
            return;
        }
        self.expanded = !self.expanded;
        if !self.expanded {
            self.menu_open = false;
            self.seek_preview = None;
        }
    }

    pub(crate) fn tick(&mut self, dt: f64) {
        self.time += dt;
        self.last_tick = Instant::now();
        let now = Instant::now();

        if self.osd.as_ref().is_some_and(|o| now >= o.until) {
            self.osd = None;
        }
        let keep_n = self.notifications.len();
        self.notifications
            .retain(|n| n.expires_at.map_or(true, |e| e > now));
        if self.notifications.len() != keep_n {
            self.last_region = None;
        }

        // Countdown timer.
        if self.timer.running {
            if let Some(deadline) = self.timer.deadline {
                let rem = deadline.saturating_duration_since(now).as_secs_f64();
                self.timer.remaining = rem.max(0.0);
                if rem <= 0.0001 {
                    self.timer.remaining = 0.0;
                    self.timer.running = false;
                    self.timer.deadline = None;
                    self.show_toast("Таймер завершён");
                }
            }
        }

        // Stopwatch.
        if self.stopwatch.running {
            if let Some(started) = self.stopwatch.started_at {
                self.stopwatch.elapsed = self.stopwatch.base + started.elapsed().as_secs_f64();
            }
        }

        // Fullscreen auto-hide.
        let hide = self.config.general.hide_fullscreen && self.wm.fullscreen();
        if hide != self.hidden {
            self.hidden = hide;
            if hide {
                self.expanded = false;
                self.menu_open = false;
                self.pointer_inside = false;
                self.pointer = None;
                self.dragging = None;
                self.seek_preview = None;
            }
        }

        let open = (self.expanded || self.menu_open || self.dragging.is_some()) && !self.hidden;
        let phys = self.config.physics.clone();

        // Magnetic hover spring (only affects the collapsed capsule).
        let want_hover = self.pointer_inside && !open && self.config.general.hover_expand;
        self.hover_spring.set_target(if want_hover { 1.0 } else { 0.0 });
        self.hover_spring
            .step(dt, phys.hover_stiffness, phys.damping, phys.mass);
        let hu = self.hover_spring.unit().clamp(0.0, 1.35);

        let g = self.config.geometry.clone();
        if open {
            self.length.set_target(EXPANDED_LENGTH);
            self.thickness.set_target(g.expanded_thickness);
            self.radius.set_target(g.radius);
            self.content.set_target(1.0);
            self.bubble.set_target(0.0);
        } else {
            self.length.set_target(g.collapsed_length + 34.0 * hu);
            self.thickness.set_target(g.collapsed_thickness + 8.0 * hu);
            self.radius.set_target(g.collapsed_thickness / 2.0 + 4.0 * hu);
            self.content.set_target(0.0);
            self.bubble.set_target(if !self.hidden && self.bubble_activity() {
                1.0
            } else {
                0.0
            });
        }

        self.length
            .step(dt, phys.stiffness, phys.damping, phys.mass);
        self.thickness
            .step(dt, phys.stiffness, phys.damping, phys.mass);
        self.radius
            .step(dt, phys.stiffness, phys.damping * 1.15, phys.mass);
        self.content
            .step(dt, phys.stiffness, phys.damping * 0.95, phys.mass);
        self.bubble
            .step(dt, phys.bubble_stiffness, phys.damping, phys.mass);
    }

    // -----------------------------------------------------------------------
    // Actions
    // -----------------------------------------------------------------------

    fn save_config(&self) {
        if let Err(e) = config::save(&self.config_path, &self.config) {
            tracing::warn!("failed to save config: {e}");
        }
    }

    fn apply_menu(&mut self, action: MenuAction) {
        match action {
            MenuAction::Side => {
                let side = self.config.general.side.next();
                self.config.general.side = side;
                self.expanded = false;
                self.menu_open = false;
                self.dragging = None;
                self.seek_preview = None;
                self.snap_collapsed();
                self.apply_geometry();
                self.save_config();
                self.show_toast(format!("Грань экрана: {}", side.label_ru()));
            }
            MenuAction::Rotation => {
                let rot = match self.config.general.rotation {
                    0 => 90,
                    90 => 180,
                    180 => 270,
                    _ => 0,
                };
                self.config.general.rotation = rot;
                self.apply_geometry();
                self.save_config();
                self.show_toast(format!("Поворот: {rot}°"));
            }
            MenuAction::Theme => {
                self.config.general.theme = match self.config.general.theme {
                    config::ThemeMode::Oled => config::ThemeMode::Glass,
                    config::ThemeMode::Glass => config::ThemeMode::Oled,
                };
                self.save_config();
            }
            MenuAction::Blur => {
                self.config.general.blur = !self.config.general.blur;
                self.apply_geometry();
                self.save_config();
            }
            MenuAction::AudioMute => {
                let _ = self.audio_tx.send(AudioCommand::ToggleMute);
            }
            MenuAction::MicMute => {
                let _ = self.audio_tx.send(AudioCommand::ToggleMicMute);
            }
            MenuAction::HideFullscreen => {
                self.config.general.hide_fullscreen = !self.config.general.hide_fullscreen;
                self.save_config();
            }
            MenuAction::Quit => {
                self.app.quit();
            }
        }
    }

    fn dispatch(&mut self, action: Action) {
        match action {
            Action::Toggle => self.toggle_expanded(),
            Action::MediaPlayPause => {
                let _ = self.media_tx.send(MediaCommand::PlayPause);
            }
            Action::MediaNext => {
                let _ = self.media_tx.send(MediaCommand::Next);
            }
            Action::MediaPrev => {
                let _ = self.media_tx.send(MediaCommand::Previous);
            }
            Action::Workspace(id) => {
                let _ = self.wm_tx.send(WmCommand::SwitchWorkspace(id));
            }
            Action::AudioMute => {
                let _ = self.audio_tx.send(AudioCommand::ToggleMute);
            }
            Action::MicMute => {
                let _ = self.audio_tx.send(AudioCommand::ToggleMicMute);
            }
            Action::NotifDismiss(id) => self.dismiss_notification(id),
            Action::TimerPreset(secs) => {
                let secs = secs.max(1) as f64;
                self.timer.duration = secs;
                self.timer.remaining = secs;
                self.timer.running = false;
                self.timer.deadline = None;
                self.show_toast(format!("Таймер: {}", crate::render::fmt_duration(secs)));
            }
            Action::TimerToggle => {
                if self.timer.running {
                    if let Some(deadline) = self.timer.deadline {
                        self.timer.remaining = deadline.saturating_duration_since(Instant::now()).as_secs_f64();
                    }
                    self.timer.running = false;
                    self.timer.deadline = None;
                } else {
                    if self.timer.remaining <= 0.05 {
                        self.timer.remaining = self.timer.duration;
                    }
                    self.timer.running = true;
                    self.timer.deadline =
                        Some(Instant::now() + Duration::from_secs_f64(self.timer.remaining.max(0.05)));
                }
            }
            Action::TimerReset => {
                self.timer.running = false;
                self.timer.deadline = None;
                self.timer.remaining = self.timer.duration;
            }
            Action::StopwatchToggle => {
                let now = Instant::now();
                if self.stopwatch.running {
                    if let Some(started) = self.stopwatch.started_at {
                        self.stopwatch.base += started.elapsed().as_secs_f64();
                    }
                    self.stopwatch.elapsed = self.stopwatch.base;
                    self.stopwatch.running = false;
                    self.stopwatch.started_at = None;
                } else {
                    self.stopwatch.base = self.stopwatch.elapsed;
                    self.stopwatch.started_at = Some(now);
                    self.stopwatch.running = true;
                }
            }
            Action::StopwatchReset => {
                self.stopwatch.running = false;
                self.stopwatch.elapsed = 0.0;
                self.stopwatch.base = 0.0;
                self.stopwatch.started_at = None;
            }
            Action::ShelfClear => {
                self.shelf.clear();
                self.last_region = None;
            }
            Action::ShelfOpen(index) => {
                if let Some(file) = self.shelf.get(index) {
                    let uri = file.uri();
                    if let Err(e) =
                        gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>)
                    {
                        self.show_toast(format!("Не удалось открыть файл: {e}"));
                    }
                }
            }
            Action::Menu(m) => self.apply_menu(m),
        }
    }

    fn hit_action(&self, lx: f64, ly: f64) -> Option<Action> {
        let lay = self.layout.borrow();
        for (rect, action) in lay.regions.iter().rev() {
            if rect.contains(lx, ly) {
                return Some(action.clone());
            }
        }
        None
    }

    fn on_primary(&mut self, lx: f64, ly: f64) {
        if let Some(action) = self.hit_action(lx, ly) {
            match action {
                Action::Menu(m) => self.apply_menu(m),
                other => self.dispatch(other),
            }
            return;
        }
        let lay = self.layout.borrow().clone();
        // Slider tracks (checked before the generic capsule click).
        if let Some(track) = lay.seek_track {
            if track.contains(lx, ly) {
                self.dragging = Some((DragKind::Seek, track));
                self.update_drag(lx);
                return;
            }
        }
        if self.config.modules.audio {
            if let Some(track) = lay.vol_track {
                if track.contains(lx, ly) {
                    self.dragging = Some((DragKind::Volume, track));
                    self.update_drag(lx);
                    return;
                }
            }
            if let Some(track) = lay.mic_track {
                if track.contains(lx, ly) {
                    self.dragging = Some((DragKind::Mic, track));
                    self.update_drag(lx);
                    return;
                }
            }
        }
        if lay.has_bubble && lay.bubble.contains(lx, ly) {
            self.dispatch(Action::Toggle);
            return;
        }
        if lay.capsule.contains(lx, ly) {
            if self.menu_open {
                self.menu_open = false;
                return;
            }
            self.toggle_expanded();
        }
    }

    fn on_middle(&mut self, lx: f64, ly: f64) {
        if let Some(action) = self.hit_action(lx, ly) {
            match action {
                Action::NotifDismiss(id) => {
                    self.dismiss_notification(id);
                    return;
                }
                _ => {}
            }
        }
        let _ = self.media_tx.send(MediaCommand::PlayPause);
    }

    fn update_drag(&mut self, lx: f64) {
        let Some((kind, track)) = self.dragging.clone() else {
            return;
        };
        let ratio = ((lx - track.x) / track.w.max(1.0)).clamp(0.0, 1.0);
        match kind {
            DragKind::Seek => {
                if let Some(player) = self.media.active() {
                    let len = player.length_us.max(0) as f64;
                    self.seek_preview = Some((ratio * len) as i64);
                }
            }
            DragKind::Volume => {
                let v = ratio as f32;
                self.audio.volume = v;
                if self.audio.muted && v > 0.0 {
                    self.audio.muted = false;
                }
                let _ = self.audio_tx.send(AudioCommand::SetVolume(v));
                self.show_volume_osd(OsdKind::Volume);
            }
            DragKind::Mic => {
                let v = ratio as f32;
                self.audio.mic_volume = v;
                let _ = self.audio_tx.send(AudioCommand::SetMicVolume(v));
                self.show_volume_osd(OsdKind::Mic);
            }
        }
    }

    fn finish_drag(&mut self) {
        let Some((kind, _)) = self.dragging.clone() else {
            return;
        };
        self.dragging = None;
        if kind == DragKind::Seek {
            if let Some(pos) = self.seek_preview.take() {
                if let Some(player) = self.media.players.get_mut(self.media.active) {
                    player.position_us = pos.clamp(0, player.length_us.max(0));
                    player.position_at = Instant::now();
                }
                let _ = self.media_tx.send(MediaCommand::SeekTo(pos));
            }
        }
    }

    fn on_press(&mut self, button: u32, x: f64, y: f64) {
        let (lx, ly) = self.physical_to_logical(x, y);
        self.pointer = Some((lx, ly));
        if button == 3 {
            // Right click: context menu (also opens the card if collapsed).
            if !self.hidden {
                if self.menu_open {
                    self.menu_open = false;
                } else {
                    self.expanded = true;
                    self.menu_open = true;
                    self.pointer_inside = true;
                }
            }
            return;
        }
        self.pointer_inside = true;
        match button {
            1 => self.on_primary(lx, ly),
            2 => self.on_middle(lx, ly),
            _ => {}
        }
    }

    fn on_release(&mut self) {
        self.finish_drag();
    }

    fn on_motion(&mut self, x: f64, y: f64) {
        let (lx, ly) = self.physical_to_logical(x, y);
        self.pointer = Some((lx, ly));
        let lay = self.layout.borrow();
        let inside = lay.capsule.contains(lx, ly) || (lay.has_bubble && lay.bubble.contains(lx, ly));
        drop(lay);
        self.pointer_inside = inside;
        if self.dragging.is_some() {
            self.update_drag(lx);
        }
    }

    fn on_leave(&mut self) {
        self.pointer = None;
        self.pointer_inside = false;
        if self.dragging.is_none() && self.menu_open {
            self.menu_open = false;
        }
    }

    fn adjust_volume(&mut self, delta: f32) {
        let v = (self.audio.volume + delta).clamp(0.0, 1.0);
        self.audio.volume = v;
        if self.audio.muted && delta > 0.0 {
            self.audio.muted = false;
        }
        let _ = self.audio_tx.send(AudioCommand::SetVolume(v));
        self.show_volume_osd(OsdKind::Volume);
    }

    fn cycle_workspace(&mut self, forward: bool) {
        let ws = &self.wm.workspaces;
        if ws.is_empty() {
            return;
        }
        let cur = ws.iter().position(|w| w.active).unwrap_or(0);
        let n = ws.len();
        let next = if forward { (cur + 1) % n } else { (cur + n - 1) % n };
        let id = ws[next].id;
        let _ = self.wm_tx.send(WmCommand::SwitchWorkspace(id));
    }

    fn on_scroll(&mut self, dx: f64, dy: f64) {
        if self.hidden || self.menu_open {
            return;
        }
        let Some((lx, ly)) = self.pointer else {
            return;
        };
        let open = self.expanded || self.dragging.is_some();
        let lay = self.layout.borrow().clone();

        // Horizontal wheel / two-finger swipe: media next/previous.
        if dx.abs() > 0.001 {
            self.scroll_acc += dx;
            if self.scroll_acc.abs() >= 1.0 {
                if self.scroll_acc > 0.0 {
                    let _ = self.media_tx.send(MediaCommand::Next);
                } else {
                    let _ = self.media_tx.send(MediaCommand::Previous);
                }
                self.scroll_acc = 0.0;
            }
        }
        if dy.abs() <= 0.0001 {
            return;
        }

        // Over a workspace chip in the expanded card: switch workspaces.
        let mut over_workspace = false;
        if open && self.config.modules.workspaces {
            for (rect, action) in lay.regions.iter() {
                if matches!(action, Action::Workspace(_)) && rect.contains(lx, ly) {
                    over_workspace = true;
                    break;
                }
            }
        }
        if over_workspace {
            self.scroll_acc += dy;
            if self.scroll_acc.abs() >= 1.0 {
                // Scroll down (dy > 0) moves to the next workspace.
                self.cycle_workspace(self.scroll_acc > 0.0);
                self.scroll_acc = 0.0;
            }
            return;
        }

        // Otherwise vertical wheel adjusts volume (one notch = 1.0 -> 5 %).
        let delta = (-dy * 0.05) as f32;
        if delta.abs() > 0.0 {
            self.adjust_volume(delta);
        }
    }

    fn add_shelf_file(&mut self, file: gio::File) {
        if self.shelf.iter().any(|f| f.uri() == file.uri()) {
            return;
        }
        self.shelf.push(file);
        if self.shelf.len() > 12 {
            let overflow = self.shelf.len() - 12;
            self.shelf.drain(0..overflow);
        }
        if !self.hidden {
            self.expanded = true;
            self.menu_open = false;
        }
        self.show_toast(format!("На полочке файлов: {}", self.shelf.len()));
        self.last_region = None;
    }
}

// ---------------------------------------------------------------------------
// GTK wiring
// ---------------------------------------------------------------------------

fn install_css() {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    provider.load_from_data(
        "window.xunland, window.xunland drawingarea {\
            background-color: transparent;\
            background-image: none;\
            box-shadow: none;\
            border: none;\
            outline: none;\
         }",
    );
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

/// Create the layer-shell window, wire up controllers and return the shared state.
pub fn build(deps: UiDeps) -> Rc<RefCell<UiState>> {
    install_css();

    let window = gtk::ApplicationWindow::new(&deps.app);
    window.set_decorated(false);
    window.set_resizable(false);
    window.set_title(Some("XunLand"));
    window.add_css_class("xunland");

    let area = gtk::DrawingArea::new();
    area.set_hexpand(true);
    area.set_vexpand(true);
    area.set_can_focus(false);
    area.set_focusable(false);
    area.set_content_width(WINDOW_SIZE as i32);
    area.set_content_height(WINDOW_SIZE as i32);
    area.set_size_request(WINDOW_SIZE as i32, WINDOW_SIZE as i32);
    area.add_css_class("xunland-canvas");
    window.set_child(Some(&area));

    window.init_layer_shell();
    window.set_layer(Layer::Overlay);
    window.set_namespace(Some("xunland"));
    window.set_keyboard_mode(KeyboardMode::None);
    window.set_exclusive_zone(-1);
    window.set_default_size(WINDOW_SIZE as i32, WINDOW_SIZE as i32);

    let state = Rc::new(RefCell::new(UiState::new(deps, window.clone(), area.clone())));
    {
        let mut st = state.borrow_mut();
        st.apply_geometry();
    }

    // Draw callback: render, rebuild input region, publish the layout.
    {
        let rc = state.clone();
        let lay = state.borrow().layout.clone();
        area.set_draw_func(move |_area, cr, _w, _h| {
            let mut st = rc.borrow_mut();
            let mut fresh = Layout::default();
            st.draw(cr, &mut fresh);
            let region = st.build_input_region(&fresh);
            st.apply_input_region(region);
            *lay.borrow_mut() = fresh;
        });
    }

    // Animation tick: simulate springs and repaint at the compositor refresh rate.
    {
        let rc = state.clone();
        area.add_tick_callback(move |area, _clock| {
            let (dt, hidden) = {
                let mut st = rc.borrow_mut();
                let now = Instant::now();
                let dt = now
                    .saturating_duration_since(st.last_tick)
                    .as_secs_f64()
                    .clamp(0.0, 0.05);
                st.last_tick = now;
                st.tick(dt);
                (dt, st.hidden)
            };
            let _ = dt;
            if !hidden || rc.borrow().hidden {
                area.queue_draw();
            }
            glib::ControlFlow::Continue
        });
    }

    // Left mouse button: click / slider drag.
    {
        let rc = state.clone();
        let click = gtk::GestureClick::new();
        click.set_button(1);
        {
            let rc = rc.clone();
            click.connect_pressed(move |_, _n, x, y| {
                rc.borrow_mut().on_press(1, x, y);
            });
        }
        {
            let rc = rc.clone();
            click.connect_released(move |_, _n, _x, _y| {
                rc.borrow_mut().on_release();
            });
        }
        area.add_controller(click);
    }

    // Middle mouse button: play/pause or dismiss notification.
    {
        let rc = state.clone();
        let click = gtk::GestureClick::new();
        click.set_button(2);
        click.connect_pressed(move |_, _n, x, y| {
            let mut st = rc.borrow_mut();
            let (lx, ly) = st.physical_to_logical(x, y);
            st.pointer = Some((lx, ly));
            st.on_middle(lx, ly);
        });
        area.add_controller(click);
    }

    // Right mouse button: context menu.
    {
        let rc = state.clone();
        let click = gtk::GestureClick::new();
        click.set_button(3);
        click.connect_pressed(move |_, _n, x, y| {
            rc.borrow_mut().on_press(3, x, y);
        });
        area.add_controller(click);
    }

    // Pointer motion / enter / leave.
    {
        let motion = gtk::EventControllerMotion::new();
        {
            let rc = state.clone();
            motion.connect_enter(move |_, x, y| {
                rc.borrow_mut().on_motion(x, y);
            });
        }
        {
            let rc = state.clone();
            motion.connect_motion(move |_, x, y| {
                rc.borrow_mut().on_motion(x, y);
            });
        }
        {
            let rc = state.clone();
            motion.connect_leave(move |_| {
                rc.borrow_mut().on_leave();
            });
        }
        area.add_controller(motion);
    }

    // Scroll wheel / touchpad scroll.
    {
        let rc = state.clone();
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        scroll.connect_scroll(move |_, dx, dy| {
            rc.borrow_mut().on_scroll(dx, dy);
            glib::Propagation::Proceed
        });
        area.add_controller(scroll);
    }

    // Drag-and-drop files onto the island: local file shelf.
    {
        let rc = state.clone();
        let drop = gtk::DropTarget::new(gio::File::static_type(), gdk::DragAction::COPY);
        drop.connect_drop(move |_, value, _x, _y| match value.get::<gio::File>() {
            Ok(file) => {
                rc.borrow_mut().add_shelf_file(file);
                true
            }
            Err(_) => false,
        });
        area.add_controller(drop);
    }

    window.present();
    state
}

/// Drain `AppEvent`s from background threads into GTK on a light timeout.
pub fn install_event_pump(state: &Rc<RefCell<UiState>>, rx: mpsc::Receiver<AppEvent>) {
    let rc = state.clone();
    let rx = Rc::new(RefCell::new(rx));
    glib::timeout_add_local(Duration::from_millis(12), move || {
        let rx = rx.borrow();
        let mut st = rc.borrow_mut();
        let mut budget = 256;
        while budget > 0 {
            match rx.try_recv() {
                Ok(event) => {
                    st.handle_event(event);
                    budget -= 1;
                }
                Err(mpsc::TryRecvError::Empty) | Err(mpsc::TryRecvError::Disconnected) => break,
            }
        }
        glib::ControlFlow::Continue
    });
}
