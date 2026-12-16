//! Level 0–100 progression, Trackmania-style medals (Bronze / Silver / Gold + hidden Platinum),
//! and difficulty-scaled XP math.

use serde::{Deserialize, Serialize};

pub const MAX_LEVEL: u32 = 100;
pub const MIN_TIER: u8 = 1;
pub const MAX_TIER: u8 = 6;

/// Trackmania-style completion medals. `Platinum` is hidden until unlocked on a course.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Medal {
    Bronze,
    Silver,
    Gold,
    Platinum,
}

impl Medal {
    pub const ALL: [Medal; 4] = [Medal::Bronze, Medal::Silver, Medal::Gold, Medal::Platinum];
    pub const VISIBLE: [Medal; 3] = [Medal::Bronze, Medal::Silver, Medal::Gold];

    pub fn label(self) -> &'static str {
        match self {
            Self::Bronze => "BRONZE",
            Self::Silver => "SILVER",
            Self::Gold => "GOLD",
            Self::Platinum => "PLATINUM",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Bronze => "BRZ",
            Self::Silver => "SLV",
            Self::Gold => "GLD",
            Self::Platinum => "PLT",
        }
    }

    pub fn is_hidden(self) -> bool {
        matches!(self, Self::Platinum)
    }

    /// Per-completion XP scaler for finishing at this medal pace.
    pub fn xp_multiplier(self) -> f64 {
        match self {
            Self::Bronze => 1.00,
            Self::Silver => 1.50,
            Self::Gold => 2.25,
            Self::Platinum => 3.50,
        }
    }

    /// One-time bounty multiplier awarded the first time this medal is unlocked on a course.
    pub fn bounty_multiplier(self) -> f64 {
        match self {
            Self::Bronze => 1.00,
            Self::Silver => 1.50,
            Self::Gold => 2.50,
            Self::Platinum => 4.00,
        }
    }
}

/// How a course's medal baseline times were determined.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MedalSource {
    /// Curated from the bundled CS:S surf catalog or built-in course defaults.
    Curated,
    /// Estimated automatically from BSP geometry/stage layout on import.
    #[default]
    Estimated,
    /// Explicitly specified in `.map` worldspawn or custom `.srff` manifest.
    Custom,
}

/// Target completion times (in seconds) for a course's medals.
/// `platinum_secs` is kept hidden from players until they unlock it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MedalTimes {
    pub platinum_secs: f64,
    pub gold_secs: f64,
    pub silver_secs: f64,
    pub bronze_secs: f64,
}

impl Default for MedalTimes {
    fn default() -> Self {
        Self::from_platinum(45.0)
    }
}

impl MedalTimes {
    /// Derives Bronze / Silver / Gold thresholds from the hidden Platinum baseline time.
    pub fn from_platinum(platinum_secs: f64) -> Self {
        let p = platinum_secs.clamp(1.0, 3600.0);
        Self {
            platinum_secs: p,
            gold_secs: p * 1.30,
            silver_secs: p * 1.75,
            bronze_secs: p * 2.50,
        }
    }

    /// Evaluates which medal a clean run time earns (if any).
    pub fn evaluate(&self, time_secs: f64) -> Option<Medal> {
        if !time_secs.is_finite() || time_secs <= 0.0 {
            return None;
        }
        if time_secs <= self.platinum_secs {
            Some(Medal::Platinum)
        } else if time_secs <= self.gold_secs {
            Some(Medal::Gold)
        } else if time_secs <= self.silver_secs {
            Some(Medal::Silver)
        } else if time_secs <= self.bronze_secs {
            Some(Medal::Bronze)
        } else {
            None
        }
    }

    pub fn target_for(&self, medal: Medal) -> f64 {
        match medal {
            Medal::Bronze => self.bronze_secs,
            Medal::Silver => self.silver_secs,
            Medal::Gold => self.gold_secs,
            Medal::Platinum => self.platinum_secs,
        }
    }

