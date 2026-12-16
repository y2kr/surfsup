use crate::config::{BindAction, HudSettings, Keybinds, MenuTheme};
use crate::game::tutorial::{Cue, Guide};
use crate::game::{HudSnapshot, KeyVisualState, RunPhase};
use crate::level::Lesson;
use crate::physics::constants::SV_MAXVELOCITY;
use crate::progression::{tier_short_label, Medal};
use crate::ui::fx_tags::fx;
use crate::ui::theme::ThemePalette;
use crate::ui::{format_delta, format_short_time, format_surf_time, medal_color, tier_color};
use rune::tok::{radius, TextStyle};
use rune::{effect, Color, El, col, el, row, text};

const FONT_TIMER: TextStyle = TextStyle::new(28.0, 700.0).mono();
const FONT_SPEED: TextStyle = TextStyle::new(34.0, 700.0).mono();
const FONT_HUD_TAG: TextStyle = TextStyle::new(10.0, 600.0).mono().tracking(0.8);
const FONT_HUD_META: TextStyle = TextStyle::new(11.5, 500.0).mono();
const FONT_KEY: TextStyle = TextStyle::new(11.0, 700.0).mono();
const FONT_FINISH_TIME: TextStyle = TextStyle::new(36.0, 700.0).mono();

#[inline]
fn hud_bg(p: ThemePalette) -> Color {
    if p.hud_blur > 0.0 {
        Color::srgba_u8(10, 15, 24, 152)
    } else {
        Color::srgba_u8(12, 15, 21, 204)
    }
}
#[inline]
fn hud_border(p: ThemePalette) -> Color {
    if p.theme == MenuTheme::RetroDither {
        p.border_strong
    } else {
        Color::srgba_u8(255, 255, 255, 42)
    }
}
#[inline]
fn hud_text() -> Color { Color::srgb_u8(244, 246, 250) }
#[inline]
fn hud_muted() -> Color { Color::srgb_u8(156, 170, 190) }

#[inline]
fn style_hud_card(mut card: El, r: f32, p: ThemePalette, hair: f32) -> El {
    let rad = if p.radius_card == 0.0 { 0.0 } else { r };
    card = card
        .radius(rad)
        .fill(hud_bg(p))
        .border(p.stroke(hair), hud_border(p));
    if p.continuous_corners && rad > 0.0 {
        card = card.continuous_corners();
    }
    if p.hud_blur > 0.0 {
        card = card.backdrop_blur(p.hud_blur);
    }
    if p.theme == MenuTheme::LiquidMetal {
        card = card.child(
            effect(fx::LIQUID_METAL)
                .key("hud-metal-rim")
                .effect_data([0.0, 1.8, 0.55, 0.0])
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(rad)
                .inert(),
        );
    }
    card
}

