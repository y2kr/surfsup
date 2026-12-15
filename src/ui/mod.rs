pub mod hud;
pub mod menus;

use crate::config::GameConfig;
use crate::game::{AppScreen, HudSnapshot, UiAction};
use crate::level::LevelEntry;
use crate::persistence::RecordsStore;
use egui::{Color32, CornerRadius, Shadow, Stroke, Visuals};

pub(crate) const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    let pr = ((r as u16 * a as u16 + 127) / 255) as u8;
    let pg = ((g as u16 * a as u16 + 127) / 255) as u8;
    let pb = ((b as u16 * a as u16 + 127) / 255) as u8;
    Color32::from_rgba_premultiplied(pr, pg, pb, a)
}

pub(crate) const PANEL_BG: Color32 = rgba(12, 15, 20, 198);
pub(crate) const PANEL_BG_SOLID: Color32 = rgba(15, 19, 25, 240);
pub(crate) const PANEL_ELEVATED: Color32 = rgba(24, 30, 40, 235);
pub(crate) const SCREEN_BG: Color32 = Color32::from_rgb(13, 16, 22);
pub(crate) const BACKDROP_DIM: Color32 = rgba(8, 10, 14, 165);

pub(crate) const BORDER_SUBTLE: Color32 = rgba(255, 255, 255, 38);
pub(crate) const BORDER_STRONG: Color32 = rgba(255, 255, 255, 92);

pub(crate) const TEXT_PRIMARY: Color32 = Color32::from_rgb(242, 244, 247);
pub(crate) const TEXT_SECONDARY: Color32 = Color32::from_rgb(142, 153, 168);
pub(crate) const TEXT_MUTED: Color32 = Color32::from_rgb(96, 106, 120);

pub(crate) const ACCENT_GOLD: Color32 = Color32::from_rgb(226, 178, 78);
pub(crate) const ACCENT_EMERALD: Color32 = Color32::from_rgb(60, 208, 112);
pub(crate) const ACCENT_CORAL: Color32 = Color32::from_rgb(224, 82, 82);
pub(crate) const ACCENT_STEEL: Color32 = Color32::from_rgb(112, 158, 206);

pub fn apply_bf1_theme(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();

    visuals.dark_mode = true;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.window_fill = PANEL_BG_SOLID;
    visuals.panel_fill = SCREEN_BG;
    visuals.faint_bg_color = rgba(255, 255, 255, 8);
    visuals.extreme_bg_color = Color32::from_rgb(9, 11, 16);
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.window_shadow = Shadow::NONE;
    visuals.popup_shadow = Shadow::NONE;
    visuals.window_corner_radius = CornerRadius::same(1);
    visuals.menu_corner_radius = CornerRadius::same(1);

    visuals.selection.bg_fill = rgba(226, 178, 78, 55);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT_GOLD);

    visuals.widgets.noninteractive.bg_fill = PANEL_BG;
    visuals.widgets.noninteractive.weak_bg_fill = PANEL_BG;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(1);

    visuals.widgets.inactive.bg_fill = Color32::from_rgb(22, 27, 36);
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(22, 27, 36);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(1);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(34, 41, 54);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(34, 41, 54);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT_GOLD);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(1);
    visuals.widgets.hovered.expansion = 0.0;

    visuals.widgets.active.bg_fill = Color32::from_rgb(46, 54, 68);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(46, 54, 68);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT_GOLD);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, ACCENT_GOLD);
    visuals.widgets.active.corner_radius = CornerRadius::same(1);
    visuals.widgets.active.expansion = 0.0;

    visuals.widgets.open.bg_fill = Color32::from_rgb(30, 36, 48);
    visuals.widgets.open.weak_bg_fill = Color32::from_rgb(30, 36, 48);
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.open.corner_radius = CornerRadius::same(1);

    ctx.set_visuals(visuals);

    ctx.style_mut(|style| {
        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
        style.spacing.button_padding = egui::vec2(14.0, 8.0);
        style.spacing.slider_width = 210.0;
        style.spacing.interact_size = egui::vec2(36.0, 22.0);
    });
}

pub fn build_ui(
    ctx: &egui::Context,
    screen: AppScreen,
    levels: &[LevelEntry],
    records: &RecordsStore,
    config: &mut GameConfig,
    hud_snapshot: Option<&HudSnapshot>,
) -> (UiAction, bool) {
    match screen {
        AppScreen::LevelSelect => menus::draw_level_select(ctx, levels, records, config),
        AppScreen::Playing => {
            if let Some(snap) = hud_snapshot {
                hud::draw_hud(ctx, snap, &config.hud, false);
            }
            (UiAction::None, false)
        }
        AppScreen::Paused => {
            if let Some(snap) = hud_snapshot {
                hud::draw_hud(ctx, snap, &config.hud, true);
            }
            menus::draw_pause_menu(ctx, hud_snapshot, config)
        }
    }
}
