use crate::config::GameConfig;
use crate::game::{format_surf_time, HudSnapshot, UiAction};
use crate::level::LevelEntry;
use crate::persistence::RecordsStore;
use crate::ui::{
    rgba, ACCENT_CORAL, ACCENT_EMERALD, ACCENT_GOLD, ACCENT_STEEL, BACKDROP_DIM, BORDER_STRONG,
    BORDER_SUBTLE, PANEL_BG_SOLID, PANEL_ELEVATED, SCREEN_BG, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use egui::{
    vec2, Align2, Area, Button, CentralPanel, Color32, CornerRadius, Frame, Id, Margin, Order,
    Pos2, Rect, RichText, ScrollArea, Sense, Slider, Stroke, StrokeKind, TopBottomPanel, Ui,
};

pub fn draw_level_select(
    ctx: &egui::Context,
    levels: &[LevelEntry],
    records: &RecordsStore,
    config: &mut GameConfig,
) -> (UiAction, bool) {
    let mut action = UiAction::None;
    let mut config_changed = false;

    let drawer_id = Id::new("level_select_settings_open");
    let mut settings_open = ctx.data_mut(|d| *d.get_temp_mut_or(drawer_id, true));

    TopBottomPanel::top("level_select_header")
        .frame(
            Frame::NONE
                .fill(Color32::from_rgb(10, 13, 18))
                .inner_margin(Margin {
                    left: 36,
                    right: 36,
                    top: 24,
                    bottom: 18,
                }),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label(
                        RichText::new("SURFSUP")
                            .size(34.0)
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    let (rule_rect, _) = ui.allocate_exact_size(vec2(72.0, 2.0), Sense::hover());
                    ui.painter()
                        .rect_filled(rule_rect, CornerRadius::ZERO, ACCENT_GOLD);
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new("66-TICK SOURCE MOVEMENT ENGINE")
                            .size(11.0)
                            .monospace()
                            .strong()
                            .color(TEXT_SECONDARY),
                    );
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let toggle_label = if settings_open {
                        "HIDE SETTINGS"
                    } else {
                        "SETTINGS"
                    };
                    if bf1_secondary_button(ui, toggle_label, vec2(128.0, 34.0)).clicked() {
                        settings_open = !settings_open;
                    }
                });
            });

            let rect = ui.max_rect();
            ui.painter().line_segment(
                [
                    Pos2::new(rect.left() - 36.0, rect.bottom() + 18.0),
                    Pos2::new(rect.right() + 36.0, rect.bottom() + 18.0),
                ],
                Stroke::new(1.0_f32, BORDER_SUBTLE),
            );
        });

    TopBottomPanel::bottom("level_select_footer")
        .frame(
            Frame::NONE
                .fill(Color32::from_rgb(10, 13, 18))
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .inner_margin(Margin::symmetric(36, 14)),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if bf1_secondary_button(ui, "RESCAN LEVELS/", vec2(148.0, 34.0)).clicked() {
                    action = UiAction::RefreshLevels;
                }

                ui.add_space(12.0);
                ui.label(
                    RichText::new("DROP .MAP FILES INTO LEVELS/ TO ADD COURSES")
                        .size(10.5)
                        .monospace()
                        .color(TEXT_MUTED),
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if bf1_danger_button(ui, "QUIT", vec2(96.0, 34.0)).clicked() {
                        action = UiAction::QuitApp;
                    }
                });
            });
        });

    CentralPanel::default()
        .frame(
            Frame::NONE
                .fill(SCREEN_BG)
                .inner_margin(Margin::symmetric(36, 24)),
        )
        .show(ctx, |ui| {
            let total_w = ui.available_width();
            let show_drawer = settings_open && total_w >= 720.0;
            let drawer_w = 310.0;
            let gap = 24.0;
            let list_w = if show_drawer {
                (total_w - drawer_w - gap).max(320.0)
            } else {
                total_w
            };

            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(list_w, ui.available_height()),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("SELECT COURSE")
                                    .size(12.0)
                                    .strong()
                                    .color(ACCENT_GOLD),
                            );
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(format!("{} AVAILABLE", levels.len()))
                                    .size(11.0)
                                    .monospace()
                                    .color(TEXT_MUTED),
                            );
                        });
                        ui.add_space(10.0);

                        ScrollArea::vertical()
                            .id_salt("level_list_scroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                if levels.is_empty() {
                                    Frame::NONE
                                        .fill(PANEL_BG_SOLID)
                                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                        .corner_radius(CornerRadius::ZERO)
                                        .inner_margin(Margin::same(24))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.label(
                                                RichText::new("NO .MAP COURSES FOUND")
                                                    .size(15.0)
                                                    .strong()
                                                    .color(TEXT_PRIMARY),
                                            );
                                            ui.add_space(4.0);
                                            ui.label(
                                                RichText::new(
                                                    "Add TrenchBroom / Quake .map files to the levels/ directory and click RESCAN LEVELS/.",
                                                )
                                                .size(12.0)
                                                .color(TEXT_SECONDARY),
                                            );
                                        });
                                } else {
                                    for entry in levels {
                                        if let Some(selected) =
                                            draw_level_card(ui, entry, records)
                                        {
                                            action = selected;
                                        }
                                        ui.add_space(10.0);
                                    }
                                }
                            });
                    },
                );

                if show_drawer {
                    ui.add_space(gap);
                    ui.allocate_ui_with_layout(
                        vec2(drawer_w, ui.available_height()),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            Frame::NONE
                                .fill(PANEL_BG_SOLID)
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .corner_radius(CornerRadius::ZERO)
                                .inner_margin(Margin::same(18))
                                .show(ui, |ui| {
                                    ui.set_width(drawer_w - 36.0);
                                    ui.label(
                                        RichText::new("QUICK SETTINGS")
                                            .size(12.0)
                                            .strong()
                                            .color(ACCENT_GOLD),
                                    );
                                    ui.add_space(12.0);
                                    if draw_controls_sliders(ui, config, 175.0) {
                                        config_changed = true;
                                    }
                                    ui.add_space(14.0);
                                    draw_divider(ui);
                                    ui.add_space(10.0);
                                    ui.label(
                                        RichText::new("CONTROLS")
                                            .size(10.5)
                                            .strong()
                                            .color(TEXT_SECONDARY),
                                    );
                                    ui.add_space(4.0);
                                    draw_keybind_row(ui, "A / D", "STRAFE INTO RAMP");
                                    draw_keybind_row(ui, "Q / E", "LEFT / RIGHT TURNBINDS");
                                    draw_keybind_row(ui, "SPACE", "AUTO-BHOP JUMP");
                                    draw_keybind_row(ui, "CTRL", "CROUCH");
                                    draw_keybind_row(ui, "R", "INSTANT RESTART");
                                    draw_keybind_row(ui, "ESC", "PAUSE & HUD SETTINGS");
                                });
                        },
                    );
                }
            });
        });

    ctx.data_mut(|d| d.insert_temp(drawer_id, settings_open));
    (action, config_changed)
}

