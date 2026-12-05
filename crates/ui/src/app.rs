//! The application: owns all state, reacts to touch and API calls, and
//! repaints only the screen regions whose content changed.

use serde_json::Value;

use crate::{
    action::Action,
    defaults,
    feed::{Feed, Item},
    info,
    layout::Layout,
    model::{
        ALL_SCREENS, Beep, Calibration, Effect, Env, ItemColor, Led, NetState, RawTouch, Settings,
        ViewId,
    },
    own_icons::{Bitmap, OwnIcons},
    profile::Profile,
    screen::{Entry, Screens},
    theme::Theme,
    touch::{Fed, Touch},
    values::{Reading, Values},
    views,
    weather::{self, Weather},
};

/// Most bytes the saved screens may take on the device (compact JSON).
/// The NVS partition is 20 KB on every board; settings and `WiFi` take
/// about 2 KB.
pub const SAVED_SCREENS_MAX: usize = 10 * 1024;

/// After a touch, rotation waits this long before it moves on.
pub const ROTATE_TOUCH_PAUSE_MS: u64 = 60_000;

/// What currently fills the display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Showing {
    Calibrate,
    WifiSetup,
    Menu,
    View(ViewId),
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent UI flags, not a state machine"
)]
pub struct App {
    profile: Profile,
    pub(crate) settings: Settings,
    /// Touch input; `None` on boards without a touch panel.
    pub(crate) touch: Option<Touch>,
    pub(crate) view: ViewId,
    pub(crate) menu_open: bool,
    pub(crate) menu_confirm_wifi: bool,
    pub(crate) setup_dismissed: bool,
    pub(crate) feed: Feed,
    pub(crate) weather: Option<Weather>,
    /// When the weather was last set, to drop it once stale.
    weather_ms: u64,
    pub(crate) screens: Screens,
    /// Readings that fill the screens' placeholders.
    values: Values,
    /// Icons uploaded to the device.
    pub(crate) icons: OwnIcons,
    /// Built-in pages edited in the web app, by name (see
    /// [`crate::defaults::EDITABLE`]); the others are drawn as made.
    overrides: std::collections::BTreeMap<String, Entry>,
    /// The info page, and the language it was made in.
    info: Option<Entry>,
    info_lang: crate::i18n::Language,
    /// When the system values (`sys.*`) were last updated.
    system_at_ms: Option<u64>,
    /// Night mode applies right now (updated every tick).
    night_now: bool,
    /// Night mode applies and nothing has lit the screen (every tick).
    night_dim: bool,
    /// At night, a touch or an alert lights the screen until then.
    night_wake_until_ms: u64,
    last_activity_ms: u64,
    /// When the view last changed, for rotation.
    last_switch_ms: u64,
    pub(crate) asleep: bool,
    /// A full redraw was asked for (on e-paper: a full refresh).
    refresh_requested: bool,
    effects: Vec<Effect>,
    /// On e-paper boards: the picture the panel shows and a counter that
    /// changes with it, for the web app.
    pub(crate) shown_frame: Option<(u64, crate::present::Frame)>,
    /// Counts commands and actions that may have changed what is shown, so
    /// the e-paper presenter can skip drawing when nothing did.
    changes: u64,
}

impl App {
    /// The app for a board described by `profile`. On touch boards,
    /// `calibration` is `None` on first boot, which starts with the
    /// calibration screen; so does one made for another layout. Boards
    /// without touch ignore it.
    #[must_use]
    pub fn new(profile: Profile, settings: Settings, calibration: Option<Calibration>) -> Self {
        let info_lang = settings.language;
        Self {
            profile,
            settings,
            touch: profile.touch.then(|| Touch::new(calibration)),
            view: ViewId::Home,
            menu_open: false,
            menu_confirm_wifi: false,
            setup_dismissed: false,
            feed: Feed::default(),
            weather: None,
            weather_ms: 0,
            screens: Screens::default(),
            values: Values::default(),
            overrides: std::collections::BTreeMap::new(),
            icons: OwnIcons::default(),
            info: Entry::new("info", info::template(info_lang), &Values::default()).ok(),
            info_lang,
            system_at_ms: None,
            night_now: false,
            night_dim: false,
            night_wake_until_ms: 0,
            last_activity_ms: 0,
            last_switch_ms: 0,
            asleep: false,
            refresh_requested: false,
            effects: Vec::new(),
            shown_frame: None,
            changes: 0,
        }
    }

    /// Changes whenever a command or an action may have changed what is
    /// shown. [`App::tick`] changes the app on its own too (rotation,
    /// expiring items, night mode); a presenter that relies on this must
    /// compare those as well.
    #[must_use]
    pub const fn changes(&self) -> u64 {
        self.changes
    }

