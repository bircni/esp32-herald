use std::hash::{DefaultHasher, Hash, Hasher};

use embedded_graphics::pixelcolor::{Rgb565, RgbColor};

use crate::{
    app::App,
    gfx::{self, Canvas},
    model::Env,
};

/// A partial refresh leaves a faint trace of what was there before. After
/// this many, the next refresh is a full one (black, white, picture).
pub const FULL_EVERY: u32 = 30;

/// While nothing that [`inputs_key`] compares changes, the picture is
/// still drawn this often, for what it leaves out (countdown seconds, an
/// item's age turning to the next minute).
pub const RECHECK_MS: u64 = 10_000;

/// One picture, one bit per pixel (set = black), upright.
#[derive(Clone, PartialEq, Eq)]
pub struct Frame {
    width: i32,
    height: i32,
    bits: Vec<u8>,
}

impl Frame {
    #[must_use]
    pub fn blank(width: i32, height: i32) -> Self {
        Self {
            width,
            height,
            bits: vec![0; Self::row_bytes_for(width) * height as usize],
        }
    }

    const fn row_bytes_for(width: i32) -> usize {
        (width as usize).div_ceil(8)
    }

    const fn row_bytes(&self) -> usize {
        Self::row_bytes_for(self.width)
    }

    #[must_use]
    pub const fn width(&self) -> i32 {
        self.width
    }

    #[must_use]
    pub const fn height(&self) -> i32 {
        self.height
    }

    /// Whether the pixel at `x`, `y` is black.
    #[must_use]
    pub fn black(&self, x: i32, y: i32) -> bool {
        if !(0..self.width).contains(&x) || !(0..self.height).contains(&y) {
            return false;
        }
        let i = y as usize * self.row_bytes() + x as usize / 8;
        self.bits[i] & (0x80 >> (x % 8)) != 0
    }

    pub fn set_black(&mut self, x: usize, y: usize) {
        let i = y * self.row_bytes() + x / 8;
        self.bits[i] |= 0x80 >> (x % 8);
    }

    /// The picture as a 1-bit BMP file, for the web app.
    #[must_use]
    pub fn to_bmp(&self) -> Vec<u8> {
        // Rows are padded to 4 bytes and stored bottom-up.
        let src = self.row_bytes();
        let row = src.next_multiple_of(4);
        let h = self.height as usize;
        let offset: u32 = 14 + 40 + 8;
        let size = offset + (row * h) as u32;
        let mut out = Vec::with_capacity(size as usize);
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&offset.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&self.width.to_le_bytes());
        out.extend_from_slice(&self.height.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&1u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&[0; 4]); // no compression
        out.extend_from_slice(&((row * h) as u32).to_le_bytes());
        out.extend_from_slice(&2835u32.to_le_bytes()); // 72 dpi
        out.extend_from_slice(&2835u32.to_le_bytes());
        out.extend_from_slice(&2u32.to_le_bytes()); // colours
        out.extend_from_slice(&2u32.to_le_bytes());
        // Colour 0 white, 1 black: the frame's bits as they are.
        out.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0, 0, 0, 0, 0]);
        for y in (0..h).rev() {
            out.extend_from_slice(&self.bits[y * src..(y + 1) * src]);
            out.resize(out.len() + row - src, 0);
        }
        out
    }
}

impl App {
    /// Remembers what the display shows, for the web app's mirror.
    pub fn set_shown_frame(&mut self, frame: Frame) {
        let rev = self.shown_frame.as_ref().map_or(1, |(rev, _)| rev + 1);
        self.shown_frame = Some((rev, frame));
    }
}

