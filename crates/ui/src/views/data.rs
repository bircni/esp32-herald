//! Widgets that show the device's own data: the weather, the date, the
//! forecast, the feed, the month and daylight. With them the built-in
//! pages are screens like any other. Each fills the rectangle its cell
//! gives it: the larger the card, the larger it draws.

use std::hash::{DefaultHasher, Hash, Hasher};

use embedded_graphics::{prelude::*, primitives::Rectangle};

use super::icons::{self, Symbol};
use crate::{
    app::App,
    gfx::{self, Align, Canvas, Font},
    i18n::{Language, Text},
    layout::paper::{self, Col},
    model::{Env, LocalTime, days_in_month, weekday_of},
    screen::Widget,
    theme::Theme,
    weather::{Weather, deg},
};

/// Room kept free inside a card, left and right.
const PAD_X: i32 = 12;
/// Room kept free inside a card, above and below.
const PAD_Y: i32 = 8;

/// Fonts for text, largest first.
const TEXT_FONTS: [Font; 5] = [
    Font::Big,
    Font::Medium,
    Font::Body,
    Font::Small,
    Font::Small,
];
/// Fonts for a number with letters or a degree sign, largest first.
const NUMBER_FONTS: [Font; 5] = [Font::Huge, Font::Temp, Font::Big, Font::Medium, Font::Body];

const fn col(area: Rectangle) -> Col {
    Col {
        x: area.top_left.x,
        w: area.size.width as i32,
    }
}

/// The part of `area` inside the padding: left, top, width and height.
const fn inner(area: Rectangle) -> (i32, i32, i32, i32) {
    (
        area.top_left.x + PAD_X,
        area.top_left.y + PAD_Y,
        area.size.width as i32 - 2 * PAD_X,
        area.size.height as i32 - 2 * PAD_Y,
    )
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
    let band = (top + PAD_Y, top + height - PAD_Y);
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
        Widget::Weather => match &app.weather {
            Some(w) => paint_weather(c, area, w, lang, t),
            None => quiet(c, lang.text(Text::NoWeather)),
        },
        Widget::Date => match env.local {
            Some(today) => paint_date(c, area, today, lang, t),
            None => quiet(c, lang.text(Text::WaitingForTime)),
        },
        Widget::Hours => match &app.weather {
            Some(weather) => {
                let upcoming = weather.upcoming(env.local.as_ref());
                paper::paint_hours_fitted(c, col(area), band, upcoming, t);
            }
            None => quiet(c, lang.text(Text::NoForecastYet)),
        },
        Widget::Days => {
            let drawn = app
                .weather
                .as_ref()
                .is_some_and(|w| paper::paint_days_fitted(c, col(area), band, (w, lang), t));
            if !drawn {
                quiet(c, lang.text(Text::NoForecastYet));
            }
        }
        Widget::Feed => paper::paint_feed(app, c, env, t, col(area), band),
        Widget::Month => match env.local {
            Some(today) => paint_month(c, area, today, lang, t),
            None => quiet(c, lang.text(Text::WaitingForTime)),
        },
        Widget::Sun => match app
            .weather
            .as_ref()
            .and_then(|w| Some((w.sunrise?, w.sunset?)))
        {
            Some((rise, set)) => paint_sun(c, area, (rise, set), t),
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
        | Widget::Clock => return false,
    }
    true
}