fn lesson_hud(guide: Guide, kb: &Keybinds, p: ThemePalette, hair: f32) -> (El, El) {
    let forward = kb.display(BindAction::MoveForward);
    let left = kb.display(BindAction::MoveLeft);
    let right = kb.display(BindAction::MoveRight);
    let jump = kb.display(if kb.get(BindAction::Jump).is_some() {
        BindAction::Jump
    } else {
        BindAction::JumpAlt
    });
    let (title, motion, tip) = match guide.lesson {
        Lesson::Coast => (
            "1 / 4    CARRY YOUR SPEED",
            format!("Let go of [{forward}] in the air."),
            "Momentum carries you across the gap.",
        ),
        Lesson::Left => (
            "2 / 4    CURVE LEFT",
            format!("Release [{forward}]. Hold [{left}] and move the mouse left."),
            "Sweep smoothly toward the blue gate.",
        ),
        Lesson::Right => (
            "3 / 4    CURVE RIGHT",
            format!("Release [{forward}]. Hold [{right}] and move the mouse right."),
            "Matching the key and turn adds speed.",
        ),
        Lesson::Switch => (
            "4 / 4    SWITCH SIDES",
            format!("Release [{forward}]. Start with [{left}] and turn left. At the top, switch to [{right}] and turn right."),
            "Change key and mouse direction together.",
        ),
    };
    let line = |s: String, color| text(s).w_full().wrap().font(FONT_HUD_META).color(color);
    let briefing = style_hud_card(
        col().key("lesson-card").w_full().padding(14.0).gap(6.0),
        radius::MD, p, hair,
    )
    .child(text(title).font(FONT_HUD_TAG).color(match guide.lesson {
        Lesson::Coast => Color::srgb_u8(91, 245, 187),
        Lesson::Left => Color::srgb_u8(84, 223, 255),
        Lesson::Right => Color::srgb_u8(255, 146, 105),
        Lesson::Switch => Color::srgb_u8(255, 211, 74),
    }))
    .child(line(format!("Run straight with [{forward}]. Tap [{jump}] on the white strip."), hud_text()))
    .child(line(motion, hud_text()))
    .child(line(tip.to_owned(), hud_muted()));

    let cue = match guide.cue {
        Cue::Ready if guide.lesson == Lesson::Coast => format!("[{forward}]  Run to the white strip"),
        Cue::Ready => format!("Nice landing!  [{forward}]  Run straight"),
        Cue::Jump => format!("[{jump}]  Jump now"),
        Cue::ReleaseForward => format!("Let go of [{forward}] in the air"),
        Cue::Coast => "Let your momentum carry you".into(),
        Cue::Left => format!("[{left}]  +  Move mouse left"),
        Cue::Right => format!("[{right}]  +  Move mouse right"),
        Cue::OnTarget => "Good turn! Follow the markers".into(),
        Cue::MissedJump => format!("Tap [{jump}] before leaving the edge"),
        Cue::JumpedEarly => "Too early! Wait for the white strip".into(),
        Cue::MissedLanding if guide.lesson == Lesson::Coast => "Run straight and jump closer to the edge".into(),
        Cue::MissedLanding => "Try a gentler arc toward the gate".into(),
        Cue::MissedTurn if guide.lesson == Lesson::Right => format!("After jumping, hold [{right}] and turn right together"),
        Cue::MissedTurn => format!("After jumping, hold [{left}] and turn left together"),
        Cue::MissedSwitch => format!("At the top, switch to [{right}] and turn right"),
    };
    let prompt = col()
        .key("lesson-prompt")
        .absolute(0.0, 0.0)
        .w_full()
        .h_frac(0.5)
        .justify_end()
        .items_center()
        .pb(64.0)
        .child(
            style_hud_card(el().px(16.0).py(9.0), radius::MD, p, hair)
                .child(text(cue).font(TextStyle::new(15.0, 700.0)).color(hud_text())),
        );
    (briefing, prompt)
}

