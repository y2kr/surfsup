//! Course difficulty (Tier 1–6) & baseline medal-time resolver.
//!
//! Resolution priority:
//! 1. Explicit overrides (e.g. `.map` worldspawn `tier`/`platinum_time` or edited `.srff` manifest)
//! 2. Bundled community CS:S surf map catalog (KSF / SurfTimer canonical tiers + Platinum baselines)
//! 3. GameBanana submission text/tag tier extraction (during URL import)
//! 4. Automatic geometry / stage-layout fallback estimator for unknown BSPs

use crate::level::zones::{CourseZones, MapCourseType};
use crate::level::SolidBrush;
use crate::progression::{clamp_tier, MedalSource, MedalTimes};
use glam::Vec3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CourseDifficulty {
    pub tier: u8,
    pub medal_times: MedalTimes,
    pub medal_source: MedalSource,
}

#[derive(Debug, Clone, Copy)]
pub struct CatalogEntry {
    pub tier: u8,
    pub platinum_secs: f64,
}

/// Curated CS:S surf & SurfsUp built-in catalog: `(normalized_map_id, tier 1..=6, platinum_secs)`.
/// `platinum_secs` represents a hidden Trackmania-style Author/Platinum benchmark (~1.15–1.25x WR
/// for CS:S surf maps, and calibrated fast-run targets for built-in courses).
const KNOWN_MAPS: &[(&str, u8, f64)] = &[
    // ── SurfsUp built-in courses ─────────────────────────────────────────────────────────────────
    ("01_single_ramp", 1, 3.30),
    ("02_switchback", 1, 6.40),
    ("03_airstrafe_tutorial", 1, 7.10),
    // ── Tier 1 (Novice) CS:S surf classics ───────────────────────────────────────────────────────
    ("surf_kitsune", 1, 62.0),
    ("surf_beginner", 1, 68.0),
    ("surf_beginner2", 1, 66.0),
    ("surf_greatriver_2015", 1, 36.0),
    ("surf_greatriver_xdre4m", 1, 38.0),
    ("surf_greatriver", 1, 34.0),
    ("surf_utopia", 1, 58.0),
    ("surf_utopia_v3", 1, 58.0),
    ("surf_utopia_njv", 1, 58.0),
    ("surf_mesa", 1, 48.0),
    ("surf_mesa_revo", 1, 52.0),
    ("surf_aircontrol", 1, 36.0),
    ("surf_rebel_resistance", 1, 55.0),
    ("surf_lullaby", 1, 54.0),
    ("surf_derpis", 1, 48.0),
    ("surf_aweles", 1, 38.0),
    ("surf_borderlands", 1, 52.0),
    ("surf_forbidden_ways", 1, 56.0),
    ("surf_lux", 1, 55.0),
    ("surf_summer", 1, 50.0),
    ("surf_waterworks", 1, 46.0),
    ("surf_prelude", 1, 50.0),
    ("surf_minuet", 1, 48.0),
    ("surf_how2surf", 1, 75.0),
    ("surf_simpsons_go", 1, 58.0),
    ("surf_trance", 1, 46.0),
    ("surf_reprise", 1, 44.0),
    ("surf_lore", 1, 52.0),
    ("surf_classics", 1, 65.0),
    ("surf_classics2", 1, 68.0),
    ("surf_and_destroy", 1, 48.0),
    ("surf_butter", 1, 45.0),
    ("surf_leet_xl_beta7z", 1, 42.0),
    ("surf_ny_momentum", 1, 48.0),
    ("surf_fruits", 1, 65.0),
    ("surf_fruits2", 1, 72.0),
    ("surf_akai", 1, 42.0),
    ("surf_pox", 1, 44.0),
    ("surf_funhouse", 1, 48.0),
    ("surf_mom", 1, 54.0),
    ("surf_newbie", 1, 64.0),
    ("surf_oasis", 1, 52.0),
    ("surf_prime_time", 1, 46.0),
    ("surf_rebel_scaz", 1, 52.0),
    ("surf_year3000", 1, 48.0),
    // ── Tier 2 (Easy) ────────────────────────────────────────────────────────────────────────────
    ("surf_rookie", 2, 115.0),
    ("surf_mesa_aether", 2, 54.0),
    ("surf_ace", 2, 52.0),
    ("surf_nyx", 2, 58.0),
    ("surf_island", 2, 55.0),
    ("surf_rainbow", 2, 62.0),
    ("surf_sunnyhappylove", 2, 68.0),
    ("surf_vegetables", 2, 54.0),
    ("surf_lessons", 2, 50.0),
    ("surf_elysium", 2, 64.0),
    ("surf_elysium2", 2, 68.0),
    ("surf_elysium3", 2, 74.0),
    ("surf_color", 2, 52.0),
    ("surf_krow10", 2, 58.0),
    ("surf_delusional", 2, 60.0),
    ("surf_not_so_zen", 2, 55.0),
    ("surf_zen", 2, 52.0),
    ("surf_ethereal", 2, 60.0),
    ("surf_olympics", 2, 78.0),
    ("surf_horizon", 2, 58.0),
    ("surf_whiteout", 2, 56.0),
    ("surf_pantheon", 2, 58.0),
    ("surf_eclipse", 2, 56.0),
    ("surf_happyhands", 2, 64.0),
    ("surf_network2008", 2, 55.0),
    ("surf_network_2009", 2, 62.0),
    ("surf_cubic", 2, 65.0),
    ("surf_beyer", 2, 55.0),
    ("surf_beyer2", 2, 60.0),
    ("surf_overgrowth", 2, 62.0),
    ("surf_overgrowth2", 2, 68.0),
    ("surf_sundown", 2, 56.0),
    ("surf_amplitude_apex", 2, 54.0),
    ("surf_amplitude_encore", 2, 58.0),
    ("surf_amplitude_light", 2, 52.0),
    ("surf_ascent", 2, 58.0),
    ("surf_atlas", 2, 62.0),
    ("surf_aurora", 2, 60.0),
    ("surf_bork_nbv", 2, 56.0),
    ("surf_canisius", 2, 54.0),
    ("surf_canisius2", 2, 58.0),
    ("surf_colours", 2, 62.0),
    ("surf_depressing", 2, 56.0),
    ("surf_elites", 2, 64.0),
    ("surf_fathom", 2, 58.0),
    ("surf_glasgow", 2, 60.0),
    ("surf_globalchaos", 2, 64.0),
    ("surf_halloween", 2, 60.0),
    ("surf_inspire", 2, 58.0),
    ("surf_kloakk", 2, 54.0),
    ("surf_lazarus", 2, 60.0),
    ("surf_milkyway", 2, 62.0),
    ("surf_nikolo", 2, 58.0),
    ("surf_palette", 2, 64.0),
    ("surf_presmon_lite", 2, 58.0),
    ("surf_ravine", 2, 56.0),
    ("surf_rookie_fix", 2, 115.0),
    ("surf_singletons", 2, 58.0),
    ("surf_tomb_redone", 2, 52.0),
    ("surf_water_run", 2, 54.0),
    // ── Tier 3 (Intermediate) ────────────────────────────────────────────────────────────────────
    ("surf_mesa_mine", 3, 62.0),
    ("surf_omnibus", 3, 66.0),
    ("surf_kitsune2", 3, 115.0),
    ("surf_cyberwave", 3, 68.0),
    ("surf_artifex", 3, 62.0),
    ("surf_boondocks", 3, 64.0),
    ("surf_calycate", 3, 58.0),
    ("surf_calycate2", 3, 65.0),
    ("surf_cataclysm", 3, 60.0),
    ("surf_dusk", 3, 58.0),
    ("surf_exocube", 3, 66.0),
    ("surf_forgotten", 3, 72.0),
    ("surf_froots", 3, 70.0),
    ("surf_graphia", 3, 60.0),
    ("surf_heaven", 3, 58.0),
    ("surf_imex", 3, 64.0),
    ("surf_ing", 3, 62.0),
    ("surf_inrage", 3, 64.0),
    ("surf_jaqen", 3, 62.0),
    ("surf_liberation", 3, 65.0),
    ("surf_liberation2", 3, 70.0),
    ("surf_lt_omnific", 3, 125.0),
    ("surf_molstration", 3, 58.0),
    ("surf_morbid", 3, 62.0),
    ("surf_neo", 3, 60.0),
    ("surf_nexus", 3, 62.0),
    ("surf_nouveau", 3, 65.0),
    ("surf_ny_advance", 3, 70.0),
    ("surf_odyssey", 3, 68.0),
    ("surf_oma", 3, 55.0),
    ("surf_portal_game4", 3, 74.0),
    ("surf_proximity", 3, 65.0),
    ("surf_qlimax_q", 3, 68.0),
    ("surf_quattro", 3, 58.0),
    ("surf_sandman", 3, 64.0),
    ("surf_sensation", 3, 62.0),
    ("surf_spacejam", 3, 64.0),
    ("surf_torque", 3, 66.0),
    ("surf_torque2", 3, 70.0),
    ("surf_valpect", 3, 62.0),
    ("surf_velocity", 3, 65.0),
    ("surf_zephyr", 3, 62.0),
    ("surf_2012", 3, 64.0),
    ("surf_3", 3, 60.0),
    ("surf_aether_lite", 3, 62.0),
    ("surf_amateur", 3, 66.0),
    ("surf_angst", 3, 64.0),
    ("surf_b_r_o_x_x_x", 3, 68.0),
    ("surf_beyer_fix", 3, 55.0),
    ("surf_bob", 3, 60.0),
    ("surf_calamity", 3, 65.0),
    ("surf_calamity2", 3, 68.0),
    ("surf_canyon", 3, 62.0),
    ("surf_concretejungle", 3, 64.0),
    ("surf_cram", 3, 58.0),
    ("surf_creation", 3, 66.0),
    ("surf_diminsion", 3, 64.0),
    ("surf_elements", 3, 68.0),
    ("surf_ember", 3, 64.0),
    ("surf_entropy_hardmode", 3, 70.0),
    ("surf_fortum", 3, 66.0),
    ("surf_furry", 3, 64.0),
    ("surf_gold", 3, 60.0),
    ("surf_hades", 3, 68.0),
    ("surf_harmony", 3, 62.0),
    ("surf_injection_njv", 3, 66.0),
    ("surf_kawaii_lite", 3, 64.0),
    ("surf_lament", 3, 66.0),
    ("surf_life_of_duck", 3, 64.0),
    ("surf_lighthouse", 3, 66.0),
    ("surf_lithium", 3, 68.0),
    ("surf_mansion", 3, 62.0),
    ("surf_marble", 3, 64.0),
    ("surf_neon_dream", 3, 66.0),
    ("surf_ny_platinum", 3, 68.0),
    ("surf_obsidian", 3, 66.0),
    ("surf_paradise", 3, 64.0),
    ("surf_psi", 3, 66.0),
    ("surf_relict", 3, 68.0),
    ("surf_sanding", 3, 62.0),
    ("surf_scoria", 3, 66.0),
    ("surf_skyages", 3, 64.0),
    ("surf_solstice", 3, 68.0),
    ("surf_synthwave", 3, 66.0),
    ("surf_tensile", 3, 64.0),
    ("surf_tron", 3, 62.0),
    ("surf_ultimatum_lite", 3, 68.0),
    ("surf_vdl_training_lite", 3, 62.0),
    // ── Tier 4 (Hard) ────────────────────────────────────────────────────────────────────────────
    ("surf_aether", 4, 72.0),
    ("surf_artillery", 4, 68.0),
    ("surf_asrown", 4, 65.0),
    ("surf_blackout", 4, 72.0),
    ("surf_catalyst", 4, 70.0),
    ("surf_catalyst2", 4, 75.0),
    ("surf_commune_too", 4, 78.0),
    ("surf_conserve", 4, 66.0),
    ("surf_deceptive", 4, 70.0),
    ("surf_dynasty", 4, 72.0),
    ("surf_exurbia", 4, 68.0),
    ("surf_fast", 4, 52.0),
    ("surf_faint", 4, 72.0),
    ("surf_frequency", 4, 68.0),
    ("surf_gurus", 4, 75.0),
    ("surf_impact", 4, 68.0),
    ("surf_infected", 4, 72.0),
    ("surf_injection", 4, 70.0),
    ("surf_jenocide", 4, 74.0),
    ("surf_kawaii", 4, 72.0),
    ("surf_legendary", 4, 75.0),
    ("surf_looksmodern", 4, 72.0),
    ("surf_mellow", 4, 66.0),
    ("surf_metalwall", 4, 68.0),
    ("surf_mynah", 4, 70.0),
    ("surf_nautilus", 4, 74.0),
    ("surf_neoplasma", 4, 72.0),
    ("surf_ny_superhappiest", 4, 82.0),
    ("surf_orca", 4, 68.0),
    ("surf_paradigm", 4, 72.0),
    ("surf_prosaic", 4, 70.0),
    ("surf_purgatory", 4, 76.0),
    ("surf_quasar", 4, 72.0),
    ("surf_rands", 4, 70.0),
    ("surf_refraxis", 4, 74.0),
    ("surf_salient", 4, 72.0),
    ("surf_salient2", 4, 76.0),
    ("surf_savant_njv", 4, 74.0),
    ("surf_seaworld", 4, 76.0),
    ("surf_sippysip", 4, 68.0),
    ("surf_skill8", 4, 74.0),
    ("surf_slob", 4, 72.0),
    ("surf_smaragd", 4, 70.0),
    ("surf_stick", 4, 68.0),
    ("surf_stonework", 4, 72.0),
    ("surf_syria", 4, 76.0),
    ("surf_tendies", 4, 68.0),
    ("surf_tronic", 4, 72.0),
    ("surf_unusual", 4, 70.0),
    ("surf_val", 4, 72.0),
    ("surf_vortex", 4, 74.0),
    ("surf_whoknows", 4, 72.0),
    ("surf_wood", 4, 68.0),
    // ── Tier 5 (Expert) ──────────────────────────────────────────────────────────────────────────
    ("surf_666", 5, 85.0),
    ("surf_abhorrence", 5, 82.0),
    ("surf_abyss", 5, 86.0),
    ("surf_adtr", 5, 84.0),
    ("surf_amber", 5, 80.0),
    ("surf_antimatter", 5, 85.0),
    ("surf_apollon", 5, 84.0),
    ("surf_ataque", 5, 86.0),
    ("surf_auroria", 5, 88.0),
    ("surf_benediction", 5, 84.0),
    ("surf_blackside", 5, 82.0),
    ("surf_bluewinter", 5, 80.0),
    ("surf_christmas", 5, 84.0),
    ("surf_classics3", 5, 86.0),
    ("surf_compulsive", 5, 82.0),
    ("surf_coralis", 5, 85.0),
    ("surf_dionysus", 5, 86.0),
    ("surf_disneyland", 5, 88.0),
    ("surf_diverge", 5, 82.0),
    ("surf_euphoria", 5, 86.0),
    ("surf_finesse", 5, 82.0),
    ("surf_flyin_fortress", 5, 88.0),
    ("surf_goldarn", 5, 84.0),
    ("surf_happyhands2", 5, 85.0),
    ("surf_happyhands3", 5, 88.0),
    ("surf_happyhands4", 5, 90.0),
    ("surf_hyper", 5, 82.0),
    ("surf_illumination", 5, 86.0),
    ("surf_insignia", 5, 84.0),
    ("surf_junglespic", 5, 86.0),
    ("surf_kalium", 5, 84.0),
    ("surf_loentra", 5, 86.0),
    ("surf_magic", 5, 84.0),
    ("surf_meme", 5, 82.0),
    ("surf_monolith", 5, 88.0),
    ("surf_nemesis", 5, 86.0),
    ("surf_oompa", 5, 84.0),
    ("surf_overcast", 5, 85.0),
    ("surf_perforated", 5, 84.0),
    ("surf_plaguelands", 5, 88.0),
    ("surf_polygon", 5, 84.0),
    ("surf_presmon", 5, 85.0),
    ("surf_psykopat", 5, 86.0),
    ("surf_quantum", 5, 85.0),
    ("surf_s_t_a_t_i_o_n", 5, 88.0),
    ("surf_sc_essence", 5, 86.0),
    ("surf_sentient", 5, 84.0),
    ("surf_shady", 5, 84.0),
    ("surf_sinister", 5, 90.0),
    ("surf_sinister2", 5, 92.0),
    ("surf_sinsane", 5, 95.0),
    ("surf_smeg", 5, 84.0),
    ("surf_spectrum", 5, 86.0),
    ("surf_stages", 5, 90.0),
    ("surf_the_gloaming", 5, 88.0),
    ("surf_timewarp", 5, 86.0),
    ("surf_ultimatum", 5, 88.0),
    ("surf_undergrowth", 5, 85.0),
    ("surf_unholy", 5, 86.0),
    ("surf_valkyrie", 5, 88.0),
    ("surf_vdl_training", 5, 84.0),
    ("surf_wazor", 5, 85.0),
    ("surf_yeet", 5, 82.0),
    // ── Tier 6 (Master) ──────────────────────────────────────────────────────────────────────────
    ("surf_sinister_evil", 6, 105.0),
    ("surf_sinsane_ksf", 6, 115.0),
    ("surf_royal", 6, 108.0),
    ("surf_christmas2", 6, 102.0),
    ("surf_goliath", 6, 110.0),
    ("surf_infamous", 6, 104.0),
    ("surf_insomnia", 6, 106.0),
    ("surf_lt_unicorn", 6, 118.0),
    ("surf_map_h", 6, 105.0),
    ("surf_nightmare", 6, 108.0),
    ("surf_not_so_sinister", 6, 100.0),
    ("surf_placid", 6, 102.0),
    ("surf_pure", 6, 104.0),
    ("surf_qlimax", 6, 106.0),
    ("surf_quack", 6, 102.0),
    ("surf_ragequit", 6, 108.0),
    ("surf_savant", 6, 104.0),
    ("surf_skill8_h", 6, 108.0),
    ("surf_skynet", 6, 105.0),
    ("surf_strafing", 6, 102.0),
    ("surf_symphony", 6, 110.0),
    ("surf_thembria", 6, 112.0),
    ("surf_trinity", 6, 106.0),
    ("surf_void", 6, 108.0),
    ("surf_y", 6, 104.0),
    ("surf_zeus", 6, 110.0),
];

