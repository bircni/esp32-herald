//! Building blocks of the e-paper layouts ([`super::portrait`] and
//! [`super::wide`]): the pages, and the feed, forecast and page dots drawn
//! into a column of any width.
//!
//! E-paper cannot animate and every refresh takes a moment, so there is no
//! menu and nothing moves; `Next` and `Previous` page through the dashboard
//! and the custom screens.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use crate::{
    app::App,
    feed::Item,
    gfx::{self, Align, Canvas, Font},
    i18n::{Language, Text},
    model::{Env, ItemColor, ViewId},
    theme::Theme,
    views::{home, icons},
    weather::{Condition, Hour, Weather, deg},
};

/// Space between a column's edge and its content.
const MARGIN: i32 = 16;
const LINE_H: i32 = 22;
/// The "+N more" line.
const MORE_H: i32 = 30;

/// A vertical strip of the screen: its left edge and width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Col {
    pub x: i32,
    pub w: i32,
}

impl Col {
    const fn center(self) -> i32 {
        self.x + self.w / 2
    }

    /// Width inside the margins.
    const fn inner(self) -> i32 {
        self.w - 2 * MARGIN
    }

    /// Feed text starts here, right of the dot or icon.
    const fn text_x(self) -> i32 {
        self.x + MARGIN + 28
    }

    const fn text_w(self) -> i32 {
        self.x + self.w - MARGIN - self.text_x()
    }
}

/// The dashboard, the forecast and calendar once edited (until then
/// they are part of the dashboard), every custom screen, then the info
/// page.
#[must_use]
pub fn pages(app: &App) -> Vec<ViewId> {
    std::iter::once(ViewId::Home)
        .chain(
            [ViewId::Forecast, ViewId::Calendar]
                .into_iter()
                .filter(|v| app.entry(*v).is_some()),
        )
        .filter(|v| !app.is_hidden(*v))
        .chain(app.screens.ordered().into_iter().map(ViewId::Screen))
        .chain([ViewId::Info])
        .collect()
}

/// The page shown for the app's current view: forecast and calendar are
/// part of the dashboard here.
pub fn page(app: &App) -> ViewId {
    match app.view {
        ViewId::Screen(slot) if app.screens.get(slot).is_some() => app.view,
        ViewId::Info => ViewId::Info,
        ViewId::Forecast | ViewId::Calendar if app.entry(app.view).is_some() => app.view,
        ViewId::Home | ViewId::Forecast | ViewId::Calendar | ViewId::Screen(_) => ViewId::Home,
    }
}

pub fn center(c: &mut Canvas<'_>, col: Col, font: Font, text: &str, y: i32, color: Rgb565) {
    let text = gfx::shorten(font, text, col.inner());
    gfx::text(
        c,
        font,
        &text,
        Point::new(col.center(), y),
        Align::Center,
        color,
    );
}

/// A line across the column.
pub fn rule(c: &mut Canvas<'_>, col: Col, y: i32, t: &Theme) {
    gfx::fill(c, gfx::rect(col.x + MARGIN, y, col.inner() as u32, 2), t.fg);
}

pub fn time_text(env: &Env) -> String {
    env.local.map_or_else(
        || "--:--".to_owned(),
        |l| format!("{:02}:{:02}", l.hour, l.minute),
    )
}

/// "Monday 23 Nov" (with `short`: "Mon 23 Nov"), or why the clock is not
/// set.
pub fn date_text(env: &Env, short: bool, lang: Language) -> String {
    env.local.map_or_else(
        || home::date_line(env, lang),
        |l| lang.date_with_weekday(&l, short),
    )
}

/// Dots for the pages, centred on `mid` in `row`, when there is more than
/// one.
pub fn paint_dots(app: &App, c: &mut Canvas<'_>, t: &Theme, (mid, row): (i32, i32)) {
    // The info page has no dot: none is filled while it shows.
    let order: Vec<_> = pages(app)
        .into_iter()
        .filter(|v| *v != ViewId::Info)
        .collect();
    if order.len() < 2 {
        return;
    }
    let current = page(app);
    let count = order.len() as i32;
    let left = mid - 7 * (count - 1);
    for (i, v) in order.iter().enumerate() {
        let at = Point::new(left + 14 * i as i32, row);
        if *v == current {
            gfx::circle(c, at, 8, t.fg);
        } else {
            gfx::ring(c, at, 8, 1, t.fg);
        }
    }
}

