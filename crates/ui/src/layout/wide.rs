//! The wide layout, for e-paper used in landscape (792x272, 800x480).
//!
//! The dashboard has three columns: clock, date and the current weather on
//! the left, the next hours and days in the middle, the feed on the right.
//! Custom screens are further pages with their widgets side by side.
//!
//! The left and middle columns are laid out for 272 pixels and centred on
//! taller screens; the feed and the custom screens use the whole height.

use embedded_graphics::prelude::*;

use super::paper::{self, Col, center, rule};
use crate::{
    app::{App, Showing},
    gfx::{self, Align, Canvas, Font},
    i18n::{Language, Text},
    model::{Env, NetState, ViewId},
    theme::Theme,
    views::{custom, icons, qr},
    weather::{Weather, deg},
};

/// The height the left and middle columns are laid out for.
const BASE_H: i32 = 272;
/// Space between the forecast's line and the hours above, the days below.
const GAP: i32 = 14;

/// Where things go on a screen of one size.
struct Grid {
    w: i32,
    h: i32,
    /// How far the left and middle columns move down to be centred.
    dy: i32,
    left: Col,
    middle: Col,
    right: Col,
}

impl Grid {
    fn new(size: Size) -> Self {
        let (w, h) = (size.width as i32, size.height as i32);
        // Three columns; the feed on the right takes what does not divide.
        let third = w / 3;
        Self {
            w,
            h,
            dy: (h - BASE_H).max(0) / 2,
            left: Col { x: 0, w: third },
            middle: Col { x: third, w: third },
            right: Col {
                x: 2 * third,
                w: w - 2 * third,
            },
        }
    }

    /// The page dots' row, at the very bottom.
    const fn dots_y(&self) -> i32 {
        self.h - 9
    }

    /// The lines across the left and middle columns, in the middle of the
    /// screen.
    const fn line_y(&self) -> i32 {
        self.h / 2 - 1
    }
}

pub(crate) fn paint(app: &App, c: &mut Canvas<'_>, env: &Env, t: &Theme, size: Size) {
    let g = Grid::new(size);
    if app.showing(env) == Showing::WifiSetup {
        paint_setup(c, env, app.lang(), t, &g);
        return;
    }
    let page = paper::page(app);
    match (page, app.entry(page)) {
        // Custom screens, the info page and edited built-in pages.
        (_, Some(entry)) => {
            let area = custom::Area {
                width: g.w,
                bottom: g.dots_y() - 10,
                portrait: false,
                outlined: true,
            };
            custom::paint_entry(app, entry, c, env, t, area);
            paper::paint_dots(app, c, t, (g.w / 2, g.dots_y()));
        }
        (ViewId::Screen(_) | ViewId::Info, None) => {
            paper::paint_dots(app, c, t, (g.w / 2, g.dots_y()));
        }
        (ViewId::Home | ViewId::Forecast | ViewId::Calendar, None) => {
            paint_dashboard(app, c, env, t, &g);
            let mid = g.middle.x + g.middle.w / 2;
            paper::paint_dots(app, c, t, (mid, g.dots_y()));
        }
    }
}

/// A line down between two columns, from `top` to `bottom`.
fn divider(c: &mut Canvas<'_>, x: i32, (top, bottom): (i32, i32), t: &Theme) {
    gfx::fill(c, gfx::rect(x - 1, top, 2, (bottom - top) as u32), t.fg);
}

