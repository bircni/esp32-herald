//! Persistent storage in the NVS flash partition.

use anyhow::Result;
use esp_idf_svc::nvs::{EspDefaultNvsPartition, EspNvs, NvsDefault};
use serde::{Serialize, de::DeserializeOwned};

const NAMESPACE: &str = "herald";
const KEY_SETTINGS: &str = "settings";
const KEY_CALIBRATION: &str = "calibration";
const KEY_WIFI: &str = "wifi";
const KEY_SCREENS: &str = "screens";
const KEY_ICONS: &str = "icons";

#[derive(Serialize, serde::Deserialize, Clone)]
pub struct WifiCredentials {
    pub ssid: String,
    pub password: String,
}

pub struct Storage {
    nvs: EspNvs<NvsDefault>,
}

impl Storage {
    pub fn new(partition: EspDefaultNvsPartition) -> Result<Self> {
        Ok(Self {
            nvs: EspNvs::new(partition, NAMESPACE, true)?,
        })
    }

    /// The text stored under `key`, however long.
    fn load_text(&self, key: &str) -> Option<String> {
        let read = || -> Result<Option<String>> {
            let Some(len) = self.nvs.str_len(key)? else {
                return Ok(None);
            };
            let mut buf = vec![0u8; len];
            Ok(self.nvs.get_str(key, &mut buf)?.map(str::to_owned))
        };
        read().unwrap_or_else(|e| {
            log::warn!("reading {key} failed: {e}");
            None
        })
    }

    fn load<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let text = self.load_text(key)?;
        match serde_json::from_str(&text) {
            Ok(value) => Some(value),
            Err(e) => {
                log::warn!("stored {key} is not valid, ignoring it: {e}");
                None
            }
        }
    }

    fn save<T: Serialize>(&self, key: &str, value: &T) {
        let result = serde_json::to_string(value)
            .map_err(anyhow::Error::from)
            .and_then(|text| Ok(self.nvs.set_str(key, &text)?));
        if let Err(e) = result {
            log::error!("saving {key} failed: {e}");
        }
    }

    pub fn settings(&self) -> Option<ui::Settings> {
        self.load::<ui::Settings>(KEY_SETTINGS)
            .filter(|s| s.validate().is_ok())
    }

    pub fn save_settings(&self, settings: &ui::Settings) {
        self.save(KEY_SETTINGS, settings);
    }

    pub fn calibration(&self) -> Option<ui::Calibration> {
        self.load(KEY_CALIBRATION)
    }

    pub fn save_calibration(&self, calibration: &ui::Calibration) {
        self.save(KEY_CALIBRATION, calibration);
    }

    /// The screens saved on the device, as JSON (see
    /// [`ui::App::saved_screens_json`]).
    pub fn screens(&self) -> Option<String> {
        self.load_text(KEY_SCREENS)
    }

    pub fn save_screens(&self, json: &str) {
        if let Err(e) = self.nvs.set_str(KEY_SCREENS, json) {
            log::error!("saving screens failed: {e}");
        }
    }

    /// The uploaded icons, as JSON (see [`ui::own_icons`]).
    pub fn icons(&self) -> Option<String> {
        self.load_text(KEY_ICONS)
    }

    pub fn save_icons(&self, json: &str) {
        if let Err(e) = self.nvs.set_str(KEY_ICONS, json) {
            log::error!("saving icons failed: {e}");
        }
    }

    pub fn wifi(&self) -> Option<WifiCredentials> {
        self.load(KEY_WIFI)
    }

    pub fn save_wifi(&self, credentials: &WifiCredentials) {
        self.save(KEY_WIFI, credentials);
    }

    pub fn forget_wifi(&self) {
        if let Err(e) = self.nvs.remove(KEY_WIFI) {
            log::error!("erasing WiFi credentials failed: {e}");
        }
    }
}
