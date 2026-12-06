//! Custom screens: an optional title and up to twelve widgets, laid out
//! by count or in the screen's grid.
//!
//! Laid out like the web app's mirror (`drawScreen` and `widget` in
//! `web/index.html`), so a screen looks the same in the builder and on the
//! device. Each widget is a region of its own, keyed by the screen's content
//! plus whatever changes on the device (countdowns, the clock, the weather).

use embedded_graphics::{pixelcolor::Rgb565, prelude::*, primitives::Rectangle};

use super::{Region, data, icons, region};
use crate::{
    app::App,
    color::Color,
    de::format_float,
    gfx::{self, Align, Canvas, Font},
    i18n::Language,
    model::Env,
    screen::{ChartStyle, Entry, GaugeStyle, Row, Screen, TextSize, Widget, Zone},
    theme::Theme,
};

const TITLE_H: i32 = 42;
/// Content ends above the navigation dots.
const BOTTOM: i32 = 300;

/// Where a screen is laid out: the landscape TFT or the tall e-paper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Area {
    pub width: i32,
    /// Content ends above this line.
    pub bottom: i32,
    /// Widgets stacked in one column instead of side by side.
    pub portrait: bool,
    /// Cards drawn as outlines (for black and white).
    pub outlined: bool,
}

pub(crate) const LANDSCAPE: Area = Area {
    width: 480,
    bottom: BOTTOM,
    portrait: false,
    outlined: false,
};

const fn title_rect() -> Rectangle {
    gfx::rect(0, 0, 480, TITLE_H as u32)
}

/// Cells for a screen's widgets, inset like the web app; `None` for a
/// widget that does not fit its grid.
///
/// With a grid, widgets fill it row by row, each taking its span at the
/// first place where that is free. Without, they are laid out by count:
/// 1 full, 2 side by side, 3 in a row, 4 as 2x2, 5-6 as 3x2, more in rows
/// of four (in portrait, one widget per row).
fn cells(area: Area, screen: &Screen, titled: bool) -> Vec<Option<Rectangle>> {
    let n = screen.widgets.len();
    let top = if titled { TITLE_H } else { 8 };
    let height = (area.bottom - top) as f32;
    let rect =
        |(col, row): (usize, usize), (w, h): (usize, usize), (cols, rows): (usize, usize)| {
            let (col_w, row_h) = (area.width as f32 / cols as f32, height / rows as f32);
            let x = (col as f32 * col_w).round() as i32;
            let y = (row as f32 * row_h).round() as i32;
            let right = ((col + w) as f32 * col_w).round() as i32;
            let bottom = ((row + h) as f32 * row_h).round() as i32;
            gfx::rect(
                x + 6,
                top + y + 4,
                (right - x - 12).max(1) as u32,
                (bottom - y - 8).max(1) as u32,
            )
        };
    if let Some(g) = screen.grid {
        let (cols, rows) = (usize::from(g.cols), usize::from(g.rows));
        let mut taken = vec![false; cols * rows];
        return (0..n)
            .map(|i| {
                let (w, h) = screen.place(i).span;
                let (w, h) = (usize::from(w), usize::from(h));
                let free = |c: usize, r: usize| {
                    c + w <= cols
                        && r + h <= rows
                        && (r..r + h).all(|y| (c..c + w).all(|x| !taken[y * cols + x]))
                };
                let at = (0..rows)
                    .flat_map(|r| (0..cols).map(move |c| (c, r)))
                    .find(|&(c, r)| free(c, r))?;
                for y in at.1..at.1 + h {
                    for x in at.0..at.0 + w {
                        taken[y * cols + x] = true;
                    }
                }
                Some(rect(at, (w, h), (cols, rows)))
            })
            .collect();
    }
    let (cols, rows) = match n {
        _ if area.portrait => (1, n.max(1)),
        0 | 1 => (1, 1),
        2 => (2, 1),
        3 => (3, 1),
        4 => (2, 2),
        5 | 6 => (3, 2),
        _ => (4, n.div_ceil(4)),
    };
    (0..n)
        .map(|i| Some(rect((i % cols, i / cols), (1, 1), (cols, rows))))
        .collect()
}

/// The device font closest to a web font size in CSS pixels.
fn font_for(px: f32) -> Font {
    if px >= 56.0 {
        Font::Huge
    } else if px >= 33.0 {
        Font::Temp
    } else if px >= 21.0 {
        Font::Big
    } else if px >= 16.5 {
        Font::Medium
    } else if px >= 14.5 {
        Font::Body
    } else {
        Font::Small
    }
}

/// The fonts [`font_for`] picks from, largest first.
const STEPS: [Font; 6] = [
    Font::Huge,
    Font::Temp,
    Font::Big,
    Font::Medium,
    Font::Body,
    Font::Small,
];