    pub(crate) const fn note_change(&mut self) {
        self.changes = self.changes.wrapping_add(1);
    }

    // ------------------------------------------------------------ accessors

    /// The board this app runs on.
    #[must_use]
    pub const fn profile(&self) -> &Profile {
        &self.profile
    }

    /// The screen as it is used now: the profile, turned by the
    /// `orientation` setting where the board allows it.
    #[must_use]
    pub const fn screen(&self) -> Profile {
        self.profile.oriented(self.settings.orientation)
    }

    /// The language the displays use.
    #[must_use]
    pub const fn lang(&self) -> crate::i18n::Language {
        self.settings.language
    }

    /// The layout for the screen as it is used now.
    #[must_use]
    pub const fn layout(&self) -> Layout {
        Layout::for_profile(&self.screen())
    }

    #[must_use]
    pub const fn settings(&self) -> &Settings {
        &self.settings
    }

    #[must_use]
    pub const fn view(&self) -> ViewId {
        self.view
    }

    #[must_use]
    pub fn feed(&self) -> &[Item] {
        self.feed.items()
    }

    #[must_use]
    pub const fn weather(&self) -> Option<&Weather> {
        self.weather.as_ref()
    }

    #[must_use]
    pub const fn is_asleep(&self) -> bool {
        self.asleep
    }

    /// Side effects for the platform to carry out. Call after every tick and
    /// every API request.
    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    /// Backlight level in percent.
    #[must_use]
    pub const fn backlight(&self) -> u8 {
        if self.asleep {
            0
        } else if self.night_dimmed() {
            self.settings.night_brightness
        } else {
            self.settings.brightness
        }
    }

    /// Night mode applies and nothing has lit the screen.
    #[must_use]
    pub const fn night_dimmed(&self) -> bool {
        self.night_dim
    }

    /// Whether night mode applies right now.
    #[must_use]
    pub const fn is_night(&self) -> bool {
        self.night_now
    }

    #[must_use]
    pub const fn screens(&self) -> &Screens {
        &self.screens
    }

    /// Whether `view` is a built-in page switched off in the settings.
    #[must_use]
    pub fn is_hidden(&self, view: ViewId) -> bool {
        view.built_in_name()
            .is_some_and(|name| self.settings.hidden.iter().any(|h| h == name))
    }

    /// Where "home" leads: the home page, or the first page there is when
    /// it is switched off.
    #[must_use]
    pub fn home_view(&self) -> ViewId {
        let (pages, _) = self.layout().pages(self);
        if pages.contains(&ViewId::Home) {
            ViewId::Home
        } else {
            pages.first().copied().unwrap_or(ViewId::Info)
        }
    }

    /// Views in swipe order: the built-in ones that are not switched off,
    /// custom screens by name, then the info page.
    #[must_use]
    pub fn nav_order(&self) -> Vec<ViewId> {
        ViewId::BUILT_IN
            .into_iter()
            .filter(|v| !self.is_hidden(*v))
            .chain(self.screens.ordered().into_iter().map(ViewId::Screen))
            .chain([ViewId::Info])
            .collect()
    }

    /// The screen a view shows: custom screens, the info page and edited
    /// built-in pages; `None` for a built-in page drawn as made.
    #[must_use]
    pub fn entry(&self, view: ViewId) -> Option<&Entry> {
        match view {
            ViewId::Screen(slot) => self.screens.get(slot),
            ViewId::Info => self.info.as_ref(),
            ViewId::Home | ViewId::Forecast | ViewId::Calendar => {
                self.overrides.get(view.built_in_name()?)
            }
        }
    }

    #[must_use]
    pub fn view_name(&self, view: ViewId) -> String {
        match (view.built_in_name(), view) {
            (Some(name), _) => name.to_owned(),
            (None, ViewId::Screen(slot)) => self
                .screens
                .get(slot)
                .map_or_else(String::new, |e| e.name.clone()),
            (None, ViewId::Home | ViewId::Forecast | ViewId::Calendar | ViewId::Info) => {
                String::new()
            }
        }
    }

    /// A built-in view or a custom screen by name.
    #[must_use]
    pub fn view_by_name(&self, name: &str) -> Option<ViewId> {
        ViewId::built_in(name).or_else(|| self.screens.slot(name).map(ViewId::Screen))
    }

    /// A red or yellow item at the top of the feed lights the LED in its
    /// colour.
    #[must_use]
    pub fn led(&self) -> Led {
        match self.feed.top().map(|i| i.color) {
            Some(ItemColor::Red) => Led::Red,
            Some(ItemColor::Yellow) => Led::Yellow,
            _ => Led::Off,
        }
    }