/// Looks up a map in the bundled CS:S surf + built-in catalog.
/// Matches exact lowercase ID first, then strips common community release suffixes
/// (`_ksf`, `_njv`, `_v1_1`, `_final`, `_fix`, `_e`, `_b3`, `_rc2`, etc.).
pub fn lookup_known_map(map_id: &str) -> Option<CatalogEntry> {
    let lc = map_id.trim().to_ascii_lowercase();
    if lc.is_empty() {
        return None;
    }
    if let Some(&(_, tier, platinum_secs)) = KNOWN_MAPS.iter().find(|&&(id, _, _)| id == lc) {
        return Some(CatalogEntry {
            tier,
            platinum_secs,
        });
    }

    let stripped = strip_release_suffixes(&lc);
    if stripped != lc {
        if let Some(&(_, tier, platinum_secs)) =
            KNOWN_MAPS.iter().find(|&&(id, _, _)| id == stripped)
        {
            return Some(CatalogEntry {
                tier,
                platinum_secs,
            });
        }
    }
    None
}

fn strip_release_suffixes(id: &str) -> String {
    let mut cur = id.trim_end_matches('_').to_string();
    loop {
        let before = cur.clone();
        // Strip known trailing tags
        for suffix in [
            "_ksf", "_njv", "_fix", "_final", "_css", "_csgo", "_go", "_v1p", "_e", "_h",
        ] {
            if let Some(s) = cur.strip_suffix(suffix) {
                if !s.is_empty() {
                    cur = s.to_string();
                }
            }
        }
        // Strip trailing version tokens like `_v1`, `_v1_1`, `_v2_3`, `_b3`, `_rc2`, `_beta5`
        if let Some(pos) = cur.rfind('_') {
            let tail = &cur[pos + 1..];
            let is_ver_num = !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit());
            let is_ver_tag = (tail.starts_with('v')
                || tail.starts_with('b')
                || tail.starts_with("rc")
                || tail.starts_with("beta"))
                && tail
                    .trim_start_matches("beta")
                    .trim_start_matches("rc")
                    .trim_start_matches(['v', 'b'])
                    .chars()
                    .all(|c| c.is_ascii_digit())
                && tail.chars().any(|c| c.is_ascii_digit());
            // Only strip pure digit tails when preceded by `_v<digits>` (e.g. `surf_greatriver_2015_v1_1`)
            let prev_is_v = is_ver_num
                && cur[..pos]
                    .rsplit('_')
                    .next()
                    .is_some_and(|p| p.starts_with('v') && p[1..].chars().all(|c| c.is_ascii_digit()) && p.len() > 1);
            if (is_ver_tag || prev_is_v) && pos > 0 {
                cur.truncate(pos);
            }
        }
        if cur == before {
            break;
        }
    }
    cur
}