/// [`font_for`], stepping down until `text` fits `width`.
fn fit(px: f32, text: &str, width: i32) -> Font {
    let first = font_for(px);
    let from = STEPS.iter().position(|f| *f == first).unwrap_or(0);
    gfx::fitting_font(&STEPS[from..], text, width)
}

/// What changes on the device without a new message.
fn live_key(app: &App, w: &Widget, env: &Env) -> i64 {
    match w {
        Widget::Countdown { until, .. } => match env.unix_s {
            // Seconds in the last hour, minutes before.
            Some(now) if until - now < 3600 => (until - now).max(0),
            Some(now) => (until - now) / 60 + 1_000_000,
            None => -1,
        },
        Widget::Clock => env
            .local
            .map_or(-1, |t| i64::from(t.hour) * 60 + i64::from(t.minute)),
        Widget::Value { .. }
        | Widget::Gauge { .. }
        | Widget::Chart { .. }
        | Widget::List { .. }
        | Widget::Grid { .. }
        | Widget::Progress { .. }
        | Widget::Text { .. } => 0,
        // An uploaded icon may change under the same name.
        Widget::Icon { .. } => app.icons.rev() as i64,
        Widget::Weather
        | Widget::Date
        | Widget::Hours
        | Widget::Days
        | Widget::Feed
        | Widget::Month
        | Widget::Sun => data::live_key(app, w, env).unwrap_or(0),
    }
}

pub(crate) fn regions(app: &App, entry: Option<&Entry>, env: &Env) -> Vec<Region> {
    let Some(entry) = entry else {
        return vec![region(super::area(), &[-1])];
    };
    let titled = !entry.screen.title.is_empty();
    let theme_key = app.theme().key();
    // The status bar shows the time and the battery too.
    let minute = env
        .local
        .map_or(-1, |t| i64::from(t.hour) * 60 + i64::from(t.minute));
    let battery = env.battery.map_or(-1, |b| i64::from(b.percent));
    let mut regions = vec![region(
        title_rect(),
        &[entry.key, i64::from(titled), theme_key, minute, battery],
    )];
    for (i, (w, r)) in entry
        .screen
        .widgets
        .iter()
        .zip(cells(LANDSCAPE, &entry.screen, true))
        .enumerate()
    {
        let Some(r) = r else { continue };
        regions.push(region(
            r,
            &[entry.key, i as i64, live_key(app, w, env), theme_key],
        ));
    }
    regions
}

pub(crate) fn paint(
    app: &App,
    entry: Option<&Entry>,
    c: &mut Canvas<'_>,
    env: &Env,
    theme: &Theme,
) {
    let Some(entry) = entry else {
        return;
    };
    paint_entry(app, entry, c, env, theme, LANDSCAPE);
}

pub(crate) fn paint_entry(
    app: &App,
    entry: &Entry,
    c: &mut Canvas<'_>,
    env: &Env,
    theme: &Theme,
    area: Area,
) {
    let screen = &entry.screen;
    status_bar(c, env, theme, area, &screen.title);
    for (i, (w, r)) in screen
        .widgets
        .iter()
        .zip(cells(area, screen, true))
        .enumerate()
    {
        // Skip widgets that do not fit, or lie outside the band drawn.
        let Some(r) = r.filter(|r| !r.intersection(&c.bounding_box()).is_zero_sized()) else {
            continue;
        };
        if screen.place(i).frame {
            if area.outlined {
                gfx::round_rect_outline(c, r, 12, 1, theme.fg);
            } else {
                gfx::round_rect(c, r, 12, theme.panel);
            }
        }
        if !data::paint(app, w, c, env, r, theme) {
            let mono = area.outlined;
            widget(app, w, c, env, &Cell { r, theme, mono });
        }
    }
}

/// The bar at the top of a screen: the time on the left, the screen's
/// title in the middle, the battery on the right where there is one.
fn status_bar(c: &mut Canvas<'_>, env: &Env, theme: &Theme, area: Area, title: &str) {
    let y = TITLE_H / 2 - 2;
    let time = env.local.map_or_else(
        || "--:--".to_owned(),
        |t| format!("{:02}:{:02}", t.hour, t.minute),
    );
    gfx::text(
        c,
        Font::Bold,
        &time,
        Point::new(16, y),
        Align::Left,
        theme.fg,
    );
    let mut right = area.width - 16;
    if let Some(b) = env.battery {
        let pct = format!("{}%", b.percent);
        gfx::text(
            c,
            Font::Body,
            &pct,
            Point::new(right, y),
            Align::Right,
            theme.fg,
        );
        right -= gfx::text_width(Font::Body, &pct) + 8;
        battery_glyph(c, Point::new(right - 26, y - 7), b.percent, theme.fg);
        right -= 30;
    }
    if !title.is_empty() {
        // Centred on the screen, kept clear of the time and the battery;
        // where that leaves too little room, right after the time.
        let after_time = 16 + gfx::text_width(Font::Bold, &time) + 16;
        let room = 2 * (right - area.width / 2).min(area.width / 2 - after_time) - 8;
        if gfx::text_width(Font::Bold, title) <= room {
            let at = Point::new(area.width / 2, y);
            gfx::text(c, Font::Bold, title, at, Align::Center, theme.fg);
        } else {
            let title = gfx::shorten(Font::Bold, title, (right - 8 - after_time).max(40));
            let at = Point::new(after_time, y);
            gfx::text(c, Font::Bold, &title, at, Align::Left, theme.fg);
        }
    }
    gfx::fill(
        c,
        gfx::rect(12, TITLE_H - 4, (area.width - 24) as u32, 1),
        theme.fg,
    );
}

