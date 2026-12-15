use crate::config::HudSettings;
use crate::game::{format_surf_time, FinishSummary, HudSnapshot, KeyVisualState, RunPhase};
use crate::ui::{
    rgba, ACCENT_CORAL, ACCENT_EMERALD, ACCENT_GOLD, ACCENT_STEEL, BORDER_STRONG, BORDER_SUBTLE,
    PANEL_BG, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use egui::{
    vec2, Align2, Area, Color32, CornerRadius, FontId, Frame, Id, LayerId, Margin, Order, Pos2,
    Rect, RichText, Sense, Stroke, StrokeKind, Ui,
};

pub fn draw_hud(
    ctx: &egui::Context,
    snap: &HudSnapshot,
    settings: &HudSettings,
    dimmed: bool,
) {
    if settings.show_timer || settings.show_zone_badge || settings.show_pb_delta {
        draw_timer_cluster(ctx, snap, settings);
    }

    if settings.show_speedometer || settings.show_peak_speed || settings.show_strafe_sync {
        draw_speed_cluster(ctx, snap, settings);
    }

    if settings.show_keypresses {
        draw_keypress_cluster(ctx, &snap.keys);
    }

    if settings.show_surf_guide {
        draw_surf_guide(ctx);
    }

    if snap.phase == RunPhase::Finished {
        if let Some(summary) = &snap.finish_summary {
            draw_finish_banner(ctx, summary);
        }
    }

    if settings.show_crosshair && !dimmed {
        draw_crosshair(ctx);
    }
}

fn draw_timer_cluster(ctx: &egui::Context, snap: &HudSnapshot, settings: &HudSettings) {
    let accent = match snap.phase {
        RunPhase::InStartZone => ACCENT_EMERALD,
        RunPhase::Running => TEXT_PRIMARY,
        RunPhase::Finished => ACCENT_GOLD,
    };

    let zone_label = match snap.phase {
        RunPhase::InStartZone => "START ZONE",
        RunPhase::Running => "SURFING",
        RunPhase::Finished => "FINISHED",
    };

    Area::new(Id::new("hud_timer_cluster"))
        .anchor(Align2::CENTER_TOP, vec2(0.0, 16.0))
        .interactable(false)
        .order(Order::Background)
        .show(ctx, |ui| {
            let response = Frame::NONE
                .fill(PANEL_BG)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::ZERO)
                .inner_margin(Margin {
                    left: 20,
                    right: 20,
                    top: 10,
                    bottom: 12,
                })
                .show(ui, |ui| {
                    ui.set_min_width(256.0);
                    ui.vertical_centered(|ui| {
                        ui.horizontal(|ui| {
                            if settings.show_zone_badge {
                                let (sq_rect, _) =
                                    ui.allocate_exact_size(vec2(7.0, 7.0), Sense::hover());
                                ui.painter()
                                    .rect_filled(sq_rect, CornerRadius::ZERO, accent);
                                ui.label(
                                    RichText::new(zone_label)
                                        .size(10.5)
                                        .strong()
                                        .color(accent),
                                );
                                ui.label(RichText::new("|").size(10.5).color(TEXT_MUTED));
                            }

                            ui.label(
                                RichText::new(snap.level_name.to_ascii_uppercase())
                                    .size(10.5)
                                    .strong()
                                    .color(TEXT_SECONDARY),
                            );

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(format!("{:.0} FPS", snap.fps))
                                            .size(10.0)
                                            .monospace()
                                            .color(TEXT_MUTED),
                                    );
                                },
                            );
                        });

                        if settings.show_timer {
                            ui.add_space(2.0);
                            let time_color = if snap.phase == RunPhase::Finished {
                                ACCENT_GOLD
                            } else {
                                TEXT_PRIMARY
                            };
                            ui.label(
                                RichText::new(format_surf_time(snap.elapsed_secs))
                                    .size(34.0)
                                    .monospace()
                                    .strong()
                                    .color(time_color),
                            );
                        }

                        if settings.show_pb_delta {
                            ui.add_space(1.0);
                            match snap.personal_best {
                                Some(pb) => {
                                    let pb_text = match snap.phase {
                                        RunPhase::Running if snap.elapsed_secs > pb => {
                                            format!(
                                                "PB {}   +{:.3}s",
                                                format_surf_time(pb),
                                                snap.elapsed_secs - pb
                                            )
                                        }
                                        RunPhase::Finished => {
                                            if let Some(fin) = &snap.finish_summary {
                                                if fin.is_new_pb {
                                                    format!("NEW PB   {}", format_surf_time(pb))
                                                } else if let Some(d) = fin.pb_delta_secs {
                                                    format!(
                                                        "PB {}   +{:.3}s",
                                                        format_surf_time(pb),
                                                        d.max(0.0)
                                                    )
                                                } else {
                                                    format!("PB {}", format_surf_time(pb))
                                                }
                                            } else {
                                                format!("PB {}", format_surf_time(pb))
                                            }
                                        }
                                        _ => format!("PB {}", format_surf_time(pb)),
                                    };
                                    let pb_color = match snap.phase {
                                        RunPhase::Running if snap.elapsed_secs > pb => ACCENT_CORAL,
                                        RunPhase::Finished
                                            if snap
                                                .finish_summary
                                                .as_ref()
                                                .is_some_and(|f| !f.is_new_pb) =>
                                        {
                                            ACCENT_CORAL
                                        }
                                        _ => ACCENT_GOLD,
                                    };
                                    ui.label(
                                        RichText::new(pb_text)
                                            .size(11.5)
                                            .monospace()
                                            .color(pb_color),
                                    );
                                }
                                None => {
                                    ui.label(
                                        RichText::new("PB --:--.---")
                                            .size(11.5)
                                            .monospace()
                                            .color(TEXT_MUTED),
                                    );
                                }
                            }
                        }
                    });
                });

            let rect = response.response.rect;
            let bar_rect = Rect::from_min_max(
                Pos2::new(rect.left(), rect.bottom() - 2.0),
                Pos2::new(rect.right(), rect.bottom()),
            );
            ui.painter()
                .rect_filled(bar_rect, CornerRadius::ZERO, accent);
        });
}