/// Extracts a CS:S surf difficulty tier (1..=6) from GameBanana API v11 `ProfilePage` JSON
/// by inspecting `_sName`, `_sDescription`, `_sText`, and `_aTags`.
pub fn parse_tier_from_gamebanana(meta: &serde_json::Value) -> Option<u8> {
    if let Some(name) = meta.get("_sName").and_then(|v| v.as_str()) {
        if let Some(t) = parse_tier_from_text(name) {
            return Some(t);
        }
    }
    if let Some(tags) = meta.get("_aTags").and_then(|v| v.as_array()) {
        for tag in tags {
            let s = tag
                .as_str()
                .or_else(|| tag.get("_sTitle").and_then(|v| v.as_str()))
                .or_else(|| tag.get("_sValue").and_then(|v| v.as_str()));
            if let Some(text) = s {
                if let Some(t) = parse_tier_from_text(text) {
                    return Some(t);
                }
            }
        }
    }
    if let Some(desc) = meta.get("_sDescription").and_then(|v| v.as_str()) {
        if let Some(t) = parse_tier_from_text(desc) {
            return Some(t);
        }
    }
    if let Some(body) = meta.get("_sText").and_then(|v| v.as_str()) {
        if let Some(t) = parse_tier_from_text(body) {
            return Some(t);
        }
    }
    None
}