    /// Returns the next *visible* medal target above `current`.
    /// Never reveals the hidden Platinum target time.
    pub fn next_visible_target(&self, current: Option<Medal>) -> Option<(Medal, f64)> {
        match current {
            None => Some((Medal::Bronze, self.bronze_secs)),
            Some(Medal::Bronze) => Some((Medal::Silver, self.silver_secs)),
            Some(Medal::Silver) => Some((Medal::Gold, self.gold_secs)),
            Some(Medal::Gold) | Some(Medal::Platinum) => None,
        }
    }
}

/// Clamps a difficulty tier into the canonical CS:S surf 1..=6 range.
pub fn clamp_tier(tier: u8) -> u8 {
    tier.clamp(MIN_TIER, MAX_TIER)
}

/// XP multiplier for a course's difficulty tier (Tier 1..=6).
pub fn tier_multiplier(tier: u8) -> f64 {
    match clamp_tier(tier) {
        1 => 1.00,
        2 => 1.40,
        3 => 2.00,
        4 => 2.80,
        5 => 3.80,
        _ => 5.00,
    }
}

pub fn tier_label(tier: u8) -> &'static str {
    match clamp_tier(tier) {
        1 => "T1 NOVICE",
        2 => "T2 EASY",
        3 => "T3 INTERMEDIATE",
        4 => "T4 HARD",
        5 => "T5 EXPERT",
        _ => "T6 MASTER",
    }
}

pub fn tier_short_label(tier: u8) -> &'static str {
    match clamp_tier(tier) {
        1 => "T1",
        2 => "T2",
        3 => "T3",
        4 => "T4",
        5 => "T5",
        _ => "T6",
    }
}

/// XP required to advance from `level` to `level + 1` (0 once at `MAX_LEVEL`).
pub fn xp_to_next_level(level: u32) -> u64 {
    if level >= MAX_LEVEL {
        return 0;
    }
    let l = level as u64;
    150 + 35 * l + 4 * l * l
}

/// Cumulative XP required to reach `level` from Level 0.
pub fn total_xp_for_level(level: u32) -> u64 {
    let capped = level.min(MAX_LEVEL);
    let mut sum = 0u64;
    for l in 0..capped {
        sum += xp_to_next_level(l);
    }
    sum
}

/// Snapshot of a player's current level and progress bar state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgressSnapshot {
    pub level: u32,
    pub total_xp: u64,
    pub xp_into_level: u64,
    pub xp_for_next_level: u64,
    pub progress_frac: f32,
    pub is_max_level: bool,
}

impl Default for ProgressSnapshot {
    fn default() -> Self {
        progress_from_xp(0)
    }
}

/// Computes the player's Level 0..=100 progress snapshot from cumulative `total_xp`.
pub fn progress_from_xp(total_xp: u64) -> ProgressSnapshot {
    let mut level = 0u32;
    let mut remaining = total_xp;
    while level < MAX_LEVEL {
        let req = xp_to_next_level(level);
        if remaining >= req {
            remaining -= req;
            level += 1;
        } else {
            let frac = (remaining as f32 / req as f32).clamp(0.0, 1.0);
            return ProgressSnapshot {
                level,
                total_xp,
                xp_into_level: remaining,
                xp_for_next_level: req,
                progress_frac: frac,
                is_max_level: false,
            };
        }
    }
    ProgressSnapshot {
        level: MAX_LEVEL,
        total_xp,
        xp_into_level: 0,
        xp_for_next_level: 0,
        progress_frac: 1.0,
        is_max_level: true,
    }
}

/// Breakdown of medal + XP rewards granted for a single completed run.
#[derive(Debug, Clone)]
pub struct XpAward {
    pub medal: Option<Medal>,
    pub best_medal_after: Option<Medal>,
    pub newly_unlocked_medals: Vec<Medal>,
    pub platinum_just_unlocked: bool,
    pub run_xp: u64,
    pub medal_bounty_xp: u64,
    pub pb_bonus_xp: u64,
    pub total_xp_gained: u64,
    pub level_before: u32,
    pub level_after: u32,
    pub progress_after: ProgressSnapshot,
    pub tier: u8,
    pub medal_times: Option<MedalTimes>,
    pub is_bonus_track: bool,
}

