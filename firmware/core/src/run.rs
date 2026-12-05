//! Start-up and the main loop, the same for every board.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::Result;
use esp_idf_svc::{
    eventloop::EspSystemEventLoop,
    hal::{delay::FreeRtos, modem::WifiModemPeripheral, peripherals::Peripherals, reset},
    nvs::EspDefaultNvsPartition,
    sys,
};
use ui::{App, Beep, Env, Led, Profile};

use crate::{
    logger, net,
    shared::{self, Shared},
    storage::Storage,
};

const STATS_INTERVAL_MS: u64 = 60_000;
/// Often enough for the filter to average out the noise of single
/// readings; each takes a few milliseconds.
const BATTERY_INTERVAL_MS: u64 = 10_000;

/// One board: its display, input and outputs. The loop calls `input`,
/// carries out what the app asked for, then `present` and `outputs`.
pub trait Board {
    /// Time between loop steps (a step that takes longer starts the next
    /// one right away).
    const TICK: Duration;
    /// What the board can do: screen size, inputs, outputs.
    const PROFILE: Profile;
    /// Whether to start `WiFi` (off for emulators without a radio).
    const NETWORK: bool = true;
    /// Whether the chip may light-sleep between ticks, `WiFi` staying
    /// connected. Only for boards whose pins hold their state while asleep
    /// (see `gpio_sleep_sel_dis`) and that need no clock running for their
    /// outputs, such as a PWM backlight.
    const LIGHT_SLEEP: bool = false;

    /// Reads the input and advances the app: calls [`App::tick`] once.
    fn input(&mut self, app: &mut App, env: &Env);

    /// Shows the app on the display. Locks the app itself, for as short as
    /// it can: an e-paper refresh may take seconds.
    fn present(&mut self, shared: &Shared, env: &Env);

    /// Backlight, LED and speaker. Boards without them ignore this.
    fn outputs(&mut self, out: &Outputs, now_ms: u64) {
        let _ = (out, now_ms);
    }

    /// The battery's voltage in millivolts, on boards that can measure
    /// it. Called every 10 s; the loop smooths the readings.
    fn battery_mv(&mut self) -> Option<u16> {
        None
    }
}

/// What the app wants from the board's outputs after a step.
pub struct Outputs {
    /// Backlight in percent; 0 is off.
    pub backlight: u8,
    pub led: Led,
    /// Beeps requested since the last step.
    pub beeps: Vec<Beep>,
}

/// What [`start`] sets up before the board takes its pins.
pub struct Start {
    sysloop: EspSystemEventLoop,
    nvs: EspDefaultNvsPartition,
    storage: Storage,
}

/// Starts the log and takes the peripherals. Call first thing in `main`,
/// then build the board from the peripherals' pins. `board` names it in the
/// log.
///
/// # Errors
/// When ESP-IDF's event loop or NVS cannot be set up.
pub fn start(board: &str) -> Result<(Peripherals, Start)> {
    sys::link_patches();
    logger::init();
    log::info!("herald {} on {board} starting", ui::VERSION);
    let peripherals = Peripherals::take()?;
    let sysloop = EspSystemEventLoop::take()?;
    let nvs = EspDefaultNvsPartition::take()?;
    let storage = Storage::new(nvs.clone())?;
    Ok((
        peripherals,
        Start {
            sysloop,
            nvs,
            storage,
        },
    ))
}

