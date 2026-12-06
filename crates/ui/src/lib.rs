//! Hardware-independent part of Herald: state, rendering, gestures,
//! and the HTTP API. The firmware and the desktop simulator are thin shells
//! around this crate.

pub mod action;
pub mod api;
pub mod app;
pub mod color;
pub mod command;
pub mod de;
pub mod defaults;
pub mod dns;
pub mod feed;
pub mod gesture;
pub mod gfx;
pub mod i18n;
pub mod info;
pub mod layout;
pub mod logbuf;
pub mod model;
pub mod mqtt;
pub mod own_icons;
pub mod present;
pub mod profile;
pub mod screen;
pub mod theme;
pub mod touch;
pub mod values;
pub mod vector;
pub mod views;
pub mod weather;

pub use action::Action;
pub use app::App;
pub use feed::Item;
pub use model::{
    Beep, Calibration, Effect, Env, ItemColor, Language, Led, LocalTime, NetState, Orientation,
    RawTouch, Settings, ViewId,
};
pub use profile::Profile;

/// The version this build reports.
///
/// `0.2.0` for a release, otherwise a pre-release naming the commit, such
/// as `0.2.0-dev+g1a2b3c4` (`.dirty` with uncommitted changes), or
/// `0.2.0-dev` when built without git. Worked out by the `version` crate in
/// the build script.
pub const VERSION: &str = env!("HERALD_BUILD_VERSION");
