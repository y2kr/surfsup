use crate::progression::{
    calculate_bonus_xp, calculate_course_xp, progress_from_xp, Medal, MedalTimes, ProgressSnapshot,
    XpAward,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LevelRecord {
    pub best_time_secs: f64,
    pub best_peak_speed: f32,
    pub completions: u32,
    /// Highest medal earned in this mode/tick-rate bucket.
    #[serde(default)]
    pub best_medal: Option<Medal>,
    /// Best cumulative elapsed time upon entering each stage/checkpoint (1-based index).
    #[serde(default)]
    pub stage_splits: BTreeMap<u32, f64>,
    /// Optional per-bonus track personal bests (1-based bonus index).
    #[serde(default)]
    pub bonus_records: BTreeMap<u32, BonusRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BonusRecord {
    pub best_time_secs: f64,
    pub best_peak_speed: f32,
    pub completions: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerProgress {
    pub total_xp: u64,
    /// Highest medal unlocked per course ID (normalized lowercase) across all tick rates/modes,
    /// ensuring one-time medal bounties cannot be double-claimed by toggling rules.
    pub map_medals: BTreeMap<String, Medal>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordsStore {
    pub levels: BTreeMap<String, LevelRecord>,
    pub progression: PlayerProgress,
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

    pub fn best_stage_split(&self, level_id: &str, stage_index: u32) -> Option<f64> {
        self.levels
            .get(level_id)
            .and_then(|r| r.stage_splits.get(&stage_index).copied())
    }

    pub fn best_bonus_time(&self, level_id: &str, bonus_index: u32) -> Option<f64> {
        self.levels
            .get(level_id)
            .and_then(|r| r.bonus_records.get(&bonus_index).map(|b| b.best_time_secs))
    }

    pub fn progress_snapshot(&self) -> ProgressSnapshot {
        progress_from_xp(self.progression.total_xp)
    }

    pub fn unlocked_medal(&self, level_id: &str) -> Option<Medal> {
        self.progression
            .map_medals
            .get(&level_id.trim().to_ascii_lowercase())
            .copied()
    }

    pub fn best_medal_for_record(&self, level_id: &str, record_key: &str) -> Option<Medal> {
        let mode_medal = self.levels.get(record_key).and_then(|r| r.best_medal);
        let global_medal = self.unlocked_medal(level_id);
        match (mode_medal, global_medal) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }

    pub fn apply_course_completion_xp(
        &mut self,
        level_id: &str,
        record_key: &str,
        tier: u8,
        medal_times: MedalTimes,
        time_secs: f64,
        is_new_pb: bool,
        had_prior_completion: bool,
    ) -> XpAward {
        let course_key = level_id.trim().to_ascii_lowercase();
        let prev_best_medal = self.progression.map_medals.get(&course_key).copied();
        let award = calculate_course_xp(
            self.progression.total_xp,
            tier,
            medal_times,
            time_secs,
            prev_best_medal,
            is_new_pb,
            had_prior_completion,
        );
        self.progression.total_xp = self
            .progression
            .total_xp
            .saturating_add(award.total_xp_gained);
        if let Some(best) = award.best_medal_after {
            self.progression.map_medals.insert(course_key, best);
        }
        if let Some(earned) = award.medal {
            if let Some(rec) = self.levels.get_mut(record_key) {
                rec.best_medal = Some(match rec.best_medal {
                    Some(prev) => prev.max(earned),
                    None => earned,
                });
            }
        }
        award
    }

    pub fn apply_bonus_completion_xp(
        &mut self,
        tier: u8,
        is_new_pb: bool,
        had_prior_completion: bool,
    ) -> XpAward {
        let award = calculate_bonus_xp(
            self.progression.total_xp,
            tier,
            is_new_pb,
            had_prior_completion,
        );
        self.progression.total_xp = self
            .progression
            .total_xp
            .saturating_add(award.total_xp_gained);
        award
    }

    pub fn record_completion(
        &mut self,
        level_id: &str,
        time_secs: f64,
        peak_speed: f32,
    ) -> (bool, Option<f64>) {
        self.record_completion_with_splits(level_id, time_secs, peak_speed, &BTreeMap::new())
    }

    pub fn record_completion_with_splits(
        &mut self,
        level_id: &str,
        time_secs: f64,
        peak_speed: f32,
        run_splits: &BTreeMap<u32, f64>,
    ) -> (bool, Option<f64>) {
        let entry = self.levels.entry(level_id.to_string());
        match entry {
            std::collections::btree_map::Entry::Vacant(v) => {
                v.insert(LevelRecord {
                    best_time_secs: time_secs,
                    best_peak_speed: peak_speed,
                    completions: 1,
                    best_medal: None,
                    stage_splits: run_splits.clone(),
                    bonus_records: BTreeMap::new(),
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
                    if !run_splits.is_empty() {
                        rec.stage_splits = run_splits.clone();
                    }
                    (true, Some(prev))
                } else {
                    (false, Some(prev))
                }
            }
        }
    }

    pub fn record_bonus_completion(
        &mut self,
        level_id: &str,
        bonus_index: u32,
        time_secs: f64,
        peak_speed: f32,
    ) -> (bool, Option<f64>) {
        let rec = self
            .levels
            .entry(level_id.to_string())
            .or_insert_with(|| LevelRecord {
                best_time_secs: f64::INFINITY,
                best_peak_speed: 0.0,
                completions: 0,
                best_medal: None,
                stage_splits: BTreeMap::new(),
                bonus_records: BTreeMap::new(),
            });
        match rec.bonus_records.entry(bonus_index) {
            std::collections::btree_map::Entry::Vacant(v) => {
                v.insert(BonusRecord {
                    best_time_secs: time_secs,
                    best_peak_speed: peak_speed,
                    completions: 1,
                });
                (true, None)
            }
            std::collections::btree_map::Entry::Occupied(mut o) => {
                let b = o.get_mut();
                let prev = b.best_time_secs;
                b.completions += 1;
                if peak_speed > b.best_peak_speed {
                    b.best_peak_speed = peak_speed;
                }
                if time_secs < b.best_time_secs {
                    b.best_time_secs = time_secs;
                    (true, Some(prev))
                } else {
                    (false, Some(prev))
                }
            }
        }
    }
}