/// Loads the settings, starts the network and runs the main loop. Only
/// returns when the network cannot be started.
///
/// # Errors
/// When the network thread cannot be created.
pub fn run<B, M>(mut board: B, modem: M, start: Start) -> Result<()>
where
    B: Board,
    M: WifiModemPeripheral + Send + 'static,
{
    if let Err(e) = save_power(B::LIGHT_SLEEP) {
        log::warn!("power management: {e}");
    }
    let Start {
        sysloop,
        nvs,
        storage,
    } = start;
    let settings = storage
        .settings()
        .unwrap_or_else(|| ui::Settings::for_profile(&B::PROFILE));
    let mut timezone = settings.timezone.clone();
    shared::set_timezone(&timezone);
    // Ignored by the app on boards without touch.
    let calibration = storage.calibration();
    let mut app = App::new(B::PROFILE, settings, calibration);
    if let Some(saved) = storage.screens() {
        for problem in app.restore_screens(&saved) {
            log::warn!("{problem}");
        }
    }
    if let Some(icons) = storage.icons() {
        for problem in app.restore_icons(&icons) {
            log::warn!("{problem}");
        }
    }
    let shared = Arc::new(Shared::new(app, storage, net::running_slot()));
    if B::NETWORK {
        net::spawn(Arc::clone(&shared), modem, sysloop, nvs)?;
    } else {
        log::warn!("networking is disabled");
        drop((modem, sysloop, nvs));
    }

    let mut stats = Stats::default();
    let mut next_stats_ms = STATS_INTERVAL_MS;
    let mut next_battery_ms = 0;
    let mut battery = ui::model::BatteryFilter::default();
    loop {
        let started = Instant::now();
        let now_ms = shared.env().now_ms;
        if now_ms >= next_battery_ms {
            next_battery_ms = now_ms + BATTERY_INTERVAL_MS;
            shared.set_battery(board.battery_mv().map(|mv| battery.push(mv)));
        }
        let env = shared.env();
        let mut out = {
            let mut app = shared.app();
            board.input(&mut app, &env);
            shared.apply_effects(&mut app);
            if app.settings().timezone != timezone {
                timezone.clone_from(&app.settings().timezone);
                shared::set_timezone(&timezone);
            }
            Outputs {
                backlight: app.backlight(),
                led: app.led(),
                beeps: Vec::new(),
            }
        };
        board.present(&shared, &env);
        out.beeps = shared.take_beeps();
        board.outputs(&out, env.now_ms);

        if shared.restart_due() {
            log::info!("restarting");
            reset::restart();
        }
        let busy = started.elapsed();
        stats.count(busy);
        if env.now_ms >= next_stats_ms {
            next_stats_ms = env.now_ms + STATS_INTERVAL_MS;
            stats.log();
        }
        // Always yield for at least a tick so lower-priority tasks run.
        let rest = B::TICK.saturating_sub(busy);
        FreeRtos::delay_ms(rest.as_millis().max(1) as u32);
    }
}

/// Fastest and slowest CPU clock. 80 MHz keeps the APB clock, which drives
/// SPI, PWM and the UART, at its usual speed.
const CPU_MAX_MHZ: i32 = 240;
const CPU_MIN_MHZ: i32 = 80;

/// Runs the CPU slower while idle and, with `light_sleep`, lets it sleep
/// between ticks. Drivers hold the full speed while they need it.
#[expect(
    unsafe_code,
    reason = "power management is set through the ESP-IDF C API"
)]
fn save_power(light_sleep: bool) -> Result<()> {
    let config = sys::esp_pm_config_t {
        max_freq_mhz: CPU_MAX_MHZ,
        min_freq_mhz: CPU_MIN_MHZ,
        light_sleep_enable: light_sleep,
    };
    // SAFETY: `config` outlives the call, which copies it.
    sys::esp!(unsafe { sys::esp_pm_configure(std::ptr::from_ref(&config).cast()) })?;
    log::info!(
        "power: {CPU_MIN_MHZ}-{CPU_MAX_MHZ} MHz, light sleep {}",
        if light_sleep { "on" } else { "off" }
    );
    Ok(())
}

/// Loop timing since the last log line.
#[derive(Default)]
struct Stats {
    steps: u64,
    busy_ms: u64,
    worst_ms: u64,
}

impl Stats {
    fn count(&mut self, busy: Duration) {
        let ms = busy.as_millis() as u64;
        self.steps += 1;
        self.busy_ms += ms;
        self.worst_ms = self.worst_ms.max(ms);
    }

    fn log(&mut self) {
        let (free, min) = shared::heap_stats();
        log::info!(
            "heap: {free} bytes free, {min} at the lowest point; ui: {} steps, \
             {} ms average, {} ms worst; {}",
            self.steps,
            self.busy_ms / self.steps.max(1),
            self.worst_ms,
            net::HTTP_STATS.take(),
        );
        *self = Self::default();
    }
}