/// Parses unambiguous surf tier indicators from free-form text (e.g. `"Tier 3"`, `"Tier: 4"`,
/// `"[T2]"`, `"(T5)"`, `"T3 Linear"`).
pub fn parse_tier_from_text(raw: &str) -> Option<u8> {
    let lc = raw.to_ascii_lowercase();
    let bytes = lc.as_bytes();

    // 1. Explicit "tier <1-6>" / "tier:<1-6>" / "tier-<1-6>" / "tier<1-6>"
    let mut idx = 0;
    while let Some(rel) = lc[idx..].find("tier") {
        let pos = idx + rel;
        let prev_ok = pos == 0 || !bytes[pos - 1].is_ascii_alphanumeric();
        let after = pos + 4;
        if prev_ok && after < bytes.len() {
            let mut j = after;
            while j < bytes.len()
                && matches!(bytes[j], b' ' | b':' | b'-' | b'_' | b'=' | b'#' | b'\t')
            {
                j += 1;
            }
            if j < bytes.len() && (b'1'..=b'6').contains(&bytes[j]) {
                let next_ok = j + 1 >= bytes.len() || !bytes[j + 1].is_ascii_alphanumeric();
                if next_ok {
                    return Some(bytes[j] - b'0');
                }
            }
        }
        idx = after;
    }

    // 2. Shorthand standalone token `t1`..`t6` (e.g. `[T3]`, `(T2)`, `surf_foo T4`)
    for token in lc.split(|c: char| !c.is_ascii_alphanumeric()) {
        if token.len() == 2 {
            let b = token.as_bytes();
            if b[0] == b't' && (b'1'..=b'6').contains(&b[1]) {
                return Some(b[1] - b'0');
            }
        }
    }

    None
}

