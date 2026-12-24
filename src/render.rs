//! Pure Cairo + Pango renderer for the island.
//!
//! Everything is drawn inside a fixed logical canvas whose dimensions depend on
//! the configured screen edge and the forced rotation. The UI layer only feeds
//! this module physics values, snapshots and a local coordinate pointer; the
//! renderer in turn produces a [`Layout`] with hit-testable rectangles.

use std::f64::consts::{FRAC_PI_2, PI};

use gio::prelude::FileExt;
use gtk::cairo::{self, Context, LinearGradient, Operator};
use gtk::pango;
use pangocairo::functions::{create_layout, show_layout};

use crate::config::{Side, ThemeMode};
use crate::model::{Artwork, PlaybackStatus};
use crate::theme::{self, Rgb};
use crate::ui::{EXPANDED_LENGTH, OsdKind, UiState};

// ---------------------------------------------------------------------------
// Geometry helpers
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, px: f64, py: f64) -> bool {
        px >= self.x && py >= self.y && px <= self.x + self.w && py <= self.y + self.h
    }

    pub fn center(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn inset(&self, d: f64) -> Self {
        Self {
            x: self.x + d,
            y: self.y + d,
            w: (self.w - 2.0 * d).max(0.0),
            h: (self.h - 2.0 * d).max(0.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    Side,
    Rotation,
    Theme,
    Blur,
    AudioMute,
    MicMute,
    HideFullscreen,
    Quit,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Toggle,
    MediaPlayPause,
    MediaNext,
    MediaPrev,
    Workspace(u32),
    AudioMute,
    MicMute,
    NotifDismiss(u32),
    TimerPreset(u64),
    TimerToggle,
    TimerReset,
    StopwatchToggle,
    StopwatchReset,
    ShelfClear,
    ShelfOpen(usize),
    Menu(MenuAction),
}

/// Hit-test map produced by the renderer for the current frame.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub regions: Vec<(Rect, Action)>,
    pub menu_items: Vec<(Rect, MenuAction)>,
    pub capsule: Rect,
    pub bubble: Rect,
    pub has_bubble: bool,
    pub seek_track: Option<Rect>,
    pub vol_track: Option<Rect>,
    pub mic_track: Option<Rect>,
    pub notif_card: Option<Rect>,
    /// Logical canvas size in base (unrotated) coordinates.
    pub content: (f64, f64),
    /// Physical surface size in logical pixels.
    pub physical: (f64, f64),
    pub rotation: u16,
}

// ---------------------------------------------------------------------------
// Small drawing primitives
// ---------------------------------------------------------------------------

fn rrect(cr: &Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let w = w.max(0.0);
    let h = h.max(0.0);
    let r = r.clamp(0.0, w.min(h) / 2.0);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    cr.arc(x + r, y + r, r, PI, 3.0 * FRAC_PI_2);
    cr.close_path();
}

fn circle(cr: &Context, cx: f64, cy: f64, r: f64) {
    cr.new_sub_path();
    cr.arc(cx, cy, r.max(0.0), 0.0, 2.0 * PI);
    cr.close_path();
}

#[allow(clippy::too_many_arguments)]
fn draw_text(
    cr: &Context,
    family: &str,
    text: &str,
    x: f64,
    y: f64,
    width: f64,
    size: f64,
    weight: pango::Weight,
    color: Rgb,
    alpha: f32,
    align: pango::Alignment,
) -> f64 {
    if text.is_empty() || alpha <= 0.002 {
        return 0.0;
    }
    let layout = create_layout(cr);
    let mut desc = pango::FontDescription::from_string(family);
    desc.set_absolute_size(size * pango::SCALE as f64);
    desc.set_weight(weight);
    layout.set_font_description(Some(&desc));
    layout.set_text(text);
    layout.set_single_paragraph_mode(true);
    if width > 1.0 {
        layout.set_width((width * pango::SCALE as f64) as i32);
        layout.set_ellipsize(pango::EllipsizeMode::End);
        layout.set_alignment(align);
    } else {
        layout.set_alignment(align);
    }
    let (_, logical) = layout.pixel_extents();
    let logical_height = logical.height() as f64;
    cr.move_to(x, y);
    theme::set_color(cr, color, alpha);
    show_layout(cr, &layout);
    logical_height
}

fn draw_text_w(
    cr: &Context,
    family: &str,
    text: &str,
    x: f64,
    y: f64,
    width: f64,
    size: f64,
    weight: pango::Weight,
    color: Rgb,
    alpha: f32,
) -> f64 {
    draw_text(
        cr,
        family,
        text,
        x,
        y,
        width,
        size,
        weight,
        color,
        alpha,
        pango::Alignment::Left,
    )
}

fn draw_text_right(
    cr: &Context,
    family: &str,
    text: &str,
    x: f64,
    y: f64,
    width: f64,
    size: f64,
    weight: pango::Weight,
    color: Rgb,
    alpha: f32,
) -> f64 {
    draw_text(
        cr,
        family,
        text,
        x,
        y,
        width,
        size,
        weight,
        color,
        alpha,
        pango::Alignment::Right,
    )
}

fn draw_text_center(
    cr: &Context,
    family: &str,
    text: &str,
    x: f64,
    y: f64,
    width: f64,
    size: f64,
    weight: pango::Weight,
    color: Rgb,
    alpha: f32,
) -> f64 {
    draw_text(
        cr,
        family,
        text,
        x,
        y,
        width,
        size,
        weight,
        color,
        alpha,
        pango::Alignment::Center,
    )
}

// ---------------------------------------------------------------------------
// Vector icons (no external assets, no emoji fonts needed)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Icon {
    Play,
    Pause,
    Prev,
    Next,
    Speaker { muted: bool },
    Mic { muted: bool },
    Bell,
    Folder,
    Timer,
    Stopwatch,
    Close,
    Power,
    Bluetooth,
    Note,
}

fn shelf_name(f: &gio::File) -> String {
    f.basename()
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "файл".into())
}

