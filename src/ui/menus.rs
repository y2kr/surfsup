use crate::config::{Backdrop, BindAction, ButtonFx, CardFx, Keybinds, MenuTheme};
use crate::game::UiAction;
use crate::level::LevelEntry;
use crate::physics::{MovementRules, TickRate};
use crate::progression::{tier_label, tier_short_label, Medal, MedalTimes, ProgressSnapshot};
use crate::ui::fx_tags::{fx, lit};
use crate::ui::theme::ThemePalette;
use crate::ui::{format_short_time, format_surf_time, medal_color, tier_color, PauseTab, SidebarTab, UiState};
use rune::tok::{TextStyle, space};
use rune::{Align, Color, Cursor, El, ScrollSpec, col, effect, el, row, text};

const FONT_BRAND: TextStyle = TextStyle::new(25.0, 700.0).tracking(1.6);
const FONT_SUBTITLE: TextStyle = TextStyle::new(10.5, 500.0).mono().tracking(0.8);
const FONT_SECTION: TextStyle = TextStyle::new(11.0, 600.0).tracking(1.1);
fn course_title(p: ThemePalette) -> TextStyle {
    let title = TextStyle::new(p.title_size, 600.0).tracking(0.3);
    if p.mono_headings { title.mono() } else { title }
}
const FONT_CARD_AUTHOR: TextStyle = TextStyle::new(10.5, 500.0).mono().tracking(0.5);
const FONT_CARD_DESC: TextStyle = TextStyle::new(12.5, 400.0).lh(18.0);
const FONT_STAT_LABEL: TextStyle = TextStyle::new(9.5, 600.0).tracking(0.9);
const FONT_STAT_VALUE: TextStyle = TextStyle::new(16.0, 700.0).mono();
const FONT_STAT_META: TextStyle = TextStyle::new(10.5, 500.0).mono();
const FONT_BUTTON: TextStyle = TextStyle::new(11.5, 700.0).tracking(0.8);
const FONT_LABEL: TextStyle = TextStyle::new(12.0, 500.0);
const FONT_SMALL_MONO: TextStyle = TextStyle::new(11.0, 500.0).mono();
const FONT_BIND_KEY: TextStyle = TextStyle::new(10.5, 700.0).mono().tracking(0.4);
const FONT_MODAL_TITLE: TextStyle = TextStyle::new(22.0, 700.0).tracking(1.0);
const FONT_CHIP: TextStyle = TextStyle::new(11.0, 600.0);

#[inline]
fn apply_corners(el: El, radius: f32, p: ThemePalette) -> El {
    let el = el.radius(radius);
    if p.continuous_corners && radius > 0.0 {
        el.continuous_corners()
    } else {
        el
    }
}

#[inline]
fn apply_border(el: El, width: f32, color: Color, p: ThemePalette, gradient: bool) -> El {
    if gradient && p.gradient_border {
        el.border_gradient(width, p.border_top, p.border_bottom)
    } else {
        el.border(width, color)
    }
}

#[inline]
fn apply_tactile(mut el: El, p: ThemePalette) -> El {
    el = el.motion(p.spring);
    if (p.hover_scale - 1.0).abs() > 0.001 {
        el = el.hover_scale(p.hover_scale);
    }
    if (p.press_scale - 1.0).abs() > 0.001 {
        el = el.press_scale(p.press_scale);
    }
    if p.press_offset_y.abs() > 0.001 {
        el = el.press_offset(0.0, p.press_offset_y);
    }
    el
}

pub fn level_select_view(s: &UiState, p: ThemePalette, hair: f32, width: f32) -> El {
    let stroke = p.stroke(hair);

    let mut cards = col().key("course-cards").w_full().gap(p.card_gap);
    if s.levels.is_empty() {
        let mut empty = col()
            .key("empty-levels")
            .w_full()
            .padding(28.0)
            .gap(8.0)
            .fill(p.surface)
            .border(stroke, p.border)
            .child(text("NO COURSES FOUND").font(course_title(p)).color(p.text))
            .child(
                text("Add TrenchBroom / Quake .map files to the levels/ folder and click Refresh.")
                    .w_full()
                    .wrap()
                    .font(FONT_CARD_DESC)
                    .color(p.text_secondary),
            );
        empty = apply_corners(empty, p.radius_card, p);
        cards = cards.child(empty);
    } else {
        for (idx, entry) in s.levels.iter().enumerate() {
            cards = cards.child(course_card(s, entry, idx, p, hair));
        }
    }

    let left_col = col()
        .key("courses-pane")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .gap(12.0)
        .child(
            row()
                .key("courses-header")
                .w_full()
                .center_y()
                .justify_between()
                .child(
                    row()
                        .key("courses-title-group")
                        .px(10.0)
                        .py(5.0)
                        .radius(p.radius_control.min(10.))
                        .fill(p.bg_header.alpha(0.94))
                        .center_y()
                        .gap(10.0)
                        .child(text("SELECT COURSE").font(FONT_SECTION).color(p.accent))
                        .child(apply_corners(
                            el().key("course-count-pill")
                                .px(8.0)
                                .py(3.0)
                                .fill(p.surface_elevated)
                                .border(stroke, p.border)
                                .child(
                                    text(format!("{} AVAILABLE", s.levels.len()))
                                        .font(FONT_STAT_LABEL)
                                        .color(p.text_secondary),
                                ),
                            p.radius_pill,
                            p,
                        )),
                )
                .child(
                    row()
                        .key("courses-header-actions")
                        .center_y()
                        .gap(8.0)
                        .child(secondary_button(
                            "import-file-btn",
                            "IMPORT MAP",
                            104.0,
                            30.0,
                            p,
                            hair,
                            |s| {
                                s.pending_action = UiAction::ImportFromFilePicker;
                            },
                        ))
                        .child(secondary_button(
                            "import-gb-btn",
                            "GAMEBANANA URL",
                            132.0,
                            30.0,
                            p,
                            hair,
                            |s| {
                                s.pending_action = UiAction::ImportFromUrl(String::new());
                            },
                        ))
                        .child(secondary_button(
                            "css-path-btn",
                            "CS:S FOLDER",
                            104.0,
                            30.0,
                            p,
                            hair,
                            |s| {
                                s.pending_action = UiAction::PickCssFolder;
                            },
                        ))
                        .child(secondary_button(
                            "refresh-btn",
                            "REFRESH",
                            84.0,
                            30.0,
                            p,
                            hair,
                            |s| {
                                s.pending_action = UiAction::RefreshLevels;
                            },
                        )),
                ),
        )
        .child(
            col()
                .key("courses-scroll")
                .grow(1.0)
                .min_h(0.0)
                .w_full()
                .scroll(ScrollSpec::default())
                .px(if matches!(p.fx.card_fx, CardFx::NeonGlow | CardFx::Electric) {
                    12.0
                } else {
                    4.0
                })
                .py(if matches!(p.fx.card_fx, CardFx::NeonGlow | CardFx::Electric) {
                    8.0
                } else {
                    4.0
                })
                .pb(14.0)
                .child(cards),
        );

    let mut body = row()
        .key("menu-body")
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .px(28.0)
        .py(18.0)
        .gap(22.0);

    if s.admin_open
        && s.sidebar_tab == SidebarTab::Tune
        && width >= super::admin::PREVIEW_WIDTH
        && s.preview != super::admin::Preview::Courses
    {
        body = body.child(super::admin::run_preview(s, p, hair));
    } else if !s.admin_open || width >= 980.0 {
        body = body.child(left_col);
    }
    if s.admin_open {
        body = body.child(super::admin::panel(s, p, hair, width));
    }

    let mut screen = col()
        .key("level-select-screen")
        .w_full()
        .h_full()
        .fill(p.bg);

    // Theme-specific full-screen Rune FX animated/procedural backdrop
    screen = add_screen_backdrop_fx(screen, p);

    screen.child(top_header(s, p, hair)).child(body)
}