pub fn hud_view(
    snap: &HudSnapshot,
    cfg: &HudSettings,
    kb: &Keybinds,
    p: ThemePalette,
    hair: f32,
    dimmed: bool,
) -> El {
    let mut layer = el()
        .key("hud-layer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .inert();

    if dimmed {
        layer = layer.opacity(0.35);
    }

    // Center minimalist crosshair
    if cfg.show_crosshair && !dimmed {
        layer = layer.child(
            el()
                .key("crosshair-wrap")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .child(
                    el()
                        .key("xhair-h")
                        .size(12.0, 2.0)
                        .fill(Color::WHITE.alpha(0.85)),
                ),
        );
        layer = layer.child(
            el()
                .key("crosshair-wrap-v")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .child(
                    el()
                        .key("xhair-v")
                        .size(2.0, 12.0)
                        .fill(Color::WHITE.alpha(0.85)),
                ),
        );
    }

    // Top row: Surf Guide (left) | Timer & Zone Badge (center) | FPS (right)
    // Keep the timer centred without reserving two guide-width columns in a narrow preview.
    let side = |key: &'static str| {
        let column = col().key(key);
        if snap.tutorial.is_some() || cfg.show_surf_guide {
            column.w(285.0)
        } else {
            column.w(0.0).min_w(0.0).grow(1.0)
        }
    };
    let mut top_left = side("hud-top-left");
    if let Some(guide) = snap.tutorial {
        if snap.phase != RunPhase::Finished {
            let (briefing, prompt) = lesson_hud(guide, kb, p, hair);
            top_left = top_left.child(briefing);
            layer = layer.child(prompt);
        }
    } else if cfg.show_surf_guide {
        let left_k = kb.display(BindAction::MoveLeft);
        let right_k = kb.display(BindAction::MoveRight);
        let fwd_k = kb.display(BindAction::MoveForward);
        let jump_k = kb.display(BindAction::Jump);
        let restart_k = kb.display(BindAction::Restart);
        let save_cp_k = kb.display(BindAction::SaveCheckpoint);
        let load_cp_k = kb.display(BindAction::LoadCheckpoint);
        let courses_k = kb.display(BindAction::CourseSelect);
        let pause_k = kb.display(BindAction::Pause);
        let cp_line = if snap.has_checkpoint {
            format!("[{save_cp_k}] save cp • [{load_cp_k}] load cp (saved)")
        } else {
            format!("[{save_cp_k}] save cp • [{load_cp_k}] load cp")
        };
        let shortcuts = if snap.stage_label.is_some() {
            let retry = if kb.get(BindAction::Restart).is_some_and(|b| b.is_scroll()) {
                format!("[{restart_k}] retry stage")
            } else {
                format!("Tap [{restart_k}] for stage • Hold for map")
            };
            format!("{retry}\n{cp_line}\n[{jump_k}] bhop • [{courses_k}] courses • [F6] zones • [{pause_k}] menu")
        } else {
            format!("[{jump_k}] bhop • [{restart_k}] restart • [{courses_k}] courses • [F6] zones\n{cp_line}")
        };
        top_left = top_left.child(
            style_hud_card(
                col().key("surf-guide").padding(12.0).gap(4.0),
                radius::MD,
                p,
                hair,
            )
                .child(text("SURF BRIEFING").font(FONT_HUD_TAG).color(p.accent))
                .child(
                    text(format!("Hold [{right_k}] on left face • [{left_k}] on right"))
                        .font(FONT_HUD_META)
                        .color(hud_text()),
                )
                .child(
                    text(format!("Never hold [{fwd_k}] on ramps"))
                        .font(FONT_HUD_META)
                        .color(hud_muted()),
                )
                .child(text(shortcuts).font(FONT_HUD_TAG).color(hud_muted())),
        );
    }

    let mut top_center = col().key("hud-top-center").items_center().gap(6.0);
    if cfg.show_timer {
        let (phase_label, phase_color) = if snap.used_checkpoint {
            ("PRACTICE", p.accent_secondary)
        } else {
            match snap.phase {
                RunPhase::InStartZone => ("START ZONE", p.accent_secondary),
                RunPhase::Running => {
                    if snap.on_ramp {
                        ("SURFING", p.positive)
                    } else {
                        ("RUNNING", p.accent)
                    }
                }
                RunPhase::Finished => ("FINISHED", p.positive),
            }
        };

        let mut timer_card = style_hud_card(
            col()
                .key("timer-card")
                .items_center()
                .px(20.0)
                .py(10.0)
                .gap(4.0),
            radius::MD,
            p,
            hair,
        );

        if cfg.show_zone_badge {
            let mut course = snap.level_name.to_ascii_uppercase();
            if let Some(bonus) = &snap.active_bonus_label {
                course.push_str(" / ");
                course.push_str(&bonus.to_ascii_uppercase());
            } else if let Some(stage) = &snap.stage_label {
                course.push_str(" / ");
                course.push_str(&stage.to_ascii_uppercase());
            }
            timer_card = timer_card.child(
                row()
                    .key("zone-row")
                    .center_y()
                    .gap(8.0)
                    .child(text(course).font(FONT_HUD_TAG).color(hud_muted()))
                    .child(text("•").font(FONT_HUD_TAG).color(hud_muted()))
                    .child(text(phase_label).font(FONT_HUD_TAG).color(phase_color)),
            );
        }

        if snap.used_checkpoint {
            timer_card = timer_card
                .child(text("--:--.---").font(FONT_TIMER).color(hud_muted()))
                .child(
                    text("CHECKPOINT USED • TIMER DISABLED")
                        .font(FONT_HUD_TAG)
                        .color(hud_muted()),
                );
        } else {
            timer_card = timer_card.child(
                text(format_surf_time(snap.elapsed_secs))
                    .font(FONT_TIMER)
                    .color(hud_text()),
            );

            if cfg.show_pb_delta {
                if let Some(pb) = snap.personal_best {
                    let delta = snap.elapsed_secs - pb;
                    let (d_str, d_col) = if snap.phase == RunPhase::InStartZone {
                        (format!("PB {}", format_surf_time(pb)), hud_muted())
                    } else if delta <= 0.0 {
                        (format!("PB {} ({})", format_surf_time(pb), format_delta(delta)), p.positive)
                    } else {
                        (format!("PB {} ({})", format_surf_time(pb), format_delta(delta)), p.negative)
                    };
                    timer_card = timer_card.child(text(d_str).font(FONT_HUD_TAG).color(d_col));
                }
            }
        }

        top_center = top_center.child(timer_card);
    }

    if let Some(split) = &snap.split_popup {
        let (split_str, split_col) = match split.delta_secs {
            Some(d) => (
                format!(
                    "{}  {}  ({})",
                    split.stage_label.to_ascii_uppercase(),
                    format_surf_time(split.split_time_secs),
                    format_delta(d)
                ),
                if d <= 0.0 { p.positive } else { p.negative },
            ),
            None => (
                format!(
                    "{}  {}",
                    split.stage_label.to_ascii_uppercase(),
                    format_surf_time(split.split_time_secs)
                ),
                p.accent,
            ),
        };
        top_center = top_center.child(
            style_hud_card(el().key("split-popup").px(14.0).py(6.0), radius::MD, p, hair)
                .child(text(split_str).font(FONT_HUD_TAG).color(split_col)),
        );
    }

    if let Some(ze) = &snap.zone_editor_hud {
        let save_tag = if ze.dirty { "UNSAVED CHANGES" } else { "SAVED" };
        let summary = format!(
            "TOOL: {}  •  {:?}  •  Start:{}  Finish:{}  Stages:{}  Bonus:{}  •  {}",
            ze.tool_label,
            ze.course_type,
            ze.start_count,
            ze.finish_count,
            ze.stage_count,
            ze.bonus_count,
            save_tag
        );
        top_center = top_center.child(
            style_hud_card(
                col().key("zone-editor-card").items_center().px(16.0).py(10.0).gap(4.0),
                radius::MD,
                p,
                hair,
            )
            .child(text("3D NOCLIP ZONE EDITOR [F6 TO EXIT]").font(FONT_HUD_TAG).color(p.accent))
            .child(text(summary).font(FONT_HUD_TAG).color(hud_text()))
            .child(text(ze.status_msg.clone()).font(FONT_HUD_META).color(p.positive))
            .child(
                text("[LMB] Place Corner • [RMB] Cancel/Delete • [TAB/1-5] Tool • [ARROWS] Resize • [G] Set Spawn • [T] Staged/Linear • [ENTER] Save .srff")
                    .font(FONT_HUD_TAG)
                    .color(hud_muted()),
            ),
        );
    }

    if let Some(progress) = snap.restart_hold {
        top_center = top_center.child(
            style_hud_card(
                col().key("restart-hold").items_center().px(14.0).py(8.0).gap(6.0),
                radius::MD,
                p,
                hair,
            )
            .child(text("RELEASE FOR STAGE  •  HOLD FOR MAP").font(FONT_HUD_TAG).color(hud_text()))
            .child(
                el().key("restart-track").w_full().h(3.0).fill(Color::WHITE.alpha(0.15))
                    .child(el().key("restart-fill").w_frac(progress).h_full().fill(p.accent)),
            ),
        );
    }

    let top_right = side("hud-top-right")
        .items_end()
        .child(
            style_hud_card(
                el().key("fps-badge").px(10.0).py(5.0),
                radius::SM,
                p,
                hair,
            )
                .child(
                    text(format!("{:.0} FPS  •  {}", snap.fps, snap.tick_rate.label()))
                        .font(FONT_HUD_TAG)
                        .color(hud_muted()),
                ),
        );

    // Bottom center: Speedometer + Keypress display
    let mut bottom_center = col().key("hud-bottom-center").items_center().gap(10.0);

    if cfg.show_speedometer {
        // Sensitive per-tick delta thresholds so air-strafe speed gains/losses (~0.3–1.5 u/s/tick)
        // give immediate visual feedback alongside ramp acceleration.
        let speed_color = if snap.speed_delta > 0.15 {
            p.positive
        } else if snap.speed_delta < -0.25 {
            p.negative
        } else {
            hud_text()
        };

        let mut meta_parts = Vec::new();
        if let Some(start_xyz) = snap.start_speed_xyz {
            meta_parts.push(format!("START {:.0}", start_xyz));
        }
        if cfg.show_peak_speed {
            meta_parts.push(format!("PEAK {:.0}", snap.peak_speed));
        }
        if cfg.show_strafe_sync {
            meta_parts.push(format!("SYNC {:.0}%", snap.strafe_sync_pct));
        }
        let speed_bar_frac = (snap.speed / SV_MAXVELOCITY).clamp(0.0, 1.0);

        let mut speed_card = style_hud_card(
            col()
                .key("speed-card")
                .items_center()
                .w(248.0)
                .px(16.0)
                .py(10.0)
                .gap(4.0),
            radius::MD,
            p,
            hair,
        )
            .child(
                row()
                    .key("spd-num-row")
                    .items_end()
                    .gap(5.0)
                    .child(text(format!("{:.0}", snap.speed)).font(FONT_SPEED).color(speed_color))
                    .child(text("u/s").font(FONT_HUD_TAG).color(hud_muted()).pb(5.0)),
            )
            .child(
                el()
                    .key("spd-bar-track")
                    .w_full()
                    .h(4.0)
                    .radius(2.0)
                    .fill(Color::WHITE.alpha(0.12))
                    .clip_rounded(2.0)
                    .child(
                        el()
                            .key("spd-bar-fill")
                            .w_frac(speed_bar_frac)
                            .h_full()
                            .fill(p.accent),
                    ),
            );

        if !meta_parts.is_empty() {
            speed_card = speed_card.child(
                text(meta_parts.join("  •  "))
                    .font(FONT_HUD_TAG)
                    .color(hud_muted()),
            );
        }

        bottom_center = bottom_center.child(speed_card);
    }

    if cfg.show_keypresses {
        bottom_center = bottom_center.child(keypress_cluster(snap.keys, p, hair));
    }

    let hud_frame = col()
        .key("hud-layout")
        .w_full()
        .h_full()
        .padding(18.0)
        .justify_between()
        .child(
            row()
                .key("hud-top-row")
                .w_full()
                .justify_between()
                .items_start()
                .child(top_left)
                .child(top_center)
                .child(top_right),
        )
        .child(
            row()
                .key("hud-bottom-row")
                .w_full()
                .justify_center()
                .child(bottom_center),
        );

    layer = layer.child(hud_frame);

    // Finish banner overlay when run completes
    if let Some(summary) = &snap.finish_summary {
        let earned_medal = summary.xp_award.as_ref().and_then(|a| a.medal);
        let plat_just_unlocked = summary
            .xp_award
            .as_ref()
            .is_some_and(|a| a.platinum_just_unlocked);
        let border_col = if plat_just_unlocked {
            medal_color(Medal::Platinum)
        } else if let Some(m) = earned_medal {
            medal_color(m)
        } else if summary.is_new_pb {
            p.accent
        } else {
            p.positive
        };

        let mut card = style_hud_card(
            col()
                .key("finish-banner")
                .items_center()
                .px(28.0)
                .py(18.0)
                .gap(6.0),
            radius::LG,
            p,
            hair,
        )
        .border(p.stroke(hair), border_col);

        card = card
            .child(
                text(if snap.tutorial.is_some() {
                    "ALL 4 LESSONS COMPLETE"
                } else if plat_just_unlocked {
                    "HIDDEN PLATINUM MEDAL UNLOCKED"
                } else if summary.is_new_pb {
                    "NEW PERSONAL BEST"
                } else {
                    "COURSE COMPLETE"
                })
                .font(FONT_HUD_TAG)
                .color(border_col),
            )
            .child(
                text(format_surf_time(summary.time_secs))
                    .font(FONT_FINISH_TIME)
                    .color(hud_text()),
            );

        if let Some(d) = summary.pb_delta_secs {
            card = card.child(
                text(format!("{} VS PB", format_delta(d)))
                    .font(FONT_HUD_META)
                    .color(if d <= 0.0 { p.positive } else { p.negative }),
            );
        }

        if let Some(award) = &summary.xp_award {
            let mut badge_row = row().key("finish-medal-xp-row").center_y().gap(8.0).mt(2.0);
            badge_row = badge_row.child(
                el().key("finish-tier-pill")
                    .px(7.0)
                    .py(3.0)
                    .radius(radius::SM)
                    .fill(tier_color(award.tier).alpha(0.18))
                    .border(p.stroke(hair), tier_color(award.tier).alpha(0.75))
                    .child(
                        text(tier_short_label(award.tier))
                            .font(FONT_HUD_TAG)
                            .color(tier_color(award.tier)),
                    ),
            );
            if let Some(m) = award.medal {
                let mc = medal_color(m);
                let label = if m == Medal::Platinum {
                    "PLATINUM MEDAL".to_string()
                } else {
                    format!("{} MEDAL ({:.2}x)", m.label(), m.xp_multiplier())
                };
                badge_row = badge_row.child(
                    el().key("finish-medal-pill")
                        .px(9.0)
                        .py(3.0)
                        .radius(radius::SM)
                        .fill(mc.alpha(0.20))
                        .border(p.stroke(hair), mc.alpha(0.85))
                        .child(text(label).font(FONT_HUD_TAG).color(mc)),
                );
            } else if !award.is_bonus_track {
                badge_row = badge_row.child(
                    el().key("finish-clear-pill")
                        .px(9.0)
                        .py(3.0)
                        .radius(radius::SM)
                        .fill(Color::WHITE.alpha(0.08))
                        .border(p.stroke(hair), hud_border(p))
                        .child(text("CLEAR (0.50x)").font(FONT_HUD_TAG).color(hud_muted())),
                );
            }
            card = card.child(badge_row);

            // XP gained breakdown
            let mut xp_parts = vec![format!("RUN +{}", award.run_xp)];
            if award.medal_bounty_xp > 0 {
                let names: Vec<&str> = award
                    .newly_unlocked_medals
                    .iter()
                    .map(|m| m.short_label())
                    .collect();
                xp_parts.push(format!("NEW {} +{}", names.join("/"), award.medal_bounty_xp));
            }
            if award.pb_bonus_xp > 0 {
                xp_parts.push(format!("PB +{}", award.pb_bonus_xp));
            }

            card = card.child(
                text(format!("+{} XP   ({})", award.total_xp_gained, xp_parts.join(" • ")))
                    .font(FONT_HUD_META)
                    .color(p.positive),
            );

            if award.leveled_up() {
                card = card.child(
                    text(format!(
                        "LEVEL UP!   LVL {}  ->  LVL {}",
                        award.level_before, award.level_after
                    ))
                    .font(FONT_HUD_TAG)
                    .color(medal_color(Medal::Gold)),
                );
            }

            // Compact level XP progress bar
            let prog = award.progress_after;
            let prog_label = if prog.is_max_level {
                format!("LVL {} MAX  •  {} TOTAL XP", prog.level, prog.total_xp)
            } else {
                format!(
                    "LVL {}  •  {} / {} XP",
                    prog.level, prog.xp_into_level, prog.xp_for_next_level
                )
            };
            card = card.child(
                col()
                    .key("finish-lvl-progress")
                    .w(240.0)
                    .items_center()
                    .gap(4.0)
                    .child(
                        el().key("finish-lvl-track")
                            .w_full()
                            .h(5.0)
                            .radius(2.5)
                            .fill(Color::WHITE.alpha(0.14))
                            .clip_rounded(2.5)
                            .child(
                                el().key("finish-lvl-fill")
                                    .w_frac(prog.progress_frac)
                                    .h_full()
                                    .fill(if award.leveled_up() {
                                        medal_color(Medal::Gold)
                                    } else {
                                        p.accent
                                    }),
                            ),
                    )
                    .child(text(prog_label).font(FONT_HUD_TAG).color(hud_muted())),
            );

            // Next visible medal target (never leaks hidden Platinum time)
            if let Some(mt) = award.medal_times {
                if let Some((next_m, next_t)) = mt.next_visible_target(award.medal) {
                    card = card.child(
                        text(format!(
                            "NEXT MEDAL: {}  ({})",
                            next_m.label(),
                            format_short_time(next_t)
                        ))
                        .font(FONT_HUD_TAG)
                        .color(medal_color(next_m)),
                    );
                }
            }
        }

        let mut summary_meta = Vec::new();
        if let Some(start_xyz) = summary.start_speed_xyz {
            summary_meta.push(format!("START {:.0} u/s", start_xyz));
        }
        summary_meta.push(format!("PEAK {:.0} u/s", summary.peak_speed));
        summary_meta.push(format!("SYNC {:.0}%", summary.strafe_sync_pct));

        card = card
            .child(
                text(summary_meta.join("  •  "))
                    .font(FONT_HUD_TAG)
                    .color(hud_muted()),
            )
            .child(
                text(format!(
                    "PRESS [{}] TO RUN AGAIN  •  [{}] COURSES  •  [{}] MENU",
                    kb.display(BindAction::Restart),
                    kb.display(BindAction::CourseSelect),
                    kb.display(BindAction::Pause),
                ))
                .font(FONT_HUD_TAG)
                .color(p.accent)
                .mt(4.0),
            );

        layer = layer.child(
            col()
                .key("finish-banner-wrap")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .items_center()
                .pt(120.0)
                .child(card),
        );
    }

    layer
}

