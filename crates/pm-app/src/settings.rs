//! Per-user settings, stored as JSON in the app data folder. The API key is
//! never stored here; it lives in the OS credential store (AI-05).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub dark: Option<bool>,
    pub recent: Vec<PathBuf>,
    /// Run the AI structure pass automatically after import when a key is set.
    pub ai_on_import: bool,
    pub ask_before_sending: bool,
    pub monthly_cap_usd: Option<f64>,
    pub show_guides: bool,
    /// Page sizes saved by the user (PAGE-09): name, width and height in points.
    pub custom_presets: Vec<(String, f64, f64)>,
    /// Curly quotes, dashes and ellipses while typing (TYPO-05).
    pub smart_quotes: bool,
    /// Also convert straight quotes in imported text.
    pub smart_quotes_on_import: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            dark: None,
            recent: Vec::new(),
            ai_on_import: true,
            ask_before_sending: false,
            monthly_cap_usd: Some(20.0),
            show_guides: true,
            custom_presets: Vec::new(),
            smart_quotes: true,
            smart_quotes_on_import: false,
        }
    }
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("pm")
}

impl Settings {
    fn path() -> PathBuf {
        data_dir().join("settings.json")
    }

    pub fn load() -> Settings {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let p = Self::path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(json) = serde_json::to_vec_pretty(self) {
            let tmp = p.with_extension("tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(tmp, p);
            }
        }
    }

    pub fn add_recent(&mut self, path: PathBuf) {
        self.recent.retain(|p| p != &path);
        self.recent.insert(0, path);
        self.recent.truncate(8);
        self.save();
    }
}