/// The weather now: icon and temperature, with the condition and today's
/// range under them, or beside them in a wide and low card.
fn paint_weather(
    c: &mut Canvas<'_>,
    area: Rectangle,
    weather: &Weather,
    lang: Language,
    t: &Theme,
) {
    let (left, top, width, height) = inner(area);
    let temp = deg(weather.temp_c);
    let condition = lang.condition(weather.condition);
    let range = format!("{} / {}", deg(weather.min_c), deg(weather.max_c));
    let (cx, cy) = (left + width / 2, top + height / 2);
    // Icon and temperature as large as `room` allows, the icon a little
    // taller than the digits.
    let main = |(room_w, room_h): (i32, i32)| {
        let font = gfx::fitting_font_in(&NUMBER_FONTS, &temp, (room_w * 3 / 5, room_h));
        let temp_w = gfx::text_width(font, &temp);
        let size = (gfx::font_height(font) * 6 / 5)
            .min(room_h)
            .min(room_w - temp_w - 10)
            .max(16);
        (font, temp_w, size)
    };
    let draw_main = |c: &mut Canvas<'_>, (font, temp_w, size): (Font, i32, i32), from: i32, mid| {
        let at = Point::new(from + size / 2, mid);
        icons::weather(
            c,
            at,
            size as u32,
            weather.condition,
            weather.is_day,
            1.7,
            t.dim,
        );
        let at = Point::new(from + size + 10, mid);
        gfx::text(c, font, &temp, at, Align::Left, t.fg);
        size + 10 + temp_w
    };
    if width >= 2 * height + 40 {
        // Wide and low: condition and range in a column on the right.
        let (font, temp_w, size) = main((width * 3 / 5, height));
        let main_w = size + 10 + temp_w;
        let room = width - main_w - 20;
        let longer = if gfx::text_width(Font::Body, condition) > gfx::text_width(Font::Body, &range)
        {
            condition
        } else {
            range.as_str()
        };
        let small = gfx::fitting_font_in(&TEXT_FONTS, longer, (room, height / 2 - 2));
        let small_w = gfx::text_width(small, condition).max(gfx::text_width(small, &range));
        let from = cx - (main_w + 20 + small_w) / 2;
        draw_main(c, (font, temp_w, size), from, cy);
        let line = gfx::font_height(small) / 2 + 2;
        let tx = from + main_w + 20;
        gfx::text(
            c,
            small,
            condition,
            Point::new(tx, cy - line),
            Align::Left,
            t.fg,
        );
        gfx::text(
            c,
            small,
            &range,
            Point::new(tx, cy + line),
            Align::Left,
            t.dim,
        );
        return;
    }
    // Stacked: the lines below take about a sixth of the height each.
    let small = gfx::fitting_font_in(&TEXT_FONTS, condition, (width, height / 6));
    let line = gfx::font_height(small) + 4;
    let lines = if height >= 130 { 2 } else { 1 };
    let row_h = height - lines * line - 6;
    let (font, temp_w, size) = main((width, row_h));
    let row = size.max(gfx::font_height(font));
    let block = row + 6 + lines * line;
    let mid = cy - block / 2 + row / 2;
    draw_main(c, (font, temp_w, size), cx - (size + 10 + temp_w) / 2, mid);
    let mut at = mid + row / 2 + 6 + line / 2;
    gfx::text(c, small, condition, Point::new(cx, at), Align::Center, t.fg);
    if lines == 2 {
        at += line;
        gfx::text(c, small, &range, Point::new(cx, at), Align::Center, t.dim);
    }
}

/// Today: a calendar leaf (weekday, the day large, month and year) in a
/// tall card, two lines in a middling one, else one line.
fn paint_date(c: &mut Canvas<'_>, area: Rectangle, today: LocalTime, lang: Language, t: &Theme) {
    let (left, top, width, height) = inner(area);
    let (cx, cy) = (left + width / 2, top + height / 2);
    let weekday = lang.weekday(today.weekday);
    if height >= 140 {
        let head =
            gfx::fitting_font_in(&[Font::Large, Font::Bold, Font::Body], weekday, (width, 32));
        let month = lang.month_year(&today);
        let foot = gfx::fitting_font_in(&TEXT_FONTS, &month, (width, 32));
        let (head_h, foot_h) = (gfx::font_height(head), gfx::font_height(foot));
        let day = today.day.to_string();
        let room = height - head_h - foot_h - 12;
        let big = gfx::fitting_font_in(
            &[Font::Clock, Font::Day, Font::Huge, Font::Temp],
            &day,
            (width, room),
        );
        let big_h = gfx::font_height(big);
        let mut at = cy - (head_h + big_h + foot_h + 12) / 2;
        gfx::text(
            c,
            head,
            weekday,
            Point::new(cx, at + head_h / 2),
            Align::Center,
            t.dim,
        );
        at += head_h + 6;
        gfx::text(
            c,
            big,
            &day,
            Point::new(cx, at + big_h / 2),
            Align::Center,
            t.fg,
        );
        at += big_h + 6;
        gfx::text(
            c,
            foot,
            &month,
            Point::new(cx, at + foot_h / 2),
            Align::Center,
            t.fg,
        );
    } else if height >= 70 {
        let rest = lang.day_month(&today);
        let fonts = [Font::Large, Font::Big, Font::Medium, Font::Body];
        let half = height / 2 - 2;
        let head = gfx::fitting_font_in(&fonts, weekday, (width, half));
        let foot = gfx::fitting_font_in(&TEXT_FONTS, &rest, (width, half));
        let (head_h, foot_h) = (gfx::font_height(head), gfx::font_height(foot));
        let from = cy - (head_h + foot_h + 4) / 2;
        gfx::text(
            c,
            head,
            weekday,
            Point::new(cx, from + head_h / 2),
            Align::Center,
            t.fg,
        );
        let at = Point::new(cx, from + head_h + 4 + foot_h / 2);
        gfx::text(c, foot, &rest, at, Align::Center, t.fg);
    } else {
        let full = lang.date_with_weekday(&today, false);
        let text = if gfx::text_width(Font::Body, &full) <= width {
            full
        } else {
            lang.date_with_weekday(&today, true)
        };
        let font = gfx::fitting_font_in(&TEXT_FONTS, &text, (width, height));
        gfx::text(c, font, &text, Point::new(cx, cy), Align::Center, t.fg);
    }
}