fn draw_speed_cluster(ctx: &egui::Context, snap: &HudSnapshot, settings: &HudSettings) {
    let speed_color = if snap.speed_delta > 1.5 {
        ACCENT_EMERALD
    } else if snap.speed_delta < -1.5 {
        ACCENT_CORAL
    } else {
        TEXT_PRIMARY
    };

    let (state_label, state_color) = if snap.on_ramp {
        ("SURFING", ACCENT_GOLD)
    } else if snap.on_ground {
        ("GROUND", TEXT_SECONDARY)
    } else {
        ("AIR", ACCENT_STEEL)
    };

    Area::new(Id::new("hud_speed_cluster"))
        .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -24.0))
        .interactable(false)
        .order(Order::Background)
        .show(ctx, |ui| {
            Frame::NONE
                .fill(PANEL_BG)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::ZERO)
                .inner_margin(Margin::symmetric(18, 10))
                .show(ui, |ui| {
                    ui.set_min_width(248.0);
                    ui.vertical_centered(|ui| {
                        if settings.show_speedometer {
                            ui.horizontal(|ui| {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(format!("{:>4}", snap.speed.round() as u32))
                                        .size(38.0)
                                        .monospace()
                                        .strong()
                                        .color(speed_color),
                                );
                                ui.vertical(|ui| {
                                    ui.add_space(10.0);
                                    ui.label(
                                        RichText::new("U/S")
                                            .size(10.5)
                                            .strong()
                                            .color(TEXT_SECONDARY),
                                    );
                                    ui.label(
                                        RichText::new(state_label)
                                            .size(10.0)
                                            .strong()
                                            .color(state_color),
                                    );
                                });
                            });

                            ui.add_space(4.0);
                            let (bar_rect, _) =
                                ui.allocate_exact_size(vec2(224.0, 4.0), Sense::hover());
                            let painter = ui.painter();
                            painter.rect_filled(
                                bar_rect,
                                CornerRadius::ZERO,
                                rgba(255, 255, 255, 24),
                            );

                            let frac = (snap.speed / 1200.0).clamp(0.0, 1.0);
                            if frac > 0.001 {
                                let fill_rect = Rect::from_min_max(
                                    bar_rect.min,
                                    Pos2::new(
                                        bar_rect.left() + bar_rect.width() * frac,
                                        bar_rect.bottom(),
                                    ),
                                );
                                painter.rect_filled(fill_rect, CornerRadius::ZERO, speed_color);
                            }

                            let cap_x = bar_rect.left() + bar_rect.width() * (350.0 / 1200.0);
                            painter.line_segment(
                                [
                                    Pos2::new(cap_x, bar_rect.top() - 1.0),
                                    Pos2::new(cap_x, bar_rect.bottom() + 1.0),
                                ],
                                Stroke::new(1.0_f32, BORDER_STRONG),
                            );
                        }

                        if settings.show_peak_speed || settings.show_strafe_sync {
                            if settings.show_speedometer {
                                ui.add_space(6.0);
                            }
                            ui.horizontal(|ui| {
                                if settings.show_peak_speed {
                                    draw_stat_chip(
                                        ui,
                                        "PEAK",
                                        &format!("{:.0} u/s", snap.peak_speed),
                                        TEXT_PRIMARY,
                                    );
                                }
                                if settings.show_peak_speed && settings.show_strafe_sync {
                                    ui.add_space(8.0);
                                }
                                if settings.show_strafe_sync {
                                    let sync_color = if snap.strafe_sync_pct >= 80.0 {
                                        ACCENT_EMERALD
                                    } else if snap.strafe_sync_pct >= 55.0 {
                                        TEXT_PRIMARY
                                    } else {
                                        ACCENT_CORAL
                                    };
                                    draw_stat_chip(
                                        ui,
                                        "SYNC",
                                        &format!("{:.0}%", snap.strafe_sync_pct),
                                        sync_color,
                                    );
                                }
                            });
                        }
                    });
                });
        });
}