fn add_screen_backdrop_fx(mut screen: El, p: ThemePalette) -> El {
    use Backdrop::*;
    if p.backdrop_strength == 0.0 {
        return screen;
    }
    let layer = |kind, data| {
        effect(kind)
            .key(format!("backdrop-{kind}"))
            .effect_data(data)
            .effect_backdrop(kind == fx::FLUTED_GLASS)
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .inert()
            .dim(p.backdrop_strength)
    };
    match p.backdrop {
        Solid => {}
        Steel => screen = screen.child(layer(fx::GRAIN_GRADIENT, [3.0, 0.14, 0.0, 0.0])),
        Aurora => {
            screen = screen.child(layer(fx::MESH_GRADIENT, [0.0, 0.28, 3.0, 0.16]));
            screen = screen.child(layer(fx::AURORA, [0.42, 0.24, 150.0, 56.0]));
        }
        Grain => screen = screen.child(layer(fx::GRAIN, [0.022, 0.0, 0.0, 0.0])),
        Halo => screen = screen.child(layer(fx::GRAIN_GRADIENT, [1.0, 0.22, 0.0, 0.0])),
        Dither => screen = screen.child(layer(fx::DITHER, [0.0, 3.0, 1.15, 0.14])),
        Ember => screen = screen.child(layer(fx::GRAIN_GRADIENT, [0.0, 0.30, 1.05, 0.0])),
        Waves => screen = screen.child(layer(fx::WAVE, [0.0; 4])),
        Dunes => screen = screen.child(layer(fx::WAVE, [1.0, 0.0, 0.0, 0.0])),
        Marble => screen = screen.child(layer(fx::SWIRL, [1.0, 0.0, 0.0, 0.0])),
        Swirl => screen = screen.child(layer(fx::SWIRL, [0.0; 4])),
        StainedGlass => screen = screen.child(layer(fx::VORONOI, [1.0, 82.0, 0.0, 0.0])),
        Cells => screen = screen.child(layer(fx::VORONOI, [0.0, 68.0, 0.0, 0.0])),
        Metaballs => screen = screen.child(layer(fx::METABALLS, [1.0, 7.0, 0.38, 0.85])),
        Dusk => screen = screen.child(layer(fx::MESH_GRADIENT, [1.0, 0.18, 8.0, 0.22])),
        Orchid => screen = screen.child(layer(fx::MESH_GRADIENT, [2.0, 0.44, 5.0, 0.34])),
        Lagoon => screen = screen.child(layer(fx::MESH_GRADIENT, [4.0, 0.16, 2.0, 0.25])),
        Sweep => screen = screen.child(layer(fx::GRAIN_GRADIENT, [2.0, 0.18, 0.0, 0.0])),
        Halftone => screen = screen.child(layer(fx::HALFTONE, [6.0, 0.78, 8.0, 7.0])),
        Blueprint => screen = screen.child(layer(fx::HALFTONE, [12.0, 0.0, 14.0, 12.0])),
        RoseMetal => screen = screen.child(layer(fx::LIQUID_METAL, [2.0, 0.0, 0.6, 0.0])),
        FlutedGlass => {
            screen = screen.child(layer(fx::WAVE, [1.0, 0.0, 0.0, 0.0]));
            screen = screen.child(layer(fx::FLUTED_GLASS, [24.0, 12.0, 0.25, 0.24]));
        }
    }
    screen
}

fn movement_picker(s: &UiState, p: ThemePalette, hair: f32) -> El {
    let rules = s.config.movement_rules;
    let rate = s.config.tick_rate;
    let option = |key: &'static str, label: &'static str, selected: bool| {
        apply_corners(
            el().key(key)
                .px(11.0)
                .py(7.0)
                .cursor(Cursor::Pointer)
                .fill(if selected { p.accent } else { p.surface })
                .hover(if selected { p.accent } else { p.surface_hover })
                .child(text(label).font(FONT_CHIP).color(if selected {
                    p.accent_text
                } else {
                    p.text_secondary
                })),
            p.radius_control.min(8.0),
            p,
        )
    };
    let group = |key: &'static str| {
        apply_corners(
            row()
                .key(key)
                .gap(2.0)
                .padding(3.0)
                .fill(p.surface)
                .border(p.stroke(hair), p.border),
            p.radius_control.min(10.0),
            p,
        )
    };
    let mut modes = group("movement-rules");
    for (mode, label) in [
        (MovementRules::Local, "Local"),
        (MovementRules::Surf, "Surf + auto-bhop"),
    ] {
        modes = modes.child(option(label, label, rules == mode).on_press(
            move |s: &mut UiState| {
                s.config.movement_rules = mode;
                s.config_dirty = true;
            },
        ));
    }
    let mut rates = group("movement-rate");
    for tick in TickRate::ALL {
        rates = rates.child(option(tick.label(), tick.label(), rate == tick).on_press(
            move |s: &mut UiState| {
                s.config.tick_rate = tick;
                s.config_dirty = true;
            },
        ));
    }
    row()
        .key("movement-picker")
        .gap(10.0)
        .center_y()
        .child(modes)
        .child(rates)
}

fn level_progress_pill(prog: ProgressSnapshot, p: ThemePalette, hair: f32) -> El {
    let stroke = p.stroke(hair);
    let xp_text = if prog.is_max_level {
        format!("MAX  •  {} XP", prog.total_xp)
    } else {
        format!("{} / {} XP", prog.xp_into_level, prog.xp_for_next_level)
    };
    let badge = apply_corners(
        el().key("lvl-num-badge")
            .px(8.0)
            .py(4.0)
            .fill(p.accent)
            .child(
                text(format!("LVL {}", prog.level))
                    .font(FONT_BIND_KEY)
                    .color(p.accent_text),
            ),
        p.radius_control.min(6.0),
        p,
    );
    let bar = el()
        .key("lvl-bar-track")
        .w(118.0)
        .h(5.0)
        .radius(2.5)
        .fill(p.border_strong.alpha(0.45))
        .clip_rounded(2.5)
        .child(
            el().key("lvl-bar-fill")
                .w_frac(prog.progress_frac)
                .h_full()
                .fill(p.accent),
        );
    apply_corners(
        row()
            .key("header-level-pill")
            .px(10.0)
            .py(6.0)
            .center_y()
            .gap(10.0)
            .fill(p.surface)
            .border(stroke, p.border)
            .child(badge)
            .child(
                col()
                    .key("lvl-meta")
                    .gap(4.0)
                    .child(bar)
                    .child(text(xp_text).font(FONT_STAT_LABEL).color(p.text_secondary)),
            ),
        p.radius_control.min(10.0),
        p,
    )
}

fn medal_targets_row(
    key_prefix: &str,
    times: MedalTimes,
    best_medal: Option<Medal>,
    p: ThemePalette,
    hair: f32,
) -> El {
    let stroke = p.stroke(hair);
    let mut r = row().key(format!("{key_prefix}-medals")).center_y().gap(6.0);

    for m in Medal::VISIBLE {
        let earned = best_medal.is_some_and(|b| b >= m);
        let col_m = medal_color(m);
        let pill = apply_corners(
            el().key(format!("{key_prefix}-m-{}", m.short_label()))
                .px(7.0)
                .py(2.5)
                .fill(if earned {
                    col_m.alpha(0.18)
                } else {
                    p.surface_elevated.alpha(0.75)
                })
                .border(
                    stroke,
                    if earned { col_m.alpha(0.75) } else { p.border },
                )
                .child(
                    text(format!("{} {}", m.short_label(), format_short_time(times.target_for(m))))
                        .font(FONT_STAT_LABEL)
                        .color(if earned { col_m } else { p.text_muted }),
                ),
            p.radius_pill.min(6.0),
            p,
        );
        r = r.child(pill);
    }

    // Hidden Platinum medal: ONLY shown after the player unlocks it on this course!
    if best_medal == Some(Medal::Platinum) {
        let col_p = medal_color(Medal::Platinum);
        let plat_pill = apply_corners(
            el().key(format!("{key_prefix}-m-PLT"))
                .px(7.0)
                .py(2.5)
                .fill(col_p.alpha(0.20))
                .border(stroke, col_p.alpha(0.85))
                .child(
                    text(format!("PLT {}", format_short_time(times.platinum_secs)))
                        .font(FONT_STAT_LABEL)
                        .color(col_p),
                ),
            p.radius_pill.min(6.0),
            p,
        );
        r = r.child(plat_pill);
    }

    r
}