/// One size of the forecast rows: each part's font (or icon size) and its
/// centre below the top. The dashboards use [`HOURS_DASHBOARD`] and
/// [`DAYS_DASHBOARD`]; widgets the largest their card has room for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rows {
    /// The hour or weekday.
    head: (Font, i32),
    icon: (u32, i32),
    /// The temperature, or a day's high and low.
    value: (Font, i32),
    /// The chance of rain, where there is room for it.
    note: Option<(Font, i32)>,
    /// Height the rows take.
    pub height: i32,
}

/// Sizes for the next hours, largest first.
const HOURS: [Rows; 4] = [
    Rows {
        head: (Font::Medium, 14),
        icon: (56, 66),
        value: (Font::Big, 118),
        note: Some((Font::Medium, 150)),
        height: 166,
    },
    Rows {
        head: (Font::Body, 12),
        icon: (40, 50),
        value: (Font::Medium, 88),
        note: Some((Font::Body, 112)),
        height: 128,
    },
    HOURS_DASHBOARD,
    // For low cards: no rain.
    Rows {
        head: (Font::Small, 9),
        icon: (24, 33),
        value: (Font::Body, 58),
        note: None,
        height: 68,
    },
];

/// The next hours on the dashboards.
const HOURS_DASHBOARD: Rows = Rows {
    head: (Font::Small, 10),
    icon: (28, 38),
    value: (Font::Body, 68),
    note: Some((Font::Small, 88)),
    height: 102,
};

/// Sizes for the next days, largest first.
const DAYS: [Rows; 4] = [
    Rows {
        head: (Font::Large, 20),
        icon: (56, 74),
        value: (Font::Medium, 122),
        note: None,
        height: 140,
    },
    Rows {
        head: (Font::Bold, 16),
        icon: (40, 54),
        value: (Font::Body, 90),
        note: None,
        height: 104,
    },
    DAYS_DASHBOARD,
    // For low cards.
    Rows {
        head: (Font::Bold, 13),
        icon: (24, 38),
        value: (Font::Small, 60),
        note: None,
        height: 70,
    },
];

/// The next days on the dashboards.
const DAYS_DASHBOARD: Rows = Rows {
    head: (Font::Bold, 16),
    icon: (28, 44),
    value: (Font::Small, 72),
    note: None,
    height: 82,
};

/// Height of [`paint_days`].
pub const DAYS_H: i32 = DAYS_DASHBOARD.height;

/// One hour or day of the forecast, as drawn.
struct Column {
    head: String,
    condition: Condition,
    is_day: bool,
    value: String,
    note: Option<String>,
}

impl Column {
    /// Width it needs in `rows`.
    fn width(&self, rows: &Rows) -> i32 {
        let note = match (&self.note, rows.note) {
            (Some(note), Some((font, _))) => gfx::text_width(font, note),
            _ => 0,
        };
        (rows.icon.0 as i32)
            .max(gfx::text_width(rows.head.0, &self.head))
            .max(gfx::text_width(rows.value.0, &self.value))
            .max(note)
            + 8
    }
}

/// How many of `columns` fit `col` side by side in `rows`.
fn fitting(col: Col, columns: &[Column], rows: &Rows) -> usize {
    let widest = columns.iter().map(|c| c.width(rows)).max().unwrap_or(1);
    (col.inner() / widest.max(1)).clamp(0, columns.len() as i32) as usize
}

/// The first `n` columns from `top`, spread across the column.
fn paint_columns(
    c: &mut Canvas<'_>,
    col: Col,
    top: i32,
    columns: &[Column],
    rows: &Rows,
    t: &Theme,
) {
    let count = columns.len().max(1) as i32;
    let cell = col.inner() / count;
    for (i, column) in columns.iter().enumerate() {
        let mid = col.x + MARGIN + cell * i as i32 + cell / 2;
        let at = |y| Point::new(mid, top + y);
        gfx::text(
            c,
            rows.head.0,
            &column.head,
            at(rows.head.1),
            Align::Center,
            t.fg,
        );
        let (size, y) = rows.icon;
        icons::weather(c, at(y), size, column.condition, column.is_day, 1.8, t.fg);
        gfx::text(
            c,
            rows.value.0,
            &column.value,
            at(rows.value.1),
            Align::Center,
            t.fg,
        );
        if let (Some(note), Some((font, y))) = (&column.note, rows.note) {
            gfx::text(c, font, note, at(y), Align::Center, t.fg);
        }
    }
}