fn paint_dashboard(app: &App, c: &mut Canvas<'_>, env: &Env, t: &Theme, g: &Grid) {
    let (left, middle, dy) = (g.left, g.middle, g.dy);
    // Clock and date centred above the middle line, the weather below it.
    center(c, left, Font::Clock, &paper::time_text(env), 50 + dy, t.fg);
    center(
        c,
        left,
        Font::Big,
        &paper::date_text(env, true, app.lang()),
        112 + dy,
        t.fg,
    );
    let line_y = g.line_y();
    rule(c, left, line_y, t);
    divider(c, middle.x, (16, g.h - 16), t);
    divider(c, g.right.x, (16, g.h - 16), t);

    if let Some(w) = &app.weather {
        paint_now(c, w, app.lang(), t, g);
        // The line between hours and days sits in the middle of the
        // screen, both at the same distance from it. Hours take 96 pixels
        // from their top (time to rain), days 74 from 6 below theirs.
        let upcoming = w.upcoming(env.local.as_ref());
        if w.days.is_empty() {
            paper::paint_hours(c, middle, line_y - 48, upcoming, t);
        } else {
            paper::paint_hours(c, middle, line_y - GAP - 96, upcoming, t);
            paper::paint_days(c, middle, line_y + 2 + GAP - 6, (w, app.lang()), t);
            rule(c, middle, line_y, t);
        }
    } else {
        let lang = app.lang();
        let no_weather = lang.text(Text::NoWeatherYet);
        center(c, left, Font::Medium, no_weather, 210 + dy, t.fg);
        let no_forecast = lang.text(Text::NoForecastYet);
        center(c, middle, Font::Medium, no_forecast, 120 + dy, t.fg);
    }
    paper::paint_feed(app, c, env, t, g.right, (8, g.h - 8));
}

/// Current weather, below the date.
fn paint_now(c: &mut Canvas<'_>, w: &Weather, lang: Language, t: &Theme, g: &Grid) {
    let at = |x, y| Point::new(g.left.x + x, y + g.dy);
    icons::weather(c, at(54, 183), 56, w.condition, w.is_day, 1.6, t.fg);
    gfx::text(
        c,
        Font::Huge,
        &deg(w.temp_c),
        at(98, 180),
        Align::Left,
        t.fg,
    );
    let range = format!("{} / {}", deg(w.min_c), deg(w.max_c));
    gfx::text(c, Font::Body, &range, at(100, 218), Align::Left, t.fg);
    let condition = lang.condition(w.condition);
    center(c, g.left, Font::Medium, condition, 246 + g.dy, t.fg);
}

/// Three columns: a QR code that joins the setup network, the network to
/// join by hand, and the page to open.
fn paint_setup(c: &mut Canvas<'_>, env: &Env, lang: Language, t: &Theme, g: &Grid) {
    let NetState::Setup { ssid, password, ip } = &env.net else {
        return;
    };
    let (w, dy) = (g.w, g.dy);
    let all = Col { x: 0, w };
    let (scan, join, open) = (g.left, g.middle, g.right);
    let say = |id| lang.text(id);
    center(c, all, Font::Large, say(Text::WifiSetup), 34 + dy, t.fg);
    rule(c, all, 62 + dy, t);

    let qr_at = Point::new(scan.x + scan.w / 2, 154 + dy);
    let side = qr::paint(c, &qr::wifi_text(ssid, password), qr_at, 164);
    if side > 0 {
        center(c, scan, Font::Body, say(Text::ScanToJoin), 252 + dy, t.fg);
    }

    center(c, join, Font::Body, say(Text::JoinNetwork), 104 + dy, t.fg);
    center(c, join, Font::Large, ssid, 140 + dy, t.fg);
    center(c, join, Font::Body, say(Text::Password), 186 + dy, t.fg);
    center(c, join, Font::Large, password, 220 + dy, t.fg);
    let url = format!("http://{ip}");
    center(
        c,
        open,
        Font::Body,
        say(Text::OpenInBrowser),
        104 + dy,
        t.fg,
    );
    center(c, open, Font::Bold, &url, 140 + dy, t.fg);
    center(
        c,
        open,
        Font::Body,
        say(Text::EnterHomeWifi),
        186 + dy,
        t.fg,
    );
    center(c, open, Font::Body, say(Text::Band), 212 + dy, t.fg);
    for x in [join.x, open.x] {
        divider(c, x, (80 + dy, g.h - 16 - dy), t);
    }
}