fn top_header(s: &UiState, p: ThemePalette, hair: f32) -> El {
    let stroke = p.stroke(hair);

    // Theme-flavored brand emblem accent next to SURFSUP
    let brand_accent = match p.theme {
        MenuTheme::LiquidMetal => effect(fx::LIQUID_METAL)
            .key("brand-metal-capsule")
            .effect_data([0.0, 0.0, 0.85, 1.0])
            .size(48.0, 12.0)
            .radius(6.0)
            .inert(),
        MenuTheme::SolarEmber => effect(fx::METABALLS)
            .key("brand-metaball-capsule")
            .effect_data([0.0, 4.0, 0.5, 0.65])
            .size(48.0, 12.0)
            .radius(6.0)
            .inert(),
        MenuTheme::NeonOverdrive => el()
            .key("brand-neon-bar")
            .size(40.0, 4.0)
            .radius(2.0)
            .fill(p.accent_secondary)
            .child(
                effect(fx::GLOW)
                    .key("brand-neon-glow")
                    .effect_data([1.0, 1.0, 1.15, 10.0])
                    .effect_bleed(12.0)
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .inert(),
            ),
        _ => el()
            .key("brand-bar")
            .size(34.0, 3.0)
            .radius(if p.radius_pill == 0.0 { 0.0 } else { 2.0 })
            .fill(p.accent),
    };

    let mut header_wrap = col().key("top-header-wrap").w_full().fill(p.bg_header);

    if p.card_blur > 0.0 {
        header_wrap = header_wrap.backdrop_blur(p.card_blur);
    }
    if p.studio_lighting() {
        header_wrap = header_wrap.mark(lit::HEADER);
    }

    let divider = match p.theme {
        MenuTheme::LiquidMetal => effect(fx::LIQUID_METAL)
            .key("header-metal-div")
            .effect_data([4.0, 0.0, 0.6, 0.0])
            .w_full()
            .h(2.0)
            .inert(),
        MenuTheme::NeonOverdrive => el()
            .key("header-neon-div")
            .w_full()
            .h(2.0)
            .fill(p.accent_secondary.alpha(0.65))
            .child(
                effect(fx::ELECTRIC)
                    .key("header-elec-div")
                    .effect_data([0.75, 2.5, 1.0, 1.0])
                    .effect_bleed(8.0)
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .inert(),
            ),
        _ => el().key("header-divider").w_full().h(stroke).fill(p.border),
    };

    header_wrap
        .child(
            row()
                .key("top-header")
                .w_full()
                .px(28.0)
                .py(14.0)
                .center_y()
                .justify_between()
                .child(
                    col()
                        .key("brand")
                        .gap(3.0)
                        .shrink_by(0.0)
                        .child(
                            row()
                                .key("brand-row")
                                .center_y()
                                .gap(10.0)
                                .child(text("SURFSUP").font(FONT_BRAND).color(p.text))
                                .child(brand_accent),
                        )
                        .child(
                            text(format!(
                                "{}  /  {} AIR ACCELERATION",
                                s.config.tick_rate.label(),
                                s.config
                                    .movement_rules
                                    .air_acceleration(s.config.tick_rate.interval())
                            ))
                            .font(FONT_SUBTITLE)
                            .color(p.text_secondary),
                        ),
                )
                .child(
                    row()
                        .key("header-controls")
                        .center_y()
                        .gap(10.0)
                        .child(level_progress_pill(s.records.progress_snapshot(), p, hair))
                        .child(movement_picker(s, p, hair))
                        .child(secondary_button(
                            "open-admin-btn",
                            if s.admin_open { "HIDE LAB" } else { "UI LAB [F9]" },
                            104.0,
                            32.0,
                            p,
                            hair,
                            UiState::toggle_admin,
                        )),
                ),
        )
        .child(divider)
}

