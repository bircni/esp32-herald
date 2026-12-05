//! Widgets that show the device's own data: the date, the forecast, the
//! feed, the month and daylight. With them the built-in pages are screens
//! like any other. Each draws into the rectangle its cell gives it.

use std::hash::{DefaultHasher, Hash, Hasher};

use embedded_graphics::{prelude::*, primitives::Rectangle};

use super::icons::{self, Symbol};
use crate::{
    app::App,
    gfx::{self, Align, Canvas, Font},
    i18n::Text,
    layout::paper::{self, Col},
    model::{Env, LocalTime, days_in_month, weekday_of},
    screen::Widget,
    theme::Theme,
};

/// Height [`paper::paint_hours`] takes.
const HOURS_H: i32 = 102;

const fn col(area: Rectangle) -> Col {
    Col {
        x: area.top_left.x,
        w: area.size.width as i32,
    }
}

/// A line of text centred in `area`, in the largest of `fonts` that fits.
fn centered(c: &mut Canvas<'_>, area: Rectangle, fonts: &[Font], text: &str, y: i32, t: &Theme) {
    let font = gfx::fitting_font(fonts, text, area.size.width as i32 - 16);
    let at = Point::new(area.center().x, y);
    gfx::text(c, font, text, at, Align::Center, t.fg);
}

/// Draws one of the data widgets; returns `false` for other widgets.
pub(super) fn paint(
    app: &App,
    widget: &Widget,
    c: &mut Canvas<'_>,
    env: &Env,
    area: Rectangle,
    t: &Theme,
) -> bool {
    let lang = app.lang();
    let (top, height) = (area.top_left.y, area.size.height as i32);
    let quiet = |c: &mut Canvas<'_>, text| {
        centered(
            c,
            area,
            &[Font::Medium, Font::Body, Font::Small],
            text,
            area.center().y,
            t,
        );
    };
    match widget {
        Widget::Date => match env.local {
            Some(today) => {
                let fonts = [Font::Big, Font::Medium, Font::Body];
                let full = lang.date_with_weekday(&today, false);
                let fits =
                    gfx::fitting_font(&fonts, &full, area.size.width as i32 - 16) != Font::Body;
                let text = if fits {
                    full
                } else {
                    lang.date_with_weekday(&today, true)
                };
                centered(c, area, &fonts, &text, area.center().y, t);
            }
            None => quiet(c, lang.text(Text::WaitingForTime)),
        },
        Widget::Hours => match &app.weather {
            Some(weather) => {
                let at = top + (height - HOURS_H).max(0) / 2;
                paper::paint_hours(c, col(area), at, weather.upcoming(env.local.as_ref()), t);
            }
            None => quiet(c, lang.text(Text::NoForecastYet)),
        },
        Widget::Days => {
            let drawn = app.weather.as_ref().is_some_and(|weather| {
                let at = top + (height - paper::DAYS_H).max(0) / 2;
                paper::paint_days(c, col(area), at, (weather, lang), t)
            });
            if !drawn {
                quiet(c, lang.text(Text::NoForecastYet));
            }
        }
        Widget::Feed => paper::paint_feed(app, c, env, t, col(area), (top + 8, top + height - 8)),
        Widget::Month => match env.local {
            Some(today) => paint_month(c, area, today, app, t),
            None => quiet(c, lang.text(Text::WaitingForTime)),
        },
        Widget::Sun => match app
            .weather
            .as_ref()
            .and_then(|w| Some((w.sunrise?, w.sunset?)))
        {
            Some(((rh, rm), (sh, sm))) => {
                let x = area.center().x - 40;
                let line = |c: &mut Canvas<'_>, sym, text: &str, y| {
                    icons::symbol(c, sym, Point::new(x, y), 22, 2.0, t.fg);
                    gfx::text(
                        c,
                        Font::Body,
                        text,
                        Point::new(x + 20, y),
                        Align::Left,
                        t.fg,
                    );
                };
                line(
                    c,
                    Symbol::Sun,
                    &format!("{rh:02}:{rm:02}"),
                    area.center().y - 15,
                );
                line(
                    c,
                    Symbol::Moon,
                    &format!("{sh:02}:{sm:02}"),
                    area.center().y + 15,
                );
            }
            None => quiet(c, lang.text(Text::NoWeatherYet)),
        },
        Widget::Value { .. }
        | Widget::Gauge { .. }
        | Widget::Chart { .. }
        | Widget::List { .. }
        | Widget::Grid { .. }
        | Widget::Progress { .. }
        | Widget::Countdown { .. }
        | Widget::Text { .. }
        | Widget::Icon { .. }
        | Widget::Clock
        | Widget::Weather => return false,
    }
    true
}