impl XpAward {
    pub fn leveled_up(&self) -> bool {
        self.level_after > self.level_before
    }
}

/// Base course XP value derived purely from the map's fixed `platinum_secs` par length
/// (never from the player's elapsed time, preventing AFK farming).
pub fn base_course_xp(platinum_secs: f64) -> f64 {
    let par = platinum_secs.clamp(2.0, 600.0);
    (24.0 * par.powf(0.62)).clamp(35.0, 420.0)
}

/// Calculates XP and newly unlocked medals for a clean main-course completion.
pub fn calculate_course_xp(
    total_xp_before: u64,
    tier: u8,
    medal_times: MedalTimes,
    run_time_secs: f64,
    prev_best_medal: Option<Medal>,
    is_new_pb: bool,
    had_prior_completion: bool,
) -> XpAward {
    let clamped_tier = clamp_tier(tier);
    let tier_mult = tier_multiplier(clamped_tier);
    let base_xp = base_course_xp(medal_times.platinum_secs);

    let medal = medal_times.evaluate(run_time_secs);
    let medal_mult = medal.map_or(0.50, Medal::xp_multiplier);

    // Repeatable completion XP scales with map par length, difficulty tier, and medal speed scaler.
    let run_xp = (base_xp * tier_mult * medal_mult * 0.30)
        .round()
        .max(10.0) as u64;

    // One-time bounties for every medal threshold newly reached on this course.
    let mut newly_unlocked_medals = Vec::new();
    let mut medal_bounty_xp = 0u64;
    if let Some(earned) = medal {
        for m in Medal::ALL {
            if m <= earned && prev_best_medal.is_none_or(|prev| m > prev) {
                newly_unlocked_medals.push(m);
                medal_bounty_xp += (base_xp * tier_mult * m.bounty_multiplier()).round() as u64;
            }
        }
    }

    let platinum_just_unlocked = newly_unlocked_medals.contains(&Medal::Platinum);
    let best_medal_after = match (prev_best_medal, medal) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };

    let pb_bonus_xp = if is_new_pb && had_prior_completion {
        (base_xp * tier_mult * 0.35).round().max(15.0) as u64
    } else {
        0
    };

    let total_xp_gained = run_xp + medal_bounty_xp + pb_bonus_xp;
    let level_before = progress_from_xp(total_xp_before).level;
    let progress_after = progress_from_xp(total_xp_before.saturating_add(total_xp_gained));

    XpAward {
        medal,
        best_medal_after,
        newly_unlocked_medals,
        platinum_just_unlocked,
        run_xp,
        medal_bounty_xp,
        pb_bonus_xp,
        total_xp_gained,
        level_before,
        level_after: progress_after.level,
        progress_after,
        tier: clamped_tier,
        medal_times: Some(medal_times),
        is_bonus_track: false,
    }
}