fn draw_stat_chip(ui: &mut Ui, label: &str, value: &str, value_color: Color32) {
    Frame::NONE
        .fill(rgba(255, 255, 255, 10))
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::ZERO)
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new(label).size(10.0).strong().color(TEXT_SECONDARY));
                ui.label(
                    RichText::new(value)
                        .size(11.5)
                        .monospace()
                        .strong()
                        .color(value_color),
                );
            });
        });
}

fn draw_keypress_cluster(ctx: &egui::Context, keys: &KeyVisualState) {
    Area::new(Id::new("hud_keypress_cluster"))
        .anchor(Align2::RIGHT_BOTTOM, vec2(-22.0, -24.0))
        .interactable(false)
        .order(Order::Background)
        .show(ctx, |ui| {
            Frame::NONE
                .fill(PANEL_BG)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::ZERO)
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                    let key_w = 38.0;
                    let key_h = 30.0;

                    ui.horizontal(|ui| {
                        draw_keycap(ui, "Q <", vec2(key_w, key_h), keys.turn_left, true);
                        draw_keycap(ui, "W", vec2(key_w, key_h), keys.w, false);
                        draw_keycap(ui, "E >", vec2(key_w, key_h), keys.turn_right, true);
                    });

                    ui.horizontal(|ui| {
                        draw_keycap(ui, "A", vec2(key_w, key_h), keys.a, false);
                        draw_keycap(ui, "S", vec2(key_w, key_h), keys.s, false);
                        draw_keycap(ui, "D", vec2(key_w, key_h), keys.d, false);
                    });

                    ui.horizontal(|ui| {
                        draw_keycap(ui, "CTRL", vec2(46.0, 24.0), keys.duck, false);
                        draw_keycap(ui, "SPACE", vec2(72.0, 24.0), keys.jump, false);
                    });
                });
        });
}

fn draw_keycap(ui: &mut Ui, label: &str, size: egui::Vec2, active: bool, accent_amber: bool) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();

    let (fill, border, text_color) = if active {
        if accent_amber {
            (ACCENT_GOLD, ACCENT_GOLD, Color32::from_rgb(12, 15, 20))
        } else {
            (TEXT_PRIMARY, TEXT_PRIMARY, Color32::from_rgb(12, 15, 20))
        }
    } else {
        (rgba(255, 255, 255, 10), BORDER_SUBTLE, TEXT_SECONDARY)
    };

    painter.rect_filled(rect, CornerRadius::same(1), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(1),
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::monospace(11.0),
        text_color,
    );
}

