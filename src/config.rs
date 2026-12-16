use crate::physics::{MovementRules, TickRate};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use winit::event::MouseButton;
use winit::keyboard::KeyCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MouseBind {
    Left,
    Right,
    Middle,
    Back,
    Forward,
    Other(u16),
    WheelUp,
    WheelDown,
}

impl MouseBind {
    pub fn from_winit(button: MouseButton) -> Self {
        match button {
            MouseButton::Left => Self::Left,
            MouseButton::Right => Self::Right,
            MouseButton::Middle => Self::Middle,
            MouseButton::Back => Self::Back,
            MouseButton::Forward => Self::Forward,
            MouseButton::Other(n) => Self::Other(n),
        }
    }

    pub fn display_label(self) -> String {
        match self {
            Self::Left => "LMB".to_string(),
            Self::Right => "RMB".to_string(),
            Self::Middle => "MMB".to_string(),
            Self::Back => "MOUSE 4".to_string(),
            Self::Forward => "MOUSE 5".to_string(),
            Self::Other(n) => format!("MOUSE {}", n + 1),
            Self::WheelUp => "MWHEEL UP".to_string(),
            Self::WheelDown => "MWHEEL DN".to_string(),
        }
    }
}

/// Any bindable input: keyboard key, mouse button (LMB/RMB/MMB/Mouse4/Mouse5/etc.), or scroll wheel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InputBind {
    Key(KeyCode),
    Mouse(MouseBind),
}

impl InputBind {
    pub fn is_scroll(self) -> bool {
        matches!(self, Self::Mouse(MouseBind::WheelUp | MouseBind::WheelDown))
    }

    pub fn display_label(self) -> String {
        match self {
            Self::Mouse(m) => m.display_label(),
            Self::Key(code) => key_code_label(code),
        }
    }
}