    pub(crate) fn theme(&self) -> Theme {
        Theme::from_settings(&self.settings)
    }

    // ------------------------------------------------------------ commands

    pub fn wake(&mut self, now_ms: u64) {
        self.asleep = false;
        self.last_activity_ms = now_ms;
        self.light_at_night(now_ms);
    }

    /// Lights a night-dimmed screen for `sleep_secs` (at least 30 s).
    fn light_at_night(&mut self, now_ms: u64) {
        let secs = u64::from(self.settings.sleep_secs.max(30));
        self.night_wake_until_ms = now_ms + secs * 1000;
        self.night_dim = false;
    }

    /// Sends the display to sleep now, e.g. from the web page.
    pub const fn sleep(&mut self) {
        self.asleep = true;
        self.menu_open = false;
    }

    /// Saves a custom screen on the device, from its template (the JSON as
    /// sent, placeholders and all). A screen of that name pushed over MQTT
    /// is taken over: its retained message is cleared. Returns how many
    /// bytes the saved screens take now.
    ///
    /// # Errors
    /// When the screen is invalid, has a lifetime, all slots are taken or
    /// the saved screens would not fit.
    pub fn save_screen(
        &mut self,
        name: &str,
        template: Value,
        now_ms: u64,
    ) -> Result<usize, String> {
        if template.get("lifetime").is_some() {
            return Err(
                "lifetime is for screens pushed over MQTT; a saved screen stays until deleted"
                    .to_owned(),
            );
        }
        let mut saved = self.saved_map();
        saved.insert(name.to_owned(), template.clone());
        let bytes = Value::Object(saved).to_string().len();
        if bytes > SAVED_SCREENS_MAX {
            return Err(format!(
                "the saved screens would take {:.1} KB, more than the {} KB the device keeps",
                bytes as f32 / 1024.0,
                SAVED_SCREENS_MAX / 1024
            ));
        }
        if defaults::EDITABLE.contains(&name) {
            let mut entry = Entry::new(name, template, &self.values)?;
            entry.saved = true;
            self.overrides.insert(name.to_owned(), entry);
            self.push_effect(Effect::SaveScreens);
            return Ok(bytes);
        }
        let pushed = self.screens.named(name).is_some_and(|e| !e.saved);
        self.screens
            .put(name, template, &self.values, now_ms, true)?;
        self.push_effect(Effect::SaveScreens);
        if pushed {
            self.push_effect(Effect::ClearPushedScreen {
                name: name.to_owned(),
            });
        }
        Ok(bytes)
    }

    /// Adds or replaces a screen pushed over MQTT, kept in RAM.
    ///
    /// # Errors
    /// When the screen is invalid, all slots are taken, or a screen of
    /// that name is saved on the device.
    pub fn push_screen(&mut self, name: &str, template: Value, now_ms: u64) -> Result<(), String> {
        if self.screens.named(name).is_some_and(|e| e.saved) {
            return Err(format!(
                "{name:?} is saved on the device; send its values instead"
            ));
        }
        self.screens
            .put(name, template, &self.values, now_ms, false)
            .map(|_| ())
    }

    /// Puts back the screens saved on the device, at start-up. Ones that
    /// no longer pass the checks are dropped; returns why, for the log.
    pub fn restore_screens(&mut self, json: &str) -> Vec<String> {
        let saved: serde_json::Map<String, Value> = match serde_json::from_str(json) {
            Ok(saved) => saved,
            Err(e) => return vec![format!("saved screens are not valid, ignoring them: {e}")],
        };
        saved
            .into_iter()
            .filter_map(|(name, template)| {
                let restored = if defaults::EDITABLE.contains(&name.as_str()) {
                    Entry::new(&name, template, &self.values).map(|mut entry| {
                        entry.saved = true;
                        self.overrides.insert(name.clone(), entry);
                    })
                } else {
                    self.screens
                        .put(&name, template, &self.values, 0, true)
                        .map(|_| ())
                };
                restored
                    .err()
                    .map(|e| format!("saved screen {name:?} dropped: {e}"))
            })
            .collect()
    }

    /// Adds or replaces an uploaded icon and saves the icons.
    ///
    /// # Errors
    /// When the icon or its name is invalid, or all places are taken.
    pub fn put_icon(&mut self, name: &str, json: &Value) -> Result<(), String> {
        let icon = Bitmap::parse(json)?;
        self.icons.put(name, icon)?;
        self.push_effect(Effect::SaveIcons);
        Ok(())
    }