fn draw_level_card(
    ui: &mut Ui,
    entry: &LevelEntry,
    records: &RecordsStore,
) -> Option<UiAction> {
    let mut triggered = None;
    let rec = records.levels.get(&entry.id);
    let accent = if rec.is_some() {
        ACCENT_GOLD
    } else {
        ACCENT_STEEL
    };

    let card_frame = Frame::NONE
        .fill(PANEL_BG_SOLID)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::ZERO)
        .inner_margin(Margin {
            left: 20,
            right: 18,
            top: 14,
            bottom: 14,
        });

    let inner = card_frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(
                    RichText::new(entry.name.to_ascii_uppercase())
                        .size(17.0)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.label(
                    RichText::new(format!("BY {}", entry.author.to_ascii_uppercase()))
                        .size(10.5)
                        .monospace()
                        .color(TEXT_SECONDARY),
                );
                if !entry.description.is_empty() {
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(&entry.description)
                            .size(12.0)
                            .color(TEXT_MUTED),
                    );
                }
            });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if bf1_primary_button(ui, "LAUNCH", vec2(104.0, 36.0)).clicked() {
                    triggered = Some(UiAction::SelectLevel(entry.path.clone()));
                }

                ui.add_space(18.0);

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    match rec {
                        Some(r) => {
                            ui.label(
                                RichText::new("PERSONAL BEST")
                                    .size(9.5)
                                    .strong()
                                    .color(TEXT_MUTED),
                            );
                            ui.label(
                                RichText::new(format_surf_time(r.best_time_secs))
                                    .size(16.0)
                                    .monospace()
                                    .strong()
                                    .color(ACCENT_GOLD),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{} RUNS  •  PEAK {:.0}",
                                    r.completions, r.best_peak_speed
                                ))
                                .size(10.0)
                                .monospace()
                                .color(TEXT_SECONDARY),
                            );
                        }
                        None => {
                            ui.label(
                                RichText::new("PERSONAL BEST")
                                    .size(9.5)
                                    .strong()
                                    .color(TEXT_MUTED),
                            );
                            ui.label(
                                RichText::new("NO RECORD")
                                    .size(13.0)
                                    .monospace()
                                    .color(TEXT_MUTED),
                            );
                            ui.label(
                                RichText::new("0 RUNS")
                                    .size(10.0)
                                    .monospace()
                                    .color(TEXT_MUTED),
                            );
                        }
                    }
                });
            });
        });
    });

    let rect = inner.response.rect;
    let stripe = Rect::from_min_max(rect.min, Pos2::new(rect.left() + 3.0, rect.bottom()));
    ui.painter()
        .rect_filled(stripe, CornerRadius::ZERO, accent);

    if ui.rect_contains_pointer(rect) {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.0_f32, BORDER_STRONG),
            StrokeKind::Inside,
        );
    }

    triggered
}