/// The largest of `sizes` that fits `height` and shows at least `want`
/// of `columns` (or all of them, when fewer); the smallest otherwise.
/// Returns it with how many columns it shows.
fn choose<'a>(
    sizes: &'a [Rows],
    col: Col,
    height: i32,
    columns: &[Column],
    want: usize,
) -> (&'a Rows, usize) {
    let want = want.min(columns.len()).max(1);
    sizes
        .iter()
        .filter(|rows| rows.height <= height)
        .map(|rows| (rows, fitting(col, columns, rows)))
        .find(|&(_, n)| n >= want)
        .unwrap_or_else(|| {
            let smallest = &sizes[sizes.len() - 1];
            (smallest, fitting(col, columns, smallest).max(1))
        })
}

/// The hours to show: every second one of an hourly forecast, at most six.
fn hour_columns(upcoming: &[Hour]) -> Vec<Column> {
    // Hourly forecasts show every second hour; coarser ones every entry.
    let hourly = upcoming
        .windows(2)
        .next()
        .is_some_and(|p| (p[1].hour + 24 - p[0].hour) % 24 == 1);
    let step = if hourly { 2 } else { 1 };
    upcoming
        .iter()
        .step_by(step)
        .take(6)
        .map(|h| Column {
            head: format!("{:02}", h.hour),
            condition: h.condition,
            is_day: h.is_day,
            value: deg(h.temp_c),
            note: (h.rain_pct > 0).then(|| format!("{}%", h.rain_pct)),
        })
        .collect()
}

fn day_columns(w: &Weather, lang: Language) -> Vec<Column> {
    w.days
        .iter()
        .map(|d| Column {
            head: lang.weekday_abbr(d.weekday).to_owned(),
            condition: d.condition,
            is_day: true,
            value: format!("{} {}", deg(d.max_c), deg(d.min_c)),
            note: None,
        })
        .collect()
}

/// The next hours from `top`, in the dashboards' size: time, icon,
/// temperature, rain. Returns where the section ends.
pub fn paint_hours(c: &mut Canvas<'_>, col: Col, top: i32, upcoming: &[Hour], t: &Theme) -> i32 {
    let mut columns = hour_columns(upcoming);
    if columns.is_empty() {
        return top;
    }
    let rows = &HOURS_DASHBOARD;
    columns.truncate(fitting(col, &columns, rows).max(1));
    paint_columns(c, col, top, &columns, rows, t);
    top + rows.height
}

/// The next hours as large as fit between `top` and `bottom`, centred.
pub fn paint_hours_fitted(
    c: &mut Canvas<'_>,
    col: Col,
    (top, bottom): (i32, i32),
    upcoming: &[Hour],
    t: &Theme,
) {
    let mut columns = hour_columns(upcoming);
    if columns.is_empty() {
        return;
    }
    let (rows, n) = choose(&HOURS, col, bottom - top, &columns, 4);
    columns.truncate(n);
    let at = top + (bottom - top - rows.height).max(0) / 2;
    paint_columns(c, col, at, &columns, rows, t);
}

/// The next days from `top`, in the dashboards' size: weekday, icon, high
/// and low. Draws nothing without days and returns whether it drew.
pub fn paint_days(
    c: &mut Canvas<'_>,
    col: Col,
    top: i32,
    (w, lang): (&Weather, Language),
    t: &Theme,
) -> bool {
    let mut columns = day_columns(w, lang);
    if columns.is_empty() {
        return false;
    }
    let rows = &DAYS_DASHBOARD;
    columns.truncate(fitting(col, &columns, rows).max(1));
    paint_columns(c, col, top, &columns, rows, t);
    true
}

/// The next days as large as fit between `top` and `bottom`, centred.
/// Returns whether there were days to draw.
pub fn paint_days_fitted(
    c: &mut Canvas<'_>,
    col: Col,
    (top, bottom): (i32, i32),
    (w, lang): (&Weather, Language),
    t: &Theme,
) -> bool {
    let mut columns = day_columns(w, lang);
    if columns.is_empty() {
        return false;
    }
    let (rows, n) = choose(&DAYS, col, bottom - top, &columns, columns.len());
    columns.truncate(n);
    let at = top + (bottom - top - rows.height).max(0) / 2;
    paint_columns(c, col, at, &columns, rows, t);
    true
}