/// Estimates baseline `MedalTimes` automatically for unknown imported maps using their
/// zone structure, stage count, and spatial span.
pub fn estimate_medal_times(
    zones: &CourseZones,
    solid_brushes: &[SolidBrush],
    tier: u8,
) -> MedalTimes {
    let clamped_tier = clamp_tier(tier);
    let stage_count = zones.stages.len() as u32;

    if zones.map_type == MapCourseType::Staged && stage_count >= 2 {
        // Typical CS:S surf stage runs ~5.5–8.5s at Platinum pace depending on tier.
        let secs_per_stage = 5.8 + 0.9 * (clamped_tier.saturating_sub(1) as f64);
        let stage_est = stage_count as f64 * secs_per_stage;
        return MedalTimes::from_platinum(stage_est.clamp(12.0, 240.0));
    }

    // Linear course: estimate from start -> finish span (or world bounding box if unzoned)
    let start_pos = zones
        .start_zones
        .first()
        .map(|z| z.center())
        .unwrap_or_else(|| Vec3::from_array(zones.spawn_origin));

    let path_dist: f64 = if !zones.stages.is_empty() {
        let mut dist = 0.0f64;
        let mut prev = start_pos;
        for st in &zones.stages {
            let p = Vec3::from_array(st.respawn_origin);
            dist += prev.distance(p) as f64;
            prev = p;
        }
        if let Some(fin) = zones.finish_zones.first() {
            dist += prev.distance(fin.center()) as f64;
        }
        dist
    } else if let Some(fin) = zones.finish_zones.first() {
        // Actual surf path arcs around ramps, typically ~1.25x straight-line distance.
        (start_pos.distance(fin.center()) as f64) * 1.25
    } else if !solid_brushes.is_empty() {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for b in solid_brushes {
            min = min.min(b.bounds.min);
            max = max.max(b.bounds.max);
        }
        (min.distance(max) as f64) * 0.85
    } else {
        36_000.0
    };

    // Average surf speed scales slightly with difficulty tier (~820 u/s T1 -> ~1020 u/s T6).
    let avg_speed = 820.0 + 40.0 * (clamped_tier.saturating_sub(1) as f64);
    let est = (path_dist / avg_speed).clamp(3.0, 240.0);
    MedalTimes::from_platinum(est)
}