pub fn draw_pause_menu(
    ctx: &egui::Context,
    hud_snapshot: Option<&HudSnapshot>,
    config: &mut GameConfig,
) -> (UiAction, bool) {
    let mut action = UiAction::None;
    let mut config_changed = false;

    let screen_rect = ctx.screen_rect();
    Area::new(Id::new("pause_backdrop"))
        .fixed_pos(screen_rect.min)
        .order(Order::Middle)
        .interactable(true)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(screen_rect.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, CornerRadius::ZERO, BACKDROP_DIM);
        });

    Area::new(Id::new("pause_overlay_panel"))
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .order(Order::Foreground)
        .show(ctx, |ui| {
            let panel_w = (screen_rect.width() - 64.0).clamp(560.0, 820.0);

            let response = Frame::NONE
                .fill(PANEL_BG_SOLID)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::ZERO)
                .inner_margin(Margin::same(24))
                .show(ui, |ui| {
                    ui.set_width(panel_w);

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("PAUSED")
                                .size(24.0)
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        if let Some(snap) = hud_snapshot {
                            ui.add_space(10.0);
                            ui.label(RichText::new("|").size(18.0).color(TEXT_MUTED));
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(snap.level_name.to_ascii_uppercase())
                                    .size(13.0)
                                    .strong()
                                    .color(ACCENT_GOLD),
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new("[ESC] RESUME")
                                    .size(10.5)
                                    .monospace()
                                    .color(TEXT_MUTED),
                            );
                        });
                    });

                    ui.add_space(12.0);
                    draw_divider(ui);
                    ui.add_space(16.0);

                    let left_w = 210.0;
                    let right_w = (panel_w - left_w - 36.0).max(300.0);

                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(
                            vec2(left_w, 330.0),
                            egui::Layout::top_down(egui::Align::LEFT),
                            |ui| {
                                ui.spacing_mut().item_spacing.y = 8.0;
                                ui.label(
                                    RichText::new("SESSION")
                                        .size(10.5)
                                        .strong()
                                        .color(TEXT_SECONDARY),
                                );
                                ui.add_space(2.0);

                                if bf1_primary_button(ui, "RESUME  [ESC]", vec2(left_w, 38.0))
                                    .clicked()
                                {
                                    action = UiAction::ResumeGame;
                                }
                                if bf1_secondary_button(
                                    ui,
                                    "RESTART RUN  [R]",
                                    vec2(left_w, 36.0),
                                )
                                .clicked()
                                {
                                    action = UiAction::RestartRun;
                                }
                                if bf1_secondary_button(ui, "LEVEL SELECT", vec2(left_w, 36.0))
                                    .clicked()
                                {
                                    action = UiAction::ReturnToLevelSelect;
                                }

                                ui.add_space(28.0);
                                draw_divider(ui);
                                ui.add_space(8.0);

                                if bf1_danger_button(ui, "QUIT", vec2(left_w, 34.0)).clicked() {
                                    action = UiAction::QuitApp;
                                }
                            },
                        );

                        ui.add_space(16.0);
                        let (sep_rect, _) = ui.allocate_exact_size(vec2(1.0, 330.0), Sense::hover());
                        ui.painter()
                            .rect_filled(sep_rect, CornerRadius::ZERO, BORDER_SUBTLE);
                        ui.add_space(16.0);

                        ui.allocate_ui_with_layout(
                            vec2(right_w, 330.0),
                            egui::Layout::top_down(egui::Align::LEFT),
                            |ui| {
                                ui.label(
                                    RichText::new("CONTROLS & CAMERA")
                                        .size(11.0)
                                        .strong()
                                        .color(ACCENT_GOLD),
                                );
                                ui.add_space(8.0);
                                if draw_controls_sliders(ui, config, (right_w - 170.0).max(160.0)) {
                                    config_changed = true;
                                }

                                ui.add_space(14.0);
                                draw_divider(ui);
                                ui.add_space(12.0);

                                ui.label(
                                    RichText::new("CLASSIC SURF HUD")
                                        .size(11.0)
                                        .strong()
                                        .color(ACCENT_GOLD),
                                );
                                ui.add_space(8.0);

                                ui.columns(2, |cols| {
                                    cols[0].spacing_mut().item_spacing.y = 6.0;
                                    cols[1].spacing_mut().item_spacing.y = 6.0;

                                    if hud_toggle(
                                        &mut cols[0],
                                        &mut config.hud.show_timer,
                                        "RUN TIMER",
                                    ) {
                                        config_changed = true;
                                    }
                                    if hud_toggle(
                                        &mut cols[0],
                                        &mut config.hud.show_zone_badge,
                                        "ZONE STATUS BADGE",
                                    ) {
                                        config_changed = true;
                                    }
                                    if hud_toggle(
                                        &mut cols[0],
                                        &mut config.hud.show_pb_delta,
                                        "PERSONAL BEST & DELTA",
                                    ) {
                                        config_changed = true;
                                    }
                                    if hud_toggle(
                                        &mut cols[0],
                                        &mut config.hud.show_speedometer,
                                        "SPEEDOMETER",
                                    ) {
                                        config_changed = true;
                                    }
                                    if hud_toggle(
                                        &mut cols[0],
                                        &mut config.hud.show_peak_speed,
                                        "PEAK SPEED",
                                    ) {
                                        config_changed = true;
                                    }

                                    if hud_toggle(
                                        &mut cols[1],
                                        &mut config.hud.show_strafe_sync,
                                        "STRAFE SYNC %",
                                    ) {
                                        config_changed = true;
                                    }
                                    if hud_toggle(
                                        &mut cols[1],
                                        &mut config.hud.show_keypresses,
                                        "KEYPRESS VISUALIZER",
                                    ) {
                                        config_changed = true;
                                    }
                                    if hud_toggle(
                                        &mut cols[1],
                                        &mut config.hud.show_crosshair,
                                        "CENTER CROSSHAIR",
                                    ) {
                                        config_changed = true;
                                    }
                                    if hud_toggle(
                                        &mut cols[1],
                                        &mut config.hud.show_surf_guide,
                                        "HOW TO SURF GUIDE",
                                    ) {
                                        config_changed = true;
                                    }
                                });
                            },
                        );
                    });
                });

            let rect = response.response.rect;
            let top_accent = Rect::from_min_max(
                rect.min,
                Pos2::new(rect.right(), rect.top() + 2.0),
            );
            ui.painter()
                .rect_filled(top_accent, CornerRadius::ZERO, ACCENT_GOLD);
        });

    (action, config_changed)
}