/// The month in `area`: weekday letters, then the days, today marked.
fn paint_month(c: &mut Canvas<'_>, area: Rectangle, today: LocalTime, app: &App, t: &Theme) {
    let lang = app.lang();
    let first = i32::from(weekday_of(today.year, today.month, 1));
    let days = i32::from(days_in_month(today.year, today.month));
    let rows = (first + days + 6) / 7;
    let cell_w = (area.size.width as i32 - 16) / 7;
    let row_h = (area.size.height as i32 - 12) / (rows + 1);
    let font = if row_h >= 26 && cell_w >= 30 {
        Font::Body
    } else {
        Font::Small
    };
    let x0 = area.top_left.x + 8 + cell_w / 2;
    let y0 = area.top_left.y + 6 + row_h / 2;
    for i in 0..7u8 {
        let at = Point::new(x0 + cell_w * i32::from(i), y0);
        gfx::text(c, font, lang.weekday_letters(i), at, Align::Center, t.dim);
    }
    for day in 1..=days {
        let n = first + day - 1;
        let at = Point::new(x0 + cell_w * (n % 7), y0 + row_h * (n / 7 + 1));
        let color = if day == i32::from(today.day) {
            gfx::circle(c, at, (row_h.min(cell_w) - 2).max(8) as u32, t.fg);
            t.bg
        } else {
            t.fg
        };
        gfx::text(c, font, &day.to_string(), at, Align::Center, color);
    }
}

/// What a data widget shows besides its screen's content, for redraws;
/// `None` for other widgets.
pub(super) fn live_key(app: &App, widget: &Widget, env: &Env) -> Option<i64> {
    let mut hasher = DefaultHasher::new();
    match widget {
        Widget::Date | Widget::Month => {
            env.local
                .map(|l| (l.year, l.month, l.day))
                .hash(&mut hasher);
        }
        Widget::Hours | Widget::Days | Widget::Sun => weather_key(app, env, &mut hasher),
        Widget::Feed => {
            // Ages change by the minute.
            (env.now_ms / 60_000).hash(&mut hasher);
            for item in app.feed.items() {
                let icon = item.icon.map(|i| i as u8);
                (&item.text, &item.detail, item.color, icon).hash(&mut hasher);
            }
        }
        Widget::Value { .. }
        | Widget::Gauge { .. }
        | Widget::Chart { .. }
        | Widget::List { .. }
        | Widget::Grid { .. }
        | Widget::Progress { .. }
        | Widget::Countdown { .. }
        | Widget::Text { .. }
        | Widget::Icon { .. }
        | Widget::Clock
        | Widget::Weather => return None,
    }
    Some(hasher.finish() as i64)
}

/// The forecast as far as the forecast widgets show it.
fn weather_key(app: &App, env: &Env, hasher: &mut DefaultHasher) {
    // The hour moves the next hours along.
    env.local.map(|l| l.hour).hash(hasher);
    let Some(weather) = &app.weather else {
        return;
    };
    (weather.sunrise, weather.sunset).hash(hasher);
    for hour in &weather.hours {
        let condition = hour.condition as u8;
        (hour.hour, hour.temp_c.to_bits(), hour.rain_pct, condition).hash(hasher);
    }
    for day in &weather.days {
        let condition = day.condition as u8;
        (
            day.weekday,
            day.max_c.to_bits(),
            day.min_c.to_bits(),
            condition,
        )
            .hash(hasher);
    }
}