/// Sunrise and sunset, each a symbol and a time: one over the other, or
/// side by side in a wide and low card; as large as fits.
fn paint_sun(c: &mut Canvas<'_>, area: Rectangle, (rise, set): ((u8, u8), (u8, u8)), t: &Theme) {
    const SIZES: [(Font, i32); 4] = [
        (Font::Temp, 40),
        (Font::Big, 32),
        (Font::Medium, 26),
        (Font::Body, 22),
    ];
    let (left, top, width, height) = inner(area);
    let (cx, cy) = (left + width / 2, top + height / 2);
    let times = [
        (Symbol::Sun, format!("{:02}:{:02}", rise.0, rise.1)),
        (Symbol::Moon, format!("{:02}:{:02}", set.0, set.1)),
    ];
    // Width of one symbol and time, and the height of a line.
    let entry = |(font, icon): (Font, i32)| {
        let time_w = times
            .iter()
            .map(|(_, s)| gfx::text_width(font, s))
            .max()
            .unwrap_or(0);
        (icon + 10 + time_w, icon.max(gfx::font_height(font)))
    };
    let wide = width >= 2 * height;
    let fits = |size| {
        let (entry_w, line_h) = entry(size);
        if wide {
            2 * entry_w + 24 <= width && line_h <= height
        } else {
            entry_w <= width && 2 * line_h + 8 <= height
        }
    };
    let size = SIZES
        .iter()
        .copied()
        .find(|&s| fits(s))
        .unwrap_or(SIZES[SIZES.len() - 1]);
    let (font, icon) = size;
    let (entry_w, line_h) = entry(size);
    for (index, (symbol, time)) in times.iter().enumerate() {
        let index = index as i32;
        let (from, mid) = if wide {
            (cx - entry_w - 12 + index * (entry_w + 24), cy)
        } else {
            (cx - entry_w / 2, cy - line_h / 2 - 4 + index * (line_h + 8))
        };
        icons::symbol(
            c,
            *symbol,
            Point::new(from + icon / 2, mid),
            icon as u32,
            2.0,
            t.fg,
        );
        let at = Point::new(from + icon + 10, mid);
        gfx::text(c, font, time, at, Align::Left, t.fg);
    }
}

/// The month in `area`: weekday letters, then the days, today marked. In
/// a card too low for every week, the weeks from today's on.
fn paint_month(c: &mut Canvas<'_>, area: Rectangle, today: LocalTime, lang: Language, t: &Theme) {
    let first = i32::from(weekday_of(today.year, today.month, 1));
    let days = i32::from(days_in_month(today.year, today.month));
    let weeks = (first + days + 6) / 7;
    let cell_w = (area.size.width as i32 - 16) / 7;
    let room = area.size.height as i32 - 12;
    // Rows of at least 18 pixels: all weeks where they fit.
    let shown = weeks.min((room / 18 - 1).max(1));
    let today_week = (first + i32::from(today.day) - 1) / 7;
    let from = today_week.min(weeks - shown);
    let row_h = room / (shown + 1);
    let font = [
        (Font::Big, 40, 44),
        (Font::Medium, 32, 36),
        (Font::Body, 24, 28),
    ]
    .iter()
    .find(|&&(_, row, col)| row_h >= row && cell_w >= col)
    .map_or(Font::Small, |&(font, _, _)| font);
    let x0 = area.top_left.x + 8 + cell_w / 2;
    let y0 = area.top_left.y + 6 + row_h / 2;
    // Two letters for the weekdays where all of them fit, else one.
    let two = (0..7u8).all(|i| gfx::text_width(font, lang.weekday_letters(i)) <= cell_w - 4);
    for i in 0..7u8 {
        let at = Point::new(x0 + cell_w * i32::from(i), y0);
        let letters = lang.weekday_letters(i);
        let letters = if two {
            letters
        } else {
            letters.get(..1).unwrap_or(letters)
        };
        gfx::text(c, font, letters, at, Align::Center, t.dim);
    }
    let font_h = gfx::font_height(font);
    for day in 1..=days {
        let slot = first + day - 1;
        let week = slot / 7 - from;
        if !(0..shown).contains(&week) {
            continue;
        }
        let at = Point::new(x0 + cell_w * (slot % 7), y0 + row_h * (week + 1));
        let text = day.to_string();
        let color = if day == i32::from(today.day) {
            let diameter = (row_h.min(cell_w) - 2).min(font_h + 10);
            if diameter >= font_h + 2 {
                gfx::circle(c, at, diameter as u32, t.fg);
            } else {
                // Too tight for a circle around the number: a box.
                let w = gfx::text_width(font, &text) + 6;
                let r = gfx::rect(at.x - w / 2, at.y - font_h / 2, w as u32, font_h as u32);
                gfx::round_rect(c, r, 3, t.fg);
            }
            t.bg
        } else {
            t.fg
        };
        gfx::text(c, font, &text, at, Align::Center, color);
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
        Widget::Weather => app
            .weather
            .as_ref()
            .map(|w| {
                let round = |v: f32| v.round() as i32;
                let condition = w.condition as u8;
                (
                    round(w.temp_c),
                    round(w.min_c),
                    round(w.max_c),
                    condition,
                    w.is_day,
                )
            })
            .hash(&mut hasher),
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
        | Widget::Clock => return None,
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