    pub fn remove_icon(&mut self, name: &str) -> bool {
        let removed = self.icons.remove(name);
        if removed {
            self.push_effect(Effect::SaveIcons);
        }
        removed
    }

    #[must_use]
    pub const fn icons(&self) -> &OwnIcons {
        &self.icons
    }

    /// Puts back the icons saved on the device, at start-up; returns
    /// problems, for the log.
    pub fn restore_icons(&mut self, json: &str) -> Vec<String> {
        let saved: serde_json::Map<String, Value> = match serde_json::from_str(json) {
            Ok(saved) => saved,
            Err(e) => return vec![format!("saved icons are not valid, ignoring them: {e}")],
        };
        saved
            .into_iter()
            .filter_map(|(name, json)| {
                Bitmap::parse(&json)
                    .and_then(|icon| self.icons.put(&name, icon))
                    .err()
                    .map(|e| format!("saved icon {name:?} dropped: {e}"))
            })
            .collect()
    }

    /// The saved screens and edited built-in pages, by name.
    fn saved_map(&self) -> serde_json::Map<String, Value> {
        let mut saved = self.screens.saved();
        for (name, entry) in &self.overrides {
            saved.insert(name.clone(), entry.template.clone());
        }
        saved
    }

    /// The saved screens, as the platform stores them.
    #[must_use]
    pub fn saved_screens_json(&self) -> String {
        Value::Object(self.saved_map()).to_string()
    }

    /// Whether the built-in page `name` was edited.
    #[must_use]
    pub fn is_edited(&self, name: &str) -> bool {
        self.overrides.contains_key(name)
    }

    /// The edited built-in pages' templates, by name.
    pub fn overrides(&self) -> impl Iterator<Item = (&String, &Value)> {
        self.overrides.iter().map(|(name, e)| (name, &e.template))
    }

    #[must_use]
    pub const fn values(&self) -> &Values {
        &self.values
    }

    /// Sets or, with `None`, removes a value, and fills the screens that
    /// use it again.
    ///
    /// # Errors
    /// When the key is invalid or the store is full.
    pub fn set_value(&mut self, key: &str, reading: Option<Reading>) -> Result<(), String> {
        if key.starts_with(info::PREFIX) {
            return Err(format!(
                "{}* values come from the device itself",
                info::PREFIX
            ));
        }
        self.store_value(key, reading)?;
        Ok(())
    }