/// What the picture depends on, cheap to compare: the app's commands and
/// actions, the minute, the network, and what [`App::tick`] changes on its
/// own.
fn inputs_key(app: &App, env: &Env) -> u64 {
    let mut h = DefaultHasher::new();
    app.changes().hash(&mut h);
    env.local
        .map(|l| (l.year, l.month, l.day, l.hour, l.minute))
        .hash(&mut h);
    env.net.hash(&mut h);
    env.mqtt.hash(&mut h);
    app.view().hash(&mut h);
    app.feed().len().hash(&mut h);
    app.weather().is_some().hash(&mut h);
    (app.is_night(), app.is_asleep(), app.backlight()).hash(&mut h);
    h.finish()
}

/// 4x4 ordered dither: whether this pixel of a colour comes out black.
fn dark(px: Rgb565, col: usize, row: usize) -> bool {
    const BAYER: [[u16; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    let red = u16::from(px.r()) * 255 / 31;
    let green = u16::from(px.g()) * 255 / 63;
    let blue = u16::from(px.b()) * 255 / 31;
    let luma = (red * 3 + green * 6 + blue) / 10;
    luma * 16 < BAYER[row % 4][col % 4] * 16 * 16 + 128
}

/// How to show a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refresh {
    /// Flashes black and white first; clears all traces.
    Full,
    /// Only changes what differs, without flashing.
    Partial,
}

/// Renders the app as 1-bit frames and decides how each reaches the
/// display.
pub struct FramePresenter {
    band_rows: usize,
    /// Colour drawing buffer, `band_rows` rows of the layout's width.
    buf: Vec<Rgb565>,
    shown: Option<Frame>,
    partials: u32,
    force_full: bool,
    /// How the display is turned now; a change needs a full refresh, as
    /// the upright frame stays the same.
    upside_down: bool,
    /// [`inputs_key`] when the picture was last drawn, and when to draw it
    /// again anyway.
    drawn_for: Option<u64>,
    recheck_at_ms: u64,
}

impl FramePresenter {
    /// `band_rows` rows are drawn at a time; the layout's height draws all
    /// in one pass (for the e-paper's 272x792, 430 KB: boards with PSRAM).
    #[must_use]
    pub const fn new(band_rows: usize) -> Self {
        Self {
            band_rows,
            buf: Vec::new(),
            shown: None,
            partials: 0,
            force_full: false,
            upside_down: false,
            drawn_for: None,
            recheck_at_ms: 0,
        }
    }

    /// The next refresh is a full one, e.g. after the display failed.
    pub const fn force_full(&mut self) {
        self.force_full = true;
    }

    /// The picture for the app's current state.
    pub fn render(&mut self, app: &App, env: &Env) -> Frame {
        let layout = app.layout();
        let theme = layout.theme(app);
        let size = layout.area().size;
        let (width, height) = (size.width as usize, size.height as usize);
        let rows = self.band_rows.clamp(1, height);
        self.buf.resize(width * rows, Rgb565::WHITE);
        let mut frame = Frame::blank(width as i32, height as i32);
        let mut top = 0;
        while top < height {
            let band = (height - top).min(rows);
            let area = gfx::rect(0, top as i32, width as u32, band as u32);
            let mut canvas = Canvas::new(&mut self.buf, area);
            layout.paint(app, &mut canvas, env, &theme);
            for (i, px) in self.buf[..width * band].iter().enumerate() {
                let (col, row) = (i % width, top + i / width);
                if dark(*px, col, row) {
                    frame.set_black(col, row);
                }
            }
            top += band;
        }
        frame
    }

    /// The frame to show now and how, or `None` when the display already
    /// shows it. Assumes the refresh then happens; if it fails, call
    /// [`FramePresenter::force_full`].
    ///
    /// Drawing the whole picture takes the CPU far longer than comparing,
    /// so it is only drawn when its inputs changed, or every
    /// [`RECHECK_MS`].
    pub fn next(&mut self, app: &mut App, env: &Env) -> Option<(Frame, Refresh)> {
        if app.take_refresh() {
            self.force_full = true;
        }
        let upside_down = app.settings().upside_down;
        if upside_down != self.upside_down {
            self.upside_down = upside_down;
            self.force_full = true;
        }
        let key = inputs_key(app, env);
        if !self.force_full && self.drawn_for == Some(key) && env.now_ms < self.recheck_at_ms {
            return None;
        }
        self.drawn_for = Some(key);
        self.recheck_at_ms = env.now_ms + RECHECK_MS;
        let frame = self.render(app, env);
        let refresh = self.refresh_for(&frame)?;
        Some((frame, refresh))
    }

    fn refresh_for(&mut self, frame: &Frame) -> Option<Refresh> {
        if !self.force_full && self.shown.as_ref() == Some(frame) {
            return None;
        }
        // A new page is a partial refresh too: a full one flashes black
        // and white for seconds, which rotating pages would do every few
        // seconds. Ghosting is cleared by the full refresh every
        // `FULL_EVERY`.
        let resized = self
            .shown
            .as_ref()
            .is_none_or(|old| (old.width, old.height) != (frame.width, frame.height));
        let full = self.force_full || resized || self.partials + 1 >= FULL_EVERY;
        self.force_full = false;
        self.shown = Some(frame.clone());
        if full {
            self.partials = 0;
            Some(Refresh::Full)
        } else {
            self.partials += 1;
            Some(Refresh::Partial)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Action, Profile, Settings,
        model::{LocalTime, ThemeKind},
        theme::Theme,
    };

    fn env() -> Env {
        Env {
            now_ms: 600_000,
            local: Some(LocalTime {
                year: 2026,
                month: 11,
                day: 23,
                weekday: 0,
                hour: 14,
                minute: 32,
                second: 0,
            }),
            ..Env::default()
        }
    }

    fn app() -> App {
        let settings = Settings {
            theme: ThemeKind::Light,
            ..Settings::default()
        };
        App::new(Profile::CROWPANEL_579, settings, None)
    }

    #[test]
    fn renders_in_bands_and_at_once_alike() {
        let a = app();
        let whole = FramePresenter::new(1000).render(&a, &env());
        let banded = FramePresenter::new(50).render(&a, &env());
        assert!(whole == banded, "band rendering changes the picture");
        assert_eq!((whole.width(), whole.height()), (272, 792));
        let clock = (0..272).flat_map(|x| (30..100).map(move |y| (x, y)));
        assert!(
            clock.filter(|(x, y)| whole.black(*x, *y)).count() > 1000,
            "the clock is drawn"
        );
        assert!(!whole.black(2, 2), "the corner stays white");
    }

    #[test]
    fn dark_theme_is_white_on_black() {
        let mut a = app();
        a.settings.theme = ThemeKind::Dark;
        let f = FramePresenter::new(1000).render(&a, &env());
        assert!(f.black(2, 2), "the background is black");
    }

    #[test]
    fn dither_keeps_black_and_white_pure() {
        for (x, y) in [(0, 0), (1, 2), (3, 3)] {
            assert!(dark(Rgb565::BLACK, x, y));
            assert!(!dark(Rgb565::WHITE, x, y));
        }
        let grey = Theme::mono(false).rule;
        let dots = (0..16).filter(|i| dark(grey, i % 4, i / 4)).count();
        assert!((5..=11).contains(&dots), "tracks are a mid grey: {dots}");
    }

    #[test]
    fn bmp_has_the_right_size_and_pixels() {
        let mut f = Frame::blank(272, 792);
        f.set_black(0, 0);
        let bmp = f.to_bmp();
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(bmp.len(), 62 + 36 * 792);
        // The top row is stored last.
        assert_eq!(bmp[62 + 36 * 791], 0x80);
        assert_eq!(bmp[62], 0);
    }

    #[test]
    fn unchanged_inputs_skip_drawing_until_the_recheck() {
        let mut a = app();
        let mut p = FramePresenter::new(1000);
        let mut e = env();
        assert!(p.next(&mut a, &e).is_some());
        // Changed behind the presenter's back: no command, no action.
        a.settings.theme = ThemeKind::Dark;
        e.now_ms += RECHECK_MS - 1;
        assert!(
            p.next(&mut a, &e).is_none(),
            "not drawn: nothing it compares changed"
        );
        e.now_ms += 1;
        assert!(p.next(&mut a, &e).is_some(), "drawn at the recheck");
    }

    #[test]
    fn commands_actions_and_the_minute_redraw_at_once() {
        let mut a = app();
        let mut p = FramePresenter::new(1000);
        let mut e = env();
        assert!(p.next(&mut a, &e).is_some());
        assert!(p.next(&mut a, &e).is_none());

        let item = serde_json::from_str(r#"{"text":"Kitchen window open"}"#).unwrap();
        let put = crate::command::Command::PutItem {
            id: "window".into(),
            item,
        };
        crate::command::execute(&mut a, &e, put).unwrap();
        assert!(p.next(&mut a, &e).is_some(), "a new item");

        crate::command::execute(&mut a, &e, crate::command::Command::State).unwrap();
        assert!(p.next(&mut a, &e).is_none(), "reading changes nothing");

        // Drawn, though going home from home shows the same.
        let drawn_for = p.drawn_for;
        a.act(Action::Home, &e);
        p.next(&mut a, &e);
        assert_ne!(p.drawn_for, drawn_for, "a button");

        if let Some(l) = e.local.as_mut() {
            l.minute += 1;
        }
        assert!(p.next(&mut a, &e).is_some(), "the clock");

        let drawn_for = p.drawn_for;
        e.net = crate::model::NetState::Connecting {
            ssid: "home".into(),
        };
        p.next(&mut a, &e);
        assert_ne!(p.drawn_for, drawn_for, "the network");
    }

    #[test]
    fn refreshes_go_full_now_and_then() {
        let mut a = app();
        let mut p = FramePresenter::new(1000);
        let mut e = env();
        assert_eq!(p.next(&mut a, &e).map(|f| f.1), Some(Refresh::Full));
        assert!(p.next(&mut a, &e).is_none(), "nothing changed");
        let mut kinds = Vec::new();
        for minute in 0..40 {
            if let Some(l) = e.local.as_mut() {
                l.minute = minute;
            }
            kinds.push(p.next(&mut a, &e).map(|f| f.1));
        }
        let full = kinds.iter().filter(|k| **k == Some(Refresh::Full)).count();
        assert_eq!(full, 1, "one full refresh in 40 partial ones: {kinds:?}");

        a.act(Action::Refresh, &e);
        assert_eq!(p.next(&mut a, &e).map(|f| f.1), Some(Refresh::Full));
        a.act(Action::Next, &e);
        assert_eq!(
            p.next(&mut a, &e).map(|f| f.1),
            Some(Refresh::Partial),
            "another page, without the flash of a full refresh"
        );
        a.settings.upside_down = true;
        assert_eq!(
            p.next(&mut a, &e).map(|f| f.1),
            Some(Refresh::Full),
            "turning the display needs a full refresh"
        );
    }

    /// Pixelated scaling drops whole pixel columns when it shrinks a
    /// picture, and the 1 px card borders with them. The web app may only
    /// enlarge that way: the class `crisp` is set where the picture is
    /// enlarged, and the 32 px icon canvas is always shown at 96 px.
    #[test]
    fn the_web_app_shrinks_the_picture_smoothly() {
        let html = include_str!("../../web/index.html");
        let rest = html
            .replace(".screen.framed img.crisp{image-rendering:pixelated}", "")
            .replace("width:96px;height:96px;image-rendering:pixelated", "");
        assert!(
            !rest.contains("pixelated"),
            "pixelated scaling where the picture may shrink"
        );
        assert!(html.contains(r#"classList.toggle("crisp","#));
    }
}