fn draw_controls_sliders(ui: &mut Ui, config: &mut GameConfig, slider_width: f32) -> bool {
    let mut changed = false;
    ui.spacing_mut().slider_width = slider_width;

    changed |= draw_slider_row(
        ui,
        "MOUSE SENSITIVITY",
        Slider::new(&mut config.sensitivity, 0.2..=12.0)
            .step_by(0.05)
            .fixed_decimals(2),
    );
    changed |= draw_slider_row(
        ui,
        "VERTICAL FOV",
        Slider::new(&mut config.fov_y, 55.0..=110.0)
            .step_by(1.0)
            .fixed_decimals(0)
            .suffix("°"),
    );
    changed |= draw_slider_row(
        ui,
        "TURNBIND YAW SPEED",
        Slider::new(&mut config.yaw_speed, 60.0..=450.0)
            .step_by(5.0)
            .fixed_decimals(0)
            .suffix("°/s"),
    );

    changed
}

fn draw_slider_row(ui: &mut Ui, label: &str, slider: Slider<'_>) -> bool {
    let mut changed = false;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(
            RichText::new(label)
                .size(10.0)
                .strong()
                .color(TEXT_SECONDARY),
        );
        if ui.add(slider).changed() {
            changed = true;
        }
    });
    changed
}