/// A battery outline, 26 x 14, filled to `percent`.
fn battery_glyph(c: &mut Canvas<'_>, top_left: Point, percent: u8, color: Rgb565) {
    let body = gfx::rect(top_left.x, top_left.y, 23, 14);
    gfx::round_rect_outline(c, body, 3, 2, color);
    gfx::fill(c, gfx::rect(top_left.x + 23, top_left.y + 4, 3, 6), color);
    let inner = 17 * u32::from(percent.min(100)) / 100;
    if inner > 0 {
        gfx::fill(
            c,
            gfx::rect(top_left.x + 3, top_left.y + 3, inner, 8),
            color,
        );
    }
}

struct Cell<'a> {
    r: Rectangle,
    theme: &'a Theme,
    /// Black and white: no greys, which e-paper can only dither.
    mono: bool,
}

impl Cell<'_> {
    const fn color(&self, c: Option<Color>, default: Rgb565) -> Rgb565 {
        match c {
            // Black and white: a colour of its own would only be dithered.
            Some(Color::Rgb(..)) if self.mono => self.theme.fg,
            Some(c) => c.rgb565(self.theme),
            None => default,
        }
    }

    const fn x(&self) -> i32 {
        self.r.top_left.x
    }

    const fn y(&self) -> i32 {
        self.r.top_left.y
    }

    const fn w(&self) -> i32 {
        self.r.size.width as i32
    }

    const fn h(&self) -> i32 {
        self.r.size.height as i32
    }

    const fn cx(&self) -> i32 {
        self.x() + self.w() / 2
    }

    const fn cy(&self) -> i32 {
        self.y() + self.h() / 2
    }

    /// The web app's base size for big values.
    fn big(&self) -> f32 {
        (self.h() as f32 * 0.36)
            .min(self.w() as f32 * 0.28)
            .min(64.0)
    }

    /// Secondary text: dim on colour screens, plain black and white
    /// otherwise.
    const fn muted(&self) -> Rgb565 {
        if self.mono {
            self.theme.fg
        } else {
            self.theme.dim
        }
    }

    /// The card's name, top left.
    fn label(&self, c: &mut Canvas<'_>, label: &str) {
        let label = label.trim();
        if !label.is_empty() {
            let text = gfx::shorten(Font::Body, label, self.w() - 28);
            let at = Point::new(self.x() + 14, self.y() + 18);
            gfx::text(c, Font::Body, &text, at, Align::Left, self.muted());
        }
    }

    /// Where content goes: below the label, if there is one.
    const fn body(&self, labelled: bool) -> (i32, i32) {
        let top = self.y() + if labelled { 34 } else { 8 };
        (top, self.y() + self.h() - 8)
    }

    /// A number with its unit in a smaller font after it, centred at `y`.
    fn value(&self, c: &mut Canvas<'_>, value: &str, unit: &str, y: i32, px: f32, color: Rgb565) {
        let (value, unit) = (value.trim(), unit.trim());
        let room = self.w() - 24;
        if unit.is_empty() {
            self.centered(c, value, y, px, color);
            return;
        }
        let unit_font = if px >= 40.0 { Font::Big } else { Font::Medium };
        let unit_w = gfx::text_width(unit_font, unit);
        // The large digit fonts measure tighter than they draw.
        let gap = if px >= 40.0 { 16 } else { 10 };
        let font = fit(px, value, room - unit_w - gap);
        let value_w = gfx::text_width(font, value);
        let left = self.cx() - (value_w + gap + unit_w) / 2;
        gfx::text(c, font, value, Point::new(left, y), Align::Left, color);
        let at = Point::new(left + value_w + gap, y + 4);
        gfx::text(c, unit_font, unit, at, Align::Left, self.muted());
    }

    /// Text centred at (`cx`, `y`), in the font for `px`, fitted to the cell.
    fn centered(&self, c: &mut Canvas<'_>, text: &str, y: i32, px: f32, color: Rgb565) {
        let font = fit(px, text, self.w() - 12);
        gfx::text(
            c,
            font,
            text,
            Point::new(self.cx(), y),
            Align::Center,
            color,
        );
    }

    /// Text centred between `top` and `bottom`, in the font for `px` or
    /// the largest smaller one that fits both ways.
    fn fitted(
        &self,
        c: &mut Canvas<'_>,
        text: &str,
        (top, bottom): (i32, i32),
        px: f32,
        color: Rgb565,
    ) {
        let first = font_for(px);
        let from = STEPS.iter().position(|f| *f == first).unwrap_or(0);
        let font = gfx::fitting_font_in(&STEPS[from..], text, (self.w() - 24, bottom - top));
        let at = Point::new(self.cx(), i32::midpoint(top, bottom));
        gfx::text(c, font, text, at, Align::Center, color);
    }

    /// `text` over a bar `height` high filled to `frac`, the pair centred
    /// below the label.
    fn over_bar(
        &self,
        c: &mut Canvas<'_>,
        text: &str,
        labelled: bool,
        max_px: f32,
        (height, frac, color): (i32, f32, Rgb565),
    ) {
        let (top, bottom) = self.body(labelled);
        let gap = 10;
        let room = bottom - top - height - gap;
        let first = font_for(self.big().min(max_px));
        let from = STEPS.iter().position(|f| *f == first).unwrap_or(0);
        let font = gfx::fitting_font_in(&STEPS[from..], text, (self.w() - 24, room));
        let text_h = gfx::font_height(font).min(room);
        let start = i32::midpoint(top, bottom) - (text_h + gap + height) / 2;
        let at = Point::new(self.cx(), start + text_h / 2);
        gfx::text(c, font, text, at, Align::Center, self.theme.fg);
        self.bar(c, start + text_h + gap, height as u32, frac, color);
    }

    /// A horizontal bar with a track, filled to `frac`.
    fn bar(&self, c: &mut Canvas<'_>, y: i32, height: u32, frac: f32, color: Rgb565) {
        let w = (self.w() - 24) as u32;
        let radius = height / 2;
        gfx::round_rect(
            c,
            gfx::rect(self.x() + 12, y, w, height),
            radius,
            self.theme.rule,
        );
        let filled = (w as f32 * frac).round() as u32;
        if filled > 0 {
            let bar = gfx::rect(self.x() + 12, y, filled.max(height), height);
            gfx::round_rect(c, bar, radius, color);
        }
    }
}