    /// Fills the values bound to `topic` from a message published there;
    /// an empty message removes them.
    ///
    /// # Errors
    /// The first binding whose field the message does not have.
    pub fn apply_bound(&mut self, topic: &str, payload: &[u8]) -> Result<(), String> {
        let bound: Vec<_> = self
            .settings
            .bindings
            .iter()
            .filter(|(_, b)| b.topic == topic)
            .map(|(k, b)| (k.clone(), b.clone()))
            .collect();
        let blank = payload.iter().all(u8::is_ascii_whitespace);
        let mut first_error = None;
        for (key, binding) in bound {
            let reading = if blank {
                Ok(None)
            } else {
                binding.reading(payload).map(Some)
            };
            if let Err(e) = reading.and_then(|r| self.store_value(&key, r)) {
                first_error.get_or_insert_with(|| format!("{key}: {e}"));
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    /// Sets a value and fills what uses it again; returns whether
    /// anything drawn changed.
    fn store_value(&mut self, key: &str, reading: Option<Reading>) -> Result<bool, String> {
        if !self.values.set(key, reading)? {
            return Ok(false);
        }
        let rev = self.screens.rev();
        self.screens.refill(key, &self.values);
        let info = self
            .info
            .as_mut()
            .is_some_and(|i| i.refill(key, &self.values));
        let mut edited = false;
        for entry in self.overrides.values_mut() {
            edited |= entry.refill(key, &self.values);
        }
        Ok(info || edited || self.screens.rev() != rev)
    }

    /// Brings the system values (`sys.*`) and the info page up to date,
    /// once a second.
    fn update_system(&mut self, env: &Env) {
        if self
            .system_at_ms
            .is_some_and(|at| env.now_ms.saturating_sub(at) < 1000)
        {
            return;
        }
        self.system_at_ms = Some(env.now_ms);
        let mut changed = self.info_lang != self.settings.language;
        if changed {
            self.info_lang = self.settings.language;
            self.info = Entry::new("info", info::template(self.info_lang), &self.values).ok();
        }
        for (key, text) in info::system_values(&self.settings, &self.profile, env) {
            let reading = text.map(|t| Reading {
                value: Value::from(t),
                unit: String::new(),
            });
            let key = format!("{}{key}", info::PREFIX);
            changed |= self.store_value(&key, reading).unwrap_or(false);
        }
        if changed {
            self.note_change();
        }
    }

    /// Removes a screen; a saved one is also removed from the device.
    pub fn remove_screen(&mut self, name: &str) -> bool {
        if self.overrides.remove(name).is_some() {
            self.push_effect(Effect::SaveScreens);
            return true;
        }
        let saved = self.screens.named(name).is_some_and(|e| e.saved);
        let removed = self.screens.remove(name);
        if saved {
            self.push_effect(Effect::SaveScreens);
        }
        self.leave_missing_screen();
        removed
    }

    /// Goes home if the shown custom screen no longer exists.
    fn leave_missing_screen(&mut self) {
        if let ViewId::Screen(slot) = self.view
            && self.screens.get(slot).is_none()
        {
            self.view = ViewId::Home;
        }
    }

    pub const fn set_view(&mut self, view: ViewId, now_ms: u64) {
        self.view = view;
        self.menu_open = false;
        self.last_switch_ms = now_ms;
    }

    /// Replaces the settings after validating them.
    ///
    /// # Errors
    /// When the new settings are invalid; the old ones stay.
    pub fn update_settings(&mut self, new: Settings) -> Result<(), String> {
        new.validate()?;
        if new != self.settings {
            self.settings = new;
            self.effects.push(Effect::SaveSettings);
        }
        Ok(())
    }

    /// Adds or replaces a feed item; see [`Feed::upsert`].
    ///
    /// # Errors
    /// When the feed is full.
    pub fn put_item(&mut self, item: Item, explicit_since: bool) -> Result<(), String> {
        self.feed.upsert(item, explicit_since)
    }

    pub fn remove_item(&mut self, id: &str) -> bool {
        self.feed.remove(id)
    }

    pub fn clear_items(&mut self) {
        self.feed.clear();
    }

    /// Brings the home view up so a new item is seen.
    pub fn alert(&mut self, beep: bool, now_ms: u64) {
        self.wake(now_ms);
        if !self.calibrating() {
            self.set_view(self.home_view(), now_ms);
        }
        if beep {
            self.effects.push(Effect::Beep(Beep::Notice));
        }
    }

    pub(crate) fn push_effect(&mut self, effect: Effect) {
        self.effects.push(effect);
    }

    // ------------------------------------------------------------- weather

    pub fn clear_weather(&mut self) {
        self.weather = None;
    }

    /// Replaces the weather, e.g. from an MQTT message.
    pub fn set_weather(&mut self, mut w: Weather, env: &Env) {
        w.updated = env.local.map(|t| (t.hour, t.minute));
        w.date_hours(env.local.as_ref());
        self.weather = Some(w);
        self.weather_ms = env.now_ms;
    }

    // ---------------------------------------------------------------- tick

    /// One sample from the touch panel, on touch boards: call every tick,
    /// before [`App::tick`]. Calibrates, recognises gestures and acts on
    /// them.
    pub fn touch(&mut self, raw: Option<RawTouch>, env: &Env) {
        let now = env.now_ms;
        let upside_down = self.settings.upside_down;
        let dark = self.is_dark();
        let Some(touch) = self.touch.as_mut() else {
            return;
        };
        match touch.feed(raw, upside_down, now) {
            Fed::Nothing => {}
            Fed::Calibrated(calibration) => {
                self.effects.push(Effect::SaveCalibration(calibration));
                self.last_activity_ms = now;
            }
            Fed::Contact => {
                // A dark screen only wakes; the touch does nothing else.
                if dark {
                    touch.swallow();
                }
                self.wake(now);
            }
            Fed::Action(action) => self.act(action, env),
        }
    }

    /// The screen shows nothing: asleep, or off for the night.
    const fn is_dark(&self) -> bool {
        self.asleep || (self.night_dim && self.settings.night_brightness == 0)
    }

    /// Does what a person asked for, from any input: touch, buttons, the
    /// web app or MQTT. It lights the screen and pauses rotation; on a dark
    /// screen it does nothing else.
    pub fn act(&mut self, action: Action, env: &Env) {
        self.note_change();
        let now = env.now_ms;
        let dark = self.is_dark();
        self.wake(now);
        if dark {
            return;
        }
        if action == Action::Refresh {
            self.refresh_requested = true;
            return;
        }
        match self.showing(env) {
            Showing::Calibrate => {}
            Showing::WifiSetup => match action {
                Action::LongPress(_) | Action::Menu if self.has_menu() => self.menu_open = true,
                // Any other input continues without WiFi.
                Action::Next
                | Action::Previous
                | Action::Home
                | Action::Menu
                | Action::Refresh
                | Action::Tap(_)
                | Action::LongPress(_) => self.setup_dismissed = true,
            },
            Showing::Menu => match action {
                Action::Tap(p) => views::menu::tap(self, p),
                Action::Home => self.menu_open = false,
                Action::Next
                | Action::Previous
                | Action::Menu
                | Action::Refresh
                | Action::LongPress(_) => {}
            },
            Showing::View(_) => match action {
                Action::LongPress(_) | Action::Menu if self.has_menu() => {
                    self.menu_open = true;
                    self.menu_confirm_wifi = false;
                }
                Action::Next => self.step_view(true, now),
                Action::Previous => self.step_view(false, now),
                Action::Home => self.set_view(self.home_view(), now),
                Action::Menu | Action::LongPress(_) | Action::Tap(_) | Action::Refresh => {}
            },
        }
    }

    /// Whether a full redraw was asked for since the last call.
    pub const fn take_refresh(&mut self) -> bool {
        std::mem::replace(&mut self.refresh_requested, false)
    }

    /// Only touch boards with a layout that has one open the menu.
    const fn has_menu(&self) -> bool {
        self.touch.is_some() && self.layout().has_menu()
    }

    pub(crate) const fn calibrating(&self) -> bool {
        match &self.touch {
            Some(t) => t.calibrating(),
            None => false,
        }
    }

    /// Advances the state by one step: expiry, night mode, sleep and
    /// rotation.
    pub fn tick(&mut self, env: &Env) {
        let now = env.now_ms;
        self.update_system(env);
        // A page switched off (or a screen gone) is left for the first
        // page there is.
        let (pages, current) = self.layout().pages(self);
        if !pages.contains(&current) {
            self.view = self.home_view();
        }
        self.feed.expire(now);
        self.screens.expire(now);
        self.leave_missing_screen();
        if now.saturating_sub(self.weather_ms) >= weather::STALE_MS {
            self.weather = None;
        }
        self.night_now = self.settings.is_night(env.local.as_ref());
        // Sleep and night dimming switch a backlight; a screen without one
        // (e-paper) keeps showing, and its buttons always act.
        let lit = self.profile.backlight;
        self.night_dim = lit && self.night_now && now >= self.night_wake_until_ms;
        if !matches!(env.net, NetState::Setup { .. }) {
            self.setup_dismissed = false;
        }

        if lit
            && !self.asleep
            && self.settings.sleep_secs > 0
            && now.saturating_sub(self.last_activity_ms)
                >= u64::from(self.settings.sleep_secs) * 1000
        {
            self.asleep = true;
            self.menu_open = false;
        }
        self.rotate(env);
    }

    /// Moves to the next view of the rotation when it is time to.
    fn rotate(&mut self, env: &Env) {
        let s = &self.settings;
        let now = env.now_ms;
        let showing_view = matches!(self.showing(env), Showing::View(_));
        if !s.rotate
            || self.asleep
            || !showing_view
            || self.touch.as_ref().is_some_and(Touch::is_pressed)
            || now.saturating_sub(self.last_activity_ms) < ROTATE_TOUCH_PAUSE_MS
            || now.saturating_sub(self.last_switch_ms) < u64::from(s.rotate_secs) * 1000
            || !s.in_rotate_window(env.local.as_ref())
        {
            return;
        }
        let order = self.rotation_order();
        let Some(&first) = order.first() else {
            return;
        };
        let next = order
            .iter()
            .position(|v| *v == self.view)
            .map_or(first, |i| order[(i + 1) % order.len()]);
        self.view = next;
        self.last_switch_ms = now;
    }

    /// `rotate_views` resolved to existing views, without repeats. The
    /// info page is only ever shown on request.
    fn rotation_order(&self) -> Vec<ViewId> {
        let mut order = Vec::new();
        for name in &self.settings.rotate_views {
            let views = if name == ALL_SCREENS {
                self.screens
                    .ordered()
                    .into_iter()
                    .map(ViewId::Screen)
                    .collect()
            } else {
                self.view_by_name(name).into_iter().collect::<Vec<_>>()
            };
            for v in views {
                if v != ViewId::Info && !self.is_hidden(v) && !order.contains(&v) {
                    order.push(v);
                }
            }
        }
        order
    }

    pub(crate) const fn showing(&self, env: &Env) -> Showing {
        if self.calibrating() {
            Showing::Calibrate
        } else if self.menu_open {
            Showing::Menu
        } else if matches!(env.net, NetState::Setup { .. }) && !self.setup_dismissed {
            Showing::WifiSetup
        } else {
            Showing::View(self.view)
        }
    }

    fn step_view(&mut self, forward: bool, now_ms: u64) {
        let (order, current) = self.layout().pages(self);
        let i = order.iter().position(|v| *v == current).unwrap_or(0);
        let n = order.len();
        let next = if forward {
            (i + 1) % n
        } else {
            (i + n - 1) % n
        };
        self.set_view(order[next], now_ms);
    }

    pub(crate) fn start_calibration(&mut self) {
        self.menu_open = false;
        if let Some(touch) = self.touch.as_mut() {
            touch.start_calibration();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::LocalTime;
    use embedded_graphics::prelude::Point;

    fn env_at(now_ms: u64, hour: u8) -> Env {
        Env {
            now_ms,
            local: Some(LocalTime {
                year: 2026,
                month: 11,
                day: 21,
                weekday: 5,
                hour,
                minute: 0,
                second: 0,
            }),
            net: NetState::Offline,
            ..Env::default()
        }
    }

    fn rotating(views: &[&str]) -> App {
        let settings = Settings {
            rotate: true,
            rotate_secs: 10,
            rotate_views: views.iter().map(|v| (*v).to_owned()).collect(),
            sleep_secs: 0,
            ..Settings::default()
        };
        App::new(
            crate::Profile::FREENOVE_35,
            settings,
            Some(Calibration::identity(480, 320)),
        )
    }

    /// Ticks every 30 ms from `from` to `to` and records each view change.
    fn run(app: &mut App, from: u64, to: u64, hour: u8) -> Vec<(u64, ViewId)> {
        let mut seen = Vec::new();
        let mut t = from;
        while t < to {
            let before = app.view();
            app.touch(None, &env_at(t, hour));
            app.tick(&env_at(t, hour));
            if app.view() != before {
                seen.push((t / 1000, app.view()));
            }
            t += 30;
        }
        seen
    }

    #[test]
    fn rotation_follows_the_list() {
        let mut a = rotating(&["home", "calendar", "forecast"]);
        // Nothing happens during the first minute (counts as recent touch).
        let seen = run(&mut a, 0, 95_000, 12);
        assert_eq!(
            seen,
            [
                (60, ViewId::Calendar),
                (70, ViewId::Forecast),
                (80, ViewId::Home),
                (90, ViewId::Calendar),
            ]
        );
    }

    #[test]
    fn rotation_from_a_view_outside_the_list_starts_at_the_beginning() {
        let mut a = rotating(&["calendar", "forecast"]);
        assert_eq!(a.view(), ViewId::Home);
        assert_eq!(run(&mut a, 0, 61_000, 12), [(60, ViewId::Calendar)]);
    }

    #[test]
    fn rotation_pauses_after_touch_and_outside_its_hours() {
        let mut a = rotating(&["home", "forecast", "calendar"]);
        run(&mut a, 0, 70_000, 12);
        // A tap pauses rotation for a minute.
        a.touch(Some(RawTouch { x: 10, y: 10 }), &env_at(70_000, 12));
        a.tick(&env_at(70_000, 12));
        let seen = run(&mut a, 70_030, 135_000, 12);
        assert_eq!(seen.first().map(|s| s.0), Some(130));

        a.settings.rotate_from = "08:00".into();
        a.settings.rotate_until = "18:00".into();
        assert!(run(&mut a, 135_000, 300_000, 19).is_empty());
        assert!(!run(&mut a, 300_000, 320_000, 9).is_empty());

        a.settings.rotate = false;
        assert!(run(&mut a, 320_000, 400_000, 12).is_empty());
    }

    #[test]
    fn swipes_move_between_views() {
        let mut a = rotating(&["home", "forecast", "calendar"]);
        a.settings.rotate = false;
        let swipe = |a: &mut App, t: u64, from: (i32, i32), to: (i32, i32)| {
            for i in 0..=5u64 {
                let x = from.0 + (to.0 - from.0) * i as i32 / 5;
                let y = from.1 + (to.1 - from.1) * i as i32 / 5;
                let raw = RawTouch {
                    x: x as u16,
                    y: y as u16,
                };
                a.touch(Some(raw), &env_at(t + i * 30, 12));
            }
            a.touch(None, &env_at(t + 200, 12));
            a.touch(None, &env_at(t + 230, 12));
        };
        swipe(&mut a, 0, (400, 160), (100, 160));
        assert_eq!(a.view(), ViewId::Forecast);
        swipe(&mut a, 1_000, (240, 250), (240, 60));
        assert_eq!(a.view(), ViewId::Forecast, "vertical swipes do nothing");
        swipe(&mut a, 2_000, (100, 160), (400, 160));
        swipe(&mut a, 3_000, (100, 160), (400, 160));
        assert_eq!(a.view(), ViewId::Info, "wraps around to the info page");
    }

    #[test]
    fn an_action_on_a_dark_screen_only_wakes_it() {
        let mut a = rotating(&["home"]);
        a.sleep();
        a.act(Action::Next, &env_at(1_000, 12));
        assert!(!a.is_asleep());
        assert_eq!(a.view(), ViewId::Home, "the wake-up press did nothing else");
        a.act(Action::Next, &env_at(2_000, 12));
        assert_eq!(a.view(), ViewId::Forecast);
    }

    #[test]
    fn the_info_page_is_last_and_never_rotated() {
        let mut a = rotating(&["home", "info"]);
        assert_eq!(a.nav_order().last(), Some(&ViewId::Info));
        assert_eq!(a.rotation_order(), [ViewId::Home]);
        a.set_view(ViewId::Calendar, 0);
        a.act(Action::Next, &env_at(1_000, 12));
        assert_eq!(a.view(), ViewId::Info, "reached by stepping");
        a.tick(&Env {
            now_ms: 5_000,
            rssi: Some(-80),
            ..Env::default()
        });
        let info = a.entry(ViewId::Info).unwrap();
        assert_eq!(info.screen.title, "herald");
        assert!(a.set_value("sys.ip", None).is_err(), "the device's own");
    }

    #[test]
    fn built_in_pages_can_be_switched_off() {
        let settings = Settings {
            hidden: vec!["home".into(), "calendar".into()],
            ..Settings::default()
        };
        settings.validate().unwrap();
        let mut a = App::new(Profile::FREENOVE_35, settings, None);
        assert_eq!(a.nav_order(), [ViewId::Forecast, ViewId::Info]);
        a.tick(&env_at(0, 12));
        assert_eq!(a.view(), ViewId::Forecast, "starts on the first page left");
        a.act(Action::Home, &env_at(1_000, 12));
        assert_eq!(a.view(), ViewId::Forecast, "home leads there too");

        let mut paper = App::new(
            Profile::RETERMINAL_E1001,
            Settings {
                hidden: vec!["home".into()],
                ..Settings::default()
            },
            None,
        );
        paper.tick(&env_at(0, 12));
        assert_eq!(paper.view(), ViewId::Info, "nothing else left");
        let bad = Settings {
            hidden: vec!["info".into()],
            ..Settings::default()
        };
        bad.validate().unwrap_err();
    }

    #[test]
    fn only_a_backlight_goes_to_sleep() {
        let idle = Env {
            now_ms: 3_600_000,
            ..Env::default()
        };
        let mut paper = App::new(Profile::CROWPANEL_579, Settings::default(), None);
        paper.tick(&idle);
        assert!(!paper.is_asleep(), "e-paper has no backlight to switch off");
        let mut tft = App::new(Profile::FREENOVE_35, Settings::default(), None);
        tft.tick(&idle);
        assert!(tft.is_asleep());
    }

    #[test]
    fn any_button_leaves_the_setup_screen() {
        let mut a = App::new(Profile::CROWPANEL_579, Settings::default(), None);
        let mut env = env_at(0, 12);
        env.net = NetState::Setup {
            ssid: "Herald-1234".into(),
            password: "secret".into(),
            ip: "192.168.71.1".into(),
        };
        assert_eq!(a.showing(&env), Showing::WifiSetup);
        a.act(Action::Home, &env);
        assert_eq!(a.showing(&env), Showing::View(ViewId::Home));
    }

    #[test]
    fn upside_down_turns_touch_positions() {
        let tap = |upside_down: bool| {
            let mut touch = Touch::new(Some(Calibration::identity(views::W, views::H)));
            let raw = Some(RawTouch { x: 10, y: 20 });
            for t in 0..4 {
                touch.feed(raw, upside_down, t * 30);
            }
            touch.feed(None, upside_down, 120);
            match touch.feed(None, upside_down, 150) {
                Fed::Action(Action::Tap(p)) => p,
                Fed::Nothing | Fed::Contact | Fed::Action(_) | Fed::Calibrated(_) => {
                    panic!("expected a tap")
                }
            }
        };
        assert_eq!(tap(false), Point::new(10, 20));
        assert_eq!(tap(true), Point::new(views::W - 11, views::H - 21));
    }

    #[test]
    fn a_calibration_for_another_layout_is_redone() {
        let mut old = Calibration::identity(480, 320);
        old.screen = (320, 480);
        let a = App::new(crate::Profile::FREENOVE_35, Settings::default(), Some(old));
        assert!(a.calibrating());
        let a = App::new(
            crate::Profile::FREENOVE_35,
            Settings::default(),
            Some(Calibration::identity(480, 320)),
        );
        assert!(!a.calibrating());
    }
}
