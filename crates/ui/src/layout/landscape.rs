//! The landscape layout, for 480x320 colour TFTs.
//!
//! Home, forecast, calendar and custom screens are views to swipe between;
//! there are also the menu, touch calibration and the `WiFi` setup screen.
//! The views live in [`crate::views`]; this decides which one fills the
//! screen and which of its regions changed.

use crate::{
    app::{App, Showing},
    gfx::{self, Canvas},
    model::{Env, ViewId},
    theme::Theme,
    views::{self, Region},
};

/// Position of the current view among the dots, and how many dots there
/// are. The info page has none; while it shows, the position is past the
/// last dot, so none is lit.
fn nav_position(app: &App) -> (usize, usize) {
    let order: Vec<_> = app
        .nav_order()
        .into_iter()
        .filter(|v| *v != ViewId::Info)
        .collect();
    let i = order
        .iter()
        .position(|v| *v == app.view)
        .unwrap_or(order.len());
    (i, order.len())
}

/// What can change on screen now, each with a key of its content.
pub(crate) fn regions(app: &App, showing: Showing, env: &Env) -> Vec<Region> {
    match showing {
        Showing::Calibrate => views::setup::calibrate_regions(app),
        Showing::WifiSetup => views::setup::wifi_regions(env),
        Showing::Menu => views::menu::regions(app, env),
        Showing::View(view) => {
            // An edited built-in page is drawn like a custom screen.
            let mut regions = match (view, app.entry(view)) {
                (_, Some(entry)) => views::custom::regions(app, Some(entry), env),
                (ViewId::Home, None) => views::home::regions(app, env),
                (ViewId::Forecast, None) => views::forecast::regions(app, env),
                (ViewId::Calendar, None) => views::calendar::regions(app, env),
                (ViewId::Screen(_) | ViewId::Info, None) => views::custom::regions(app, None, env),
            };
            let (i, n) = nav_position(app);
            regions.push(views::nav_region(i, n));
            regions
        }
    }
}

/// Draws the whole screen; the canvas clips it to what is being repainted.
pub(crate) fn paint(app: &App, showing: Showing, c: &mut Canvas<'_>, env: &Env, theme: &Theme) {
    gfx::fill(c, views::area(), theme.bg);
    match showing {
        Showing::Calibrate => views::setup::paint_calibrate(app, c, theme),
        Showing::WifiSetup => views::setup::paint_wifi(c, env, theme, app.lang()),
        Showing::Menu => views::menu::paint(app, c, env, theme),
        Showing::View(view) => {
            match (view, app.entry(view)) {
                (_, Some(entry)) => views::custom::paint(app, Some(entry), c, env, theme),
                (ViewId::Home, None) => views::home::paint(app, c, env, theme),
                (ViewId::Forecast, None) => views::forecast::paint(app, c, env, theme),
                (ViewId::Calendar, None) => views::calendar::paint(app, c, env, theme),
                (ViewId::Screen(_) | ViewId::Info, None) => {}
            }
            let (i, n) = nav_position(app);
            views::paint_nav(c, i, n, theme);
        }
    }
}