fn course_card(s: &UiState, entry: &LevelEntry, idx: usize, p: ThemePalette, hair: f32) -> El {
    let stroke = p.stroke(hair);
    let key = s
        .config
        .movement_rules
        .record_key(&entry.id, s.config.tick_rate);
    let rec = s.records.levels.get(&key);
    let best_medal = s.records.best_medal_for_record(&entry.id, &key);
    let has_record = rec.is_some();
    let stripe_color = if let Some(m) = best_medal {
        medal_color(m)
    } else if has_record {
        p.accent
    } else {
        p.accent_secondary
    };
    let path = entry.path.clone();

    let stats_col = match rec {
        Some(r) => {
            let mut sc = col().key("stats").w(168.0).shrink_by(0.0).gap(3.0);
            // SolarEmber: subtle breathing pulse UNDER completed PB stats so numbers stay razor-sharp
            if p.theme == MenuTheme::SolarEmber {
                sc = sc
                    .px(10.0)
                    .py(6.0)
                    .radius(12.0)
                    .fill(p.surface_elevated)
                    .border(hair, p.accent.alpha(0.35))
                    .child(
                        effect(fx::PULSE)
                            .key(format!("ember-pulse-{idx}"))
                            .effect_data([0.0, 11.0, 3.0, 14.0])
                            .effect_bleed(14.0)
                            .absolute(0.0, 0.0)
                            .w_full()
                            .h_full()
                            .radius(12.0)
                            .inert(),
                    );
            }
            sc.child(
                text("PERSONAL BEST")
                    .font(FONT_STAT_LABEL)
                    .color(p.text_muted),
            )
            .child(
                text(format_surf_time(r.best_time_secs))
                    .font(FONT_STAT_VALUE)
                    .color(p.accent),
            )
            .child(
                text(format!(
                    "{} RUNS  •  PEAK {:.0}",
                    r.completions, r.best_peak_speed
                ))
                .font(FONT_STAT_META)
                .color(p.text_secondary),
            )
        }
        None => col()
            .key("stats")
            .w(168.0)
            .shrink_by(0.0)
            .gap(3.0)
            .child(
                text("PERSONAL BEST")
                    .font(FONT_STAT_LABEL)
                    .color(p.text_muted),
            )
            .child(text("NO RECORD").font(FONT_STAT_VALUE).color(p.text_muted))
            .child(text("0 RUNS").font(FONT_STAT_META).color(p.text_muted)),
    };

    let t_col = tier_color(entry.tier);
    let mut meta_row = row()
        .key("meta-badges")
        .center_y()
        .gap(8.0)
        .child(
            text(format!("BY {}", entry.author.to_ascii_uppercase()))
                .font(FONT_CARD_AUTHOR)
                .color(p.text_secondary),
        )
        .child(apply_corners(
            el().key("tier-pill")
                .px(7.0)
                .py(2.0)
                .fill(t_col.alpha(0.16))
                .border(stroke, t_col.alpha(0.65))
                .child(text(tier_label(entry.tier)).font(FONT_STAT_LABEL).color(t_col)),
            p.radius_pill.min(6.0),
            p,
        ));
    if entry.stage_count >= 2 {
        meta_row = meta_row.child(
            text(format!("{} STAGES", entry.stage_count))
                .font(FONT_STAT_LABEL)
                .color(p.text_muted),
        );
    }

    let mut info_col = col()
        .key("info")
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(
            text(entry.name.to_ascii_uppercase())
                .w_full()
                .wrap()
                .font(course_title(p))
                .color(p.text),
        )
        .child(meta_row);

    if !entry.description.is_empty() {
        info_col = info_col.child(
            text(entry.description.clone())
                .w_full()
                .wrap()
                .font(FONT_CARD_DESC)
                .color(p.text_muted)
                .mt(2.0),
        );
    }

    info_col = info_col.child(
        medal_targets_row(
            &format!("card-{idx}"),
            entry.medal_times,
            best_medal,
            p,
            hair,
        )
        .mt(4.0),
    );

    let stripe: El = match p.theme {
        MenuTheme::LiquidMetal => effect(fx::LIQUID_METAL)
            .key("accent-metal-stripe")
            .effect_data([if has_record { 1.0 } else { 0.0 }, 0.0, 0.8, 0.0])
            .w(6.0)
            .shrink_by(0.0)
            .h_full()
            .inert(),
        MenuTheme::RetroDither => effect(fx::HALFTONE)
            .key("accent-halftone-stripe")
            .effect_data([4.5, 0.785, 4.0, 13.0])
            .w(12.0)
            .shrink_by(0.0)
            .h_full()
            .inert(),
        _ => el()
            .key("accent-stripe")
            .w(4.0)
            .shrink_by(0.0)
            .h_full()
            .fill(stripe_color),
    };

    let mut card = row()
        .key(format!("course-card-{idx}"))
        .w_full()
        .fill(p.surface)
        .hover(p.surface_hover.alpha(p.surface.a))
        .shadow(1.0, 4.0, p.shadow)
        .motion(p.spring);

    card = apply_corners(card, p.radius_card, p);
    card = apply_border(card, stroke, p.border, p, true);

    if p.studio_lighting() {
        card = card.mark(lit::CARD);
    }

    // Card-level backdrop / surface FX layers (drawn UNDER card text & controls)
    if p.card_blur > 0.0 {
        card = card.backdrop_blur(p.card_blur);
    }
    match p.fx.card_fx {
        CardFx::GlassLens => {
            card = card.child(
                effect(fx::LENS)
                    .key(format!("glass-card-lens-{idx}"))
                    .dim((p.surface.a / 0.42).min(1.0))
                    .effect_data([
                        p.fx.glass_frost,
                        p.fx.glass_bevel,
                        p.fx.glass_dispersion,
                        p.fx.glass_veil,
                    ])
                    .effect_backdrop(true)
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(p.radius_card)
                    .inert(),
            );
        }
        CardFx::FlutedGlass => {
            card = card.child(
                effect(fx::FLUTED_GLASS)
                    .key(format!("fluted-card-{idx}"))
                    .dim((p.surface.a / 0.42).min(1.0))
                    .effect_data([
                        p.fx.fluted_rib,
                        (p.fx.fluted_rib * 0.65).clamp(4.0, 22.0),
                        p.fx.glass_frost,
                        p.fx.glass_dispersion,
                    ])
                    .effect_backdrop(true)
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(p.radius_card)
                    .inert(),
            );
        }
        CardFx::Plastic => {
            card = card.child(
                effect(fx::PLASTIC)
                    .key(format!("plastic-card-bg-{idx}"))
                    .dim(p.surface.a)
                    .effect_data([
                        7.0,
                        p.fx.plastic_roughness,
                        p.fx.plastic_dome,
                        p.fx.plastic_bevel,
                    ])
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(p.radius_card)
                    .inert(),
            );
        }
        CardFx::NeonGlow => {
            let bleed = (p.fx.glow_radius + 6.0).clamp(10.0, 42.0);
            card = card.child(
                effect(fx::GLOW)
                    .key(format!("neon-card-glow-{idx}"))
                    .effect_data([
                        1.0,
                        if has_record { -1.0 } else { 100.0 },
                        p.fx.glow_intensity,
                        p.fx.glow_radius,
                    ])
                    .effect_bleed(bleed)
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(p.radius_card)
                    .inert(),
            );
            if idx == 0 {
                card = card.child(
                    effect(fx::ELECTRIC)
                        .key(format!("neon-card-elec-{idx}"))
                        .effect_data([p.fx.glow_intensity, p.fx.electric_amplitude, 1.0, -1.0])
                        .effect_bleed(16.0)
                        .absolute(0.0, 0.0)
                        .w_full()
                        .h_full()
                        .radius(p.radius_card)
                        .inert(),
                );
            }
        }
        CardFx::Electric => {
            card = card.child(
                effect(fx::ELECTRIC)
                    .key(format!("elec-card-{idx}"))
                    .effect_data([p.fx.glow_intensity, p.fx.electric_amplitude, 0.0, -1.0])
                    .effect_bleed(18.0)
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(p.radius_card)
                    .inert(),
            );
        }
        CardFx::Solid | CardFx::MetalTube => {}
    }

    // For themes that don't bleed outer glows past bounds, clip the left stripe cleanly to rounded corners
    let inner_row = row()
        .key("card-content-wrap")
        .grow(1.0)
        .min_w(0.0)
        .child(stripe)
        .child(
            row()
                .key("card-inner")
                .grow(1.0)
                .min_w(0.0)
                .center_y()
                .px(20.0)
                .py(p.card_padding)
                .gap(18.0)
                .child(info_col)
                .child(stats_col)
                .child(primary_button(
                    &format!("launch-{idx}"),
                    "LAUNCH",
                    110.0,
                    38.0,
                    p,
                    move |s| {
                        s.listening_bind = None;
                        s.pending_action = UiAction::SelectLevel(path.clone());
                    },
                )),
        );

    let inner_row = if p.radius_card > 0.0 {
        inner_row.clip_rounded(p.radius_card)
    } else {
        inner_row
    };

    card = card.child(inner_row);

    // LiquidMetal: flowing 3D chrome/gold tube border ON TOP of the card perimeter!
    if p.fx.card_fx == CardFx::MetalTube {
        let preset = p.fx.metal_alloy.index();
        card = card.child(
            effect(fx::LIQUID_METAL)
                .key(format!("metal-card-tube-{idx}"))
                .effect_data([preset, p.fx.metal_tube_width, p.fx.metal_flow, 0.0])
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(p.radius_card)
                .inert(),
        );
    }

    card
}

pub(super) fn game_settings(s: &UiState, p: ThemePalette, hair: f32) -> El {
    let kit = p.kit();
    let kb = &s.config.keybinds;
    col()
        .key("sidebar-settings-body")
        .w_full()
        .gap(8.0)
        .child(
            col()
                .key("controls-sliders")
                .w_full()
                .gap(6.0)
                .child(text("MOVEMENT & CAMERA").font(FONT_SECTION).color(p.accent))
                .child(slider_block(
                    "sens-slider",
                    "MOUSE SENSITIVITY",
                    format!("{:.2}", s.config.sensitivity),
                    s.config.sensitivity,
                    0.5..=6.0,
                    &kit,
                    p,
                    |s, v| {
                        s.config.sensitivity = (v * 20.0).round() / 20.0;
                        s.config_dirty = true;
                    },
                ))
                .child(slider_block(
                    "fov-slider",
                    "VERTICAL FOV",
                    format!("{:.0}°", s.config.fov_y),
                    s.config.fov_y,
                    60.0..=115.0,
                    &kit,
                    p,
                    |s, v| {
                        s.config.fov_y = v.round();
                        s.config_dirty = true;
                    },
                ))
                .child(slider_block(
                    "yaw-slider",
                    "TURNBIND YAW SPEED",
                    format!("{:.0}°/s", s.config.yaw_speed),
                    s.config.yaw_speed,
                    60.0..=320.0,
                    &kit,
                    p,
                    |s, v| {
                        s.config.yaw_speed = (v / 5.0).round() * 5.0;
                        s.config_dirty = true;
                    },
                )),
        )
        .child(el().key("sep-2").w_full().h(hair).fill(p.separator))
        .child(
            col()
                .key("keybinds-summary")
                .w_full()
                .gap(4.0)
                .child(
                    row()
                        .key("kb-sum-hdr")
                        .w_full()
                        .center_y()
                        .justify_between()
                        .child(
                            text("ACTIVE CONTROLS")
                                .font(FONT_SECTION)
                                .color(p.text_secondary),
                        )
                        .child(apply_corners(
                            el().key("open-rebind-link")
                                .px(7.0)
                                .py(2.0)
                                .fill(p.accent_soft)
                                .hover(p.surface_hover)
                                .cursor(Cursor::Pointer)
                                .on_press(|s: &mut UiState| {
                                    s.sidebar_tab = SidebarTab::Keybinds;
                                    s.listening_bind = None;
                                })
                                .child(text("REBIND").font(FONT_STAT_LABEL).color(p.accent)),
                            (p.radius_control - 2.0).max(0.0),
                            p,
                        )),
                )
                .child(keybind_summary_row(
                    &format!(
                        "{} / {}",
                        kb.display(BindAction::MoveLeft),
                        kb.display(BindAction::MoveRight)
                    ),
                    "STRAFE INTO RAMP",
                    p,
                ))
                .child(keybind_summary_row(
                    &format!(
                        "{} / {}",
                        kb.display(BindAction::TurnLeft),
                        kb.display(BindAction::TurnRight)
                    ),
                    "TURNBINDS",
                    p,
                ))
                .child(keybind_summary_row(
                    &kb.display(BindAction::Jump),
                    "JUMP",
                    p,
                ))
                .child(keybind_summary_row(
                    &kb.display(BindAction::Restart),
                    "RESTART",
                    p,
                ))
                .child(keybind_summary_row(
                    &format!(
                        "{} / {}",
                        kb.display(BindAction::SaveCheckpoint),
                        kb.display(BindAction::LoadCheckpoint)
                    ),
                    "SAVE / LOAD CP",
                    p,
                ))
                .child(keybind_summary_row(
                    &kb.display(BindAction::CourseSelect),
                    "COURSE SELECT",
                    p,
                ))
                .child(keybind_summary_row(
                    &kb.display(BindAction::Pause),
                    "PAUSE MENU",
                    p,
                )),
        )
}