/// The feed between `top` and `bottom`. Rows grow with their text (up to
/// two lines); whatever does not fit is counted at the end.
pub fn paint_feed(
    app: &App,
    c: &mut Canvas<'_>,
    env: &Env,
    t: &Theme,
    col: Col,
    (top, bottom): (i32, i32),
) {
    let lang = app.lang();
    let items = app.feed.items();
    if items.is_empty() {
        center(
            c,
            col,
            Font::Medium,
            lang.text(Text::AllQuiet),
            i32::midpoint(top, bottom),
            t.fg,
        );
        return;
    }
    let rows: Vec<(&Item, Vec<String>)> = items
        .iter()
        .map(|item| (item, item_lines(item, col)))
        .collect();
    let mut y = top;
    for (i, (item, lines)) in rows.iter().enumerate() {
        let h = row_height(lines.len());
        let left = rows.len() - i - 1;
        let room = if left > 0 { bottom - MORE_H } else { bottom };
        if y + h > room {
            let more = lang.more(rows.len() - i);
            gfx::text(
                c,
                Font::Medium,
                &more,
                Point::new(col.text_x(), y + MORE_H / 2),
                Align::Left,
                t.fg,
            );
            return;
        }
        paint_item(c, col, item, lines, (env, lang), t, y);
        y += h;
    }
}

/// All feed text looks the same; urgency shows in the dot.
const ITEM_FONT: Font = Font::Medium;

/// Without colour, red and yellow items get a filled dot, the others an
/// outline.
const fn urgent(color: ItemColor) -> bool {
    match color {
        ItemColor::Red | ItemColor::Yellow => true,
        ItemColor::Blue | ItemColor::Green | ItemColor::Grey => false,
    }
}

/// The item's text in at most two lines.
fn item_lines(item: &Item, col: Col) -> Vec<String> {
    gfx::wrap(ITEM_FONT, &item.text, col.text_w(), 2)
}

/// Text lines, the age line below, and some air.
const fn row_height(lines: usize) -> i32 {
    LINE_H * (lines as i32 + 1) + 6
}

/// One feed row from `top`.
fn paint_item(
    c: &mut Canvas<'_>,
    col: Col,
    item: &Item,
    lines: &[String],
    (env, lang): (&Env, Language),
    t: &Theme,
    top: i32,
) {
    let fg = t.fg;
    let first = top + 3 + LINE_H / 2 + 1;
    let icon_at = Point::new(col.x + MARGIN + 10, first);
    match item.icon {
        Some(sym) => icons::symbol(c, sym, icon_at, 20, 2.2, fg),
        None if urgent(item.color) => gfx::circle(c, icon_at, 11, fg),
        None => gfx::ring(c, icon_at, 11, 2, fg),
    }
    let mut y = first;
    for line in lines {
        gfx::text(
            c,
            ITEM_FONT,
            line,
            Point::new(col.text_x(), y),
            Align::Left,
            fg,
        );
        y += LINE_H;
    }
    let below = if item.detail.is_empty() {
        lang.age(item.age_ms(env.now_ms))
    } else {
        item.detail.clone()
    };
    let below = gfx::shorten(Font::Small, &below, col.text_w());
    gfx::text(
        c,
        Font::Small,
        &below,
        Point::new(col.text_x(), y),
        Align::Left,
        fg,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A day of hourly forecast from 17:00.
    fn hours() -> Vec<Hour> {
        (0..12)
            .map(|i| Hour {
                hour: (17 + i) % 24,
                date: None,
                stamp: None,
                temp_c: 6.0,
                rain_pct: 35,
                condition: Condition::Rain,
                is_day: false,
            })
            .collect()
    }

    #[test]
    fn forecast_rows_grow_with_the_card() {
        let columns = hour_columns(&hours());
        assert_eq!(columns.len(), 6, "every second hour, at most six");
        let wide = Col { x: 0, w: 400 };
        let (rows, n) = choose(&HOURS, wide, 200, &columns, 4);
        assert_eq!(*rows, HOURS[0], "a large card gets the largest rows");
        assert!(n >= 4, "{n}");
        let narrow = Col { x: 0, w: 260 };
        let (rows, n) = choose(&HOURS, narrow, 200, &columns, 4);
        assert!(rows.height < HOURS[0].height, "smaller, to keep four hours");
        assert!(n >= 4, "{n}");
        let (rows, _) = choose(&HOURS, wide, 80, &columns, 4);
        assert!(
            rows.height <= 80 && rows.note.is_none(),
            "a low card drops the rain"
        );
    }
}