fn with_unit(value: &str, unit: &str) -> String {
    if unit.is_empty() {
        value.to_owned()
    } else {
        format!("{value} {unit}")
    }
}

#[expect(clippy::too_many_lines, reason = "one arm per widget type")]
fn widget(app: &App, widget: &Widget, c: &mut Canvas<'_>, env: &Env, cell: &Cell<'_>) {
    let t = cell.theme;
    let (cx, cy) = (cell.cx(), cell.cy());
    match widget {
        Widget::Value {
            label,
            value,
            unit,
            color,
            ..
        } => {
            cell.label(c, label);
            let color = cell.color(*color, t.accent);
            let (top, bottom) = cell.body(!label.trim().is_empty());
            let y = i32::midpoint(top, bottom);
            cell.value(c, value, unit, y, cell.big(), color);
        }
        Widget::Gauge {
            label,
            value,
            min,
            max,
            unit,
            style,
            color,
            zones,
        } => {
            cell.label(c, label);
            let frac = ((value - min) / (max - min)).clamp(0.0, 1.0);
            let color =
                zone_color(zones, *value, t).unwrap_or_else(|| cell.color(*color, t.accent));
            let number = format_float(f64::from(*value));
            match style {
                GaugeStyle::Bar => {
                    let text = with_unit(&number, unit);
                    let labelled = !label.trim().is_empty();
                    cell.over_bar(c, &text, labelled, 40.0, (10, frac, color));
                }
                GaugeStyle::Ring => {
                    let r = ((cell.w().min(cell.h() - 24)) as f32 * 0.36).max(10.0);
                    let center = Point::new(cx, cy + 10);
                    let d = (2.0 * r).round() as u32;
                    if cell.mono {
                        // A thin track: grey would only be dithered.
                        gfx::ring(c, center, d + 2, 2, t.fg);
                    } else {
                        gfx::ring(c, center, d + 9, 9, t.rule);
                    }
                    if frac > 0.0 {
                        gfx::arc(c, center, d + 9, -90.0, 360.0 * frac, 9, color);
                    }
                    let text = format!("{number}{unit}");
                    let font = fit((r * 0.6).min(30.0), &text, (2.0 * r) as i32);
                    gfx::text(c, font, &text, center, Align::Center, t.fg);
                }
            }
        }
        Widget::Progress {
            label,
            value,
            max,
            color,
        } => {
            cell.label(c, label);
            let frac = (value / max).clamp(0.0, 1.0);
            let pct = format!("{}%", (frac * 100.0).round() as i32);
            let labelled = !label.trim().is_empty();
            let bar = (12, frac, cell.color(*color, t.accent));
            cell.over_bar(c, &pct, labelled, 36.0, bar);
        }
        Widget::Chart {
            label,
            values,
            min,
            max,
            style,
            color,
            unit,
        } => {
            let heading = if label.is_empty() || unit.is_empty() {
                label.clone()
            } else {
                format!("{label} ({})", unit.trim())
            };
            cell.label(c, &heading);
            let top = cell.y() + if label.is_empty() { 12 } else { 30 };
            let height = cell.h() - if label.is_empty() { 24 } else { 42 };
            let plot = gfx::rect(
                cell.x() + 12,
                top,
                (cell.w() - 24) as u32,
                height.max(1) as u32,
            );
            chart(
                c,
                plot,
                values,
                *min,
                *max,
                *style,
                cell.color(*color, t.accent),
            );
        }
        Widget::List { label, rows } => {
            cell.label(c, label);
            list(c, rows, !label.is_empty(), cell);
        }
        Widget::Grid { tiles } => grid(c, tiles, cell),
        Widget::Countdown {
            label,
            until,
            color,
        } => {
            cell.label(c, label);
            let text = env.unix_s.map_or_else(
                || "--:--".to_owned(),
                |now| countdown(until - now, app.lang()),
            );
            let (top, bottom) = cell.body(!label.trim().is_empty());
            let color = cell.color(*color, t.accent);
            cell.fitted(c, &text, (top, bottom), cell.big(), color);
        }
        Widget::Text {
            label,
            text,
            color,
            size,
        } => {
            cell.label(c, label);
            // The size is the largest the text may take; it shrinks to fit.
            let fonts: &[Font] = match size {
                TextSize::Small => &[Font::Body, Font::Small],
                TextSize::Medium => &[Font::Medium, Font::Body, Font::Small],
                TextSize::Large => &[Font::Big, Font::Medium, Font::Body, Font::Small],
            };
            let area = cell.body(!label.trim().is_empty());
            paragraph(c, cell, area, text, fonts, cell.color(*color, t.fg));
        }
        Widget::Icon {
            icon,
            label,
            value,
            color,
        } => {
            cell.label(c, label);
            let (top, bottom) = cell.body(!label.trim().is_empty());
            // A value still missing shows only the icon.
            let value = value.trim();
            let value = (value != crate::values::MISSING)
                .then_some(value)
                .filter(|v| !v.is_empty());
            let height = bottom - top;
            let color = cell.color(*color, t.accent);
            let mid = i32::midpoint(top, bottom);
            match value {
                // Wide and low: the icon beside its text.
                Some(value) if cell.w() > height * 2 => {
                    let size = (height as f32 * 0.6).min(56.0) as i32;
                    let font = fit(28.0, value, cell.w() - size - 52);
                    let total = size + 16 + gfx::text_width(font, value);
                    let left = cx - total / 2;
                    let at = Point::new(left + size / 2, mid);
                    icons::draw(c, &app.icons, icon, (at, size as u32), 1.8, color);
                    let at = Point::new(left + size + 16, mid);
                    gfx::text(c, font, value, at, Align::Left, t.fg);
                }
                _ => {
                    let share = if value.is_some() { 0.5 } else { 0.7 };
                    let size = (height as f32 * share)
                        .min(cell.w() as f32 * 0.45)
                        .min(72.0);
                    let block = size as i32 + if value.is_some() { 36 } else { 0 };
                    let icon_y = mid - block / 2 + size as i32 / 2;
                    let at = Point::new(cx, icon_y);
                    icons::draw(c, &app.icons, icon, (at, size as u32), 1.8, color);
                    if let Some(value) = value {
                        let y = icon_y + size as i32 / 2 + 22;
                        cell.centered(c, value, y, 26.0, t.fg);
                    }
                }
            }
        }
        Widget::Clock => {
            let text = env.local.map_or_else(
                || "--:--".to_owned(),
                |t| format!("{:02}:{:02}", t.hour, t.minute),
            );
            // As large as the card allows, up to the dashboard's clock.
            let fonts = [Font::Clock, Font::Day, Font::Huge, Font::Temp, Font::Big];
            let font = gfx::fitting_font_in(&fonts, &text, (cell.w() - 24, cell.h() - 16));
            gfx::text(c, font, &text, Point::new(cx, cy), Align::Center, t.fg);
        }
        // Drawn by `data::paint`.
        Widget::Weather
        | Widget::Date
        | Widget::Hours
        | Widget::Days
        | Widget::Feed
        | Widget::Month
        | Widget::Sun => {}
    }
}

