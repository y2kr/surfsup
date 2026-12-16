use super::{SidebarTab, UiState, menus, theme::ThemePalette};
use crate::config::{Backdrop, ButtonFx, CardFx, MenuTheme, MetalAlloy, ThemeTuning};
use crate::game::{HudSnapshot, KeyVisualState, RunPhase};
use rune::tok::TextStyle;
use rune::{Color, Cursor, El, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{ColorPicker, Hsv, Slider};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ColorTarget {
    Accent,
    Surface,
    Text,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TuneSection {
    All,
    Color,
    Fx,
    Shape,
    Light,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Preview {
    Courses,
    Hud,
    Pause,
}

pub(super) const PREVIEW_WIDTH: f32 = 1040.;

pub(crate) fn sample_run(tick_rate: crate::physics::TickRate) -> HudSnapshot {
    HudSnapshot {
        tutorial: None,
        stage_label: None,
        active_bonus_label: None,
        split_popup: None,
        restart_hold: None,
        level_name: "01 - First Wave".to_string(),
        tier: 1,
        medal_times: crate::progression::MedalTimes::from_platinum(3.30),
        best_medal: Some(crate::progression::Medal::Gold),
        player_progress: crate::progression::progress_from_xp(1_450),
        phase: RunPhase::Running,
        elapsed_secs: 4.825,
        personal_best: Some(4.610),
        speed: 642.0,
        speed_delta: 18.0,
        peak_speed: 780.0,
        start_speed_xyz: Some(462.0),
        strafe_sync_pct: 91.0,
        on_ground: false,
        on_ramp: false,
        keys: KeyVisualState {
            a: true,
            jump: true,
            ..Default::default()
        },
        finish_summary: None,
        has_checkpoint: false,
        used_checkpoint: false,
        zone_editor_hud: None,
        fps: 144.0,
        tick_rate,
    }
}

// Reuse the game's actual controls without creating a game session or accepting input.
pub(super) fn run_preview(s: &UiState, p: ThemePalette, hair: f32) -> El {
    let snap = sample_run(s.config.tick_rate);
    let paused = s.preview == Preview::Pause;
    let mut hud = s.config.hud.clone();
    hud.show_surf_guide = false;
    let mut stage = el()
        .key("run-preview")
        .grow(1.)
        .min_w(0.)
        .h_full()
        .clip_rounded(12.)
        .child(super::hud::hud_view(
            &snap,
            &hud,
            &s.config.keybinds,
            p,
            hair,
            paused,
        ));
    if paused {
        stage = stage.child(menus::pause_panel(
            s,
            Some(&snap),
            super::PauseTab::Overview,
            p,
            hair,
        ));
    }
    stage.inert()
}

const TITLE: TextStyle = TextStyle::new(16., 650.);
const LABEL: TextStyle = TextStyle::new(11.5, 550.);
const CAPTION: TextStyle = TextStyle::new(10., 650.).tracking(0.7);
const VALUE: TextStyle = TextStyle::new(11., 500.).mono();

fn button(
    key: &str,
    name: &str,
    active: bool,
    p: ThemePalette,
    action: impl Fn(&mut UiState) + 'static,
) -> El {
    el().key(key)
        .h(30.)
        .px(8.)
        .center()
        .radius(6.)
        .fill(if active { p.accent } else { p.surface_elevated })
        .hover(if active {
            p.accent_hover
        } else {
            p.surface_hover
        })
        .cursor(Cursor::Pointer)
        .on_press(action)
        .child(
            text(name)
                .font(LABEL)
                .color(if active { p.accent_text } else { p.text }),
        )
}

pub(super) fn panel(s: &UiState, live: ThemePalette, hair: f32, width: f32) -> El {
    // Keep the editor legible even when experimenting with extreme palette settings.
    let mut p = MenuTheme::MidnightAmber.palette();
    p.accent = Color::srgb(0x7de3ca);
    p.accent_hover = Color::srgb(0xa6f4df);
    p.accent_soft = p.accent.alpha(0.13);
    let mut tabs = row().key("admin-tabs").w_full().gap(4.);
    for (tab, label) in [
        (SidebarTab::Presets, "Presets"),
        (SidebarTab::Tune, "Tune"),
        (SidebarTab::Settings, "Settings"),
        (SidebarTab::Keybinds, "Keybinds"),
    ] {
        tabs = tabs.child(
            button(label, label, s.sidebar_tab == tab, p, move |s| {
                s.sidebar_tab = tab;
                s.listening_bind = None;
            })
            .grow(1.),
        );
    }
    let body = match s.sidebar_tab {
        SidebarTab::Presets => presets(s, p),
        SidebarTab::Tune => controls(s, live, p, (width - 96.).clamp(48., 334.)),
        SidebarTab::Settings => menus::game_settings(s, p, hair),
        SidebarTab::Keybinds => menus::keybinds_editor("admin", s, p, hair),
    };
    let mut dock = col()
        .key("admin-panel")
        .w((width - 56.).clamp(1., 374.))
        .h_full()
        .shrink_by(0.)
        .padding(16.)
        .gap(12.)
        .radius(14.)
        .fill(p.surface)
        .border(hair, p.border_strong)
        .shadow(3., 16., p.shadow)
        .child(
            row()
                .key("admin-title")
                .w_full()
                .center_y()
                .justify_between()
                .child(
                    col()
                        .gap(3.)
                        .child(text("UI ADMIN").font(CAPTION).color(p.text_secondary))
                        .child(text(live.theme.name()).font(TITLE).color(p.text)),
                )
                .child(button(
                    "close-admin",
                    "Close   F9",
                    false,
                    p,
                    UiState::toggle_admin,
                )),
        )
        .child(tabs);
    if s.sidebar_tab == SidebarTab::Tune {
        let mut tools = row().key("tune-tools").w_full().gap(4.).center_y();
        if width >= PREVIEW_WIDTH {
            for (preview, label) in [
                (Preview::Courses, "Courses"),
                (Preview::Hud, "HUD"),
                (Preview::Pause, "Pause"),
            ] {
                tools = tools.child(button(label, label, s.preview == preview, p, move |s| {
                    s.preview = preview
                }));
            }
        }
        let mut sections = row().key("tune-sections").w_full().gap(4.).center_y();
        for (sec, label) in [
            (TuneSection::All, "All"),
            (TuneSection::Color, "Color"),
            (TuneSection::Fx, "FX"),
            (TuneSection::Shape, "Shape"),
            (TuneSection::Light, "Light"),
        ] {
            sections = sections.child(
                button(
                    &format!("sec-{label}"),
                    label,
                    s.tune_section == sec,
                    p,
                    move |s| s.tune_section = sec,
                )
                .grow(1.),
            );
        }
        dock = dock
            .child(tools.child(el().grow(1.)).child(button(
                "reset-preset",
                "Reset preset",
                false,
                p,
                UiState::reset_theme,
            )))
            .child(sections);
    }
    dock.child(
        col()
            .key(format!("admin-scroll-{:?}", s.sidebar_tab))
            .grow(1.)
            .min_h(0.)
            .w_full()
            .scroll(ScrollSpec::default())
            .pr(8.)
            .pb(12.)
            .child(body),
    )
}

fn presets(s: &UiState, p: ThemePalette) -> El {
    let mut grid = col().key("presets").w_full().gap(7.);
    for pair in MenuTheme::ALL.chunks(2) {
        let mut line = row().key(pair[0].name()).w_full().gap(7.);
        for &theme in pair {
            let active = theme == s.config.theme;
            let sample = s.config.palette_for(theme);
            let mut strip = row().key("palette").w_full().h(12.).clip_rounded(4.);
            for color in [
                sample.bg,
                sample.surface_elevated,
                sample.accent_secondary,
                sample.accent,
            ] {
                strip = strip.child(el().grow(1.).h_full().fill(color));
            }
            line = line.child(
                col()
                    .key(format!("preset-{theme:?}"))
                    .grow(1.)
                    .min_w(0.)
                    .w(0.)
                    .padding(10.)
                    .gap(7.)
                    .radius(9.)
                    .border(
                        if active { 1.5 } else { 1. },
                        if active { p.accent } else { p.border },
                    )
                    .fill(if active {
                        p.accent_soft
                    } else {
                        p.surface_elevated
                    })
                    .hover(p.surface_hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut UiState, tx: &mut Tx| s.set_theme(theme, tx))
                    .child(strip)
                    .child(
                        row()
                            .w_full()
                            .center_y()
                            .justify_between()
                            .child(text(theme.name()).font(LABEL).color(if active {
                                p.accent
                            } else {
                                p.text
                            }))
                            .child(
                                text(if s.config.theme_tuning.contains_key(&theme) {
                                    "*"
                                } else {
                                    ""
                                })
                                .font(VALUE)
                                .color(p.accent),
                            ),
                    ),
            );
        }
        grid = grid.child(line);
    }
    grid
}

impl UiState {
    fn tune(&mut self, edit: impl FnOnce(&mut ThemeTuning)) {
        if self.admin_open && self.screen == crate::game::AppScreen::LevelSelect {
            edit(
                self.config
                    .theme_tuning
                    .entry(self.config.theme)
                    .or_default(),
            );
            self.config_dirty = true;
        }
    }

    fn reset_theme(&mut self) {
        if self.admin_open && self.screen == crate::game::AppScreen::LevelSelect {
            self.config_dirty |= self
                .config
                .theme_tuning
                .remove(&self.config.theme)
                .is_some();
        }
    }
}

fn controls(s: &UiState, live: ThemePalette, p: ThemePalette, picker_width: f32) -> El {
    let kit = p.kit();
    let tuning = s.config.theme_tuning.get(&live.theme);
    let target = s.color_target;
    let (color, saved) = match target {
        ColorTarget::Accent => (live.accent, tuning.and_then(|t| t.accent_hsv)),
        ColorTarget::Surface => (live.surface, tuning.and_then(|t| t.surface_hsv)),
        ColorTarget::Text => (live.text, tuning.and_then(|t| t.text_hsv)),
    };
    // Preserve the selected hue through black and grey, where RGB loses it.
    let hsv = saved
        .map(|[h, s, v]| Hsv { h, s, v })
        .unwrap_or_else(|| Hsv::from_color(color));
    let mut targets = row().key("color-targets").w_full().gap(4.).center_y();
    for (channel, label) in [
        (ColorTarget::Accent, "Accent"),
        (ColorTarget::Surface, "Surface"),
        (ColorTarget::Text, "Text"),
    ] {
        targets = targets.child(
            button(label, label, target == channel, p, move |s| {
                s.color_target = channel
            })
            .grow(1.),
        );
    }
    targets = targets.child(text(hsv.hex()).font(VALUE).color(p.text_secondary).ml(6.));
    let heading = |label: &str| text(label).font(CAPTION).color(p.accent).mt(5.);
    let field = |name: &str, value: &str| {
        row()
            .w_full()
            .center_y()
            .justify_between()
            .child(text(name).font(LABEL).color(p.text))
            .child(text(value).font(VALUE).color(p.text_secondary))
    };
    let mut body = col().key("theme-tuning").w_full().gap(10.);
    let sec = s.tune_section;
    let show = |group: TuneSection| sec == TuneSection::All || sec == group;

    let slider = |name: &'static str,
                  value: f32,
                  range: std::ops::RangeInclusive<f32>,
                  step: f32,
                  update: fn(&mut ThemeTuning, f32)| {
        let label = if step >= 1. {
            format!("{value:.0}")
        } else {
            format!("{value:.2}")
        };
        col()
            .key(name)
            .w_full()
            .gap(3.)
            .child(field(name, &label))
            .child(
                Slider::new(format!("tune-{name}"), value)
                    .label(name)
                    .hide_label()
                    .range(range)
                    .step(step)
                    .fill()
                    .value_text(label)
                    .on_change(move |s: &mut UiState, v, _| s.tune(|t| update(t, v)))
                    .build(&kit),
            )
    };

    if show(TuneSection::Color) {
        body = body.child(targets).child(
            ColorPicker::new(hsv)
                .size(picker_width, 100.)
                .on_change(move |s: &mut UiState, hsv, _| {
                    let value = Some([hsv.h, hsv.s, hsv.v]);
                    s.tune(|t| match target {
                        ColorTarget::Accent => t.accent_hsv = value,
                        ColorTarget::Surface => t.surface_hsv = value,
                        ColorTarget::Text => t.text_hsv = value,
                    })
                })
                .build(&kit),
        );
    }

    if show(TuneSection::Fx) {
        let pos = Backdrop::ALL
            .iter()
            .position(|&b| b == live.backdrop)
            .unwrap();
        let cycle_bg = |offset: usize| {
            move |s: &mut UiState| {
                s.tune(|t| t.backdrop = Some(Backdrop::ALL[(pos + offset) % Backdrop::ALL.len()]));
            }
        };
        let card_pos = CardFx::ALL
            .iter()
            .position(|&c| c == live.fx.card_fx)
            .unwrap();
        let cycle_card = |offset: usize| {
            move |s: &mut UiState| {
                s.tune(|t| {
                    t.card_fx = Some(CardFx::ALL[(card_pos + offset) % CardFx::ALL.len()])
                });
            }
        };
        let btn_pos = ButtonFx::ALL
            .iter()
            .position(|&b| b == live.fx.button_fx)
            .unwrap();
        let cycle_btn = |offset: usize| {
            move |s: &mut UiState| {
                s.tune(|t| {
                    t.button_fx = Some(ButtonFx::ALL[(btn_pos + offset) % ButtonFx::ALL.len()])
                });
            }
        };
        let alloy_pos = MetalAlloy::ALL
            .iter()
            .position(|&a| a == live.fx.metal_alloy)
            .unwrap();
        let cycle_alloy = |offset: usize| {
            move |s: &mut UiState| {
                s.tune(|t| {
                    t.metal_alloy =
                        Some(MetalAlloy::ALL[(alloy_pos + offset) % MetalAlloy::ALL.len()])
                });
            }
        };

        body = body
            .child(heading("BACKDROP & MATERIALS"))
            .child(
                row()
                    .key("backdrop")
                    .w_full()
                    .center_y()
                    .justify_between()
                    .child(button("prev", "<", false, p, cycle_bg(Backdrop::ALL.len() - 1)).w(36.))
                    .child(text(live.backdrop.name()).font(LABEL).color(p.text))
                    .child(button("next", ">", false, p, cycle_bg(1)).w(36.)),
            )
            .child(slider(
                "Backdrop strength",
                live.backdrop_strength,
                0.0..=1.,
                0.01,
                |t, v| t.backdrop_strength = Some(v),
            ))
            .child(slider(
                "Effect speed",
                live.fx_speed,
                0.0..=3.,
                0.05,
                |t, v| t.fx_speed = Some(v),
            ))
            .child(field("Card shader", live.fx.card_fx.name()))
            .child(
                row()
                    .key("card-fx-row")
                    .w_full()
                    .center_y()
                    .justify_between()
                    .child(
                        button(
                            "card-fx-prev",
                            "<",
                            false,
                            p,
                            cycle_card(CardFx::ALL.len() - 1),
                        )
                        .w(36.),
                    )
                    .child(text(live.fx.card_fx.name()).font(LABEL).color(p.text))
                    .child(button("card-fx-next", ">", false, p, cycle_card(1)).w(36.)),
            )
            .child(field("Button shader", live.fx.button_fx.name()))
            .child(
                row()
                    .key("btn-fx-row")
                    .w_full()
                    .center_y()
                    .justify_between()
                    .child(
                        button(
                            "btn-fx-prev",
                            "<",
                            false,
                            p,
                            cycle_btn(ButtonFx::ALL.len() - 1),
                        )
                        .w(36.),
                    )
                    .child(text(live.fx.button_fx.name()).font(LABEL).color(p.text))
                    .child(button("btn-fx-next", ">", false, p, cycle_btn(1)).w(36.)),
            )
            .child(heading("LIQUID METAL"))
            .child(
                row()
                    .key("metal-alloy-row")
                    .w_full()
                    .center_y()
                    .justify_between()
                    .child(
                        button(
                            "alloy-prev",
                            "<",
                            false,
                            p,
                            cycle_alloy(MetalAlloy::ALL.len() - 1),
                        )
                        .w(36.),
                    )
                    .child(text(live.fx.metal_alloy.name()).font(LABEL).color(p.text))
                    .child(button("alloy-next", ">", false, p, cycle_alloy(1)).w(36.)),
            )
            .child(slider(
                "Metal flow",
                live.fx.metal_flow,
                0.0..=1.5,
                0.05,
                |t, v| t.metal_flow = Some(v),
            ))
            .child(slider(
                "Metal tube width",
                live.fx.metal_tube_width,
                1.0..=8.0,
                0.25,
                |t, v| t.metal_tube_width = Some(v),
            ))
            .child(slider(
                "Metal iridescence",
                live.fx.metal_iridescence,
                0.0..=1.0,
                0.02,
                |t, v| t.metal_iridescence = Some(v),
            ))
            .child(slider(
                "Metal dome",
                live.fx.metal_dome,
                0.0..=1.0,
                0.02,
                |t, v| t.metal_dome = Some(v),
            ))
            .child(slider(
                "Metal contrast",
                live.fx.metal_contrast,
                0.5..=2.0,
                0.05,
                |t, v| t.metal_contrast = Some(v),
            ))
            .child(heading("GLASS & FLUTED"))
            .child(slider(
                "Glass frost",
                live.fx.glass_frost,
                0.0..=1.0,
                0.02,
                |t, v| t.glass_frost = Some(v),
            ))
            .child(slider(
                "Glass dispersion",
                live.fx.glass_dispersion,
                0.0..=0.5,
                0.01,
                |t, v| t.glass_dispersion = Some(v),
            ))
            .child(slider(
                "Glass bevel",
                live.fx.glass_bevel,
                4.0..=32.0,
                1.0,
                |t, v| t.glass_bevel = Some(v),
            ))
            .child(slider(
                "Glass veil",
                live.fx.glass_veil,
                0.0..=0.85,
                0.02,
                |t, v| t.glass_veil = Some(v),
            ))
            .child(slider(
                "Fluted rib width",
                live.fx.fluted_rib,
                4.0..=36.0,
                1.0,
                |t, v| t.fluted_rib = Some(v),
            ))
            .child(heading("PLASTIC & GLOW"))
            .child(slider(
                "Plastic roughness",
                live.fx.plastic_roughness,
                0.05..=1.0,
                0.02,
                |t, v| t.plastic_roughness = Some(v),
            ))
            .child(slider(
                "Plastic dome",
                live.fx.plastic_dome,
                -0.8..=0.8,
                0.04,
                |t, v| t.plastic_dome = Some(v),
            ))
            .child(slider(
                "Plastic bevel",
                live.fx.plastic_bevel,
                1.0..=16.0,
                0.5,
                |t, v| t.plastic_bevel = Some(v),
            ))
            .child(slider(
                "Glow intensity",
                live.fx.glow_intensity,
                0.0..=2.2,
                0.05,
                |t, v| t.glow_intensity = Some(v),
            ))
            .child(slider(
                "Glow radius",
                live.fx.glow_radius,
                4.0..=36.0,
                1.0,
                |t, v| t.glow_radius = Some(v),
            ))
            .child(slider(
                "Electric amplitude",
                live.fx.electric_amplitude,
                0.5..=12.0,
                0.25,
                |t, v| t.electric_amplitude = Some(v),
            ));
    }

    if show(TuneSection::Shape) {
        body = body
            .child(heading("SHAPE & SPACING"))
            .child(slider(
                "Card radius",
                live.radius_card,
                0.0..=40.,
                1.,
                |t, v| t.card_radius = Some(v),
            ))
            .child(slider(
                "Control radius",
                live.radius_control.min(24.),
                0.0..=24.,
                1.,
                |t, v| t.control_radius = Some(v),
            ))
            .child(menus::toggle_row(
                "corners",
                "Continuous corners",
                live.continuous_corners,
                p,
                move |s| s.tune(|t| t.continuous_corners = Some(!live.continuous_corners)),
            ))
            .child(slider(
                "Card padding",
                live.card_padding,
                6.0..=30.,
                1.,
                |t, v| t.card_padding = Some(v),
            ))
            .child(slider("Card gap", live.card_gap, 4.0..=32., 1., |t, v| {
                t.card_gap = Some(v)
            }))
            .child(slider(
                "Course title size",
                live.title_size,
                12.0..=22.,
                0.5,
                |t, v| t.title_size = Some(v),
            ))
            .child(menus::toggle_row(
                "mono",
                "Monospace titles",
                live.mono_headings,
                p,
                move |s| s.tune(|t| t.mono_headings = Some(!live.mono_headings)),
            ))
            .child(heading("SURFACES"))
            .child(slider(
                "Surface opacity",
                live.surface.a,
                0.0..=1.,
                0.01,
                |t, v| t.surface_opacity = Some(v),
            ))
            .child(menus::toggle_row(
                "outline",
                "Outline buttons",
                live.outline_buttons,
                p,
                move |s| s.tune(|t| t.outline_buttons = Some(!live.outline_buttons)),
            ))
            .child(menus::toggle_row(
                "gradient",
                "Gradient borders",
                live.gradient_border,
                p,
                move |s| s.tune(|t| t.gradient_border = Some(!live.gradient_border)),
            ))
            .child(slider(
                "Border weight",
                live.border_width_mul,
                0.0..=4.,
                0.25,
                |t, v| t.border_width = Some(v),
            ))
            .child(slider(
                "Shadow opacity",
                live.shadow.a,
                0.0..=1.,
                0.01,
                |t, v| t.shadow = Some(v),
            ))
            .child(slider(
                "Menu blur",
                live.card_blur,
                0.0..=32.,
                1.,
                |t, v| t.card_blur = Some(v),
            ))
            .child(slider("HUD blur", live.hud_blur, 0.0..=32., 1., |t, v| {
                t.hud_blur = Some(v)
            }))
            .child(slider(
                "Pause dimming",
                live.scrim.a,
                0.0..=1.,
                0.01,
                |t, v| t.pause_dim = Some(v),
            ))
            .child(heading("BUTTON MOTION"))
            .child(slider(
                "Spring duration (s)",
                live.spring.duration,
                0.1..=1.,
                0.01,
                |t, v| t.duration = Some(v),
            ))
            .child(slider(
                "Bounce",
                live.spring.bounce,
                -0.3..=0.7,
                0.01,
                |t, v| t.bounce = Some(v),
            ))
            .child(slider(
                "Hover scale",
                live.hover_scale,
                1.0..=1.1,
                0.01,
                |t, v| t.hover_scale = Some(v),
            ))
            .child(slider(
                "Press scale",
                live.press_scale,
                0.8..=1.,
                0.01,
                |t, v| t.press_scale = Some(v),
            ))
            .child(slider(
                "Press depth",
                live.press_offset_y,
                0.0..=6.,
                0.25,
                |t, v| t.press_offset = Some(v),
            ))
            .child(slider(
                "Slant",
                live.button_slant,
                -0.2..=0.2,
                0.01,
                |t, v| t.slant = Some(v),
            ));
    }

    if show(TuneSection::Light) {
        body = body
            .child(heading("RAYTRACED LIGHTING"))
            .child(menus::toggle_row(
                "ray-light",
                "Raytraced lighting",
                live.fx.raytraced_lighting,
                p,
                move |s| s.tune(|t| t.raytraced_lighting = Some(!live.fx.raytraced_lighting)),
            ))
            .child(menus::toggle_row(
                "cursor-lamp",
                "Cursor-tracked lamp",
                live.fx.cursor_lamp,
                p,
                move |s| s.tune(|t| t.cursor_lamp = Some(!live.fx.cursor_lamp)),
            ))
            .child(menus::toggle_row(
                "gi-toggle",
                "Radiance-cascade GI",
                live.fx.gi_enabled,
                p,
                move |s| s.tune(|t| t.gi_enabled = Some(!live.fx.gi_enabled)),
            ))
            .child(slider(
                "Lamp intensity",
                live.fx.lamp_intensity,
                0.0..=3.0,
                0.05,
                |t, v| t.lamp_intensity = Some(v),
            ))
            .child(slider(
                "Lamp height",
                live.fx.lamp_height,
                20.0..=180.0,
                2.0,
                |t, v| t.lamp_height = Some(v),
            ))
            .child(slider(
                "Lamp softness",
                live.fx.lamp_radius,
                4.0..=50.0,
                1.0,
                |t, v| t.lamp_radius = Some(v),
            ))
            .child(slider(
                "Ambient light",
                live.fx.light_ambient,
                0.04..=0.60,
                0.02,
                |t, v| t.light_ambient = Some(v),
            ))
            .child(slider(
                "Bevel rim light",
                live.fx.light_rim,
                0.0..=2.5,
                0.05,
                |t, v| t.light_rim = Some(v),
            ))
            .child(slider(
                "Card elevation",
                live.fx.card_elevation,
                2.0..=18.0,
                0.5,
                |t, v| t.card_elevation = Some(v),
            ));
    }

    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::GameConfig, game::AppScreen, ui::ui_view};
    use rune::{Env, Runtime};

    fn state() -> UiState {
        UiState::new(vec![], Default::default(), GameConfig::default())
    }

    #[test]
    fn editor_is_hidden_by_default_and_locked_during_a_run() {
        let mut rt = Runtime::new(state(), ui_view, (1280., 720.), Env::default());
        rt.frame(0.);
        assert!(rt.find("admin-panel").is_none());
        assert!(rt.presented("courses-pane").is_some());
        rt.update(|s, _| s.toggle_admin());
        rt.frame(0.1);
        assert!(rt.find("admin-panel").is_some());
        rt.click("preset-LiquidGlass");
        rt.frame(0.1);
        assert_eq!(rt.state.config.theme, MenuTheme::LiquidGlass);
        rt.click("Tune");
        rt.frame(0.1);
        rt.click("Pause");
        rt.frame(0.1);
        assert!(rt.find("pause-card").is_some());
        assert_eq!(rt.state.screen, AppScreen::LevelSelect);
        let (x, y) = rt.find("resume-btn").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert!(matches!(
            rt.state.pending_action,
            crate::game::UiAction::None
        ));
        rt.click("HUD");
        rt.frame(0.1);
        assert!(rt.find("hud-layer").is_some());
        assert!(rt.find("pause-card").is_none());
        rt.click("Courses");
        rt.frame(0.1);
        rt.click("Surface");
        rt.frame(0.1);
        rt.click("tune-Backdrop strength");
        rt.frame(0.1);
        assert!(rt.state.config.palette().backdrop_strength < 0.9);
        rt.click("next");
        rt.frame(0.1);
        assert_eq!(rt.state.config.palette().backdrop, Backdrop::Grain);
        rt.click("reset-preset");
        rt.frame(0.1);
        assert_eq!(rt.state.config.palette().backdrop, Backdrop::Aurora);
        rt.click("close-admin");
        rt.frame(0.1);
        assert!(!rt.state.admin_open);
        for screen in [AppScreen::Playing, AppScreen::Paused] {
            rt.update(|s, tx| {
                s.screen = screen;
                s.toggle_admin();
                s.set_theme(MenuTheme::Pacific, tx);
                s.tune(|t| t.card_radius = Some(0.));
            });
            rt.frame(0.1);
            assert!(!rt.state.admin_open);
            assert!(rt.find("admin-panel").is_none());
            assert!(rt.find("pause-theme-grid").is_none());
            assert_eq!(rt.state.config.theme, MenuTheme::LiquidGlass);
            assert!(rt.state.config.theme_tuning.is_empty());
        }
        assert!(rt.presented("resume-btn").is_some());
    }

    #[test]
    fn hud_preview_keeps_the_timer_centred_and_fps_inside_the_stage() {
        for width in [PREVIEW_WIDTH, 1280.] {
            let mut s = state();
            s.toggle_admin();
            s.sidebar_tab = SidebarTab::Tune;
            s.preview = Preview::Hud;
            s.config.tick_rate = crate::physics::TickRate::Tick100;
            let mut rt = Runtime::new(s, ui_view, (width, 720.), Env::default());
            rt.frame(0.);
            let [x, _, w, _] = rt.presented("run-preview").unwrap().0;
            let [timer, _, tw, _] = rt.presented("timer-card").unwrap().0;
            let [fps, _, fw, _] = rt.presented("fps-badge").unwrap().0;
            assert!((timer + tw / 2. - x - w / 2.).abs() <= 1.);
            assert!(
                timer + tw <= fps && fps + fw <= x + w,
                "width {width}, stage ({x}, {w}), timer ({timer}, {tw}), FPS ({fps}, {fw})"
            );
        }
    }

    #[test]
    fn tuning_round_trips_and_reset_only_affects_the_active_preset() {
        let mut s = state();
        s.config = serde_json::from_str(r#"{"theme":"NordicFrost","sensitivity":2.25}"#).unwrap();
        assert_eq!(s.config.theme, MenuTheme::LiquidGlass);
        assert!(s.config.theme_tuning.is_empty());
        s.toggle_admin();
        for (i, theme) in MenuTheme::ALL.into_iter().enumerate() {
            s.config.theme = theme;
            s.tune(|t| {
                t.card_radius = Some(i as f32);
                t.accent_hsv = Some([120., 1., 1.]);
                t.backdrop = Some(Backdrop::Swirl);
                t.bounce = Some(0.42);
            });
            assert!(s.take_config_dirty());
        }
        s.config = serde_json::from_str(&serde_json::to_string(&s.config).unwrap()).unwrap();
        for (i, theme) in MenuTheme::ALL.into_iter().enumerate() {
            s.config.theme = theme;
            let p = s.config.palette();
            assert_eq!(p.theme, theme);
            assert_eq!(p.radius_card, i as f32);
            assert_eq!(p.accent, Color::srgb(0x00ff00));
            assert_eq!(p.spring.bounce, 0.42);
            assert_eq!(p.backdrop, Backdrop::Swirl);
            s.reset_theme();
            assert!(s.take_config_dirty());
            assert_eq!(s.config.palette().radius_card, theme.palette().radius_card);
            assert_eq!(s.config.sensitivity, 2.25);
        }
        assert!(s.config.theme_tuning.is_empty());
    }

    #[test]
    fn shader_and_lighting_knobs_update_live_and_persist() {
        let mut rt = Runtime::new(state(), ui_view, (1280., 720.), Env::default());
        rt.frame(0.);
        // Open UI Lab via the header button
        rt.click("open-admin-btn");
        rt.frame(0.1);
        assert!(rt.state.admin_open);
        rt.click("Tune");
        rt.frame(0.1);

        // Switch to FX section and cycle Card shader, Button shader, and Metal alloy
        rt.click("sec-FX");
        rt.frame(0.1);
        let initial_card = rt.state.config.palette().fx.card_fx;
        rt.click("card-fx-next");
        rt.frame(0.1);
        assert_ne!(rt.state.config.palette().fx.card_fx, initial_card);
        let initial_btn = rt.state.config.palette().fx.button_fx;
        rt.click("btn-fx-next");
        rt.frame(0.1);
        assert_ne!(rt.state.config.palette().fx.button_fx, initial_btn);
        let initial_alloy = rt.state.config.palette().fx.metal_alloy;
        rt.click("alloy-next");
        rt.frame(0.1);
        assert_ne!(rt.state.config.palette().fx.metal_alloy, initial_alloy);

        // Switch to Light section and enable raytraced lighting on a non-StudioLight preset
        rt.click("sec-Light");
        rt.frame(0.1);
        assert!(!rt.state.config.palette().studio_lighting());
        rt.click("ray-light");
        rt.frame(0.1);
        assert!(rt.state.config.palette().studio_lighting());

        // Round-trip through JSON
        let saved = serde_json::to_string(&rt.state.config).unwrap();
        let loaded: GameConfig = serde_json::from_str(&saved).unwrap();
        assert!(loaded.palette().studio_lighting());
        assert_eq!(loaded.palette().fx.card_fx, rt.state.config.palette().fx.card_fx);
        assert_eq!(loaded.palette().fx.metal_alloy, rt.state.config.palette().fx.metal_alloy);
    }
}