fn keypress_cluster(k: KeyVisualState, p: ThemePalette, hair: f32) -> El {
    let cap_rad = if p.radius_card == 0.0 { 0.0 } else { radius::SM };
    let cap = |key: &str, label: &str, active: bool, w: f32| {
        el()
            .key(key)
            .size(w, 26.0)
            .center()
            .radius(cap_rad)
            .fill(if active { p.accent } else { hud_bg(p) })
            .border(p.stroke(hair), if active { p.accent } else { hud_border(p) })
            .child(
                text(label)
                    .font(FONT_KEY)
                    .color(if active { p.accent_text } else { hud_muted() }),
            )
    };

    col()
        .key("keys-cluster")
        .items_center()
        .gap(4.0)
        .child(
            row()
                .key("keys-r1")
                .gap(4.0)
                .child(cap("k-q", "Q", k.turn_left, 28.0))
                .child(cap("k-w", "W", k.w, 28.0))
                .child(cap("k-e", "E", k.turn_right, 28.0)),
        )
        .child(
            row()
                .key("keys-r2")
                .gap(4.0)
                .child(cap("k-a", "A", k.a, 28.0))
                .child(cap("k-s", "S", k.s, 28.0))
                .child(cap("k-d", "D", k.d, 28.0)),
        )
        .child(
            row()
                .key("keys-r3")
                .gap(4.0)
                .child(cap("k-ctrl", "CTRL", k.duck, 44.0))
                .child(cap("k-spc", "JUMP", k.jump, 44.0)),
        )
}