fn hud_toggle(ui: &mut Ui, value: &mut bool, label: &str) -> bool {
    let text_color = if *value { TEXT_PRIMARY } else { TEXT_MUTED };
    ui.checkbox(
        value,
        RichText::new(label)
            .size(11.0)
            .monospace()
            .color(text_color),
    )
    .changed()
}

fn draw_keybind_row(ui: &mut Ui, key: &str, desc: &str) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("{:<6}", key))
                .size(10.5)
                .monospace()
                .strong()
                .color(ACCENT_EMERALD),
        );
        ui.label(
            RichText::new(desc)
                .size(10.5)
                .monospace()
                .color(TEXT_SECONDARY),
        );
    });
}

fn draw_divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, BORDER_SUBTLE);
}

fn bf1_primary_button(ui: &mut Ui, label: &str, size: egui::Vec2) -> egui::Response {
    let btn = Button::new(
        RichText::new(label)
            .size(12.0)
            .strong()
            .color(Color32::from_rgb(12, 15, 20)),
    )
    .fill(ACCENT_GOLD)
    .stroke(Stroke::new(1.0_f32, ACCENT_GOLD))
    .corner_radius(CornerRadius::same(1))
    .min_size(size);
    ui.add(btn)
}

fn bf1_secondary_button(ui: &mut Ui, label: &str, size: egui::Vec2) -> egui::Response {
    let btn = Button::new(RichText::new(label).size(11.5).strong().color(TEXT_PRIMARY))
        .fill(PANEL_ELEVATED)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(1))
        .min_size(size);
    ui.add(btn)
}

fn bf1_danger_button(ui: &mut Ui, label: &str, size: egui::Vec2) -> egui::Response {
    let btn = Button::new(RichText::new(label).size(11.5).strong().color(ACCENT_CORAL))
        .fill(rgba(54, 18, 22, 180))
        .stroke(Stroke::new(1.0_f32, rgba(224, 82, 82, 120)))
        .corner_radius(CornerRadius::same(1))
        .min_size(size);
    ui.add(btn)
}