fn draw_icon(cr: &Context, icon: Icon, cx: f64, cy: f64, size: f64, color: Rgb, alpha: f32) {
    let s = size;
    let h = s / 2.0;
    theme::set_color(cr, color, alpha);
    cr.save();
    match icon {
        Icon::Play => {
            cr.move_to(cx - 0.30 * s, cy - 0.44 * s);
            cr.line_to(cx + 0.46 * s, cy);
            cr.line_to(cx - 0.30 * s, cy + 0.44 * s);
            cr.close_path();
            cr.fill();
        }
        Icon::Pause => {
            let bw = 0.26 * s;
            let bh = 0.92 * s;
            rrect(cr, cx - 0.36 * s, cy - bh / 2.0, bw, bh, 0.07 * s);
            cr.fill();
            rrect(cr, cx + 0.10 * s, cy - bh / 2.0, bw, bh, 0.07 * s);
            cr.fill();
        }
        Icon::Prev | Icon::Next => {
            let dir = if matches!(icon, Icon::Next) { 1.0 } else { -1.0 };
            cr.move_to(cx - dir * 0.42 * s, cy);
            cr.line_to(cx + dir * 0.26 * s, cy - 0.40 * s);
            cr.line_to(cx + dir * 0.26 * s, cy + 0.40 * s);
            cr.close_path();
            cr.fill();
            cr.rectangle(
                cx + dir * 0.28 * s - 0.08 * s,
                cy - 0.42 * s,
                0.16 * s,
                0.84 * s,
            );
            cr.fill();
        }
        Icon::Speaker { muted } => {
            cr.move_to(cx - 0.46 * s, cy - 0.16 * s);
            cr.line_to(cx - 0.22 * s, cy - 0.16 * s);
            cr.line_to(cx + 0.06 * s, cy - 0.42 * s);
            cr.line_to(cx + 0.06 * s, cy + 0.42 * s);
            cr.line_to(cx - 0.22 * s, cy + 0.16 * s);
            cr.line_to(cx - 0.46 * s, cy + 0.16 * s);
            cr.close_path();
            cr.fill();
            cr.set_line_width((0.11 * s).max(1.4));
            cr.set_line_cap(cairo::LineCap::Round);
            if muted {
                cr.move_to(cx + 0.20 * s, cy - 0.22 * s);
                cr.line_to(cx + 0.46 * s, cy + 0.22 * s);
                cr.move_to(cx + 0.46 * s, cy - 0.22 * s);
                cr.line_to(cx + 0.20 * s, cy + 0.22 * s);
                cr.stroke();
            } else {
                for r in [0.22_f64, 0.40] {
                    cr.new_sub_path();
                    cr.arc(cx + 0.06 * s, cy, r * s, -0.85, 0.85);
                    cr.stroke();
                }
            }
        }
        Icon::Mic { muted } => {
            rrect(cr, cx - 0.17 * s, cy - 0.46 * s, 0.34 * s, 0.58 * s, 0.17 * s);
            cr.fill();
            cr.set_line_width((0.11 * s).max(1.4));
            cr.set_line_cap(cairo::LineCap::Round);
            cr.new_sub_path();
            cr.arc(cx, cy - 0.10 * s, 0.32 * s, 0.15, PI - 0.15);
            cr.stroke();
            cr.move_to(cx, cy + 0.22 * s);
            cr.line_to(cx, cy + 0.44 * s);
            cr.stroke();
            if muted {
                cr.move_to(cx - 0.42 * s, cy - 0.42 * s);
                cr.line_to(cx + 0.42 * s, cy + 0.42 * s);
                cr.stroke();
            }
        }
        Icon::Bell => {
            cr.set_line_width((0.11 * s).max(1.4));
            cr.set_line_join(cairo::LineJoin::Round);
            cr.move_to(cx - 0.38 * s, cy + 0.20 * s);
            cr.curve_to(cx - 0.26 * s, cy + 0.08 * s, cx - 0.26 * s, cy - 0.04 * s, cx - 0.26 * s, cy - 0.12 * s);
            cr.curve_to(cx - 0.26 * s, cy - 0.46 * s, cx + 0.26 * s, cy - 0.46 * s, cx + 0.26 * s, cy - 0.12 * s);
            cr.curve_to(cx + 0.26 * s, cy - 0.04 * s, cx + 0.26 * s, cy + 0.08 * s, cx + 0.38 * s, cy + 0.20 * s);
            cr.close_path();
            cr.fill_preserve();
            cr.stroke();
            circle(cr, cx, cy + 0.36 * s, 0.10 * s);
            cr.fill();
            circle(cr, cx, cy - 0.48 * s, 0.07 * s);
            cr.fill();
        }
        Icon::Folder => {
            rrect(cr, cx - 0.46 * s, cy - 0.28 * s, 0.42 * s, 0.24 * s, 0.07 * s);
            cr.fill();
            rrect(cr, cx - 0.46 * s, cy - 0.16 * s, 0.92 * s, 0.56 * s, 0.10 * s);
            cr.fill();
        }
        Icon::Timer | Icon::Stopwatch => {
            cr.set_line_width((0.10 * s).max(1.4));
            circle(cr, cx, cy + 0.06 * s, 0.38 * s);
            cr.stroke();
            cr.set_line_cap(cairo::LineCap::Round);
            cr.move_to(cx, cy + 0.06 * s);
            cr.line_to(cx, cy - 0.18 * s);
            cr.move_to(cx, cy + 0.06 * s);
            cr.line_to(cx + 0.16 * s, cy + 0.14 * s);
            cr.stroke();
            cr.rectangle(cx - 0.10 * s, cy - 0.50 * s, 0.20 * s, 0.10 * s);
            cr.fill();
        }
        Icon::Close => {
            cr.set_line_width((0.12 * s).max(1.5));
            cr.set_line_cap(cairo::LineCap::Round);
            cr.move_to(cx - 0.34 * s, cy - 0.34 * s);
            cr.line_to(cx + 0.34 * s, cy + 0.34 * s);
            cr.move_to(cx + 0.34 * s, cy - 0.34 * s);
            cr.line_to(cx - 0.34 * s, cy + 0.34 * s);
            cr.stroke();
        }
        Icon::Power => {
            cr.set_line_width((0.12 * s).max(1.5));
            cr.set_line_cap(cairo::LineCap::Round);
            cr.new_sub_path();
            cr.arc(cx, cy + 0.04 * s, 0.36 * s, -PI / 2.0 + 0.55, PI * 1.5 - 0.55);
            cr.stroke();
            cr.move_to(cx, cy - 0.46 * s);
            cr.line_to(cx, cy - 0.02 * s);
            cr.stroke();
        }
        Icon::Bluetooth => {
            cr.set_line_width((0.10 * s).max(1.4));
            cr.set_line_join(cairo::LineJoin::Round);
            cr.set_line_cap(cairo::LineCap::Round);
            cr.move_to(cx - 0.26 * s, cy - 0.20 * s);
            cr.line_to(cx + 0.26 * s, cy + 0.22 * s);
            cr.line_to(cx, cy + 0.46 * s);
            cr.line_to(cx, cy - 0.46 * s);
            cr.line_to(cx + 0.26 * s, cy - 0.22 * s);
            cr.line_to(cx - 0.26 * s, cy + 0.20 * s);
            cr.stroke();
        }
        Icon::Note => {
            cr.set_line_width((0.11 * s).max(1.4));
            cr.set_line_cap(cairo::LineCap::Round);
            cr.move_to(cx + 0.14 * s, cy - 0.42 * s);
            cr.line_to(cx + 0.14 * s, cy + 0.22 * s);
            cr.stroke();
            cr.move_to(cx + 0.14 * s, cy - 0.42 * s);
            cr.line_to(cx + 0.42 * s, cy - 0.30 * s);
            cr.stroke();
            cr.save();
            cr.translate(cx - 0.10 * s, cy + 0.28 * s);
            cr.rotate(-0.35);
            cr.scale(0.24 * s, 0.18 * s);
            circle(cr, 0.0, 0.0, 1.0);
            cr.restore();
            cr.fill();
        }
    }
    let _ = h;
    cr.restore();
}

fn draw_equalizer(cr: &Context, x: f64, y: f64, w: f64, h: f64, t: f64, playing: bool, color: Rgb, alpha: f32) {
    let n = 4usize;
    let gap = 2.5;
    let bw = ((w - gap * (n as f64 - 1.0)) / n as f64).max(1.5);
    theme::set_color(cr, color, alpha);
    for i in 0..n {
        let phase = i as f64 * 1.7;
        let level = if playing {
            let a = (t * 6.8 + phase).sin();
            let b = (t * 3.9 + phase * 0.6).sin();
            (0.35 + 0.36 * a + 0.24 * b).clamp(0.12, 1.0)
        } else {
            0.28 + 0.1 * (i as f64 * 0.9).sin().abs()
        };
        let bh = (h * level).max(2.0);
        let bx = x + i as f64 * (bw + gap);
        rrect(cr, bx, y + h - bh, bw, bh, bw / 2.0);
        cr.fill();
    }
}

// ---------------------------------------------------------------------------
// Time / number formatting
// ---------------------------------------------------------------------------

fn local_now() -> (i32, i32, i32, i32, i32) {
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        (tm.tm_hour, tm.tm_min, tm.tm_wday, tm.tm_mday, tm.tm_mon)
    }
}

fn clock_strings() -> (String, String) {
    const DAYS: [&str; 7] = ["Вс", "Пн", "Вт", "Ср", "Чт", "Пт", "Сб"];
    const MONTHS: [&str; 12] = [
        "янв", "фев", "мар", "апр", "мая", "июн", "июл", "авг", "сен", "окт", "ноя", "дек",
    ];
    let (h, m, wd, d, mo) = local_now();
    let day = DAYS[(wd.clamp(0, 6)) as usize];
    let month = MONTHS[(mo.clamp(0, 11)) as usize];
    (format!("{h:02}:{m:02}"), format!("{day}, {d} {month}"))
}