/// Calculates XP for completing a bonus track (scaled by course difficulty tier + PB bonus).
pub fn calculate_bonus_xp(
    total_xp_before: u64,
    tier: u8,
    is_new_pb: bool,
    had_prior_completion: bool,
) -> XpAward {
    let clamped_tier = clamp_tier(tier);
    let tier_mult = tier_multiplier(clamped_tier);
    let run_xp = (55.0 * tier_mult).round().max(25.0) as u64;
    let pb_bonus_xp = if is_new_pb && had_prior_completion {
        (35.0 * tier_mult).round() as u64
    } else if !had_prior_completion {
        (90.0 * tier_mult).round() as u64
    } else {
        0
    };
    let total_xp_gained = run_xp + pb_bonus_xp;
    let level_before = progress_from_xp(total_xp_before).level;
    let progress_after = progress_from_xp(total_xp_before.saturating_add(total_xp_gained));

    XpAward {
        medal: None,
        best_medal_after: None,
        newly_unlocked_medals: Vec::new(),
        platinum_just_unlocked: false,
        run_xp,
        medal_bounty_xp: 0,
        pb_bonus_xp,
        total_xp_gained,
        level_before,
        level_after: progress_after.level,
        progress_after,
        tier: clamped_tier,
        medal_times: None,
        is_bonus_track: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_curve_bounds_0_to_100() {
        let p0 = progress_from_xp(0);
        assert_eq!(p0.level, 0);
        assert_eq!(p0.xp_into_level, 0);
        assert_eq!(p0.xp_for_next_level, 150);
        assert!(!p0.is_max_level);

        let p1 = progress_from_xp(150);
        assert_eq!(p1.level, 1);
        assert_eq!(p1.xp_into_level, 0);

        let max_req = total_xp_for_level(MAX_LEVEL);
        let p_almost = progress_from_xp(max_req - 1);
        assert_eq!(p_almost.level, 99);
        assert!(!p_almost.is_max_level);

        let p_max = progress_from_xp(max_req);
        assert_eq!(p_max.level, 100);
        assert!(p_max.is_max_level);
        assert_eq!(p_max.progress_frac, 1.0);

        let p_over = progress_from_xp(max_req + 999_999);
        assert_eq!(p_over.level, 100);
        assert!(p_over.is_max_level);
    }

    #[test]
    fn medals_scale_faster_runs_higher_and_hide_platinum() {
        let mt = MedalTimes::from_platinum(60.0);
        assert_eq!(mt.evaluate(59.5), Some(Medal::Platinum));
        assert_eq!(mt.evaluate(60.0), Some(Medal::Platinum));
        assert_eq!(mt.evaluate(75.0), Some(Medal::Gold));
        assert_eq!(mt.evaluate(100.0), Some(Medal::Silver));
        assert_eq!(mt.evaluate(140.0), Some(Medal::Bronze));
        assert_eq!(mt.evaluate(300.0), None);

        // Next visible target never leaks Platinum
        assert_eq!(mt.next_visible_target(None), Some((Medal::Bronze, mt.bronze_secs)));
        assert_eq!(mt.next_visible_target(Some(Medal::Bronze)), Some((Medal::Silver, mt.silver_secs)));
        assert_eq!(mt.next_visible_target(Some(Medal::Silver)), Some((Medal::Gold, mt.gold_secs)));
        assert_eq!(mt.next_visible_target(Some(Medal::Gold)), None);
        assert_eq!(mt.next_visible_target(Some(Medal::Platinum)), None);
    }

    #[test]
    fn faster_runs_and_higher_tiers_give_more_xp_never_afk_farmable() {
        let mt = MedalTimes::from_platinum(60.0);
        let slow_clear = calculate_course_xp(0, 1, mt, 600.0, None, true, false);
        let gold_clear = calculate_course_xp(0, 1, mt, 70.0, None, true, false);
        let plat_clear = calculate_course_xp(0, 1, mt, 58.0, None, true, false);
        let t4_gold = calculate_course_xp(0, 4, mt, 70.0, None, true, false);

        assert_eq!(slow_clear.medal, None);
        assert!(gold_clear.total_xp_gained > slow_clear.total_xp_gained * 5);
        assert!(plat_clear.total_xp_gained > gold_clear.total_xp_gained);
        assert!(plat_clear.platinum_just_unlocked);
        assert_eq!(
            gold_clear.newly_unlocked_medals,
            vec![Medal::Bronze, Medal::Silver, Medal::Gold]
        );
        assert!(t4_gold.total_xp_gained > gold_clear.total_xp_gained * 2);

        // Replaying at Gold does not re-award Bronze/Silver/Gold bounties
        let repeat_gold = calculate_course_xp(
            gold_clear.total_xp_gained,
            1,
            mt,
            71.0,
            Some(Medal::Gold),
            false,
            true,
        );
        assert_eq!(repeat_gold.medal_bounty_xp, 0);
        assert!(repeat_gold.newly_unlocked_medals.is_empty());
        assert!(repeat_gold.run_xp > 0);
    }
}
