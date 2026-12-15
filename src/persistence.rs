use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LevelRecord {
    pub best_time_secs: f64,
    pub best_peak_speed: f32,
    pub completions: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RecordsStore {
    pub levels: BTreeMap<String, LevelRecord>,
}

impl RecordsStore {
    pub fn default_path() -> PathBuf {
        PathBuf::from("surfsup_records.json")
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

    pub fn best_time(&self, level_id: &str) -> Option<f64> {
        self.levels.get(level_id).map(|r| r.best_time_secs)
    }

    pub fn record_completion(
        &mut self,
        level_id: &str,
        time_secs: f64,
        peak_speed: f32,
    ) -> (bool, Option<f64>) {
        let entry = self.levels.entry(level_id.to_string());
        match entry {
            std::collections::btree_map::Entry::Vacant(v) => {
                v.insert(LevelRecord {
                    best_time_secs: time_secs,
                    best_peak_speed: peak_speed,
                    completions: 1,
                });
                (true, None)
            }
            std::collections::btree_map::Entry::Occupied(mut o) => {
                let rec = o.get_mut();
                let prev = rec.best_time_secs;
                rec.completions += 1;
                if peak_speed > rec.best_peak_speed {
                    rec.best_peak_speed = peak_speed;
                }
                if time_secs < rec.best_time_secs {
                    rec.best_time_secs = time_secs;
                    (true, Some(prev))
                } else {
                    (false, Some(prev))
                }
            }
        }
    }
}
