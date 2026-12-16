pub(crate) mod admin;
pub mod fx_tags;
pub mod hud;
pub mod menus;
pub mod theme;

use crate::config::{BindAction, GameConfig, MenuTheme};
use crate::game::{AppScreen, HudSnapshot, UiAction};
use crate::level::LevelEntry;
use crate::persistence::RecordsStore;
use rune::tok::motion;
use rune::{Color, Cx, El, Tx, el};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarTab {
    #[default]
    Presets,
    Tune,
    Settings,
    Keybinds,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PauseTab {
    #[default]
    Overview,
    Settings,
    Keybinds,
}

/// Complete reactive state owned by `rune::Runtime<UiState>`.
pub struct UiState {
    pub screen: AppScreen,
    pub levels: Vec<LevelEntry>,
    pub records: RecordsStore,
    pub config: GameConfig,
    pub config_dirty: bool,
    pub pending_action: UiAction,
    pub hud: Option<HudSnapshot>,
    pub status_error: Option<String>,
    pub import_status: Option<String>,
    pub admin_open: bool,
    color_target: admin::ColorTarget,
    tune_section: admin::TuneSection,
    pub(crate) preview: admin::Preview,
    pub sidebar_tab: SidebarTab,
    pub pause_tab: PauseTab,
    /// When `Some(action)`, the app is listening for the next keyboard key, mouse button, or scroll.
    pub listening_bind: Option<BindAction>,
}

impl UiState {
    pub fn new(levels: Vec<LevelEntry>, records: RecordsStore, config: GameConfig) -> Self {
        Self {
            screen: AppScreen::LevelSelect,
            levels,
            records,
            config,
            config_dirty: false,
            pending_action: UiAction::None,
            hud: None,
            status_error: None,
            import_status: None,
            admin_open: false,
            color_target: admin::ColorTarget::Accent,
            tune_section: admin::TuneSection::All,
            preview: admin::Preview::Courses,
            sidebar_tab: SidebarTab::Presets,
            pause_tab: PauseTab::Overview,
            listening_bind: None,
        }
    }

    pub fn toggle_admin(&mut self) {
        if self.screen == AppScreen::LevelSelect {
            self.admin_open = !self.admin_open;
            self.listening_bind = None;
        }
    }

    pub fn set_theme(&mut self, theme: MenuTheme, tx: &mut Tx) {
        if self.admin_open && self.screen == AppScreen::LevelSelect && self.config.theme != theme {
            self.config.theme = theme;
            self.config_dirty = true;
            tx.color_motion(motion::CALM);
        }
    }

    pub fn take_action(&mut self) -> UiAction {
        std::mem::replace(&mut self.pending_action, UiAction::None)
    }

    pub fn take_config_dirty(&mut self) -> bool {
        std::mem::replace(&mut self.config_dirty, false)
    }
}

/// Root Rune view function rendering menus and/or the transparent in-game Surf HUD.
pub fn ui_view(s: &UiState, cx: &mut Cx<UiState>) -> El {
    let p = s.config.palette();
    let hair = (1.0 / cx.env().scale).max(0.5);

    let mut root = el().key("root").w_full().h_full().fill(match s.screen {
        AppScreen::LevelSelect => p.bg,
        AppScreen::Playing | AppScreen::Paused => Color::TRANSPARENT,
    });

    match s.screen {
        AppScreen::LevelSelect => {
            root = root.child(menus::level_select_view(s, p, hair, cx.window_size().0));
        }
        AppScreen::Playing => {
            if let Some(snap) = &s.hud {
                root = root.child(hud::hud_view(
                    snap,
                    &s.config.hud,
                    &s.config.keybinds,
                    p,
                    hair,
                    false,
                ));
            }
        }
        AppScreen::Paused => {
            if let Some(snap) = &s.hud {
                root = root.child(hud::hud_view(
                    snap,
                    &s.config.hud,
                    &s.config.keybinds,
                    p,
                    hair,
                    true,
                ));
            }
            root = root.child(menus::pause_menu_view(s, p, hair));
        }
    }

    if let Some(status) = &s.import_status {
        root = root.child(menus::info_toast(status, p));
    }

    if let Some(err) = &s.status_error {
        root = root.child(menus::error_toast(err, p));
    }

    root
}

pub fn format_surf_time(secs: f64) -> String {
    let clamped = secs.max(0.0);
    let mins = (clamped / 60.0).floor() as u64;
    let rem = clamped - (mins as f64) * 60.0;
    format!("{mins:02}:{rem:06.3}")
}

pub fn format_delta(delta_secs: f64) -> String {
    if delta_secs <= 0.0 {
        format!("-{:.3}s", delta_secs.abs())
    } else {
        format!("+{:.3}s", delta_secs)
    }
}

pub fn format_short_time(secs: f64) -> String {
    let clamped = secs.max(0.0);
    if clamped < 60.0 {
        format!("{clamped:.2}s")
    } else {
        let mins = (clamped / 60.0).floor() as u64;
        let rem = clamped - (mins as f64) * 60.0;
        format!("{mins}:{rem:05.2}")
    }
}

pub fn medal_color(medal: crate::progression::Medal) -> Color {
    match medal {
        crate::progression::Medal::Bronze => Color::srgb_u8(205, 133, 63),
        crate::progression::Medal::Silver => Color::srgb_u8(198, 210, 224),
        crate::progression::Medal::Gold => Color::srgb_u8(248, 200, 68),
        crate::progression::Medal::Platinum => Color::srgb_u8(94, 234, 255),
    }
}

pub fn tier_color(tier: u8) -> Color {
    match crate::progression::clamp_tier(tier) {
        1 => Color::srgb_u8(88, 214, 141),
        2 => Color::srgb_u8(93, 198, 245),
        3 => Color::srgb_u8(248, 200, 68),
        4 => Color::srgb_u8(245, 134, 66),
        5 => Color::srgb_u8(239, 88, 108),
        _ => Color::srgb_u8(196, 118, 255),
    }
}
