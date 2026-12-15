use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HudSettings {
    pub show_timer: bool,
    pub show_zone_badge: bool,
    pub show_pb_delta: bool,
    pub show_speedometer: bool,
    pub show_peak_speed: bool,
    pub show_strafe_sync: bool,
    pub show_keypresses: bool,
    pub show_crosshair: bool,
    pub show_surf_guide: bool,
}

impl Default for HudSettings {
    fn default() -> Self {
        Self {
            show_timer: true,
            show_zone_badge: true,
            show_pb_delta: true,
            show_speedometer: true,
            show_peak_speed: true,
            show_strafe_sync: true,
            show_keypresses: true,
            show_crosshair: true,
            show_surf_guide: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GameConfig {
    pub sensitivity: f32,
    pub fov_y: f32,
    pub yaw_speed: f32,
    pub hud: HudSettings,
}

impl Default for GameConfig {
    fn default() -> Self {
        Self {
            sensitivity: 2.0,
            fov_y: 74.0,
            yaw_speed: 210.0,
            hud: HudSettings::default(),
        }
    }
}

impl GameConfig {
    pub fn default_path() -> PathBuf {
        PathBuf::from("surfsup_config.json")
    }

    pub fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self, path: &Path) {
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }
}