pub(crate) fn fmt_duration(secs: f64) -> String {
    let total = secs.max(0.0) as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn fmt_stopwatch(secs: f64) -> String {
    let total = secs.max(0.0);
    let m = (total / 60.0) as u64;
    let s = total % 60.0;
    format!("{m:02}:{s:04.1}")
}

fn fmt_rate(bps: f64) -> String {
    let v = bps.max(0.0);
    if v < 1024.0 {
        format!("{v:.0}Б")
    } else if v < 1024.0 * 1024.0 {
        format!("{:.1}К", v / 1024.0)
    } else {
        format!("{:.1}М", v / 1024.0 / 1024.0)
    }
}

fn short_text(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn hex_color(c: Rgb) -> String {
    format!(
        "#{:02X}{:02X}{:02X}",
        (c[0].clamp(0.0, 1.0) * 255.0) as u8,
        (c[1].clamp(0.0, 1.0) * 255.0) as u8,
        (c[2].clamp(0.0, 1.0) * 255.0) as u8
    )
}

// ---------------------------------------------------------------------------
// UiState rendering
// ---------------------------------------------------------------------------

impl UiState {
    /// Draw the whole island into `cr` and fill `lay` with fresh hit regions.
    pub fn draw(&mut self, cr: &Context, lay: &mut Layout) {
        *lay = Layout::default();
        let (cw, ch, pw, ph) = crate::ui::canvas_metrics(&self.config);
        lay.content = (cw, ch);
        lay.physical = (pw, ph);
        lay.rotation = self.config.general.rotation;

        cr.save();
        cr.set_operator(Operator::Source);
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.0);
        cr.paint();
        cr.set_operator(Operator::Over);

        if self.hidden {
            cr.restore();
            return;
        }

        // Base logical canvas rotated around the physical surface centre.
        cr.translate(pw / 2.0, ph / 2.0);
        let rot = self.config.general.rotation as f64;
        if rot.abs() > f64::EPSILON {
            cr.rotate(rot.to_radians());
        }
        cr.translate(-cw / 2.0, -ch / 2.0);

        let side = self.config.general.side;
        let vertical = side.is_vertical();
        let cx = cw / 2.0;
        let cy = ch / 2.0;
        let len = self.length.value.max(12.0);
        let thick = self.thickness.value.max(10.0);
        let cap = if vertical {
            Rect::new(cx - thick / 2.0, cy - len / 2.0, thick, len)
        } else {
            Rect::new(cx - len / 2.0, cy - thick / 2.0, len, thick)
        };
        lay.capsule = cap;
        let rad = self.radius.value.clamp(0.0, cap.w.min(cap.h) / 2.0);

        let fallback = theme::parse_hex(&self.config.media.accent_fallback)
            .unwrap_or(theme::FALLBACK_ACCENT);
        let pal: [Rgb; 4] = self
            .media
            .active()
            .and_then(|p| p.art.as_ref())
            .map(|a| a.palette)
            .unwrap_or([
                fallback,
                theme::scale(fallback, 0.70),
                theme::mix(fallback, [1.0, 1.0, 1.0], 0.38),
                theme::scale(fallback, 0.48),
            ]);

        let cu = self.content.unit();

        // Soft multi-layer shadow when the card is expanded.
        if cu > 0.01 {
            for (i, grow) in [7.0_f64, 14.0, 22.0].iter().enumerate() {
                let k = (i as f64 + 1.0) / 3.0;
                rrect(
                    cr,
                    cap.x - grow,
                    cap.y - grow,
                    cap.w + grow * 2.0,
                    cap.h + grow * 2.0,
                    rad + grow,
                );
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.085 * cu / (1.0 + k * 2.2));
                cr.fill();
            }
        }

        // Capsule background.
        let glass = self.config.general.theme == ThemeMode::Glass;
        let base_col = if glass {
            theme::mix(theme::OLED_BASE, pal[0], 0.11)
        } else {
            theme::OLED_BASE
        };
        let bg_alpha = if glass {
            (self.config.general.opacity * 0.60).clamp(0.22, 0.9) as f32
        } else {
            self.config.general.opacity as f32
        };
        rrect(cr, cap.x, cap.y, cap.w, cap.h, rad);
        theme::set_color(cr, base_col, bg_alpha);
        cr.fill();

        // 1 px animated gradient border from the artwork palette.
        let (gx0, gy0, gx1, gy1) = if vertical {
            (cx, cap.y, cx, cap.y + cap.h)
        } else {
            (cap.x, cy, cap.x + cap.w, cy)
        };
        let grad = LinearGradient::new(gx0, gy0, gx1, gy1);
        let stops = [(0.0, pal[0], 0.82), (0.34, pal[1], 0.5), (0.68, pal[2], 0.62), (1.0, pal[0], 0.82)];
        for (off, c, a) in stops {
            grad.add_color_stop_rgba(
                off,
                c[0] as f64,
                c[1] as f64,
                c[2] as f64,
                a * (if glass { 1.0 } else { 0.9 }),
            );
        }
        rrect(cr, cap.x + 0.65, cap.y + 0.65, cap.w - 1.3, cap.h - 1.3, (rad - 0.65).max(0.0));
        let _ = cr.set_source(&grad);
        cr.set_line_width(1.3);
        cr.stroke();

        // Expanded dashboard (clipped to the animated capsule, faded by `content`).
        if cu > 0.004 {
            cr.save();
            rrect(cr, cap.x, cap.y, cap.w, cap.h, rad);
            cr.clip();
            let (ew, eh) = if vertical {
                (self.config.geometry.expanded_thickness, EXPANDED_LENGTH)
            } else {
                (EXPANDED_LENGTH, self.config.geometry.expanded_thickness)
            };
            let fx = cx - ew / 2.0;
            let fy = cy - eh / 2.0;
            cr.push_group();
            if self.menu_open {
                self.draw_menu(cr, lay, fx, fy, ew, eh);
            } else if vertical {
                self.draw_expanded_v(cr, lay, fx, fy, ew, eh);
            } else {
                self.draw_expanded_h(cr, lay, fx, fy, ew, eh);
            }
            let _ = cr.pop_group_to_source();
            cr.paint_with_alpha(cu);
            cr.restore();
        }

        // Collapsed capsule content.
        let collapsed_alpha = (1.0 - cu).clamp(0.0, 1.0);
        if collapsed_alpha > 0.008 {
            cr.save();
            rrect(cr, cap.x, cap.y, cap.w, cap.h, rad);
            cr.clip();
            let (fw, fh) = if vertical {
                (self.config.geometry.collapsed_thickness, self.config.geometry.collapsed_length)
            } else {
                (self.config.geometry.collapsed_length, self.config.geometry.collapsed_thickness)
            };
            let fx = cx - fw / 2.0;
            let fy = cy - fh / 2.0;
            let osd_a = if self.osd.is_some() { self.osd_alpha() } else { 1.0 };
            cr.push_group();
            self.draw_collapsed(cr, lay, fx, fy, fw, fh, vertical, &pal);
            let _ = cr.pop_group_to_source();
            cr.paint_with_alpha(collapsed_alpha * osd_a.clamp(0.0, 1.0));
            cr.restore();
        }

        // Detached live-activity bubble.
        let split = self.bubble.value();
        let bubble_alpha = split.clamp(0.0, 1.0) * (1.0 - cu).clamp(0.0, 1.0);
        if bubble_alpha > 0.01 {
            let size = self.config.geometry.bubble_size;
            let dist = (if vertical { cap.h / 2.0 } else { cap.w / 2.0 })
                + self.config.geometry.bubble_gap
                + size / 2.0;
            let (bx, by) = if vertical {
                (cx, cy + dist * split)
            } else {
                (cx + dist * split, cy)
            };
            lay.bubble = Rect::new(bx - size / 2.0, by - size / 2.0, size, size);
            lay.has_bubble = true;
            cr.push_group();
            self.draw_bubble(cr, bx, by, size, &pal, t_seconds(self.time));
            let _ = cr.pop_group_to_source();
            cr.paint_with_alpha(bubble_alpha);
            lay.regions.push((lay.bubble, Action::Toggle));
        } else {
            lay.has_bubble = false;
        }

        cr.restore();
    }

    // -----------------------------------------------------------------------
    // Collapsed capsule
    // -----------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn draw_collapsed(
        &mut self,
        cr: &Context,
        lay: &mut Layout,
        fx: f64,
        fy: f64,
        fw: f64,
        fh: f64,
        vertical: bool,
        pal: &[Rgb; 4],
    ) {
        let family = self.config.general.font_family.clone();
        let accent = pal[0];
        let t = t_seconds(self.time);

        // 1. Volume / mic OSD or toast.
        if let Some(osd) = self.osd.clone() {
            match &osd.kind {
                OsdKind::Toast(msg) => {
                    let msg = msg.clone();
                    if vertical {
                        draw_icon(cr, Icon::Bell, fx + fw / 2.0, fy + 46.0, 22.0, accent, 0.95);
                        draw_text_center(
                            cr, &family, &msg, fx + 3.0, fy + 76.0, fw - 6.0, 9.0,
                            pango::Weight::Medium, theme::TEXT, 0.9,
                        );
                    } else {
                        draw_icon(cr, Icon::Bell, fx + 24.0, fy + fh / 2.0, 20.0, accent, 0.95);
                        draw_text_w(
                            cr, &family, &msg, fx + 44.0, fy + 13.0, fw - 58.0, 11.5,
                            pango::Weight::Medium, theme::TEXT, 0.92,
                        );
                    }
                    return;
                }
                OsdKind::Volume | OsdKind::Mic => {
                    let mic = matches!(osd.kind, OsdKind::Mic);
                    let muted = if mic { self.audio.mic_muted } else { self.audio.muted };
                    let value = if mic {
                        self.audio.mic_volume.clamp(0.0, 1.0) as f64
                    } else {
                        self.audio.volume.clamp(0.0, 1.0) as f64
                    };
                    let icon = if mic {
                        Icon::Mic { muted }
                    } else {
                        Icon::Speaker { muted }
                    };
                    let pct = format!("{:.0}%", value * 100.0);
                    if vertical {
                        draw_icon(cr, icon, fx + fw / 2.0, fy + 38.0, 22.0, if muted { theme::TEXT_DIM } else { accent }, 1.0);
                        let (tx, ty, tw, th) = (fx + fw / 2.0 - 4.0, fy + 68.0, 8.0, fh - 126.0);
                        rrect(cr, tx, ty, tw, th, 4.0);
                        theme::set_color(cr, [1.0, 1.0, 1.0], 0.10);
                        cr.fill();
                        let fill_h = th * value;
                        rrect(cr, tx, ty + th - fill_h, tw, fill_h, 4.0);
                        theme::set_color(cr, if muted { theme::TEXT_FAINT } else { accent }, 0.95);
                        cr.fill();
                        draw_text_center(
                            cr, &family, &pct, fx, fy + fh - 42.0, fw, 11.0,
                            pango::Weight::Semibold, theme::TEXT, 0.95,
                        );
                    } else {
                        draw_icon(cr, icon, fx + 25.0, fy + fh / 2.0, 20.0, if muted { theme::TEXT_DIM } else { accent }, 1.0);
                        let (tx, ty, tw, th) = (fx + 48.0, fy + fh / 2.0 - 3.0, fw - 100.0, 6.0);
                        rrect(cr, tx, ty, tw, th, 3.0);
                        theme::set_color(cr, [1.0, 1.0, 1.0], 0.10);
                        cr.fill();
                        let fill_w = tw * value;
                        rrect(cr, tx, ty, fill_w, th, 3.0);
                        theme::set_color(cr, if muted { theme::TEXT_FAINT } else { accent }, 0.95);
                        cr.fill();
                        circle(cr, tx + fill_w, ty + th / 2.0, 5.0);
                        theme::set_color(cr, theme::TEXT, 0.95);
                        cr.fill();
                        draw_text_right(
                            cr, &family, &pct, fx + fw - 52.0, fy + 14.0, 40.0, 12.0,
                            pango::Weight::Semibold, theme::TEXT, 0.95,
                        );
                    }
                    return;
                }
            }
        }

        // 2. Active media.
        if let Some(player) = self.media.active().cloned() {
            let playing = player.status == PlaybackStatus::Playing;
            let art = player.art.clone();
            if vertical {
                let art_size = 36.0;
                self.draw_art(cr, fx + (fw - art_size) / 2.0, fy + 5.0, art_size, art_size, 12.0, art.as_ref(), pal);
                draw_text_center(
                    cr, &family, &player.title, fx + 3.0, fy + 48.0, fw - 6.0, 9.5,
                    pango::Weight::Semibold, theme::TEXT, 0.95,
                );
                draw_equalizer(cr, fx + (fw - 24.0) / 2.0, fy + fh - 46.0, 24.0, 16.0, t, playing, accent, 0.9);
                // thin progress line at the bottom
                let (pos, len_us) = (player.live_position_us(), player.length_us.max(1));
                let ratio = (pos as f64 / len_us as f64).clamp(0.0, 1.0);
                rrect(cr, fx + 9.0, fy + fh - 15.0, fw - 18.0, 3.0, 1.5);
                theme::set_color(cr, [1.0, 1.0, 1.0], 0.12);
                cr.fill();
                if ratio > 0.0 {
                    rrect(cr, fx + 9.0, fy + fh - 15.0, (fw - 18.0) * ratio, 3.0, 1.5);
                    theme::set_color(cr, accent, 0.95);
                    cr.fill();
                }
            } else {
                let art_size = 34.0;
                self.draw_art(cr, fx + 6.0, fy + (fh - art_size) / 2.0, art_size, art_size, 11.0, art.as_ref(), pal);
                let tx = fx + 48.0;
                let tw = fw - 48.0 - 42.0;
                draw_text_w(
                    cr, &family, &player.title, tx, fy + 7.0, tw, 12.0,
                    pango::Weight::Semibold, theme::TEXT, 0.96,
                );
                let sub = if player.artist.trim().is_empty() { &player.album } else { &player.artist };
                draw_text_w(
                    cr, &family, sub, tx, fy + 24.0, tw, 10.0,
                    pango::Weight::Normal, theme::TEXT_DIM, 0.9,
                );
                draw_equalizer(cr, fx + fw - 38.0, fy + 15.0, 22.0, 16.0, t, playing, accent, 0.92);
                // progress line at the bottom edge
                let (pos, len_us) = (player.live_position_us(), player.length_us.max(1));
                let ratio = (pos as f64 / len_us as f64).clamp(0.0, 1.0);
                rrect(cr, fx + 48.0, fy + fh - 6.0, fw - 48.0 - 10.0, 2.0, 1.0);
                theme::set_color(cr, [1.0, 1.0, 1.0], 0.10);
                cr.fill();
                if ratio > 0.0 {
                    rrect(cr, fx + 48.0, fy + fh - 6.0, (fw - 58.0) * ratio, 2.0, 1.0);
                    theme::set_color(cr, accent, 0.95);
                    cr.fill();
                }
            }
            return;
        }

        // 3. Running timer.
        if self.timer.running || self.timer.remaining < self.timer.duration - 0.05 && self.timer.remaining > 0.0 {
            let text = fmt_duration(self.timer.remaining.ceil());
            if vertical {
                draw_icon(cr, Icon::Timer, fx + fw / 2.0, fy + 42.0, 20.0, accent, 0.95);
                draw_text_center(cr, &family, &text, fx, fy + 68.0, fw, 12.0, pango::Weight::Semibold, theme::TEXT, 0.96);
                draw_text_center(cr, &family, "таймер", fx, fy + 92.0, fw, 9.0, pango::Weight::Normal, theme::TEXT_FAINT, 0.9);
            } else {
                draw_icon(cr, Icon::Timer, fx + 26.0, fy + fh / 2.0, 20.0, accent, 0.95);
                draw_text_w(cr, &family, "Таймер", fx + 48.0, fy + 8.0, 80.0, 9.5, pango::Weight::Normal, theme::TEXT_DIM, 0.85);
                draw_text_w(cr, &family, &text, fx + 48.0, fy + 20.0, fw - 64.0, 13.0, pango::Weight::Semibold, theme::TEXT, 0.96);
            }
            return;
        }

        // 4. Clock + date (default).
        let (clock, date) = clock_strings();
        if vertical {
            draw_text_center(cr, &family, &clock, fx, fy + 70.0, fw, 13.0, pango::Weight::Bold, theme::TEXT, 0.96);
            let short_date = date.split(',').next().unwrap_or("");
            draw_text_center(cr, &family, short_date, fx, fy + 92.0, fw, 9.0, pango::Weight::Normal, theme::TEXT_FAINT, 0.95);
        } else {
            draw_text_w(cr, &family, &clock, fx + 16.0, fy + 12.0, 52.0, 16.0, pango::Weight::Bold, theme::TEXT, 0.97);
            rrect(cr, fx + 74.0, fy + 14.0, 1.0, 18.0, 0.5);
            theme::set_color(cr, theme::TEXT, 0.14);
            cr.fill();
            draw_text_w(cr, &family, &date, fx + 85.0, fy + 15.5, fw - 100.0, 11.0, pango::Weight::Normal, theme::TEXT_DIM, 0.95);
        }
        let _ = lay;
    }

    // -----------------------------------------------------------------------
    // Detached bubble
    // -----------------------------------------------------------------------

    fn draw_bubble(&mut self, cr: &Context, bx: f64, by: f64, size: f64, pal: &[Rgb; 4], t: f64) {
        let family = self.config.general.font_family.clone();
        let accent = pal[0];
        let r = size / 2.0;
        // shadow
        circle(cr, bx, by + 2.0, r + 2.0);
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.30);
        cr.fill();
        // background
        let glass = self.config.general.theme == ThemeMode::Glass;
        let bg = if glass {
            theme::mix(theme::OLED_BASE, accent, 0.22)
        } else {
            theme::mix(theme::OLED_BASE, accent, 0.06)
        };
        circle(cr, bx, by, r);
        theme::set_color(cr, bg, if glass { 0.78 } else { 0.98 });
        cr.fill();
        // ring
        let grad = LinearGradient::new(bx - r, by - r, bx + r, by + r);
        grad.add_color_stop_rgba(0.0, pal[0][0] as f64, pal[0][1] as f64, pal[0][2] as f64, 0.95);
        grad.add_color_stop_rgba(0.5, pal[2][0] as f64, pal[2][1] as f64, pal[2][2] as f64, 0.65);
        grad.add_color_stop_rgba(1.0, pal[1][0] as f64, pal[1][1] as f64, pal[1][2] as f64, 0.95);
        circle(cr, bx, by, r - 0.8);
        let _ = cr.set_source(&grad);
        cr.set_line_width(1.6);
        cr.stroke();

        cr.save();
        circle(cr, bx, by, r - 2.0);
        cr.clip();

        // Priority: fresh notifications -> timer -> playing media -> shelf.
        if let Some(n) = self.notifications.first().cloned() {
            // accent wash
            let rg = cairo::RadialGradient::new(bx, by - r * 0.4, r * 0.1, bx, by, r * 1.2);
            rg.add_color_stop_rgba(0.0, accent[0] as f64, accent[1] as f64, accent[2] as f64, 0.55);
            rg.add_color_stop_rgba(1.0, accent[0] as f64, accent[1] as f64, accent[2] as f64, 0.0);
            cr.rectangle(bx - r, by - r, size, size);
            let _ = cr.set_source(&rg);
            cr.fill();
            draw_icon(cr, Icon::Bell, bx, by - 2.0, size * 0.44, theme::TEXT, 0.95);
            let count = self.notifications.len();
            if count > 1 {
                let badge = format!("{count}");
                circle(cr, bx + r * 0.52, by - r * 0.52, 10.0);
                theme::set_color(cr, theme::BAD, 0.98);
                cr.fill();
                draw_text_center(cr, &family, &badge, bx + r * 0.52 - 10.0, by - r * 0.52 - 7.0, 20.0, 9.0, pango::Weight::Bold, [0.08, 0.08, 0.09], 1.0);
            }
            let _ = n;
        } else if self.timer.running || (self.timer.remaining > 0.0 && self.timer.remaining < self.timer.duration - 0.05) {
            let text = fmt_duration(self.timer.remaining.ceil());
            draw_icon(cr, Icon::Timer, bx, by - r * 0.24, size * 0.34, accent, 0.95);
            draw_text_center(cr, &family, &text, bx - r, by + r * 0.12, size, 13.0, pango::Weight::Bold, theme::TEXT, 0.97);
        } else if let Some(player) = self.media.active().cloned() {
            if let Some(art) = player.art.clone() {
                self.draw_art(cr, bx - r, by - r, size, size, r, Some(&art), pal);
            } else {
                self.draw_art(cr, bx - r, by - r, size, size, r, None, pal);
            }
            // darken bottom + equalizer overlay
            let lg = LinearGradient::new(bx, by - r * 0.2, bx, by + r);
            lg.add_color_stop_rgba(0.0, 0.0, 0.0, 0.0, 0.0);
            lg.add_color_stop_rgba(1.0, 0.0, 0.0, 0.0, 0.55);
            cr.rectangle(bx - r, by - r, size, size);
            let _ = cr.set_source(&lg);
            cr.fill();
            let playing = player.status == PlaybackStatus::Playing;
            draw_equalizer(cr, bx - 15.0, by + r - 23.0, 30.0, 14.0, t, playing, theme::TEXT, 0.96);
        } else if !self.shelf.is_empty() {
            draw_icon(cr, Icon::Folder, bx, by - 3.0, size * 0.40, accent, 0.95);
            draw_text_center(cr, &family, &format!("{}", self.shelf.len()), bx - r, by + r * 0.22, size, 12.0, pango::Weight::Bold, theme::TEXT, 0.95);
        } else {
            draw_icon(cr, Icon::Note, bx, by, size * 0.4, accent, 0.95);
        }
        cr.restore();
    }

    // -----------------------------------------------------------------------
    // Expanded dashboard — horizontal (top / bottom edges): 560 x 336
    // -----------------------------------------------------------------------

    fn draw_expanded_h(&mut self, cr: &Context, lay: &mut Layout, fx: f64, fy: f64, _w: f64, _h: f64) {
        let family = self.config.general.font_family.clone();
        let accent = self.accent();

        // Left column: media + workspaces + stopwatch.
        let lx = fx + 18.0;
        let lw = 228.0;
        self.draw_media_block(cr, lay, lx, fy + 18.0, lw, 96.0, &family, accent);
        self.draw_workspaces(cr, lay, lx, fy + 212.0, lw, &family, accent);
        self.draw_stopwatch(cr, lay, lx, fy + 272.0, lw, &family, accent);
        draw_text_w(
            cr, &family, "XunLand · ЛКМ свернуть · ПКМ меню", lx, fy + 310.0, lw, 9.0,
            pango::Weight::Normal, theme::TEXT_FAINT, 0.8,
        );

        // Right column.
        let rx = fx + 262.0;
        let rw = 280.0;
        let pal = self.palette_or_fallback();
        self.draw_header(cr, rx, fy + 15.0, rw, &family, accent, &pal);
        self.draw_stats(cr, rx, fy + 46.0, rw, 54.0, &family, accent);
        self.draw_info_line(cr, rx, fy + 107.0, rw, &family, accent);
        self.draw_audio_row(cr, lay, rx, fy + 131.0, rw, false, &family, accent);
        self.draw_audio_row(cr, lay, rx, fy + 160.0, rw, true, &family, accent);
        self.draw_notification_or_shelf(cr, lay, rx, fy + 193.0, rw, 54.0, &family, accent);
        self.draw_timer_row(cr, lay, rx, fy + 256.0, rw, &family, accent);
        self.draw_timer_footer(cr, rx, fy + 301.0, rw, &family, accent);
    }

    // -----------------------------------------------------------------------
    // Expanded dashboard — vertical (left / right edges): 336 x 560
    // -----------------------------------------------------------------------

    fn draw_expanded_v(&mut self, cr: &Context, lay: &mut Layout, fx: f64, fy: f64, _w: f64, _h: f64) {
        let family = self.config.general.font_family.clone();
        let accent = self.accent();
        let x = fx + 16.0;
        let w = 304.0;
        let pal = self.palette_or_fallback();

        self.draw_header(cr, x, fy + 13.0, w, &family, accent, &pal);
        self.draw_media_block(cr, lay, x, fy + 44.0, w, 80.0, &family, accent);
        self.draw_workspaces(cr, lay, x, fy + 222.0, w, &family, accent);
        self.draw_stats(cr, x, fy + 270.0, w, 54.0, &family, accent);
        self.draw_info_line(cr, x, fy + 329.0, w, &family, accent);
        self.draw_audio_row(cr, lay, x, fy + 348.0, w, false, &family, accent);
        self.draw_audio_row(cr, lay, x, fy + 376.0, w, true, &family, accent);
        self.draw_notification_or_shelf(cr, lay, x, fy + 408.0, w, 54.0, &family, accent);
        self.draw_timer_row(cr, lay, x, fy + 470.0, w, &family, accent);
        self.draw_stopwatch(cr, lay, x, fy + 512.0, w, &family, accent);
        draw_text_w(cr, &family, "XunLand · ЛКМ свернуть · ПКМ меню", x, fy + 542.0, w, 9.0, pango::Weight::Normal, theme::TEXT_FAINT, 0.75);
    }

    // -----------------------------------------------------------------------
    // Dashboard components
    // -----------------------------------------------------------------------

    fn palette_or_fallback(&self) -> [Rgb; 4] {
        let fallback = theme::parse_hex(&self.config.media.accent_fallback)
            .unwrap_or(theme::FALLBACK_ACCENT);
        self.media
            .active()
            .and_then(|p| p.art.as_ref())
            .map(|a| a.palette)
            .unwrap_or([
                fallback,
                theme::scale(fallback, 0.70),
                theme::mix(fallback, [1.0, 1.0, 1.0], 0.38),
                theme::scale(fallback, 0.48),
            ])
    }

    fn accent(&self) -> Rgb {
        self.palette_or_fallback()[0]
    }

    fn draw_header(&mut self, cr: &Context, x: f64, y: f64, w: f64, family: &str, accent: Rgb, pal: &[Rgb; 4]) {
        let (clock, date) = clock_strings();
        draw_text_w(cr, family, &clock, x, y, 72.0, 21.0, pango::Weight::Bold, theme::TEXT, 0.97);
        draw_text_w(cr, family, &date, x + 72.0, y + 8.0, (w - 190.0).max(10.0), 10.5, pango::Weight::Normal, theme::TEXT_DIM, 0.92);

        // Right cluster: bluetooth, battery.
        let mut right = x + w;
        if let Some(bat) = self.battery.clone() {
            if bat.present {
                let pct = bat.percent.clamp(0.0, 100.0) as f64;
                let charging = bat.state.to_ascii_lowercase().contains("charg");
                let col = if charging || pct > 35.0 { theme::GOOD } else if pct > 15.0 { theme::WARN } else { theme::BAD };
                right -= 38.0;
                draw_text_right(cr, family, &format!("{pct:.0}%"), right, y + 5.0, 38.0, 11.0, pango::Weight::Semibold, theme::TEXT, 0.94);
                right -= 26.0;
                // battery outline
                let bw = 22.0;
                let bh = 11.0;
                let bx = right;
                let by = y + 8.0;
                rrect(cr, bx, by, bw, bh, 3.0);
                theme::set_color(cr, theme::TEXT_DIM, 0.75);
                cr.set_line_width(1.2);
                cr.stroke();
                rrect(cr, bx + bw, by + 3.0, 2.2, bh - 6.0, 1.0);
                theme::set_color(cr, theme::TEXT_DIM, 0.75);
                cr.fill();
                let fw = ((bw - 4.0) * pct / 100.0).max(1.5);
                rrect(cr, bx + 2.0, by + 2.0, fw, bh - 4.0, 1.5);
                theme::set_color(cr, col, 0.95);
                cr.fill();
                right -= 8.0;
            }
        }
        if self.bluetooth.iter().any(|d| d.connected) {
            right -= 20.0;
            draw_icon(cr, Icon::Bluetooth, right + 8.0, y + 13.0, 15.0, accent, 0.95);
            right -= 2.0;
        }
        let _ = pal;
        let _ = right;
    }

    fn draw_stats(&mut self, cr: &Context, x: f64, y: f64, w: f64, h: f64, family: &str, accent: Rgb) {
        let gap = 6.0;
        let cw = (w - gap * 3.0) / 4.0;
        let s = &self.system;
        let cpu_col = if s.cpu_percent > 85.0 { theme::BAD } else if s.cpu_percent > 60.0 { theme::WARN } else { theme::GOOD };
        let temp = s.temp_c;
        let temp_col = match temp {
            Some(t) if t > 85.0 => theme::BAD,
            Some(t) if t > 70.0 => theme::WARN,
            _ => theme::GOOD,
        };
        let cards: [(&str, String, f64, Rgb); 4] = [
            ("ЦП", format!("{:.0}%", s.cpu_percent), (s.cpu_percent / 100.0) as f64, cpu_col),
            ("ОЗУ", format!("{:.0}%", s.mem_percent), (s.mem_percent / 100.0) as f64, accent),
            ("ТЕМП", temp.map(|t| format!("{t:.0}°")).unwrap_or_else(|| "—".into()), temp.map(|t| (t / 100.0) as f64).unwrap_or(0.0), temp_col),
            ("СЕТЬ", fmt_rate(s.net_rx_bps + s.net_tx_bps), ((s.net_rx_bps + s.net_tx_bps) / 1.0e7).clamp(0.0, 1.0), theme::WARN),
        ];
        for (i, (label, value, ratio, color)) in cards.iter().enumerate() {
            let cx = x + i as f64 * (cw + gap);
            rrect(cr, cx, y, cw, h, 11.0);
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.045);
            cr.fill();
            rrect(cr, cx + 0.5, y + 0.5, cw - 1.0, h - 1.0, 10.5);
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.055);
            cr.set_line_width(1.0);
            cr.stroke();
            draw_text_w(cr, family, label, cx + 8.0, y + 6.0, cw - 14.0, 8.5, pango::Weight::Semibold, theme::TEXT_FAINT, 0.95);
            draw_text_w(cr, family, value, cx + 8.0, y + 18.0, cw - 12.0, if value.len() > 4 { 12.5 } else { 14.5 }, pango::Weight::Bold, theme::TEXT, 0.96);
            // mini bar
            let bx = cx + 8.0;
            let bw = cw - 16.0;
            let by = y + h - 9.0;
            rrect(cr, bx, by, bw, 3.0, 1.5);
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.10);
            cr.fill();
            let fw = bw * ratio.clamp(0.0, 1.0);
            if fw > 0.4 {
                rrect(cr, bx, by, fw, 3.0, 1.5);
                theme::set_color(cr, *color, 0.95);
                cr.fill();
            }
        }
    }

    fn draw_info_line(&mut self, cr: &Context, x: f64, y: f64, w: f64, family: &str, accent: Rgb) {
        if self.config.modules.gpu {
            if let Some(gpu) = self.gpu.clone() {
                circle(cr, x + 4.0, y + 8.0, 3.0);
                theme::set_color(cr, accent, 0.95);
                cr.fill();
                let name = short_text(gpu.name.trim(), 15);
                let text = if name.is_empty() {
                    format!("GPU · {}% · {}°C", gpu.util, gpu.temp)
                } else {
                    format!("GPU {name} · {}% · {}°C", gpu.util, gpu.temp)
                };
                draw_text_w(cr, family, &text, x + 13.0, y + 1.0, w - 13.0, 10.5, pango::Weight::Medium, theme::TEXT_DIM, 0.95);
                return;
            }
        }
        if self.config.wm.show_active_window {
            if let Some(win) = self.wm.active_window.clone() {
                circle(cr, x + 4.0, y + 8.0, 3.0);
                theme::set_color(cr, accent, 0.95);
                cr.fill();
                let head = if win.app.is_empty() { String::new() } else { format!("{} · ", short_text(&win.app, 16)) };
                let text = format!("{head}{}", win.title);
                draw_text_w(cr, family, &text, x + 13.0, y + 1.0, w - 13.0, 10.5, pango::Weight::Medium, theme::TEXT_DIM, 0.95);
                return;
            }
        }
        let backend = if self.wm.backend.is_empty() { "рабочий стол" } else { &self.wm.backend };
        draw_text_w(cr, family, &format!("Оконный менеджер: {backend}"), x + 13.0, y + 1.0, w - 13.0, 10.0, pango::Weight::Normal, theme::TEXT_FAINT, 0.9);
        circle(cr, x + 4.0, y + 8.0, 3.0);
        theme::set_color(cr, accent, 0.65);
        cr.fill();
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_media_block(&mut self, cr: &Context, lay: &mut Layout, x: f64, y: f64, w: f64, art_size: f64, family: &str, accent: Rgb) {
        let pal = self.palette_or_fallback();
        let player = self.media.active().cloned();
        let art_size = art_size;

        // Artwork.
        match player.as_ref().and_then(|p| p.art.as_ref()) {
            Some(a) => self.draw_art(cr, x, y + 2.0, art_size, art_size, 16.0, Some(a), &pal),
            None => self.draw_art(cr, x, y + 2.0, art_size, art_size, 16.0, None, &pal),
        }

        let tx = x + art_size + 12.0;
        let tw = (w - art_size - 12.0).max(20.0);
        let (title, artist, album, status, can_prev, can_next, can_seek) = match &player {
            Some(p) => (
                p.title.clone(),
                p.artist.clone(),
                p.album.clone(),
                p.status,
                p.can_go_previous,
                p.can_go_next,
                p.can_seek,
            ),
            None => ("Ничего не играет".to_string(), "Запустите музыку в любом плеере".to_string(), String::new(), PlaybackStatus::Stopped, false, false, false),
        };
        draw_text_w(cr, family, &title, tx, y + 4.0, tw, 14.0, pango::Weight::Semibold, theme::TEXT, 0.97);
        draw_text_w(cr, family, &artist, tx, y + 25.0, tw, 11.5, pango::Weight::Normal, theme::TEXT_DIM, 0.95);
        if !album.trim().is_empty() && art_size >= 80.0 {
            draw_text_w(cr, family, &album, tx, y + 43.0, tw, 10.0, pango::Weight::Normal, theme::TEXT_FAINT, 0.9);
        }
        let (pos_us, len_us) = match &player {
            Some(p) => (p.live_position_us(), p.length_us.max(0)),
            None => (0, 0),
        };
        if player.is_some() {
            let playing = status == PlaybackStatus::Playing;
            let eq_y = y + 2.0 + art_size - 24.0;
            draw_equalizer(cr, tx, eq_y, 30.0, 16.0, t_seconds(self.time), playing, accent, 0.95);
            if !playing && status == PlaybackStatus::Paused {
                draw_text_w(cr, family, "пауза", tx + 38.0, eq_y + 2.0, tw - 38.0, 9.5, pango::Weight::Normal, theme::TEXT_FAINT, 0.9);
            }
        }

        // Progress / seek bar.
        let track_y = y + 2.0 + art_size + 12.0;
        let track_hit = Rect::new(x, track_y - 4.0, w, 18.0);
        if player.is_some() && can_seek {
            lay.seek_track = Some(track_hit);
        }
        let (shown_pos, len_ref) = match self.seek_preview {
            Some(p) => (p, len_us.max(1)),
            None => (pos_us, len_us.max(1)),
        };
        let ratio = if len_us > 0 { (shown_pos as f64 / len_ref as f64).clamp(0.0, 1.0) } else { 0.0 };
        let bar_y = track_y + 5.0;
        rrect(cr, x, bar_y, w, 4.0, 2.0);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.11);
        cr.fill();
        if ratio > 0.0 {
            rrect(cr, x, bar_y, w * ratio, 4.0, 2.0);
            theme::set_color(cr, if player.is_some() { accent } else { theme::TEXT_FAINT }, 0.95);
            cr.fill();
        }
        if player.is_some() {
            circle(cr, x + w * ratio, bar_y + 2.0, 5.0);
            theme::set_color(cr, theme::TEXT, 0.97);
            cr.fill();
        }
        let elapsed = fmt_duration(shown_pos as f64 / 1_000_000.0);
        let total = if len_us > 0 { fmt_duration(len_us as f64 / 1_000_000.0) } else { "--:--".into() };
        draw_text_w(cr, family, &elapsed, x, track_y + 15.0, 60.0, 10.0, pango::Weight::Medium, theme::TEXT_DIM, 0.92);
        draw_text_right(cr, family, &total, x + w - 60.0, track_y + 15.0, 60.0, 10.0, pango::Weight::Normal, theme::TEXT_FAINT, 0.92);

        // Transport controls.
        let cy = track_y + 48.0;
        let mid = x + w / 2.0;
        let btn = if player.is_some() { 1.0 } else { 0.35 };
        let prev_c = (mid - 66.0, cy);
        let next_c = (mid + 66.0, cy);
        let play_c = (mid, cy);
        draw_icon(cr, Icon::Prev, prev_c.0, prev_c.1, 20.0, if can_prev { theme::TEXT } else { theme::TEXT_FAINT }, 0.92 * btn);
        draw_icon(cr, Icon::Next, next_c.0, next_c.1, 20.0, if can_next { theme::TEXT } else { theme::TEXT_FAINT }, 0.92 * btn);
        circle(cr, play_c.0, play_c.1, 22.0);
        theme::set_color(cr, accent, 0.96 * (if player.is_some() { 1.0 } else { 0.35 }));
        cr.fill();
        // subtle top highlight on the play button
        circle(cr, play_c.0, play_c.1 - 1.0, 21.0);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.10);
        cr.set_line_width(1.0);
        cr.stroke();
        let play_icon = if status == PlaybackStatus::Playing { Icon::Pause } else { Icon::Play };
        draw_icon(cr, play_icon, play_c.0 + if matches!(play_icon, Icon::Play) { 1.5 } else { 0.0 }, play_c.1, 19.0, theme::OLED_BASE, 0.98);

        lay.regions.push((Rect::new(prev_c.0 - 22.0, prev_c.1 - 22.0, 44.0, 44.0), Action::MediaPrev));
        lay.regions.push((Rect::new(play_c.0 - 26.0, play_c.1 - 26.0, 52.0, 52.0), Action::MediaPlayPause));
        lay.regions.push((Rect::new(next_c.0 - 22.0, next_c.1 - 22.0, 44.0, 44.0), Action::MediaNext));
    }

    fn draw_workspaces(&mut self, cr: &Context, lay: &mut Layout, x: f64, y: f64, w: f64, family: &str, accent: Rgb) {
        draw_text_w(cr, family, "РАБОЧИЕ СТОЛЫ", x, y, w, 8.5, pango::Weight::Semibold, theme::TEXT_FAINT, 0.9);
        let chips_y = y + 14.0;
        let chip_h = 27.0;
        let ws = &self.wm.workspaces;
        if ws.is_empty() {
            rrect(cr, x, chips_y, w, chip_h, 12.0);
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.04);
            cr.fill();
            draw_text_w(cr, family, "нет данных WM", x + 10.0, chips_y + 7.0, w - 20.0, 10.0, pango::Weight::Normal, theme::TEXT_FAINT, 0.9);
            return;
        }
        let max_chips = 7usize;
        let n = ws.len().min(max_chips);
        let gap = 5.0;
        let chip_w = ((w - gap * (n as f64 - 1.0)) / n as f64).clamp(22.0, 46.0);
        for (i, item) in ws.iter().take(n).enumerate() {
            let cx = x + i as f64 * (chip_w + gap);
            let r = Rect::new(cx, chips_y, chip_w, chip_h);
            rrect(cr, r.x, r.y, r.w, r.h, 12.0);
            if item.active {
                theme::set_color(cr, accent, 0.95);
                cr.fill();
            } else {
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.055);
                cr.fill();
                rrect(cr, r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0, 11.5);
                if item.urgent {
                    theme::set_color(cr, theme::BAD, 0.75);
                } else {
                    cr.set_source_rgba(1.0, 1.0, 1.0, 0.07);
                }
                cr.set_line_width(1.0);
                cr.stroke();
            }
            let fallback_name = item.id.to_string();
            let raw_name = if item.name.trim().is_empty() { fallback_name.as_str() } else { item.name.as_str() };
            let label = short_text(raw_name, 4);
            let color = if item.active { theme::OLED_BASE } else if item.urgent { theme::BAD } else { theme::TEXT };
            draw_text_center(cr, family, &label, r.x, r.y + 6.0, r.w, 11.0, pango::Weight::Semibold, color, 0.96);
            lay.regions.push((r, Action::Workspace(item.id)));
        }
        if ws.len() > max_chips {
            draw_text_right(cr, family, &format!("+{}", ws.len() - max_chips), x + w - 24.0, chips_y + 8.0, 24.0, 9.5, pango::Weight::Medium, theme::TEXT_FAINT, 0.9);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_audio_row(&mut self, cr: &Context, lay: &mut Layout, x: f64, y: f64, w: f64, mic: bool, family: &str, accent: Rgb) {
        let muted = if mic { self.audio.mic_muted } else { self.audio.muted };
        let raw = if mic { self.audio.mic_volume } else { self.audio.volume };
        let value = raw.clamp(0.0, 1.0) as f64;
        let row_h = if mic { 24.0 } else { 28.0 };
        let icon_c = (x + 13.0, y + row_h / 2.0);
        let icon = if mic { Icon::Mic { muted } } else { Icon::Speaker { muted } };
        // icon button
        circle(cr, icon_c.0, icon_c.1, 13.0);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.055);
        cr.fill();
        draw_icon(cr, icon, icon_c.0, icon_c.1, 14.0, if muted { theme::TEXT_DIM } else { accent }, 0.96);
        let action = if mic { Action::MicMute } else { Action::AudioMute };
        lay.regions.push((Rect::new(x, y, 28.0, row_h), action));

        let pct_w = 38.0;
        let tx = x + 34.0;
        let tw = (w - 34.0 - pct_w - 6.0).max(20.0);
        let cy = y + row_h / 2.0;
        let track = Rect::new(tx, y + 2.0, tw, row_h - 4.0);
        if mic {
            lay.mic_track = Some(track);
        } else {
            lay.vol_track = Some(track);
        }
        rrect(cr, tx, cy - 2.0, tw, 4.0, 2.0);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.11);
        cr.fill();
        if value > 0.0 {
            rrect(cr, tx, cy - 2.0, tw * value, 4.0, 2.0);
            theme::set_color(cr, if muted { theme::TEXT_FAINT } else { accent }, 0.95);
            cr.fill();
        }
        circle(cr, tx + tw * value, cy, if mic { 4.0 } else { 5.0 });
        theme::set_color(cr, theme::TEXT, 0.96);
        cr.fill();
        draw_text_right(
            cr, family, &format!("{:.0}%", value * 100.0), x + w - pct_w, cy - 7.0, pct_w, 10.5,
            pango::Weight::Medium, if muted { theme::TEXT_FAINT } else { theme::TEXT_DIM }, 0.93,
        );
        if mic {
            draw_text_w(cr, family, "МИК", x + 34.0, y - 11.0, 60.0, 8.0, pango::Weight::Semibold, theme::TEXT_FAINT, 0.75);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_notification_or_shelf(&mut self, cr: &Context, lay: &mut Layout, x: f64, y: f64, w: f64, h: f64, family: &str, accent: Rgb) {
        let card = Rect::new(x, y, w, h);
        if let Some(n) = self.notifications.first().cloned() {
            lay.notif_card = Some(card);
            rrect(cr, x, y, w, h, 13.0);
            theme::set_color(cr, theme::mix(theme::OLED_BASE, accent, 0.16), 0.92);
            cr.fill();
            rrect(cr, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 12.5);
            theme::set_color(cr, accent, 0.35);
            cr.set_line_width(1.0);
            cr.stroke();
            let app = if n.app_name.trim().is_empty() { "Уведомление".to_string() } else { n.app_name.clone() };
            draw_text_w(cr, family, &app.to_uppercase(), x + 12.0, y + 7.0, w - 48.0, 8.5, pango::Weight::Semibold, accent, 0.95);
            draw_text_w(cr, family, &n.summary, x + 12.0, y + 19.0, w - 46.0, 12.0, pango::Weight::Semibold, theme::TEXT, 0.97);
            if !n.body.trim().is_empty() {
                draw_text_w(cr, family, &n.body, x + 12.0, y + 35.0, w - 28.0, 10.0, pango::Weight::Normal, theme::TEXT_DIM, 0.92);
            }
            // dismiss button
            let close = Rect::new(x + w - 30.0, y + 5.0, 24.0, 24.0);
            circle(cr, close.x + 12.0, close.y + 12.0, 11.0);
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.06);
            cr.fill();
            draw_icon(cr, Icon::Close, close.x + 12.0, close.y + 12.0, 10.0, theme::TEXT_DIM, 0.95);
            lay.regions.push((card, Action::NotifDismiss(n.id)));
            lay.regions.push((close, Action::NotifDismiss(n.id)));
            if self.notifications.len() > 1 {
                draw_text_right(cr, family, &format!("+{}", self.notifications.len() - 1), x + w - 34.0, y + 36.0, 24.0, 9.0, pango::Weight::Medium, theme::TEXT_FAINT, 0.9);
            }
        } else {
            lay.notif_card = None;
            rrect(cr, x, y, w, h, 13.0);
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.035);
            cr.fill();
            rrect(cr, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 12.5);
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.05);
            cr.set_line_width(1.0);
            cr.stroke();
            draw_icon(cr, Icon::Folder, x + 22.0, y + h / 2.0, 20.0, accent, 0.9);
            if self.shelf.is_empty() {
                draw_text_w(cr, family, "Полочка файлов", x + 40.0, y + 10.0, w - 52.0, 11.0, pango::Weight::Semibold, theme::TEXT_DIM, 0.95);
                draw_text_w(cr, family, "перетащите сюда файлы", x + 40.0, y + 27.0, w - 52.0, 10.0, pango::Weight::Normal, theme::TEXT_FAINT, 0.9);
            } else {
                let first = shelf_name(&self.shelf[0]);
                draw_text_w(cr, family, &format!("Файлы · {}", self.shelf.len()), x + 40.0, y + 8.0, w - 76.0, 9.0, pango::Weight::Semibold, accent, 0.95);
                draw_text_w(cr, family, &first, x + 40.0, y + 23.0, w - 76.0, 11.0, pango::Weight::Medium, theme::TEXT, 0.95);
                if self.shelf.len() > 1 {
                    let second = shelf_name(&self.shelf[1]);
                    draw_text_w(cr, family, &second, x + 40.0, y + 38.0, w - 76.0, 9.5, pango::Weight::Normal, theme::TEXT_FAINT, 0.9);
                }
                let clear = Rect::new(x + w - 30.0, y + 6.0, 23.0, 23.0);
                circle(cr, clear.x + 11.5, clear.y + 11.5, 10.5);
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.06);
                cr.fill();
                draw_icon(cr, Icon::Close, clear.x + 11.5, clear.y + 11.5, 9.0, theme::TEXT_DIM, 0.95);
                lay.regions.push((clear, Action::ShelfClear));
                lay.regions.push((Rect::new(x + 36.0, y + 5.0, w - 70.0, 26.0), Action::ShelfOpen(0)));
            }
        }
    }

    fn draw_timer_row(&mut self, cr: &Context, lay: &mut Layout, x: f64, y: f64, w: f64, family: &str, accent: Rgb) {
        let h = 36.0;
        rrect(cr, x, y, w, h, 12.0);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.04);
        cr.fill();
        rrect(cr, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 11.5);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.05);
        cr.set_line_width(1.0);
        cr.stroke();

        let cy = y + h / 2.0;
        draw_icon(cr, Icon::Timer, x + 17.0, cy, 17.0, if self.timer.running { accent } else { theme::TEXT_DIM }, 0.95);
        let text = fmt_duration(self.timer.remaining.ceil());
        draw_text_w(cr, family, &text, x + 31.0, y + 10.0, 48.0, 13.0, pango::Weight::Semibold, theme::TEXT, 0.96);

        // Presets: 1 / 5 / 10 minutes.
        let presets: [(u64, &str); 3] = [(60, "1м"), (300, "5м"), (600, "10м")];
        let pill_w = 29.0;
        let mut bx = x + 82.0;
        for (secs, label) in presets {
            let r = Rect::new(bx, cy - 11.0, pill_w, 22.0);
            let active = (self.timer.duration - secs as f64).abs() < 0.5;
            rrect(cr, r.x, r.y, r.w, r.h, 9.0);
            if active {
                theme::set_color(cr, accent, 0.28);
                cr.fill_preserve();
                theme::set_color(cr, accent, 0.7);
                cr.set_line_width(1.0);
                cr.stroke();
            } else {
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.06);
                cr.fill();
            }
            draw_text_center(cr, family, label, r.x, r.y + 4.0, r.w, 9.5, pango::Weight::Semibold, if active { accent } else { theme::TEXT_DIM }, 0.96);
            lay.regions.push((r, Action::TimerPreset(secs)));
            bx += pill_w + 4.0;
        }
        // Play / pause + reset.
        let play_r = Rect::new(bx, cy - 12.0, 26.0, 24.0);
        circle(cr, play_r.x + 13.0, cy, 11.0);
        theme::set_color(cr, accent, 0.95);
        cr.fill();
        let picon = if self.timer.running { Icon::Pause } else { Icon::Play };
        draw_icon(cr, picon, play_r.x + 13.0 + if matches!(picon, Icon::Play) { 1.0 } else { 0.0 }, cy, 11.0, theme::OLED_BASE, 0.98);
        lay.regions.push((play_r, Action::TimerToggle));
        bx += 30.0;
        let reset_r = Rect::new(bx, cy - 12.0, 24.0, 24.0);
        circle(cr, reset_r.x + 12.0, cy, 11.0);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.06);
        cr.fill();
        draw_icon(cr, Icon::Close, reset_r.x + 12.0, cy, 9.0, theme::TEXT_DIM, 0.95);
        lay.regions.push((reset_r, Action::TimerReset));
    }

    fn draw_timer_footer(&mut self, cr: &Context, x: f64, y: f64, w: f64, family: &str, accent: Rgb) {
        let _ = accent;
        let line = if self.timer.running {
            "Таймер идёт · колесо мыши — громкость"
        } else {
            "Перетащите файлы на карточку, чтобы сохранить"
        };
        draw_text_w(cr, family, line, x + 2.0, y, w - 4.0, 9.0, pango::Weight::Normal, theme::TEXT_FAINT, 0.85);
    }

    fn draw_stopwatch(&mut self, cr: &Context, lay: &mut Layout, x: f64, y: f64, w: f64, family: &str, accent: Rgb) {
        let h = 28.0;
        let cy = y + h / 2.0;
        draw_icon(cr, Icon::Stopwatch, x + 12.0, cy, 15.0, if self.stopwatch.running { accent } else { theme::TEXT_DIM }, 0.95);
        draw_text_w(cr, family, "Секундомер", x + 24.0, y + 7.0, 66.0, 9.5, pango::Weight::Normal, theme::TEXT_DIM, 0.9);
        let text = fmt_stopwatch(self.stopwatch.elapsed);
        draw_text_w(cr, family, &text, x + 86.0, y + 5.0, 70.0, 12.5, pango::Weight::Semibold, theme::TEXT, 0.95);
        let btn_x = x + w - 62.0;
        let toggle_r = Rect::new(btn_x, cy - 11.0, 28.0, 22.0);
        rrect(cr, toggle_r.x, toggle_r.y, toggle_r.w, toggle_r.h, 9.0);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.06);
        cr.fill();
        let picon = if self.stopwatch.running { Icon::Pause } else { Icon::Play };
        draw_icon(cr, picon, toggle_r.x + 14.0, cy, 11.0, accent, 0.95);
        lay.regions.push((toggle_r, Action::StopwatchToggle));
        let reset_r = Rect::new(btn_x + 32.0, cy - 11.0, 26.0, 22.0);
        rrect(cr, reset_r.x, reset_r.y, reset_r.w, reset_r.h, 9.0);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.06);
        cr.fill();
        draw_icon(cr, Icon::Close, reset_r.x + 13.0, cy, 9.0, theme::TEXT_DIM, 0.95);
        lay.regions.push((reset_r, Action::StopwatchReset));
    }

    // -----------------------------------------------------------------------
    // Context menu
    // -----------------------------------------------------------------------

    fn menu_entries(&self) -> Vec<(MenuAction, String, bool)> {
        let g = &self.config.general;
        vec![
            (MenuAction::Side, format!("Грань экрана: {}", g.side.label_ru()), false),
            (MenuAction::Rotation, format!("Поворот: {}°", g.rotation), false),
            (MenuAction::Theme, format!("Тема: {}", if g.theme == ThemeMode::Glass { "стекло" } else { "OLED" }), g.theme == ThemeMode::Glass),
            (MenuAction::Blur, format!("Blur-подсказка: {}", if g.blur { "вкл" } else { "выкл" }), g.blur),
            (MenuAction::AudioMute, format!("Звук: {}", if self.audio.muted { "выкл" } else { "вкл" }), !self.audio.muted),
            (MenuAction::MicMute, format!("Микрофон: {}", if self.audio.mic_muted { "выкл" } else { "вкл" }), !self.audio.mic_muted),
            (MenuAction::HideFullscreen, format!("Скрывать в fullscreen: {}", if g.hide_fullscreen { "вкл" } else { "выкл" }), g.hide_fullscreen),
            (MenuAction::Quit, "Закрыть XunLand".to_string(), false),
        ]
    }

    fn draw_menu(&mut self, cr: &Context, lay: &mut Layout, fx: f64, fy: f64, ew: f64, eh: f64) {
        let family = self.config.general.font_family.clone();
        let accent = self.accent();
        let entries = self.menu_entries();
        let mw = 300.0;
        let row_h = 31.0;
        let header_h = 34.0;
        let pad = 10.0;
        let mh = header_h + entries.len() as f64 * row_h + pad;
        let mx = fx + (ew - mw) / 2.0;
        let my = fy + (eh - mh) / 2.0;

        // backdrop under the menu so the old dashboard never bleeds through
        rrect(cr, fx, fy, ew, eh, 28.0);
        theme::set_color(cr, theme::OLED_BASE, 0.72);
        cr.fill();

        rrect(cr, mx, my, mw, mh, 18.0);
        theme::set_color(cr, [0.075, 0.075, 0.09], 0.985);
        cr.fill();
        rrect(cr, mx + 0.6, my + 0.6, mw - 1.2, mh - 1.2, 17.4);
        theme::set_color(cr, accent, 0.38);
        cr.set_line_width(1.1);
        cr.stroke();

        // header
        draw_text_w(cr, &family, "XunLand", mx + 16.0, my + 9.0, 120.0, 13.5, pango::Weight::Bold, accent, 0.98);
        draw_text_right(cr, &family, "настройки", mx + mw - 100.0, my + 12.0, 84.0, 9.5, pango::Weight::Normal, theme::TEXT_FAINT, 0.85);
        rrect(cr, mx + 12.0, my + header_h - 3.0, mw - 24.0, 1.0, 0.5);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.07);
        cr.fill();

        let mut ry = my + header_h;
        for (i, (action, label, enabled)) in entries.iter().enumerate() {
            let rect = Rect::new(mx + 8.0, ry, mw - 16.0, row_h - 3.0);
            let hovered = self.pointer.is_some_and(|(px, py)| rect.contains(px, py));
            if hovered {
                rrect(cr, rect.x, rect.y, rect.w, rect.h, 10.0);
                theme::set_color(cr, accent, 0.20);
                cr.fill();
            }
            let color = if matches!(action, MenuAction::Quit) {
                theme::BAD
            } else if *enabled {
                theme::TEXT
            } else {
                theme::TEXT_DIM
            };
            draw_text_w(cr, &family, label, rect.x + 12.0, rect.y + 7.0, rect.w - 44.0, 12.0, pango::Weight::Medium, color, 0.96);
            // status dot / arrow
            if *enabled {
                circle(cr, rect.x + rect.w - 16.0, rect.y + rect.h / 2.0, 3.5);
                theme::set_color(cr, accent, 0.95);
                cr.fill();
            } else if matches!(action, MenuAction::Side | MenuAction::Rotation | MenuAction::Theme) {
                draw_text_right(cr, &family, "›", rect.x + rect.w - 26.0, rect.y + 3.0, 18.0, 16.0, pango::Weight::Medium, theme::TEXT_FAINT, 0.9);
            }
            lay.menu_items.push((rect, *action));
            lay.regions.push((rect, Action::Menu(*action)));
            ry += row_h;
            let _ = i;
        }
    }

    // -----------------------------------------------------------------------
    // Artwork helper
    // -----------------------------------------------------------------------

    fn art_surface(&mut self, art: &Artwork) -> Option<cairo::ImageSurface> {
        if let Some(s) = self.art_cache.get(&art.id) {
            return Some(s.clone());
        }
        if art.width == 0 || art.height == 0 {
            return None;
        }
        let data = (*art.pixels).clone();
        let stride = (art.width * 4) as i32;
        let surf = cairo::ImageSurface::create_for_data(
            data,
            cairo::Format::ARgb32,
            art.width as i32,
            art.height as i32,
            stride,
        )
        .ok()?;
        if self.art_cache.len() > 32 {
            self.art_cache.clear();
        }
        self.art_cache.insert(art.id, surf.clone());
        Some(surf)
    }

    fn draw_art(&mut self, cr: &Context, x: f64, y: f64, w: f64, h: f64, rad: f64, art: Option<&Artwork>, pal: &[Rgb; 4]) {
        let surf = art.and_then(|a| self.art_surface(a).map(|s| (s, a.width as f64, a.height as f64)));
        cr.save();
        rrect(cr, x, y, w, h, rad);
        cr.clip();
        match surf {
            Some((surf, sw, sh)) => {
                let sc = (w / sw).max(h / sh);
                let dw = sw * sc;
                let dh = sh * sc;
                cr.translate(x + (w - dw) / 2.0, y + (h - dh) / 2.0);
                cr.scale(sc, sc);
                let _ = cr.set_source_surface(&surf, 0.0, 0.0);
                let _ = cr.paint();
            }
            None => {
                let grad = LinearGradient::new(x, y, x + w, y + h);
                grad.add_color_stop_rgba(0.0, pal[0][0] as f64, pal[0][1] as f64, pal[0][2] as f64, 0.55);
                grad.add_color_stop_rgba(1.0, pal[1][0] as f64, pal[1][1] as f64, pal[1][2] as f64, 0.30);
                cr.rectangle(x, y, w, h);
                let _ = cr.set_source(&grad);
                cr.fill();
                draw_icon(cr, Icon::Note, x + w / 2.0, y + h / 2.0, w * 0.36, theme::TEXT, 0.86);
            }
        }
        cr.restore();
        rrect(cr, x + 0.5, y + 0.5, w - 1.0, h - 1.0, (rad - 0.5).max(0.0));
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.10);
        cr.set_line_width(1.0);
        cr.stroke();
    }
}

fn t_seconds(t: f64) -> f64 {
    t
}

/// Format a colour as `#RRGGBB` (used by the context menu when cycling accents).
#[allow(dead_code)]
pub fn rgb_to_hex(c: Rgb) -> String {
    hex_color(c)
}

/// Human label for the configured edge (re-exported for the README generator).
#[allow(dead_code)]
pub fn side_name(side: Side) -> &'static str {
    side.label_ru()
}
