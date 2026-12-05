//! What every black-and-white e-paper board shares: the main loop's board
//! ([`Paper`]), buttons, the SPI connection to the controller and keeping
//! pins powered in light sleep.
//!
//! A board crate writes its controller's driver as a [`Panel`], builds it
//! and its [`Buttons`] from its pins, and runs `Paper::new(panel, buttons)`
//! with [`herald_esp::run`].

mod bus;
mod buttons;

use std::time::{Duration, Instant};

use anyhow::Result;
use esp_idf_svc::sys;
use herald_esp::Shared;
use ui::{
    App, Env, Profile,
    present::{Frame, FramePresenter, Refresh},
};

pub use crate::{
    bus::{Bus, Busy},
    buttons::Buttons,
};

/// How often the picture is drawn to see whether it changed.
const RENDER_INTERVAL: Duration = Duration::from_secs(1);

/// An e-paper panel and its controller.
pub trait Panel {
    /// The board this panel belongs to.
    const PROFILE: Profile;

    /// Shows `frame` (upright as the app draws it; turned when
    /// `upside_down`). Blocks until the panel is done.
    ///
    /// # Errors
    /// When the panel cannot be reached or stays busy; the next frame is
    /// then shown with a full refresh.
    fn show(&mut self, frame: &Frame, upside_down: bool, refresh: Refresh) -> Result<()>;
}

/// An e-paper board for [`herald_esp::run`]: about once a second, and
/// right after a button, the picture is drawn; when it differs from what
/// the panel shows, the panel refreshes.
pub struct Paper<'d, P> {
    panel: P,
    buttons: Buttons<'d>,
    present: FramePresenter,
    next_render: Instant,
    battery: Option<Box<dyn FnMut() -> Option<u16> + 'd>>,
}

impl<'d, P: Panel> Paper<'d, P> {
    pub fn new(panel: P, buttons: Buttons<'d>) -> Self {
        let longest = P::PROFILE.width.max(P::PROFILE.height);
        Self {
            panel,
            buttons,
            // The whole picture in one pass, in either orientation; the
            // buffer goes to PSRAM.
            present: FramePresenter::new(longest as usize),
            next_render: Instant::now(),
            battery: None,
        }
    }

    /// Reads the battery with `read`, which returns millivolts.
    #[must_use]
    pub fn with_battery(mut self, read: impl FnMut() -> Option<u16> + 'd) -> Self {
        self.battery = Some(Box::new(read));
        self
    }
}

impl<P: Panel> herald_esp::Board for Paper<'_, P> {
    /// Button polling interval.
    const TICK: Duration = Duration::from_millis(20);
    const PROFILE: Profile = P::PROFILE;
    const LIGHT_SLEEP: bool = true;

    fn input(&mut self, app: &mut App, env: &Env) {
        for action in self.buttons.poll() {
            log::info!("button: {action:?}");
            app.act(action, env);
            // Drawn right away after a button.
            self.next_render = Instant::now();
        }
        app.tick(env);
    }

    fn battery_mv(&mut self) -> Option<u16> {
        self.battery.as_mut().and_then(|read| read())
    }

    fn present(&mut self, shared: &Shared, env: &Env) {
        if Instant::now() < self.next_render {
            return;
        }
        self.next_render = Instant::now() + RENDER_INTERVAL;
        let (next, upside_down) = {
            let mut app = shared.app();
            let next = self.present.next(&mut app, env);
            (next, app.settings().upside_down)
        };
        let Some((frame, refresh)) = next else {
            return;
        };
        match self.panel.show(&frame, upside_down, refresh) {
            Ok(()) => shared.app().set_shown_frame(frame),
            Err(e) => {
                log::warn!("e-paper: {e:#}");
                self.present.force_full();
            }
        }
    }
}

/// Keeps the board's `pins` working in light sleep.
///
/// In light sleep, ESP-IDF switches every pin to its sleep configuration,
/// which isolates it: a panel would lose power and its control lines would
/// float. These pins keep their normal configuration instead.
///
/// # Errors
/// When a pin number is not a valid GPIO.
#[expect(
    unsafe_code,
    reason = "sleep configuration is set through the ESP-IDF C API"
)]
pub fn keep_pins_in_sleep(pins: &[i32]) -> Result<()> {
    for &pin in pins {
        // SAFETY: plain register writes; ESP-IDF checks the GPIO number.
        sys::esp!(unsafe { sys::gpio_sleep_sel_dis(pin) })?;
    }
    Ok(())
}