pub(super) fn keybinds_editor(prefix: &str, s: &UiState, p: ThemePalette, hair: f32) -> El {
    let stroke = p.stroke(hair);
    let mut list = col().key(format!("{prefix}-kb-list")).w_full().gap(5.0);

    if let Some(listening) = s.listening_bind {
        let banner = apply_corners(
            col()
                .key(format!("{prefix}-listening-banner"))
                .w_full()
                .px(10.0)
                .py(8.0)
                .gap(2.0)
                .fill(p.accent_soft)
                .border(stroke, p.accent)
                .child(
                    text(format!(
                        "BINDING: {}",
                        listening.label().to_ascii_uppercase()
                    ))
                    .font(FONT_STAT_LABEL)
                    .color(p.accent),
                )
                .child(
                    text("Press any key, mouse button, or scroll • ESC cancel • DEL clear")
                        .w_full()
                        .wrap()
                        .font(FONT_STAT_META)
                        .color(p.text),
                ),
            p.radius_control.min(10.0),
            p,
        );
        list = list.child(banner);
    } else {
        list = list.child(
            text("Click any bind to assign a key, mouse button (LMB/RMB/MMB/M4/M5), or scroll wheel.")
                .w_full()
                .wrap()
                .font(FONT_STAT_META)
                .color(p.text_muted)
                .mb(4.0),
        );
    }

    for action in BindAction::ALL {
        let is_listening = s.listening_bind == Some(action);
        let bound_opt = s.config.keybinds.get(action);
        let pill_label = if is_listening {
            "PRESS INPUT...".to_string()
        } else {
            s.config.keybinds.display(action)
        };

        let pill_fill = if is_listening {
            p.accent
        } else if bound_opt.is_some() {
            if p.theme == MenuTheme::TactilePlastic {
                Color::TRANSPARENT
            } else {
                p.surface_elevated
            }
        } else {
            p.negative.alpha(0.14)
        };
        let pill_border = if is_listening {
            p.accent
        } else if bound_opt.is_some() {
            p.border_strong
        } else {
            p.negative.alpha(0.45)
        };
        let pill_text = if is_listening {
            p.accent_text
        } else if bound_opt.is_some() {
            p.text
        } else {
            p.negative
        };

        let pill_rad = (p.radius_control - 2.0).max(0.0).min(8.0);
        let mut pill = el()
            .key("pill")
            .min_w(94.0)
            .h(24.0)
            .px(9.0)
            .center()
            .fill(pill_fill)
            .hover(if is_listening {
                p.accent
            } else {
                p.surface_hover
            })
            .press(p.surface_press)
            .border(stroke, pill_border)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut UiState| {
                if s.listening_bind == Some(action) {
                    s.listening_bind = None;
                } else {
                    s.listening_bind = Some(action);
                }
            });
        pill = apply_corners(pill, pill_rad, p);
        pill = apply_tactile(pill, p);

        if p.theme == MenuTheme::TactilePlastic && !is_listening && bound_opt.is_some() {
            pill = pill.child(
                effect(fx::PLASTIC)
                    .key("dished-cap")
                    .effect_data([9.0, 0.72, -0.45, 4.0])
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(pill_rad)
                    .inert(),
            );
        }
        pill = pill.child(text(pill_label).font(FONT_BIND_KEY).color(pill_text));

        list = list.child(apply_corners(
            row()
                .key(format!("{prefix}-bind-{}", action.key_id()))
                .w_full()
                .h(30.0)
                .px(8.0)
                .center_y()
                .justify_between()
                .fill(if is_listening {
                    p.accent_soft
                } else {
                    Color::TRANSPARENT
                })
                .hover(if is_listening {
                    p.accent_soft
                } else {
                    p.surface_hover
                })
                .child(
                    text(action.label())
                        .font(FONT_LABEL)
                        .color(if is_listening {
                            p.text
                        } else {
                            p.text_secondary
                        }),
                )
                .child(pill),
            (p.radius_control - 3.0).max(0.0).min(8.0),
            p,
        ));
    }

    list.child(
        row()
            .key(format!("{prefix}-kb-reset-row"))
            .w_full()
            .mt(8.0)
            .child(secondary_button_flex(
                &format!("{prefix}-kb-reset-btn"),
                "RESET DEFAULT KEYBINDS",
                32.0,
                p,
                hair,
                |s| {
                    s.config.keybinds = Keybinds::default();
                    s.listening_bind = None;
                    s.config_dirty = true;
                },
            )),
    )
}

pub fn pause_menu_view(s: &UiState, p: ThemePalette, hair: f32) -> El {
    pause_panel(s, s.hud.as_ref(), s.pause_tab, p, hair)
}