fn zone_color(zones: &[Zone], value: f32, theme: &Theme) -> Option<Rgb565> {
    zones
        .iter()
        .find(|z| value <= z.to)
        .map(|z| z.color.rgb565(theme))
}

/// As in the web app: `2d 4h`, `1:05` (hours and minutes) in the last day,
/// `4:09` (minutes and seconds) in the last hour.
fn countdown(left: i64, lang: Language) -> String {
    let left = left.max(0);
    let (d, h, m, s) = (left / 86_400, left / 3600 % 24, left / 60 % 60, left % 60);
    if d > 0 {
        format!("{d}{} {h}h", lang.day_letter())
    } else if h > 0 {
        format!("{h}:{m:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

fn chart(
    c: &mut Canvas<'_>,
    area: Rectangle,
    values: &[f32],
    min: Option<f32>,
    max: Option<f32>,
    style: ChartStyle,
    color: Rgb565,
) {
    let lo = min.unwrap_or_else(|| values.iter().copied().fold(f32::MAX, f32::min));
    let hi = max.unwrap_or_else(|| values.iter().copied().fold(f32::MIN, f32::max));
    let span = if hi > lo { hi - lo } else { 1.0 };
    let (x0, y0) = (area.top_left.x, area.top_left.y);
    let (width, height) = (area.size.width as f32, area.size.height as f32);
    let count = values.len();
    let y_of = |v: f32| y0 + (height - ((v - lo) / span).clamp(0.0, 1.0) * height).round() as i32;
    match style {
        ChartStyle::Bar => {
            let slot = width / count as f32;
            for (i, v) in values.iter().enumerate() {
                let top = y_of(*v).min(y0 + height as i32 - 1);
                let x = x0 + (slot * i as f32 + 1.0).round() as i32;
                let w = (slot - 2.0).max(1.0).round() as u32;
                let h = (y0 + height as i32 - top).max(1) as u32;
                gfx::round_rect(c, gfx::rect(x, top, w, h), 1, color);
            }
        }
        ChartStyle::Line => {
            let step = width / (count.max(2) - 1) as f32;
            let points: Vec<Point> = values
                .iter()
                .enumerate()
                .map(|(i, v)| Point::new(x0 + (step * i as f32).round() as i32, y_of(*v)))
                .collect();
            for pair in points.windows(2) {
                gfx::line(c, pair[0], pair[1], 3, color);
            }
        }
    }
}

/// Label and value rows filling the card, a hairline between them.
fn list(c: &mut Canvas<'_>, rows: &[Row], labelled: bool, cell: &Cell<'_>) {
    let (top, bottom) = cell.body(labelled);
    let count = rows.len().max(1) as i32;
    let row_h = ((bottom - top) / count).min(44);
    // The larger font only where every row fits in it.
    let fits = |font| {
        rows.iter().all(|r| {
            let value = with_unit(r.value.trim(), &r.unit);
            let w = gfx::text_width(font, r.label.trim()) + 12 + gfx::text_width(font, &value);
            w <= cell.w() - 28
        })
    };
    let font = if row_h >= 32 && fits(Font::Medium) {
        Font::Medium
    } else if row_h >= gfx::font_height(Font::Body) + 2 {
        Font::Body
    } else {
        Font::Small
    };
    let start = top + (bottom - top - row_h * count) / 2;
    let (x0, x1) = (cell.x() + 14, cell.x() + cell.w() - 14);
    // Hairlines only where they stay clear of the text.
    let ruled = row_h >= gfx::font_height(font) + 6;
    for (i, row) in rows.iter().enumerate() {
        let y = start + row_h * i as i32 + row_h / 2;
        if i > 0 && ruled {
            let rule = start + row_h * i as i32;
            gfx::fill(c, gfx::rect(x0, rule, (x1 - x0) as u32, 1), cell.muted());
        }
        let value = with_unit(row.value.trim(), &row.unit);
        let value_w = gfx::text_width(font, &value);
        let label = gfx::shorten(font, row.label.trim(), x1 - x0 - value_w - 12);
        gfx::text(
            c,
            font,
            &label,
            Point::new(x0, y),
            Align::Left,
            cell.theme.fg,
        );
        let color = cell.color(row.color, cell.theme.fg);
        gfx::text(c, font, &value, Point::new(x1, y), Align::Right, color);
    }
}

/// Columns for `count` tiles in a `width` x `height` card: the
/// arrangement that gives each tile the most room for its value, which
/// reads best about twice as wide as high.
fn grid_columns(count: i32, width: i32, height: i32) -> i32 {
    (1..=count.max(1))
        .max_by_key(|&cols| {
            let rows = (count + cols - 1) / cols;
            (height / rows).min(width / cols / 2)
        })
        .unwrap_or(1)
}

fn grid(c: &mut Canvas<'_>, tiles: &[Row], cell: &Cell<'_>) {
    let count = tiles.len().max(1) as i32;
    let cols = grid_columns(count, cell.w() - 12, cell.h() - 12);
    let rows = (count + cols - 1) / cols;
    let tw = (cell.w() - 12) as f32 / cols as f32;
    let th = (cell.h() - 12) as f32 / rows as f32;
    // Labels grow a little with the tiles.
    let label_font = if th >= 64.0 { Font::Body } else { Font::Small };
    for (i, tile) in tiles.iter().enumerate() {
        let (col, row) = ((i as i32 % cols) as f32, (i as i32 / cols) as f32);
        let x = cell.x() as f32 + 6.0 + col * tw + tw / 2.0;
        let y = cell.y() as f32 + 6.0 + row * th;
        let label = gfx::shorten(label_font, &tile.label, tw as i32 - 6);
        let at = Point::new(x as i32, (y + th * 0.3) as i32);
        gfx::text(c, label_font, &label, at, Align::Center, cell.muted());
        let value = with_unit(&tile.value, &tile.unit);
        let room = (tw as i32 - 6, (th * 0.5) as i32);
        let first = font_for((th * 0.4).min(40.0));
        let from = STEPS.iter().position(|f| *f == first).unwrap_or(0);
        let font = gfx::fitting_font_in(&STEPS[from..], &value, room);
        let color = cell.color(tile.color, cell.theme.fg);
        let at = Point::new(x as i32, (y + th * 0.66) as i32);
        gfx::text(c, font, &value, at, Align::Center, color);
    }
}

const fn line_height(font: Font) -> i32 {
    match font {
        Font::Small => 18,
        Font::Body => 21,
        Font::Medium | Font::Bold => 26,
        Font::Big | Font::Large => 34,
        Font::Temp => 44,
        Font::Huge | Font::Day | Font::Clock => 70,
    }
}

/// A time or time range at the start of `s` (`15:00` or `15:00-16:30`),
/// and the rest.
fn leading_time(s: &str) -> (Option<&str>, &str) {
    let is_time = |t: &str| {
        let (h, m) = t.split_once(':').unwrap_or(("", ""));
        (1..=2).contains(&h.len())
            && m.len() == 2
            && h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit())
    };
    let Some((head, rest)) = s.split_once(char::is_whitespace) else {
        return (None, s);
    };
    let range = head.split_once(['-', '–']);
    let ok = match range {
        Some((from, to)) => is_time(from) && is_time(to),
        None => is_time(head),
    };
    if ok && !rest.trim().is_empty() {
        (Some(head), rest.trim_start())
    } else {
        (None, s)
    }
}

/// Word-wrapped and centred between `top` and `bottom`, in the largest
/// of `fonts` in which all of it fits (else the smallest, cut off). Line
/// breaks start a new paragraph, set apart by a hairline; a paragraph
/// that starts with a time shows the time small above it, like an agenda.
fn paragraph(
    c: &mut Canvas<'_>,
    cell: &Cell<'_>,
    (top, bottom): (i32, i32),
    text: &str,
    fonts: &[Font],
    color: Rgb565,
) {
    // One drawn line: its paragraph, whether it is a time, its text.
    type Line = (usize, bool, String);
    let smallest = fonts.last().copied().unwrap_or(Font::Body);
    let parts: Vec<String> = text
        .lines()
        .map(|l| gfx::printable(smallest, l))
        .filter(|l| !l.is_empty())
        .collect();
    let max_w = cell.w() - 28;
    let time_font = Font::Body;
    let lines_in = |font: Font| -> Vec<Line> {
        let mut out = Vec::new();
        for (i, part) in parts.iter().enumerate() {
            let (time, rest) = leading_time(part);
            if let Some(time) = time {
                out.push((i, true, time.to_owned()));
            }
            for l in gfx::wrap(font, rest, max_w, usize::MAX) {
                out.push((i, false, l));
            }
        }
        out
    };
    let height = |font: Font, lines: &[Line]| {
        let gap = line_height(font) / 2;
        let paragraphs = lines.last().map_or(0, |l| l.0 as i32 + 1);
        lines
            .iter()
            .map(|l| line_height(if l.1 { time_font } else { font }))
            .sum::<i32>()
            + gap * (paragraphs - 1).max(0)
    };
    let font = fonts
        .iter()
        .copied()
        .find(|f| height(*f, &lines_in(*f)) <= bottom - top)
        .unwrap_or(smallest);
    let gap = line_height(font) / 2;
    let mut lines = lines_in(font);
    while lines.len() > 1 && height(font, &lines) > bottom - top {
        lines.pop();
    }
    let mut y = i32::midpoint(top, bottom) - height(font, &lines) / 2;
    let mut last = None;
    for (part, is_time, line) in &lines {
        if last.is_some_and(|p| p != *part) {
            let rule = y + gap / 2;
            gfx::fill(
                c,
                gfx::rect(cell.x() + 14, rule, max_w as u32, 1),
                cell.muted(),
            );
            y += gap;
        }
        last = Some(*part);
        let (f, col) = if *is_time {
            (time_font, cell.muted())
        } else {
            (font, color)
        };
        let h = line_height(f);
        let at = Point::new(cell.x() + 14, y + h / 2);
        gfx::text(c, f, line, at, Align::Left, col);
        y += h;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen_of(n: usize, grid: Option<crate::screen::Grid>, spans: &[(u8, u8)]) -> Screen {
        Screen {
            title: String::new(),
            grid,
            widgets: vec![Widget::Clock; n],
            places: spans
                .iter()
                .map(|&span| crate::screen::Place { span, frame: true })
                .collect(),
        }
    }

    fn assert_tiles(cs: &[Option<Rectangle>], what: &str) {
        let cs: Vec<_> = cs.iter().flatten().collect();
        for (i, a) in cs.iter().enumerate() {
            assert!(
                a.bottom_right().is_some_and(|p| p.x < 480 && p.y < BOTTOM),
                "{what} {i}"
            );
            for b in &cs[i + 1..] {
                assert!(a.intersection(b).is_zero_sized(), "{what}: cells overlap");
            }
        }
    }

    #[test]
    fn cells_tile_the_screen_without_overlap() {
        for n in 1..=crate::screen::MAX_WIDGETS {
            for titled in [false, true] {
                let cs = cells(LANDSCAPE, &screen_of(n, None, &[]), titled);
                assert_eq!(cs.len(), n);
                assert!(cs.iter().all(Option::is_some));
                assert_tiles(&cs, &format!("{n} by count"));
            }
        }
    }

    #[test]
    fn times_at_the_start_are_found() {
        assert_eq!(
            leading_time("15:00-16:30 Weihnachtsmarkt"),
            (Some("15:00-16:30"), "Weihnachtsmarkt")
        );
        assert_eq!(leading_time("9:30 Arzt"), (Some("9:30"), "Arzt"));
        assert_eq!(leading_time("Felber Anton (4)"), (None, "Felber Anton (4)"));
        assert_eq!(leading_time("15:00"), (None, "15:00"), "nothing after it");
        assert_eq!(leading_time("1500 x"), (None, "1500 x"));
    }

    #[test]
    fn grids_place_spans_row_by_row() {
        use crate::screen::Grid;
        // The wide dashboard: clock and hours, then weather and days, the
        // feed down the right.
        let grid = Some(Grid { cols: 3, rows: 2 });
        let s = screen_of(5, grid, &[(1, 1), (1, 1), (1, 2), (1, 1), (1, 1)]);
        let cs = cells(LANDSCAPE, &s, false);
        assert_tiles(&cs, "dashboard");
        let at = |i: usize| cs[i].map(|r| (r.top_left.x, r.top_left.y));
        assert_eq!(
            at(0).map(|p| p.0),
            at(3).map(|p| p.0),
            "weather under the clock"
        );
        let feed = cs[2].unwrap_or_else(|| panic!("the feed fits"));
        let days = cs[4].unwrap_or_else(|| panic!("the days fit"));
        assert!(
            feed.size.height > days.size.height * 2,
            "the feed spans both rows"
        );
        // A sixth widget has no room left.
        let s = screen_of(6, grid, &[(1, 1), (1, 1), (1, 2), (1, 1), (1, 1), (1, 1)]);
        assert_eq!(cells(LANDSCAPE, &s, false)[5], None);
    }

    #[test]
    fn tiles_follow_the_card_shape() {
        assert_eq!(grid_columns(4, 360, 80), 4, "wide and low: one row");
        assert_eq!(grid_columns(4, 240, 150), 2, "squarish: two by two");
        assert_eq!(grid_columns(3, 100, 300), 1, "tall and narrow: one column");
    }

    #[test]
    fn countdown_like_the_web_app() {
        let en = Language::En;
        assert_eq!(countdown(-5, en), "0:00");
        assert_eq!(countdown(65, en), "1:05");
        assert_eq!(countdown(3_900, en), "1:05");
        assert_eq!(countdown(90_000, en), "1d 1h");
        assert_eq!(countdown(90_000, Language::De), "1T 1h");
    }

    #[test]
    fn fonts_follow_web_sizes() {
        assert_eq!(font_for(64.0), Font::Huge);
        assert_eq!(font_for(40.0), Font::Temp);
        assert_eq!(font_for(22.0), Font::Big);
        assert_eq!(font_for(13.0), Font::Small);
        assert_eq!(fit(64.0, "a very long value text", 100), Font::Small);
    }
}