/// Fast fallback estimate when only manifest metadata (`stage_count`, `map_type`) is available
/// (e.g. during Course Select discovery of legacy `.srff` files without unpacking geometry).
pub fn estimate_medal_times_from_counts(
    map_type: MapCourseType,
    stage_count: u32,
    tier: u8,
) -> MedalTimes {
    let clamped_tier = clamp_tier(tier);
    if map_type == MapCourseType::Staged && stage_count >= 2 {
        let secs_per_stage = 5.8 + 0.9 * (clamped_tier.saturating_sub(1) as f64);
        MedalTimes::from_platinum((stage_count as f64 * secs_per_stage).clamp(12.0, 240.0))
    } else {
        let base = 42.0 + 7.0 * (clamped_tier.saturating_sub(1) as f64);
        MedalTimes::from_platinum(base)
    }
}

/// Resolves canonical `CourseDifficulty` (tier + medal times + provenance source).
pub fn resolve_course_difficulty(
    map_id: &str,
    override_tier: Option<u8>,
    override_platinum_secs: Option<f64>,
    zones: Option<&CourseZones>,
    solid_brushes: &[SolidBrush],
    fallback_map_type: MapCourseType,
    fallback_stage_count: u32,
) -> CourseDifficulty {
    let catalog = lookup_known_map(map_id);

    let default_heuristic_tier = if fallback_stage_count >= 14 { 2 } else { 1 };
    let tier = clamp_tier(
        override_tier
            .or_else(|| catalog.map(|c| c.tier))
            .unwrap_or(default_heuristic_tier),
    );

    if let Some(p) = override_platinum_secs.filter(|p| p.is_finite() && *p > 0.0) {
        return CourseDifficulty {
            tier,
            medal_times: MedalTimes::from_platinum(p),
            medal_source: MedalSource::Custom,
        };
    }

    if let Some(entry) = catalog {
        return CourseDifficulty {
            tier,
            medal_times: MedalTimes::from_platinum(entry.platinum_secs),
            medal_source: MedalSource::Curated,
        };
    }

    let medal_times = if let Some(z) = zones {
        estimate_medal_times(z, solid_brushes, tier)
    } else {
        estimate_medal_times_from_counts(fallback_map_type, fallback_stage_count, tier)
    };

    CourseDifficulty {
        tier,
        medal_times,
        medal_source: MedalSource::Estimated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_matches_exact_and_versioned_ids() {
        let kitsune = lookup_known_map("surf_kitsune").expect("kitsune in catalog");
        assert_eq!(kitsune.tier, 1);

        let rookie = lookup_known_map("surf_rookie").expect("rookie in catalog");
        assert_eq!(rookie.tier, 2);

        let gr = lookup_known_map("surf_greatriver_2015_v1_1").expect("greatriver suffix strip");
        assert_eq!(gr.tier, 1);
        assert!((gr.platinum_secs - 36.0).abs() < 1e-6);

        let utopia = lookup_known_map("surf_utopia_ksf").expect("utopia suffix strip");
        assert_eq!(utopia.tier, 1);
    }

    #[test]
    fn gamebanana_text_tier_parsing() {
        assert_eq!(parse_tier_from_text("surf_flow - Tier 3 | Linear"), Some(3));
        assert_eq!(parse_tier_from_text("surf_bonkers [T2]"), Some(2));
        assert_eq!(parse_tier_from_text("Difficulty: Tier: 5 (6 stages)"), Some(5));
        assert_eq!(parse_tier_from_text("A fun surf map with neon ramps"), None);
        // Should not false-positive on words like "at10" or "part2"
        assert_eq!(parse_tier_from_text("part2 of my map"), None);
    }
}