pub fn key_code_label(code: KeyCode) -> String {
    use KeyCode::*;
    match code {
        KeyA => "A".into(),
        KeyB => "B".into(),
        KeyC => "C".into(),
        KeyD => "D".into(),
        KeyE => "E".into(),
        KeyF => "F".into(),
        KeyG => "G".into(),
        KeyH => "H".into(),
        KeyI => "I".into(),
        KeyJ => "J".into(),
        KeyK => "K".into(),
        KeyL => "L".into(),
        KeyM => "M".into(),
        KeyN => "N".into(),
        KeyO => "O".into(),
        KeyP => "P".into(),
        KeyQ => "Q".into(),
        KeyR => "R".into(),
        KeyS => "S".into(),
        KeyT => "T".into(),
        KeyU => "U".into(),
        KeyV => "V".into(),
        KeyW => "W".into(),
        KeyX => "X".into(),
        KeyY => "Y".into(),
        KeyZ => "Z".into(),
        Digit0 => "0".into(),
        Digit1 => "1".into(),
        Digit2 => "2".into(),
        Digit3 => "3".into(),
        Digit4 => "4".into(),
        Digit5 => "5".into(),
        Digit6 => "6".into(),
        Digit7 => "7".into(),
        Digit8 => "8".into(),
        Digit9 => "9".into(),
        Space => "SPACE".into(),
        ControlLeft => "LCTRL".into(),
        ControlRight => "RCTRL".into(),
        ShiftLeft => "LSHIFT".into(),
        ShiftRight => "RSHIFT".into(),
        AltLeft => "LALT".into(),
        AltRight => "RALT".into(),
        Tab => "TAB".into(),
        Enter => "ENTER".into(),
        Escape => "ESC".into(),
        Backspace => "BKSP".into(),
        CapsLock => "CAPS".into(),
        ArrowLeft => "LEFT".into(),
        ArrowRight => "RIGHT".into(),
        ArrowUp => "UP".into(),
        ArrowDown => "DOWN".into(),
        Backquote => "`".into(),
        Minus => "-".into(),
        Equal => "=".into(),
        BracketLeft => "[".into(),
        BracketRight => "]".into(),
        Backslash => "\\".into(),
        Semicolon => ";".into(),
        Quote => "'".into(),
        Comma => ",".into(),
        Period => ".".into(),
        Slash => "/".into(),
        F1 => "F1".into(),
        F2 => "F2".into(),
        F3 => "F3".into(),
        F4 => "F4".into(),
        F5 => "F5".into(),
        F6 => "F6".into(),
        F7 => "F7".into(),
        F8 => "F8".into(),
        F9 => "F9".into(),
        F10 => "F10".into(),
        F11 => "F11".into(),
        F12 => "F12".into(),
        Insert => "INS".into(),
        Delete => "DEL".into(),
        Home => "HOME".into(),
        End => "END".into(),
        PageUp => "PGUP".into(),
        PageDown => "PGDN".into(),
        other => format!("{other:?}").to_ascii_uppercase(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BindAction {
    MoveForward,
    MoveBack,
    MoveLeft,
    MoveRight,
    Jump,
    JumpAlt,
    Crouch,
    TurnLeft,
    TurnRight,
    Restart,
    SaveCheckpoint,
    LoadCheckpoint,
    CourseSelect,
    KnifeInspect,
    KnifeReload,
    KnifeDraw,
    KnifeSlash,
    KnifeStab,
    Fullscreen,
    Pause,
}

impl BindAction {
    pub const ALL: [Self; 20] = [
        Self::MoveForward,
        Self::MoveBack,
        Self::MoveLeft,
        Self::MoveRight,
        Self::Jump,
        Self::JumpAlt,
        Self::Crouch,
        Self::TurnLeft,
        Self::TurnRight,
        Self::Restart,
        Self::SaveCheckpoint,
        Self::LoadCheckpoint,
        Self::CourseSelect,
        Self::KnifeInspect,
        Self::KnifeReload,
        Self::KnifeDraw,
        Self::KnifeSlash,
        Self::KnifeStab,
        Self::Fullscreen,
        Self::Pause,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::MoveForward => "Move Forward",
            Self::MoveBack => "Move Back",
            Self::MoveLeft => "Strafe Left",
            Self::MoveRight => "Strafe Right",
            Self::Jump => "Jump",
            Self::JumpAlt => "Jump (Alt / Wheel)",
            Self::Crouch => "Crouch",
            Self::TurnLeft => "Turnbind Left",
            Self::TurnRight => "Turnbind Right",
            Self::Restart => "Restart",
            Self::SaveCheckpoint => "Save Checkpoint",
            Self::LoadCheckpoint => "Load Checkpoint",
            Self::CourseSelect => "Course Select Menu",
            Self::KnifeInspect => "Inspect Knife",
            Self::KnifeReload => "Knife Reload / Cancel",
            Self::KnifeDraw => "Draw Knife",
            Self::KnifeSlash => "Knife Slash",
            Self::KnifeStab => "Knife Stab",
            Self::Fullscreen => "Toggle Fullscreen",
            Self::Pause => "Pause Menu",
        }
    }

    pub fn key_id(self) -> &'static str {
        match self {
            Self::MoveForward => "fwd",
            Self::MoveBack => "back",
            Self::MoveLeft => "left",
            Self::MoveRight => "right",
            Self::Jump => "jump",
            Self::JumpAlt => "jump_alt",
            Self::Crouch => "crouch",
            Self::TurnLeft => "turn_l",
            Self::TurnRight => "turn_r",
            Self::Restart => "restart",
            Self::SaveCheckpoint => "save_cp",
            Self::LoadCheckpoint => "load_cp",
            Self::CourseSelect => "courses",
            Self::KnifeInspect => "knife_inspect",
            Self::KnifeReload => "knife_reload",
            Self::KnifeDraw => "knife_draw",
            Self::KnifeSlash => "knife_slash",
            Self::KnifeStab => "knife_stab",
            Self::Fullscreen => "fullscreen",
            Self::Pause => "pause",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keybinds {
    pub move_forward: Option<InputBind>,
    pub move_back: Option<InputBind>,
    pub move_left: Option<InputBind>,
    pub move_right: Option<InputBind>,
    pub jump: Option<InputBind>,
    pub jump_alt: Option<InputBind>,
    pub crouch: Option<InputBind>,
    pub turn_left: Option<InputBind>,
    pub turn_right: Option<InputBind>,
    pub restart: Option<InputBind>,
    pub save_checkpoint: Option<InputBind>,
    pub load_checkpoint: Option<InputBind>,
    pub course_select: Option<InputBind>,
    pub knife_inspect: Option<InputBind>,
    pub knife_reload: Option<InputBind>,
    pub knife_draw: Option<InputBind>,
    pub knife_slash: Option<InputBind>,
    pub knife_stab: Option<InputBind>,
    pub fullscreen: Option<InputBind>,
    pub pause: Option<InputBind>,
}

impl Default for Keybinds {
    fn default() -> Self {
        Self {
            move_forward: Some(InputBind::Key(KeyCode::KeyW)),
            move_back: Some(InputBind::Key(KeyCode::KeyS)),
            move_left: Some(InputBind::Key(KeyCode::KeyA)),
            move_right: Some(InputBind::Key(KeyCode::KeyD)),
            jump: Some(InputBind::Key(KeyCode::Space)),
            jump_alt: Some(InputBind::Mouse(MouseBind::WheelDown)),
            crouch: Some(InputBind::Key(KeyCode::ControlLeft)),
            turn_left: Some(InputBind::Key(KeyCode::KeyQ)),
            turn_right: Some(InputBind::Key(KeyCode::KeyE)),
            restart: Some(InputBind::Key(KeyCode::KeyR)),
            save_checkpoint: Some(InputBind::Key(KeyCode::KeyZ)),
            load_checkpoint: Some(InputBind::Key(KeyCode::KeyX)),
            course_select: Some(InputBind::Key(KeyCode::KeyM)),
            knife_inspect: Some(InputBind::Key(KeyCode::KeyF)),
            knife_reload: Some(InputBind::Key(KeyCode::KeyG)),
            knife_draw: Some(InputBind::Key(KeyCode::Digit3)),
            knife_slash: Some(InputBind::Mouse(MouseBind::Left)),
            knife_stab: Some(InputBind::Mouse(MouseBind::Right)),
            fullscreen: Some(InputBind::Key(KeyCode::F11)),
            pause: Some(InputBind::Key(KeyCode::Escape)),
        }
    }
}

impl Keybinds {
    pub fn get(&self, action: BindAction) -> Option<InputBind> {
        match action {
            BindAction::MoveForward => self.move_forward,
            BindAction::MoveBack => self.move_back,
            BindAction::MoveLeft => self.move_left,
            BindAction::MoveRight => self.move_right,
            BindAction::Jump => self.jump,
            BindAction::JumpAlt => self.jump_alt,
            BindAction::Crouch => self.crouch,
            BindAction::TurnLeft => self.turn_left,
            BindAction::TurnRight => self.turn_right,
            BindAction::Restart => self.restart,
            BindAction::SaveCheckpoint => self.save_checkpoint,
            BindAction::LoadCheckpoint => self.load_checkpoint,
            BindAction::CourseSelect => self.course_select,
            BindAction::KnifeInspect => self.knife_inspect,
            BindAction::KnifeReload => self.knife_reload,
            BindAction::KnifeDraw => self.knife_draw,
            BindAction::KnifeSlash => self.knife_slash,
            BindAction::KnifeStab => self.knife_stab,
            BindAction::Fullscreen => self.fullscreen,
            BindAction::Pause => self.pause,
        }
    }

    fn get_mut(&mut self, action: BindAction) -> &mut Option<InputBind> {
        match action {
            BindAction::MoveForward => &mut self.move_forward,
            BindAction::MoveBack => &mut self.move_back,
            BindAction::MoveLeft => &mut self.move_left,
            BindAction::MoveRight => &mut self.move_right,
            BindAction::Jump => &mut self.jump,
            BindAction::JumpAlt => &mut self.jump_alt,
            BindAction::Crouch => &mut self.crouch,
            BindAction::TurnLeft => &mut self.turn_left,
            BindAction::TurnRight => &mut self.turn_right,
            BindAction::Restart => &mut self.restart,
            BindAction::SaveCheckpoint => &mut self.save_checkpoint,
            BindAction::LoadCheckpoint => &mut self.load_checkpoint,
            BindAction::CourseSelect => &mut self.course_select,
            BindAction::KnifeInspect => &mut self.knife_inspect,
            BindAction::KnifeReload => &mut self.knife_reload,
            BindAction::KnifeDraw => &mut self.knife_draw,
            BindAction::KnifeSlash => &mut self.knife_slash,
            BindAction::KnifeStab => &mut self.knife_stab,
            BindAction::Fullscreen => &mut self.fullscreen,
            BindAction::Pause => &mut self.pause,
        }
    }

    /// Assigns `bind` to `action`, clearing any duplicate assignment on other actions so
    /// rebinding a key or mouse button never causes conflicting double-triggers.
    pub fn assign(&mut self, action: BindAction, bind: InputBind) {
        for other in BindAction::ALL {
            if other != action && self.get(other) == Some(bind) {
                *self.get_mut(other) = None;
            }
        }
        *self.get_mut(action) = Some(bind);
    }

    pub fn clear(&mut self, action: BindAction) {
        *self.get_mut(action) = None;
    }

    pub fn display(&self, action: BindAction) -> String {
        self.get(action)
            .map(|b| b.display_label())
            .unwrap_or_else(|| "UNBOUND".to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "hot-reload", derive(PartialEq))]
#[serde(default)]
pub struct HudSettings {
    pub show_timer: bool,
    pub show_zone_badge: bool,
    pub show_pb_delta: bool,
    pub show_speedometer: bool,
    pub show_peak_speed: bool,
    pub show_strafe_sync: bool,
    pub show_keypresses: bool,
    pub show_crosshair: bool,
    pub show_surf_guide: bool,
}

impl Default for HudSettings {
    fn default() -> Self {
        Self {
            show_timer: true,
            show_zone_badge: true,
            show_pb_delta: true,
            show_speedometer: true,
            show_peak_speed: true,
            show_strafe_sync: true,
            show_keypresses: true,
            show_crosshair: true,
            show_surf_guide: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
pub enum MenuTheme {
    #[default]
    LiquidMetal,
    #[serde(alias = "NordicFrost")]
    LiquidGlass,
    StudioLight,
    #[serde(alias = "Glacier")]
    TactilePlastic,
    #[serde(alias = "CrimsonVelocity")]
    NeonOverdrive,
    #[serde(alias = "EmeraldConsole")]
    RetroDither,
    SolarEmber,
    MidnightAmber,
    Pacific,
    Sandstone,
    Porcelain,
    DeepSpace,
    Cathedral,
    IceFloe,
    MintJelly,
    RoseQuartz,
    Ultraviolet,
    Abyss,
    Spectrum,
    Newsprint,
    Blueprint,
    CopperWire,
    DesertBloom,
    HighContrast,
}

impl MenuTheme {
    pub const ALL: [Self; 24] = [
        Self::LiquidMetal,
        Self::LiquidGlass,
        Self::StudioLight,
        Self::TactilePlastic,
        Self::NeonOverdrive,
        Self::RetroDither,
        Self::SolarEmber,
        Self::MidnightAmber,
        Self::Pacific,
        Self::Sandstone,
        Self::Porcelain,
        Self::DeepSpace,
        Self::Cathedral,
        Self::IceFloe,
        Self::MintJelly,
        Self::RoseQuartz,
        Self::Ultraviolet,
        Self::Abyss,
        Self::Spectrum,
        Self::Newsprint,
        Self::Blueprint,
        Self::CopperWire,
        Self::DesertBloom,
        Self::HighContrast,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::LiquidMetal => "Liquid Metal",
            Self::LiquidGlass => "Liquid Glass",
            Self::StudioLight => "Studio Light",
            Self::TactilePlastic => "Tactile Plastic",
            Self::NeonOverdrive => "Neon Overdrive",
            Self::RetroDither => "Retro Dither",
            Self::SolarEmber => "Solar Ember",
            Self::MidnightAmber => "Midnight Amber",
            Self::Pacific => "Pacific",
            Self::Sandstone => "Sandstone",
            Self::Porcelain => "Porcelain",
            Self::DeepSpace => "Deep Space",
            Self::Cathedral => "Cathedral",
            Self::IceFloe => "Ice Floe",
            Self::MintJelly => "Mint Jelly",
            Self::RoseQuartz => "Rose Quartz",
            Self::Ultraviolet => "Ultraviolet",
            Self::Abyss => "Abyss",
            Self::Spectrum => "Spectrum",
            Self::Newsprint => "Newsprint",
            Self::Blueprint => "Blueprint",
            Self::CopperWire => "Copper Wire",
            Self::DesertBloom => "Desert Bloom",
            Self::HighContrast => "High Contrast",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Backdrop {
    Solid,
    Steel,
    Aurora,
    Grain,
    Halo,
    Dither,
    Ember,
    Waves,
    Dunes,
    Marble,
    Swirl,
    StainedGlass,
    Cells,
    Metaballs,
    Dusk,
    Orchid,
    Lagoon,
    Sweep,
    Halftone,
    Blueprint,
    RoseMetal,
    FlutedGlass,
}

impl Backdrop {
    pub const ALL: [Self; 22] = [
        Self::Solid,
        Self::Steel,
        Self::Aurora,
        Self::Grain,
        Self::Halo,
        Self::Dither,
        Self::Ember,
        Self::Waves,
        Self::Dunes,
        Self::Marble,
        Self::Swirl,
        Self::StainedGlass,
        Self::Cells,
        Self::Metaballs,
        Self::Dusk,
        Self::Orchid,
        Self::Lagoon,
        Self::Sweep,
        Self::Halftone,
        Self::Blueprint,
        Self::RoseMetal,
        Self::FlutedGlass,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Solid => "Solid",
            Self::Steel => "Steel",
            Self::Aurora => "Aurora",
            Self::Grain => "Grain",
            Self::Halo => "Halo",
            Self::Dither => "Dither",
            Self::Ember => "Ember",
            Self::Waves => "Waves",
            Self::Dunes => "Dunes",
            Self::Marble => "Marble",
            Self::Swirl => "Swirl",
            Self::StainedGlass => "Stained Glass",
            Self::Cells => "Cells",
            Self::Metaballs => "Metaballs",
            Self::Dusk => "Dusk",
            Self::Orchid => "Orchid",
            Self::Lagoon => "Lagoon",
            Self::Sweep => "Sweep",
            Self::Halftone => "Halftone",
            Self::Blueprint => "Blueprint",
            Self::RoseMetal => "Rose Metal",
            Self::FlutedGlass => "Fluted Glass",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CardFx {
    #[default]
    Solid,
    MetalTube,
    GlassLens,
    FlutedGlass,
    Plastic,
    NeonGlow,
    Electric,
}

impl CardFx {
    pub const ALL: [Self; 7] = [
        Self::Solid,
        Self::MetalTube,
        Self::GlassLens,
        Self::FlutedGlass,
        Self::Plastic,
        Self::NeonGlow,
        Self::Electric,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Solid => "Solid",
            Self::MetalTube => "Liquid Metal Tube",
            Self::GlassLens => "Liquid Glass Lens",
            Self::FlutedGlass => "Fluted Glass",
            Self::Plastic => "Moulded Plastic",
            Self::NeonGlow => "Neon Glow",
            Self::Electric => "Electric Border",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ButtonFx {
    #[default]
    Solid,
    MetalTube,
    MetalFill,
    PlasticCap,
    NeonAura,
    Shimmer,
    GlassRim,
}

impl ButtonFx {
    pub const ALL: [Self; 7] = [
        Self::Solid,
        Self::MetalTube,
        Self::MetalFill,
        Self::PlasticCap,
        Self::NeonAura,
        Self::Shimmer,
        Self::GlassRim,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Solid => "Solid",
            Self::MetalTube => "Metal Tube",
            Self::MetalFill => "Molten Metal",
            Self::PlasticCap => "Plastic Keycap",
            Self::NeonAura => "Neon Aura",
            Self::Shimmer => "Shimmer Sheen",
            Self::GlassRim => "Glass Rim",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum MetalAlloy {
    #[default]
    Chrome,
    Gold,
    Rose,
    Gunmetal,
    Prism,
    Obsidian,
}

impl MetalAlloy {
    pub const ALL: [Self; 6] = [
        Self::Chrome,
        Self::Gold,
        Self::Rose,
        Self::Gunmetal,
        Self::Prism,
        Self::Obsidian,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Chrome => "Chrome",
            Self::Gold => "Gold",
            Self::Rose => "Rose Gold",
            Self::Gunmetal => "Gunmetal",
            Self::Prism => "Prismatic",
            Self::Obsidian => "Obsidian",
        }
    }

    pub fn index(self) -> f32 {
        match self {
            Self::Chrome => 0.0,
            Self::Gold => 1.0,
            Self::Rose => 2.0,
            Self::Gunmetal => 3.0,
            Self::Prism => 4.0,
            Self::Obsidian => 5.0,
        }
    }
}

/// Overrides are sparse so unchanged values continue to follow their preset.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeTuning {
    pub accent_hsv: Option<[f32; 3]>,
    pub surface_hsv: Option<[f32; 3]>,
    pub text_hsv: Option<[f32; 3]>,
    pub surface_opacity: Option<f32>,
    pub mono_headings: Option<bool>,
    pub title_size: Option<f32>,
    pub outline_buttons: Option<bool>,
    pub backdrop: Option<Backdrop>,
    pub backdrop_strength: Option<f32>,
    pub fx_speed: Option<f32>,
    pub card_fx: Option<CardFx>,
    pub button_fx: Option<ButtonFx>,
    pub metal_alloy: Option<MetalAlloy>,
    pub metal_flow: Option<f32>,
    pub metal_tube_width: Option<f32>,
    pub metal_iridescence: Option<f32>,
    pub metal_dome: Option<f32>,
    pub metal_contrast: Option<f32>,
    pub glass_frost: Option<f32>,
    pub glass_dispersion: Option<f32>,
    pub glass_bevel: Option<f32>,
    pub glass_veil: Option<f32>,
    pub fluted_rib: Option<f32>,
    pub plastic_roughness: Option<f32>,
    pub plastic_dome: Option<f32>,
    pub plastic_bevel: Option<f32>,
    pub glow_intensity: Option<f32>,
    pub glow_radius: Option<f32>,
    pub electric_amplitude: Option<f32>,
    pub raytraced_lighting: Option<bool>,
    pub cursor_lamp: Option<bool>,
    pub gi_enabled: Option<bool>,
    pub lamp_intensity: Option<f32>,
    pub lamp_height: Option<f32>,
    pub lamp_radius: Option<f32>,
    pub light_ambient: Option<f32>,
    pub light_rim: Option<f32>,
    pub card_elevation: Option<f32>,
    pub card_radius: Option<f32>,
    pub control_radius: Option<f32>,
    pub continuous_corners: Option<bool>,
    pub gradient_border: Option<bool>,
    pub border_width: Option<f32>,
    pub card_blur: Option<f32>,
    pub hud_blur: Option<f32>,
    pub shadow: Option<f32>,
    pub pause_dim: Option<f32>,
    pub card_padding: Option<f32>,
    pub card_gap: Option<f32>,
    pub duration: Option<f32>,
    pub bounce: Option<f32>,
    pub hover_scale: Option<f32>,
    pub press_scale: Option<f32>,
    pub press_offset: Option<f32>,
    pub slant: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "hot-reload", derive(PartialEq))]
#[serde(default)]
pub struct GameConfig {
    pub sensitivity: f32,
    pub fov_y: f32,
    pub yaw_speed: f32,
    pub tick_rate: TickRate,
    pub movement_rules: MovementRules,
    pub theme: MenuTheme,
    pub theme_tuning: std::collections::BTreeMap<MenuTheme, ThemeTuning>,
    pub keybinds: Keybinds,
    pub hud: HudSettings,
    pub css_path: Option<PathBuf>,
}

impl Default for GameConfig {
    fn default() -> Self {
        Self {
            sensitivity: 1.5,
            // Exact CS:S fov_desired 90 (4:3 horizontal FOV -> 2 * atan(0.75) = 73.74 deg vertical)
            fov_y: 73.74,
            yaw_speed: 210.0,
            tick_rate: TickRate::Tick66,
            movement_rules: MovementRules::Local,
            theme: MenuTheme::default(),
            theme_tuning: Default::default(),
            keybinds: Keybinds::default(),
            hud: HudSettings::default(),
            css_path: None,
        }
    }
}

impl GameConfig {
    pub fn default_path() -> PathBuf {
        PathBuf::from("surfsup_config.json")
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_settings_preserve_local_rules_and_records() {
        let mut cfg: GameConfig = serde_json::from_str(r#"{"tick_rate":"Tick66"}"#).unwrap();
        let key = |cfg: &GameConfig| cfg.movement_rules.record_key("kitsune", cfg.tick_rate);
        assert_eq!(key(&cfg), "kitsune");
        cfg.movement_rules = MovementRules::Surf;
        let surf66 = key(&cfg);
        assert_ne!(surf66, "kitsune");
        cfg.tick_rate = TickRate::Tick100;
        let saved = serde_json::to_string(&cfg).unwrap();
        let loaded: GameConfig = serde_json::from_str(&saved).unwrap();
        assert_eq!(key(&loaded), key(&cfg));
        assert_ne!(key(&loaded), surf66);
        assert_eq!(loaded.movement_rules, MovementRules::Surf);
    }

    #[test]
    fn keybinds_assign_mouse_buttons_and_deduplicates() {
        let mut kb = Keybinds::default();
        assert_eq!(kb.course_select, Some(InputBind::Key(KeyCode::KeyM)));

        // Rebind TurnLeft to Mouse4 (Back) and TurnRight to Mouse5 (Forward)
        kb.assign(BindAction::TurnLeft, InputBind::Mouse(MouseBind::Back));
        kb.assign(BindAction::TurnRight, InputBind::Mouse(MouseBind::Forward));
        assert_eq!(kb.display(BindAction::TurnLeft), "MOUSE 4");
        assert_eq!(kb.display(BindAction::TurnRight), "MOUSE 5");

        // Rebinding Space to Crouch clears Jump automatically (no conflict)
        kb.assign(BindAction::Crouch, InputBind::Key(KeyCode::Space));
        assert_eq!(kb.crouch, Some(InputBind::Key(KeyCode::Space)));
        assert_eq!(kb.jump, None);

        // Serde JSON round-trip preserves mouse & key binds cleanly
        let json = serde_json::to_string(&kb).expect("serialize keybinds");
        let back: Keybinds = serde_json::from_str(&json).expect("deserialize keybinds");
        assert_eq!(kb, back);
    }
}