pub(super) fn pause_panel(
    s: &UiState,
    snap: Option<&crate::game::HudSnapshot>,
    tab: PauseTab,
    p: ThemePalette,
    hair: f32,
) -> El {
    let kit = p.kit();
    let stroke = p.stroke(hair);

    let header = row()
        .key("pause-header")
        .w_full()
        .center_y()
        .justify_between()
        .child(
            col()
                .key("pause-title")
                .gap(3.0)
                .child(text("PAUSED").font(FONT_MODAL_TITLE).color(p.text))
                .child(
                    text(
                        snap.map(|h| h.level_name.to_ascii_uppercase())
                            .unwrap_or_else(|| "COURSE".to_string()),
                    )
                    .font(FONT_SUBTITLE)
                    .color(p.accent),
                ),
        )
        .child(pause_tab_switcher(tab, p, hair));

    let body = match tab {
        PauseTab::Overview => {
            let mut panel = col().key("pause-overview").w_full().gap(12.0);
            if let Some(h) = snap {
                panel = panel.child(
                    row()
                        .key("pause-stats-row")
                        .w_full()
                        .gap(10.0)
                        .child(stat_tile(
                            "RUN TIME",
                            format_surf_time(h.elapsed_secs),
                            p.accent,
                            p,
                            hair,
                        ))
                        .child(stat_tile(
                            "PEAK SPEED",
                            format!("{:.0} u/s", h.peak_speed),
                            p.text,
                            p,
                            hair,
                        ))
                        .child(stat_tile(
                            "STRAFE SYNC",
                            format!("{:.0}%", h.strafe_sync_pct),
                            p.positive,
                            p,
                            hair,
                        )),
                )
                .child(
                    row()
                        .key("pause-medals-row")
                        .w_full()
                        .center_y()
                        .justify_between()
                        .px(12.0)
                        .py(8.0)
                        .radius(p.radius_control.min(10.0))
                        .fill(p.surface)
                        .border(stroke, p.border)
                        .child(
                            row()
                                .key("pause-tier-medals")
                                .center_y()
                                .gap(8.0)
                                .child(
                                    text(tier_short_label(h.tier))
                                        .font(FONT_BIND_KEY)
                                        .color(tier_color(h.tier)),
                                )
                                .child(medal_targets_row(
                                    "pause",
                                    h.medal_times,
                                    h.best_medal,
                                    p,
                                    hair,
                                )),
                        )
                        .child(
                            text(if h.player_progress.is_max_level {
                                format!("LVL {} MAX", h.player_progress.level)
                            } else {
                                format!(
                                    "LVL {}  •  {}/{} XP",
                                    h.player_progress.level,
                                    h.player_progress.xp_into_level,
                                    h.player_progress.xp_for_next_level
                                )
                            })
                            .font(FONT_STAT_LABEL)
                            .color(p.text_secondary),
                        ),
                );
            }

            let courses_label = format!(
                "COURSE SELECT [{}]",
                s.config.keybinds.display(BindAction::CourseSelect)
            );
            let restart_label = if snap.is_some_and(|h| h.stage_label.is_some()) {
                "RESTART MAP".to_string()
            } else {
                format!("RESTART [{}]", s.config.keybinds.display(BindAction::Restart))
            };

            panel.child(
                col()
                    .key("pause-actions")
                    .w_full()
                    .gap(8.0)
                    .mt(4.0)
                    .child(primary_button(
                        "resume-btn",
                        "RESUME SURFING",
                        0.0,
                        42.0,
                        p,
                        |s| {
                            s.listening_bind = None;
                            s.pending_action = UiAction::ResumeGame;
                        },
                    ))
                    .child(
                        row()
                            .key("pause-sec-row")
                            .w_full()
                            .gap(8.0)
                            .child(secondary_button_flex(
                                "restart-btn",
                                &restart_label,
                                38.0,
                                p,
                                hair,
                                |s| {
                                    s.listening_bind = None;
                                    s.pending_action = UiAction::RestartRun;
                                },
                            ))
                            .child(secondary_button_flex(
                                "courses-btn",
                                &courses_label,
                                38.0,
                                p,
                                hair,
                                |s| {
                                    s.listening_bind = None;
                                    s.pending_action = UiAction::ReturnToLevelSelect;
                                },
                            )),
                    )
                    .child(secondary_button_flex(
                        "zone-editor-btn",
                        "3D ZONE EDITOR [F6]",
                        36.0,
                        p,
                        hair,
                        |s| {
                            s.listening_bind = None;
                            s.pending_action = UiAction::ToggleZoneEditor;
                        },
                    ))
                    .child(danger_button(
                        "quit-btn",
                        "QUIT TO DESKTOP",
                        36.0,
                        p,
                        hair,
                        |s| {
                            s.listening_bind = None;
                            s.pending_action = UiAction::QuitApp;
                        },
                    )),
            )
        }
        PauseTab::Settings => col()
            .key("pause-settings")
            .w_full()
            .gap(12.0)
            .child(slider_block(
                "p-sens-slider",
                "MOUSE SENSITIVITY",
                format!("{:.2}", s.config.sensitivity),
                s.config.sensitivity,
                0.5..=6.0,
                &kit,
                p,
                |s, v| {
                    s.config.sensitivity = (v * 20.0).round() / 20.0;
                    s.config_dirty = true;
                },
            ))
            .child(slider_block(
                "p-fov-slider",
                "VERTICAL FOV",
                format!("{:.0}°", s.config.fov_y),
                s.config.fov_y,
                60.0..=115.0,
                &kit,
                p,
                |s, v| {
                    s.config.fov_y = v.round();
                    s.config_dirty = true;
                },
            ))
            .child(slider_block(
                "p-yaw-slider",
                "TURNBIND YAW SPEED",
                format!("{:.0}°/s", s.config.yaw_speed),
                s.config.yaw_speed,
                60.0..=320.0,
                &kit,
                p,
                |s, v| {
                    s.config.yaw_speed = (v / 5.0).round() * 5.0;
                    s.config_dirty = true;
                },
            ))
            .child(el().key("p-sep").w_full().h(hair).fill(p.separator))
            .child(text("HUD ELEMENTS").font(FONT_SECTION).color(p.accent))
            .child(
                row()
                    .key("hud-toggles-grid")
                    .w_full()
                    .gap(16.0)
                    .child(
                        col()
                            .key("hud-col-l")
                            .grow(1.0)
                            .gap(6.0)
                            .child(toggle_row(
                                "t-timer",
                                "Timer",
                                s.config.hud.show_timer,
                                p,
                                |s| {
                                    s.config.hud.show_timer = !s.config.hud.show_timer;
                                    s.config_dirty = true;
                                },
                            ))
                            .child(toggle_row(
                                "t-speed",
                                "Speedometer",
                                s.config.hud.show_speedometer,
                                p,
                                |s| {
                                    s.config.hud.show_speedometer = !s.config.hud.show_speedometer;
                                    s.config_dirty = true;
                                },
                            ))
                            .child(toggle_row(
                                "t-keys",
                                "Key Display",
                                s.config.hud.show_keypresses,
                                p,
                                |s| {
                                    s.config.hud.show_keypresses = !s.config.hud.show_keypresses;
                                    s.config_dirty = true;
                                },
                            ))
                            .child(toggle_row(
                                "t-guide",
                                "Surf Guide",
                                s.config.hud.show_surf_guide,
                                p,
                                |s| {
                                    s.config.hud.show_surf_guide = !s.config.hud.show_surf_guide;
                                    s.config_dirty = true;
                                },
                            )),
                    )
                    .child(
                        col()
                            .key("hud-col-r")
                            .grow(1.0)
                            .gap(6.0)
                            .child(toggle_row(
                                "t-pb",
                                "PB Delta",
                                s.config.hud.show_pb_delta,
                                p,
                                |s| {
                                    s.config.hud.show_pb_delta = !s.config.hud.show_pb_delta;
                                    s.config_dirty = true;
                                },
                            ))
                            .child(toggle_row(
                                "t-peak",
                                "Peak Speed",
                                s.config.hud.show_peak_speed,
                                p,
                                |s| {
                                    s.config.hud.show_peak_speed = !s.config.hud.show_peak_speed;
                                    s.config_dirty = true;
                                },
                            ))
                            .child(toggle_row(
                                "t-sync",
                                "Strafe Sync",
                                s.config.hud.show_strafe_sync,
                                p,
                                |s| {
                                    s.config.hud.show_strafe_sync = !s.config.hud.show_strafe_sync;
                                    s.config_dirty = true;
                                },
                            ))
                            .child(toggle_row(
                                "t-xhair",
                                "Crosshair",
                                s.config.hud.show_crosshair,
                                p,
                                |s| {
                                    s.config.hud.show_crosshair = !s.config.hud.show_crosshair;
                                    s.config_dirty = true;
                                },
                            )),
                    ),
            )
            .child(primary_button(
                "p-resume-2",
                "DONE & RESUME",
                0.0,
                38.0,
                p,
                |s| {
                    s.listening_bind = None;
                    s.pending_action = UiAction::ResumeGame;
                },
            )),
        PauseTab::Keybinds => col()
            .key("pause-keybinds")
            .w_full()
            .gap(10.0)
            .child(
                col()
                    .key("pause-kb-scroll")
                    .w_full()
                    .max_h(410.0)
                    .scroll(ScrollSpec::default())
                    .child(keybinds_editor("pause", s, p, hair)),
            )
            .child(primary_button(
                "p-resume-3",
                "DONE & RESUME",
                0.0,
                38.0,
                p,
                |s| {
                    s.listening_bind = None;
                    s.pending_action = UiAction::ResumeGame;
                },
            )),
    };

    let mut card = col()
        .key("pause-card")
        .w(560.0)
        .padding(24.0)
        .gap(14.0)
        .fill(p.surface)
        .shadow(4.0, 24.0, p.shadow);
    card = apply_corners(card, p.radius_card, p);
    card = apply_border(card, stroke, p.border_strong, p, true);

    if p.card_blur > 0.0 {
        card = card.backdrop_blur(p.card_blur);
    }
    match p.fx.card_fx {
        CardFx::GlassLens => {
            card = card.child(
                effect(fx::LENS)
                    .key("pause-glass-lens")
                    .dim((p.surface.a / 0.42).min(1.0))
                    .effect_data([
                        p.fx.glass_frost,
                        p.fx.glass_bevel,
                        p.fx.glass_dispersion,
                        p.fx.glass_veil,
                    ])
                    .effect_backdrop(true)
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(p.radius_card)
                    .inert(),
            );
        }
        CardFx::FlutedGlass => {
            card = card.child(
                effect(fx::FLUTED_GLASS)
                    .key("pause-fluted-bg")
                    .dim((p.surface.a / 0.42).min(1.0))
                    .effect_data([
                        p.fx.fluted_rib,
                        (p.fx.fluted_rib * 0.65).clamp(4.0, 22.0),
                        p.fx.glass_frost,
                        p.fx.glass_dispersion,
                    ])
                    .effect_backdrop(true)
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(p.radius_card)
                    .inert(),
            );
        }
        CardFx::Plastic => {
            card = card.child(
                effect(fx::PLASTIC)
                    .key("pause-plastic-bg")
                    .dim(p.surface.a)
                    .effect_data([
                        7.0,
                        p.fx.plastic_roughness,
                        p.fx.plastic_dome,
                        p.fx.plastic_bevel,
                    ])
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(p.radius_card)
                    .inert(),
            );
        }
        CardFx::NeonGlow | CardFx::Electric => {
            let bleed = (p.fx.glow_radius + 8.0).clamp(12.0, 44.0);
            card = card
                .child(
                    effect(fx::GLOW)
                        .key("pause-neon-glow")
                        .effect_data([2.0, -1.0, p.fx.glow_intensity, p.fx.glow_radius])
                        .effect_bleed(bleed)
                        .absolute(0.0, 0.0)
                        .w_full()
                        .h_full()
                        .radius(p.radius_card)
                        .inert(),
                )
                .child(
                    effect(fx::ELECTRIC)
                        .key("pause-neon-elec")
                        .effect_data([p.fx.glow_intensity, p.fx.electric_amplitude, 1.0, -1.0])
                        .effect_bleed(16.0)
                        .absolute(0.0, 0.0)
                        .w_full()
                        .h_full()
                        .radius(p.radius_card)
                        .inert(),
                );
        }
        CardFx::Solid | CardFx::MetalTube => {
            if p.studio_lighting() {
                card = card.child(
                    effect(fx::GLOW)
                        .key("pause-lit-glow")
                        .effect_data([0.0, 5.0, 0.65, 22.0])
                        .effect_bleed(24.0)
                        .absolute(0.0, 0.0)
                        .w_full()
                        .h_full()
                        .radius(p.radius_card)
                        .inert(),
                );
            }
        }
    }

    card = card
        .child(header)
        .child(el().key("pause-sep").w_full().h(hair).fill(p.separator))
        .child(body);

    if p.fx.card_fx == CardFx::MetalTube {
        card = card.child(
            effect(fx::LIQUID_METAL)
                .key("pause-metal-tube")
                .effect_data([
                    p.fx.metal_alloy.index(),
                    p.fx.metal_tube_width,
                    p.fx.metal_flow,
                    0.0,
                ])
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(p.radius_card)
                .inert(),
        );
    }

    col()
        .key("pause-backdrop")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        .fill(p.scrim)
        .child(card)
}