fn draw_surf_guide(ctx: &egui::Context) {
    Area::new(Id::new("hud_surf_guide"))
        .anchor(Align2::LEFT_TOP, vec2(20.0, 18.0))
        .interactable(false)
        .order(Order::Background)
        .show(ctx, |ui| {
            let response = Frame::NONE
                .fill(PANEL_BG)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::ZERO)
                .inner_margin(Margin {
                    left: 14,
                    right: 14,
                    top: 9,
                    bottom: 9,
                })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.label(
                        RichText::new("SURF BRIEFING")
                            .size(10.0)
                            .strong()
                            .color(ACCENT_GOLD),
                    );
                    ui.add_space(2.0);
                    draw_guide_line(ui, "HOLD [D] ON LEFT RAMP FACE  •  [A] ON RIGHT FACE");
                    draw_guide_line(ui, "DO NOT HOLD [W] ON RAMPS");
                    draw_guide_line(ui, "STEER SMOOTHLY WITH MOUSE  •  [Q]/[E] TURNBINDS");
                    draw_guide_line(ui, "[SPACE] AUTO-BHOP  •  [R] RESTART  •  [F] FULLSCREEN  •  [ESC] SETTINGS");
                });

            let rect = response.response.rect;
            let stripe = Rect::from_min_max(
                rect.min,
                Pos2::new(rect.left() + 2.0, rect.bottom()),
            );
            ui.painter()
                .rect_filled(stripe, CornerRadius::ZERO, ACCENT_GOLD);
        });
}

fn draw_guide_line(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .size(10.5)
            .monospace()
            .color(TEXT_SECONDARY),
    );
}

fn draw_finish_banner(ctx: &egui::Context, summary: &FinishSummary) {
    Area::new(Id::new("hud_finish_banner"))
        .anchor(Align2::RIGHT_TOP, vec2(-22.0, 18.0))
        .interactable(false)
        .order(Order::Background)
        .show(ctx, |ui| {
            let response = Frame::NONE
                .fill(PANEL_BG)
                .stroke(Stroke::new(1.0_f32, ACCENT_GOLD))
                .corner_radius(CornerRadius::ZERO)
                .inner_margin(Margin {
                    left: 18,
                    right: 18,
                    top: 12,
                    bottom: 12,
                })
                .show(ui, |ui| {
                    ui.set_min_width(250.0);
                    ui.spacing_mut().item_spacing.y = 4.0;

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("RUN COMPLETE")
                                .size(11.0)
                                .strong()
                                .color(ACCENT_GOLD),
                        );
                        if summary.is_new_pb {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    Frame::NONE
                                        .fill(ACCENT_GOLD)
                                        .corner_radius(CornerRadius::ZERO)
                                        .inner_margin(Margin::symmetric(6, 1))
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new("NEW PERSONAL BEST")
                                                    .size(9.5)
                                                    .strong()
                                                    .color(Color32::from_rgb(12, 15, 20)),
                                            );
                                        });
                                },
                            );
                        }
                    });

                    ui.label(
                        RichText::new(format_surf_time(summary.time_secs))
                            .size(30.0)
                            .monospace()
                            .strong()
                            .color(TEXT_PRIMARY),
                    );

                    if let Some(delta) = summary.pb_delta_secs {
                        let (delta_text, delta_color) = if delta < 0.0 {
                            (format!("{:.3}s VS PREVIOUS PB", delta), ACCENT_EMERALD)
                        } else {
                            (format!("+{:.3}s VS PB", delta), ACCENT_CORAL)
                        };
                        ui.label(
                            RichText::new(delta_text)
                                .size(11.0)
                                .monospace()
                                .strong()
                                .color(delta_color),
                        );
                    }

                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        draw_stat_chip(
                            ui,
                            "PEAK",
                            &format!("{:.0} u/s", summary.peak_speed),
                            TEXT_PRIMARY,
                        );
                        draw_stat_chip(
                            ui,
                            "SYNC",
                            &format!("{:.0}%", summary.strafe_sync_pct),
                            ACCENT_EMERALD,
                        );
                    });

                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("[R] INSTANT RETRY   •   [ESC] MENU")
                            .size(10.0)
                            .monospace()
                            .color(TEXT_SECONDARY),
                    );
                });

            let rect = response.response.rect;
            let stripe = Rect::from_min_max(
                rect.min,
                Pos2::new(rect.left() + 3.0, rect.bottom()),
            );
            ui.painter()
                .rect_filled(stripe, CornerRadius::ZERO, ACCENT_GOLD);
        });
}

fn draw_crosshair(ctx: &egui::Context) {
    let center = ctx.screen_rect().center();
    let painter = ctx.layer_painter(LayerId::new(
        Order::Foreground,
        Id::new("hud_center_crosshair"),
    ));

    let outer = Rect::from_center_size(center, vec2(4.0, 4.0));
    let inner = Rect::from_center_size(center, vec2(2.0, 2.0));

    painter.rect_filled(outer, CornerRadius::ZERO, rgba(0, 0, 0, 190));
    painter.rect_filled(inner, CornerRadius::ZERO, Color32::WHITE);
}