fn pause_tab_switcher(current: PauseTab, p: ThemePalette, hair: f32) -> El {
    let stroke = p.stroke(hair);
    let tab_btn = |key: &str, label: &str, tab: PauseTab| {
        let active = current == tab;
        let mut b = el()
            .key(key)
            .px(11.0)
            .h(28.0)
            .center()
            .fill(if active { p.accent } else { Color::TRANSPARENT })
            .hover(if active { p.accent } else { p.surface_hover })
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut UiState| {
                s.pause_tab = tab;
                s.listening_bind = None;
            })
            .child(text(label).font(FONT_STAT_LABEL).color(if active {
                p.accent_text
            } else {
                p.text_secondary
            }));
        b = apply_corners(b, (p.radius_control - 2.0).max(0.0).min(10.0), p);
        apply_tactile(b, p)
    };

    apply_corners(
        row()
            .key("pause-tabs")
            .padding(3.0)
            .gap(3.0)
            .fill(p.control_track)
            .border(stroke, p.border)
            .child(tab_btn("tab-overview", "MENU", PauseTab::Overview))
            .child(tab_btn("tab-settings", "SETTINGS", PauseTab::Settings))
            .child(tab_btn("tab-keybinds", "KEYBINDS", PauseTab::Keybinds)),
        p.radius_control.min(12.0),
        p,
    )
}

fn stat_tile(label: &str, value: String, value_color: Color, p: ThemePalette, hair: f32) -> El {
    let stroke = p.stroke(hair);
    apply_corners(
        col()
            .key(format!("tile-{label}"))
            .grow(1.0)
            .padding(10.0)
            .gap(3.0)
            .fill(p.surface_elevated)
            .border(stroke, p.border)
            .child(text(label).font(FONT_STAT_LABEL).color(p.text_muted))
            .child(text(value).font(FONT_STAT_VALUE).color(value_color)),
        p.radius_control.min(12.0),
        p,
    )
}

#[allow(clippy::too_many_arguments)]
fn slider_block(
    key: &str,
    label: &str,
    value_str: String,
    value: f32,
    range: std::ops::RangeInclusive<f32>,
    kit: &rune_kit::Kit,
    p: ThemePalette,
    on_change: fn(&mut UiState, f32),
) -> El {
    col()
        .key(key)
        .w_full()
        .gap(6.0)
        .child(
            row()
                .key("hdr")
                .w_full()
                .justify_between()
                .center_y()
                .child(text(label).font(FONT_STAT_LABEL).color(p.text_secondary))
                .child(
                    text(value_str.clone())
                        .font(FONT_SMALL_MONO)
                        .color(p.text)
                        .align(Align::End),
                ),
        )
        .child(
            rune_kit::Slider::new(format!("{key}-inner"), value)
                .range(range)
                .label(label)
                .hide_label()
                .value_text(value_str)
                .fill()
                .on_change(move |s: &mut UiState, v, _| on_change(s, v))
                .build(kit),
        )
}

pub(super) fn toggle_row(
    key: &str,
    label: &str,
    on: bool,
    p: ThemePalette,
    flip: impl Fn(&mut UiState) + 'static,
) -> El {
    let (w, h, k) = (34.0, 20.0, 16.0);
    let inset = (h - k) / 2.0;
    let sw_rad = if p.radius_pill == 0.0 { 0.0 } else { h / 2.0 };
    let k_rad = if p.radius_pill == 0.0 { 0.0 } else { k / 2.0 };
    row()
        .key(key)
        .w_full()
        .h(30.0)
        .px(8.0)
        .center_y()
        .justify_between()
        .radius((p.radius_control - 2.0).max(0.0).min(8.0))
        .hover(p.surface_hover)
        .cursor(Cursor::Pointer)
        .on_press(flip)
        .child(text(label).font(FONT_LABEL).color(p.text))
        .child(
            el().key("sw")
                .size(w, h)
                .radius(sw_rad)
                .fill(if on { p.accent } else { p.control_off })
                .motion(p.spring)
                .child(
                    el().key("knob")
                        .size(k, k)
                        .absolute(if on { w - k - inset } else { inset }, inset)
                        .radius(k_rad)
                        .fill(p.knob),
                ),
        )
}

fn keybind_summary_row(key_str: &str, desc: &str, p: ThemePalette) -> El {
    row()
        .key(format!("kb-{desc}"))
        .w_full()
        .center_y()
        .gap(10.0)
        .child(
            el().key("key").w(88.0).shrink_by(0.0).child(
                text(key_str.to_string())
                    .font(FONT_SMALL_MONO)
                    .color(p.positive),
            ),
        )
        .child(text(desc).font(FONT_SMALL_MONO).color(p.text_secondary))
}

fn primary_button(
    key: &str,
    label: &str,
    width: f32,
    height: f32,
    p: ThemePalette,
    on_press: impl Fn(&mut UiState) + 'static,
) -> El {
    let rad = p.radius_control;
    if p.outline_buttons {
        let mut button = el()
            .key(key)
            .h(height)
            .center()
            .fill(p.surface.alpha(0.86))
            .hover(p.surface_hover)
            .press(p.surface_press)
            .border(1.5, p.accent)
            .cursor(Cursor::Pointer)
            .on_press(on_press)
            .child(text(label).font(FONT_BUTTON).color(p.accent));
        button = apply_tactile(apply_corners(button, rad, p), p).slant(p.button_slant);
        return if width > 0. {
            button.w(width).shrink_by(0.)
        } else {
            button.w_full()
        };
    }
    let btn_fill = match p.fx.button_fx {
        ButtonFx::MetalTube => Color::srgb_u8(20, 22, 28),
        ButtonFx::MetalFill | ButtonFx::PlasticCap => Color::TRANSPARENT,
        _ => p.accent,
    };
    let label_color = match p.fx.button_fx {
        ButtonFx::MetalTube => p.accent,
        ButtonFx::MetalFill => Color::srgb_u8(12, 14, 18),
        _ => p.accent_text,
    };

    let mut b = el()
        .key(key)
        .h(height)
        .center()
        .fill(btn_fill)
        .hover(match p.fx.button_fx {
            ButtonFx::MetalTube => Color::srgb_u8(30, 33, 42),
            ButtonFx::MetalFill | ButtonFx::PlasticCap => Color::WHITE.alpha(0.14),
            _ => p.accent_hover,
        })
        .press(btn_fill)
        .cursor(Cursor::Pointer)
        .on_press(on_press);

    b = apply_corners(b, rad, p);
    b = apply_tactile(b, p);
    if p.button_slant.abs() > 0.001 {
        b = b.slant(p.button_slant);
    }
    if p.studio_lighting() {
        b = b.mark(lit::EMISSIVE);
    }

    // Live-tunable GPU FX on the primary CTA
    match p.fx.button_fx {
        ButtonFx::MetalTube => {
            b = b.child(
                effect(fx::LIQUID_METAL)
                    .key("btn-metal-tube")
                    .effect_data([
                        p.fx.metal_alloy.index(),
                        (p.fx.metal_tube_width + 0.6).min(8.0),
                        p.fx.metal_flow,
                        1.0,
                    ])
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(rad)
                    .inert(),
            );
        }
        ButtonFx::MetalFill => {
            b = b.child(
                effect(fx::LIQUID_METAL)
                    .key("btn-metal-fill")
                    .effect_data([p.fx.metal_alloy.index(), 0.0, p.fx.metal_flow, 1.0])
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(rad)
                    .inert(),
            );
        }
        ButtonFx::PlasticCap => {
            b = b.child(
                effect(fx::PLASTIC)
                    .key("btn-plastic-cap")
                    .effect_data([
                        6.0,
                        (p.fx.plastic_roughness * 0.45).clamp(0.05, 1.0),
                        p.fx.plastic_dome.max(0.24),
                        (p.fx.plastic_bevel * 0.75).clamp(2.0, 10.0),
                    ])
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(rad)
                    .inert(),
            );
        }
        ButtonFx::NeonAura => {
            let bleed = (p.fx.glow_radius + 4.0).clamp(10.0, 38.0);
            b = b.child(
                effect(fx::GLOW)
                    .key("btn-neon-aura")
                    .effect_data([2.0, -1.0, p.fx.glow_intensity, p.fx.glow_radius])
                    .effect_bleed(bleed)
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(rad)
                    .inert(),
            );
        }
        ButtonFx::Shimmer => {
            b = b.child(
                effect(fx::SHIMMER)
                    .key("btn-ember-shimmer")
                    .effect_data([0.34, 2.2, 34.0, 0.38])
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(rad)
                    .inert(),
            );
        }
        ButtonFx::GlassRim => {
            b = b.border_gradient(1.0, Color::WHITE.alpha(0.65), Color::WHITE.alpha(0.18));
        }
        ButtonFx::Solid => {}
    }

    b = b.child(text(label).font(FONT_BUTTON).color(label_color));

    if width > 0.0 {
        b = b.w(width).shrink_by(0.0);
    } else {
        b = b.w_full();
    }
    b
}

fn secondary_button(
    key: &str,
    label: &str,
    width: f32,
    height: f32,
    p: ThemePalette,
    hair: f32,
    on_press: impl Fn(&mut UiState) + 'static,
) -> El {
    let stroke = p.stroke(hair);
    let rad = p.radius_control;
    let fill = if p.theme == MenuTheme::TactilePlastic {
        Color::TRANSPARENT
    } else {
        p.surface_elevated
    };
    let mut b = el()
        .key(key)
        .w(width)
        .h(height)
        .shrink_by(0.0)
        .center()
        .fill(fill)
        .hover(p.surface_hover)
        .press(p.surface_press)
        .border(stroke, p.border_strong)
        .cursor(Cursor::Pointer)
        .on_press(on_press);
    b = apply_corners(b, rad, p);
    b = apply_tactile(b, p);
    if p.studio_lighting() {
        b = b.mark(lit::CONTROL);
    }
    if p.theme == MenuTheme::TactilePlastic {
        b = b.child(
            effect(fx::PLASTIC)
                .key("sec-dished-cap")
                .effect_data([9.0, 0.70, -0.40, 4.5])
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(rad)
                .inert(),
        );
    }
    b.child(text(label).font(FONT_BUTTON).color(p.text))
}

fn secondary_button_flex(
    key: &str,
    label: &str,
    height: f32,
    p: ThemePalette,
    hair: f32,
    on_press: impl Fn(&mut UiState) + 'static,
) -> El {
    let stroke = p.stroke(hair);
    let rad = p.radius_control;
    let fill = if p.theme == MenuTheme::TactilePlastic {
        Color::TRANSPARENT
    } else {
        p.surface_elevated
    };
    let mut b = el()
        .key(key)
        .grow(1.0)
        .h(height)
        .center()
        .fill(fill)
        .hover(p.surface_hover)
        .press(p.surface_press)
        .border(stroke, p.border_strong)
        .cursor(Cursor::Pointer)
        .on_press(on_press);
    b = apply_corners(b, rad, p);
    b = apply_tactile(b, p);
    if p.theme == MenuTheme::TactilePlastic {
        b = b.child(
            effect(fx::PLASTIC)
                .key("sec-flex-cap")
                .effect_data([9.0, 0.70, -0.40, 4.5])
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(rad)
                .inert(),
        );
    }
    b.child(text(label).font(FONT_BUTTON).color(p.text))
}

fn danger_button(
    key: &str,
    label: &str,
    height: f32,
    p: ThemePalette,
    hair: f32,
    on_press: impl Fn(&mut UiState) + 'static,
) -> El {
    let stroke = p.stroke(hair);
    let mut b = el()
        .key(key)
        .w_full()
        .h(height)
        .center()
        .fill(p.negative.alpha(0.14))
        .hover(p.negative.alpha(0.26))
        .press(p.negative.alpha(0.34))
        .border(stroke, p.negative.alpha(0.45))
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(text(label).font(FONT_BUTTON).color(p.negative));
    b = apply_corners(b, p.radius_control, p);
    apply_tactile(b, p)
}

pub fn info_toast(msg: &str, p: ThemePalette) -> El {
    row()
        .key("info-toast-wrap")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .items_end()
        .justify_center()
        .pb(space::S6)
        .inert()
        .child(apply_corners(
            el().key("info-toast")
                .px(16.0)
                .py(10.0)
                .fill(p.surface_elevated)
                .border(1.0, p.accent)
                .child(text(msg.to_string()).font(FONT_LABEL).color(p.text)),
            p.radius_control.min(12.0),
            p,
        ))
}

pub fn error_toast(err: &str, p: ThemePalette) -> El {
    row()
        .key("error-toast-wrap")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .items_end()
        .justify_center()
        .pb(space::S6)
        .inert()
        .child(apply_corners(
            el().key("error-toast")
                .px(16.0)
                .py(10.0)
                .fill(p.negative)
                .child(
                    text(format!("ERROR: {err}"))
                        .font(FONT_LABEL)
                        .color(Color::WHITE),
                ),
            p.radius_control.min(12.0),
            p,
        ))
}
