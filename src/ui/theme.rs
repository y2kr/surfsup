use crate::config::{Backdrop, ButtonFx, CardFx, GameConfig, MenuTheme, MetalAlloy, ThemeTuning};
use rune::tok::motion;
use rune::{Color, Spring};
use rune_kit::Hsv;

#[derive(Debug, Clone, Copy)]
pub struct FxTuning {
    pub card_fx: CardFx,
    pub button_fx: ButtonFx,
    pub metal_alloy: MetalAlloy,
    pub metal_flow: f32,
    pub metal_tube_width: f32,
    pub metal_iridescence: f32,
    pub metal_dome: f32,
    pub metal_contrast: f32,
    pub glass_frost: f32,
    pub glass_dispersion: f32,
    pub glass_bevel: f32,
    pub glass_veil: f32,
    pub fluted_rib: f32,
    pub plastic_roughness: f32,
    pub plastic_dome: f32,
    pub plastic_bevel: f32,
    pub glow_intensity: f32,
    pub glow_radius: f32,
    pub electric_amplitude: f32,
    pub raytraced_lighting: bool,
    pub cursor_lamp: bool,
    pub gi_enabled: bool,
    pub lamp_intensity: f32,
    pub lamp_height: f32,
    pub lamp_radius: f32,
    pub light_ambient: f32,
    pub light_rim: f32,
    pub card_elevation: f32,
}

impl FxTuning {
    pub fn for_theme(theme: MenuTheme) -> Self {
        let mut f = Self {
            card_fx: CardFx::Solid,
            button_fx: ButtonFx::Solid,
            metal_alloy: MetalAlloy::Chrome,
            metal_flow: 0.75,
            metal_tube_width: 2.8,
            metal_iridescence: 0.16,
            metal_dome: 0.50,
            metal_contrast: 1.15,
            glass_frost: 0.52,
            glass_dispersion: 0.16,
            glass_bevel: 14.0,
            glass_veil: 0.50,
            fluted_rib: 12.0,
            plastic_roughness: 0.72,
            plastic_dome: 0.14,
            plastic_bevel: 7.0,
            glow_intensity: 0.80,
            glow_radius: 14.0,
            electric_amplitude: 3.0,
            raytraced_lighting: false,
            cursor_lamp: true,
            gi_enabled: true,
            lamp_intensity: 1.65,
            lamp_height: 64.0,
            lamp_radius: 12.0,
            light_ambient: 0.17,
            light_rim: 1.35,
            card_elevation: 7.5,
        };
        match theme {
            MenuTheme::LiquidMetal => {
                f.card_fx = CardFx::MetalTube;
                f.button_fx = ButtonFx::MetalTube;
                f.metal_alloy = MetalAlloy::Prism;
                f.metal_iridescence = 0.28;
            }
            MenuTheme::LiquidGlass => {
                f.card_fx = CardFx::GlassLens;
                f.button_fx = ButtonFx::GlassRim;
            }
            MenuTheme::StudioLight => {
                f.raytraced_lighting = true;
            }
            MenuTheme::TactilePlastic => {
                f.card_fx = CardFx::Plastic;
                f.button_fx = ButtonFx::PlasticCap;
            }
            MenuTheme::NeonOverdrive => {
                f.card_fx = CardFx::NeonGlow;
                f.button_fx = ButtonFx::NeonAura;
                f.glow_intensity = 0.90;
                f.glow_radius = 15.0;
            }
            MenuTheme::SolarEmber => {
                f.button_fx = ButtonFx::Shimmer;
            }
            _ => {}
        }
        f
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub theme: MenuTheme,
    pub dark: bool,
    pub bg: Color,
    pub bg_header: Color,
    pub surface: Color,
    pub surface_elevated: Color,
    pub surface_hover: Color,
    pub surface_press: Color,
    pub border: Color,
    pub border_strong: Color,
    pub border_top: Color,
    pub border_bottom: Color,
    pub separator: Color,
    pub text: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_soft: Color,
    pub accent_text: Color,
    pub accent_secondary: Color,
    pub positive: Color,
    pub negative: Color,
    pub control_off: Color,
    pub control_track: Color,
    pub knob: Color,
    pub scrim: Color,
    pub shadow: Color,
    pub shadow_soft: Color,
    pub backdrop: Backdrop,
    pub backdrop_strength: f32,
    pub fx_speed: f32,
    pub gradient_border: bool,
    pub card_padding: f32,
    pub card_gap: f32,
    pub mono_headings: bool,
    pub title_size: f32,
    pub outline_buttons: bool,
    // Geometry & tactile motion profile per Rune showcase theme
    pub radius_card: f32,
    pub radius_control: f32,
    pub radius_pill: f32,
    pub continuous_corners: bool,
    pub border_width_mul: f32,
    pub spring: Spring,
    pub hover_scale: f32,
    pub press_scale: f32,
    pub press_offset_y: f32,
    pub button_slant: f32,
    pub card_blur: f32,
    pub hud_blur: f32,
    pub fx: FxTuning,
}

#[inline]
fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::srgb_u8(r, g, b)
}

#[inline]
fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color::srgba_u8(r, g, b, (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

impl MenuTheme {
    pub fn palette(self) -> ThemePalette {
        match self {
            // 1. LIQUID METAL — rune-fx chrome/gold/gunmetal fills & tube borders, continuous squircles
            MenuTheme::LiquidMetal => ThemePalette {
                theme: self,
                dark: true,
                bg: rgb(10, 12, 16),
                bg_header: rgba(16, 19, 26, 0.90),
                surface: rgba(19, 22, 29, 0.92),
                surface_elevated: rgb(28, 32, 42),
                surface_hover: rgb(34, 40, 52),
                surface_press: rgb(42, 49, 63),
                border: rgba(215, 228, 245, 0.14),
                border_strong: rgba(226, 236, 250, 0.34),
                border_top: rgba(255, 255, 255, 0.36),
                border_bottom: rgba(120, 136, 160, 0.12),
                separator: rgba(210, 225, 245, 0.10),
                text: rgb(245, 248, 252),
                text_secondary: rgb(166, 178, 196),
                text_muted: rgb(110, 122, 140),
                accent: rgb(232, 194, 108),
                accent_hover: rgb(244, 210, 132),
                accent_soft: rgba(232, 194, 108, 0.16),
                accent_text: rgb(14, 15, 19),
                accent_secondary: rgb(186, 206, 232),
                positive: rgb(74, 222, 142),
                negative: rgb(242, 96, 104),
                control_off: rgb(44, 50, 62),
                control_track: rgb(22, 26, 34),
                knob: rgb(246, 249, 255),
                scrim: rgba(5, 7, 10, 0.74),
                shadow: rgba(0, 0, 0, 0.48),
                shadow_soft: rgba(0, 0, 0, 0.28),
                backdrop: Backdrop::Steel,
                backdrop_strength: 1.0,
                fx_speed: 1.0,
                gradient_border: true,
                card_padding: 16.0,
                card_gap: 13.0,
                mono_headings: false,
                title_size: 16.5,
                outline_buttons: false,
                radius_card: 16.0,
                radius_control: 10.0,
                radius_pill: 999.0,
                continuous_corners: true,
                border_width_mul: 1.0,
                spring: Spring::new(0.42, 0.14),
                hover_scale: 1.018,
                press_scale: 0.975,
                press_offset_y: 0.0,
                button_slant: 0.0,
                card_blur: 0.0,
                hud_blur: 8.0,
                fx: FxTuning::for_theme(self),
            },

            // 2. LIQUID GLASS — MeshGradient + Aurora + Refractive Lens + FlutedGlass + backdrop_blur
            MenuTheme::LiquidGlass => ThemePalette {
                theme: self,
                dark: true,
                bg: rgb(9, 17, 32),
                bg_header: rgba(12, 22, 38, 0.46),
                surface: rgba(13, 24, 42, 0.42),
                surface_elevated: rgba(26, 44, 72, 0.56),
                surface_hover: rgba(42, 68, 108, 0.62),
                surface_press: rgba(54, 86, 132, 0.72),
                border: rgba(190, 228, 255, 0.22),
                border_strong: rgba(215, 240, 255, 0.42),
                border_top: rgba(235, 248, 255, 0.50),
                border_bottom: rgba(120, 180, 255, 0.12),
                separator: rgba(190, 228, 255, 0.14),
                text: rgb(244, 249, 255),
                text_secondary: rgb(186, 210, 234),
                text_muted: rgb(134, 164, 194),
                accent: rgb(96, 218, 245),
                accent_hover: rgb(134, 232, 252),
                accent_soft: rgba(96, 218, 245, 0.22),
                accent_text: rgb(8, 20, 32),
                accent_secondary: rgb(138, 152, 255),
                positive: rgb(72, 234, 168),
                negative: rgb(252, 106, 122),
                control_off: rgba(56, 82, 116, 0.65),
                control_track: rgba(14, 26, 46, 0.58),
                knob: rgb(246, 251, 255),
                scrim: rgba(7, 14, 26, 0.42),
                shadow: rgba(2, 8, 20, 0.36),
                shadow_soft: rgba(2, 8, 20, 0.20),
                backdrop: Backdrop::Aurora,
                backdrop_strength: 1.0,
                fx_speed: 1.0,
                gradient_border: true,
                card_padding: 16.0,
                card_gap: 13.0,
                mono_headings: false,
                title_size: 16.5,
                outline_buttons: false,
                radius_card: 18.0,
                radius_control: 12.0,
                radius_pill: 999.0,
                continuous_corners: true,
                border_width_mul: 1.0,
                spring: Spring::new(0.46, 0.08),
                hover_scale: 1.012,
                press_scale: 0.985,
                press_offset_y: 0.0,
                button_slant: 0.0,
                card_blur: 14.0,
                hud_blur: 16.0,
                fx: FxTuning::for_theme(self),
            },

            // 3. STUDIO LIGHT — Real-time rune-light cursor lamp, SDF soft shadows, bevel highlights & GI
            MenuTheme::StudioLight => ThemePalette {
                theme: self,
                dark: true,
                bg: rgb(11, 13, 18),
                bg_header: rgb(20, 23, 31),
                surface: rgb(26, 30, 40),
                surface_elevated: rgb(36, 42, 55),
                surface_hover: rgb(51, 59, 76),
                surface_press: rgb(60, 69, 88),
                border: rgba(255, 255, 255, 0.09),
                border_strong: rgba(255, 255, 255, 0.18),
                border_top: rgba(255, 255, 255, 0.18),
                border_bottom: rgba(0, 0, 0, 0.20),
                separator: rgba(255, 255, 255, 0.08),
                text: rgb(244, 246, 250),
                text_secondary: rgb(172, 182, 198),
                text_muted: rgb(118, 129, 148),
                accent: rgb(88, 152, 255),
                accent_hover: rgb(118, 174, 255),
                accent_soft: rgba(88, 152, 255, 0.20),
                accent_text: rgb(252, 254, 255),
                accent_secondary: rgb(248, 184, 92),
                positive: rgb(68, 220, 140),
                negative: rgb(244, 98, 108),
                control_off: rgb(52, 60, 76),
                control_track: rgb(25, 29, 38),
                knob: rgb(248, 250, 255),
                scrim: rgba(8, 10, 14, 0.68),
                shadow: rgba(0, 0, 0, 0.42),
                shadow_soft: rgba(0, 0, 0, 0.24),
                backdrop: Backdrop::Solid,
                backdrop_strength: 1.0,
                fx_speed: 1.0,
                gradient_border: false,
                card_padding: 16.0,
                card_gap: 13.0,
                mono_headings: false,
                title_size: 16.5,
                outline_buttons: false,
                radius_card: 14.0,
                radius_control: 9.0,
                radius_pill: 999.0,
                continuous_corners: true,
                border_width_mul: 1.0,
                spring: Spring::new(0.32, 0.10),
                hover_scale: 1.01,
                press_scale: 0.98,
                press_offset_y: 0.0,
                button_slant: 0.0,
                card_blur: 0.0,
                hud_blur: 6.0,
                fx: FxTuning::for_theme(self),
            },

            // 4. TACTILE PLASTIC — Braun / Teenage Engineering GGX matte & dished moulded keycaps
            MenuTheme::TactilePlastic => ThemePalette {
                theme: self,
                dark: false,
                bg: rgb(228, 223, 212),
                bg_header: rgb(238, 234, 225),
                surface: rgb(235, 230, 220),
                surface_elevated: rgb(222, 216, 204),
                surface_hover: rgb(214, 208, 195),
                surface_press: rgb(204, 198, 184),
                border: rgba(30, 28, 24, 0.12),
                border_strong: rgba(30, 28, 24, 0.24),
                border_top: rgba(255, 255, 255, 0.65),
                border_bottom: rgba(30, 28, 24, 0.16),
                separator: rgba(30, 28, 24, 0.10),
                text: rgb(24, 26, 30),
                text_secondary: rgb(78, 76, 72),
                text_muted: rgb(118, 114, 106),
                accent: rgb(238, 92, 36),
                accent_hover: rgb(250, 108, 52),
                accent_soft: rgba(238, 92, 36, 0.14),
                accent_text: rgb(255, 252, 248),
                accent_secondary: rgb(48, 126, 178),
                positive: rgb(26, 152, 82),
                negative: rgb(212, 46, 46),
                control_off: rgb(186, 180, 168),
                control_track: rgb(208, 202, 190),
                knob: rgb(252, 250, 245),
                scrim: rgba(26, 24, 20, 0.52),
                shadow: rgba(28, 24, 18, 0.16),
                shadow_soft: rgba(28, 24, 18, 0.09),
                backdrop: Backdrop::Grain,
                backdrop_strength: 1.0,
                fx_speed: 1.0,
                gradient_border: false,
                card_padding: 16.0,
                card_gap: 13.0,
                mono_headings: false,
                title_size: 16.5,
                outline_buttons: false,
                radius_card: 12.0,
                radius_control: 8.0,
                radius_pill: 8.0,
                continuous_corners: false,
                border_width_mul: 1.0,
                spring: Spring::new(0.24, 0.24),
                hover_scale: 1.008,
                press_scale: 0.972,
                press_offset_y: 2.0,
                button_slant: 0.0,
                card_blur: 0.0,
                hud_blur: 0.0,
                fx: FxTuning::for_theme(self),
            },

            // 5. NEON OVERDRIVE — Glow Neon/Aura, Electric charged borders, kinetic slant, elastic springs
            MenuTheme::NeonOverdrive => ThemePalette {
                theme: self,
                dark: true,
                bg: rgb(10, 8, 18),
                bg_header: rgba(16, 12, 28, 0.88),
                surface: rgba(20, 15, 34, 0.88),
                surface_elevated: rgb(30, 22, 50),
                surface_hover: rgb(39, 29, 64),
                surface_press: rgb(49, 36, 78),
                border: rgba(146, 118, 255, 0.22),
                border_strong: rgba(34, 211, 238, 0.48),
                border_top: rgba(34, 211, 238, 0.55),
                border_bottom: rgba(244, 63, 94, 0.35),
                separator: rgba(146, 118, 255, 0.14),
                text: rgb(248, 246, 255),
                text_secondary: rgb(184, 174, 214),
                text_muted: rgb(124, 114, 158),
                accent: rgb(244, 63, 126),
                accent_hover: rgb(255, 92, 150),
                accent_soft: rgba(244, 63, 126, 0.22),
                accent_text: rgb(255, 250, 253),
                accent_secondary: rgb(34, 211, 238),
                positive: rgb(52, 238, 172),
                negative: rgb(255, 86, 108),
                control_off: rgb(48, 38, 72),
                control_track: rgb(24, 18, 40),
                knob: rgb(248, 252, 255),
                scrim: rgba(6, 4, 14, 0.78),
                shadow: rgba(0, 0, 0, 0.52),
                shadow_soft: rgba(124, 92, 255, 0.22),
                backdrop: Backdrop::Halo,
                backdrop_strength: 1.0,
                fx_speed: 1.0,
                gradient_border: false,
                card_padding: 16.0,
                card_gap: 13.0,
                mono_headings: true,
                title_size: 16.5,
                outline_buttons: false,
                radius_card: 10.0,
                radius_control: 6.0,
                radius_pill: 4.0,
                continuous_corners: false,
                border_width_mul: 1.25,
                spring: Spring::new(0.38, 0.34),
                hover_scale: 1.035,
                press_scale: 0.95,
                press_offset_y: 0.0,
                button_slant: -0.075,
                card_blur: 0.0,
                hud_blur: 0.0,
                fx: FxTuning::for_theme(self),
            },

            // 6. RETRO DITHER — Ordered Bayer8 Dither + Halftone print + 0px brutalist sharp terminal
            MenuTheme::RetroDither => ThemePalette {
                theme: self,
                dark: true,
                bg: rgb(6, 12, 10),
                bg_header: rgb(9, 17, 14),
                surface: rgba(9, 18, 14, 0.94),
                surface_elevated: rgb(14, 28, 22),
                surface_hover: rgb(20, 40, 32),
                surface_press: rgb(26, 52, 41),
                border: rgba(16, 204, 138, 0.32),
                border_strong: rgba(16, 204, 138, 0.72),
                border_top: rgba(16, 204, 138, 0.65),
                border_bottom: rgba(16, 204, 138, 0.25),
                separator: rgba(16, 204, 138, 0.22),
                text: rgb(226, 252, 240),
                text_secondary: rgb(134, 198, 170),
                text_muted: rgb(82, 136, 114),
                accent: rgb(16, 214, 142),
                accent_hover: rgb(62, 236, 172),
                accent_soft: rgba(16, 214, 142, 0.20),
                accent_text: rgb(4, 14, 10),
                accent_secondary: rgb(164, 242, 104),
                positive: rgb(52, 242, 158),
                negative: rgb(252, 96, 96),
                control_off: rgb(24, 46, 37),
                control_track: rgb(11, 22, 18),
                knob: rgb(228, 255, 242),
                scrim: rgba(3, 8, 6, 0.82),
                shadow: rgba(0, 0, 0, 0.56),
                shadow_soft: rgba(0, 0, 0, 0.32),
                backdrop: Backdrop::Dither,
                backdrop_strength: 1.0,
                fx_speed: 1.0,
                gradient_border: false,
                card_padding: 16.0,
                card_gap: 13.0,
                mono_headings: true,
                title_size: 16.5,
                outline_buttons: false,
                radius_card: 0.0,
                radius_control: 0.0,
                radius_pill: 0.0,
                continuous_corners: false,
                border_width_mul: 2.0,
                spring: Spring::new(0.14, 0.0),
                hover_scale: 1.0,
                press_scale: 0.99,
                press_offset_y: 1.0,
                button_slant: 0.0,
                card_blur: 0.0,
                hud_blur: 0.0,
                fx: FxTuning::for_theme(self),
            },

            // 7. SOLAR EMBER — GrainGradient + Lava Metaballs + Shimmer sheen + Breathing Pulse + soft pills
            MenuTheme::SolarEmber => ThemePalette {
                theme: self,
                dark: true,
                bg: rgb(20, 10, 18),
                bg_header: rgba(28, 14, 24, 0.72),
                surface: rgba(32, 17, 26, 0.70),
                surface_elevated: rgba(48, 26, 36, 0.82),
                surface_hover: rgba(62, 34, 44, 0.88),
                surface_press: rgba(76, 42, 52, 0.92),
                border: rgba(255, 168, 114, 0.20),
                border_strong: rgba(255, 152, 86, 0.44),
                border_top: rgba(255, 206, 156, 0.42),
                border_bottom: rgba(232, 72, 102, 0.16),
                separator: rgba(255, 168, 114, 0.14),
                text: rgb(255, 246, 240),
                text_secondary: rgb(214, 176, 164),
                text_muted: rgb(156, 118, 114),
                accent: rgb(255, 136, 62),
                accent_hover: rgb(255, 162, 96),
                accent_soft: rgba(255, 136, 62, 0.20),
                accent_text: rgb(24, 10, 8),
                accent_secondary: rgb(242, 78, 122),
                positive: rgb(104, 232, 148),
                negative: rgb(255, 92, 108),
                control_off: rgba(74, 44, 52, 0.80),
                control_track: rgba(24, 12, 20, 0.72),
                knob: rgb(255, 248, 242),
                scrim: rgba(14, 6, 12, 0.64),
                shadow: rgba(10, 2, 8, 0.44),
                shadow_soft: rgba(10, 2, 8, 0.26),
                backdrop: Backdrop::Ember,
                backdrop_strength: 1.0,
                fx_speed: 1.0,
                gradient_border: true,
                card_padding: 16.0,
                card_gap: 13.0,
                mono_headings: false,
                title_size: 16.5,
                outline_buttons: false,
                radius_card: 20.0,
                radius_control: 999.0,
                radius_pill: 999.0,
                continuous_corners: true,
                border_width_mul: 1.0,
                spring: Spring::new(0.48, 0.16),
                hover_scale: 1.018,
                press_scale: 0.975,
                press_offset_y: 0.0,
                button_slant: 0.0,
                card_blur: 12.0,
                hud_blur: 12.0,
                fx: FxTuning::for_theme(self),
            },

            // 8. MIDNIGHT AMBER — Clean pure Rune uber-quad baseline (zero custom shaders)
            MenuTheme::MidnightAmber => ThemePalette {
                theme: self,
                dark: true,
                bg: rgb(11, 13, 18),
                bg_header: rgb(15, 18, 25),
                surface: rgb(18, 22, 31),
                surface_elevated: rgb(25, 30, 42),
                surface_hover: rgb(30, 36, 50),
                surface_press: rgb(37, 44, 60),
                border: rgba(255, 255, 255, 0.08),
                border_strong: rgba(255, 255, 255, 0.18),
                border_top: rgba(255, 255, 255, 0.14),
                border_bottom: rgba(255, 255, 255, 0.06),
                separator: rgba(255, 255, 255, 0.07),
                text: rgb(243, 245, 249),
                text_secondary: rgb(154, 165, 182),
                text_muted: rgb(104, 115, 133),
                accent: rgb(235, 183, 72),
                accent_hover: rgb(246, 198, 92),
                accent_soft: rgba(235, 183, 72, 0.16),
                accent_text: rgb(16, 14, 10),
                accent_secondary: rgb(104, 162, 218),
                positive: rgb(62, 212, 122),
                negative: rgb(236, 92, 92),
                control_off: rgb(42, 49, 64),
                control_track: rgb(28, 33, 45),
                knob: rgb(246, 248, 252),
                scrim: rgba(7, 9, 13, 0.72),
                shadow: rgba(0, 0, 0, 0.34),
                shadow_soft: rgba(0, 0, 0, 0.22),
                backdrop: Backdrop::Solid,
                backdrop_strength: 1.0,
                fx_speed: 1.0,
                gradient_border: false,
                card_padding: 16.0,
                card_gap: 13.0,
                mono_headings: false,
                title_size: 16.5,
                outline_buttons: false,
                radius_card: 12.0,
                radius_control: 8.0,
                radius_pill: 999.0,
                continuous_corners: false,
                border_width_mul: 1.0,
                spring: motion::SNAPPY,
                hover_scale: 1.0,
                press_scale: 1.0,
                press_offset_y: 0.0,
                button_slant: 0.0,
                card_blur: 0.0,
                hud_blur: 0.0,
                fx: FxTuning::for_theme(self),
            },
            // The compact recipes share colour derivation but have independent materials,
            // silhouettes, spacing and motion profiles.
            _ => self.recipe(),
        }
    }

    pub fn is_dark(self) -> bool {
        self.palette().dark
    }

    fn recipe(self) -> ThemePalette {
        use Backdrop as B;
        // Canvas, surface, accent, alternate accent. Shape is card radius, control
        // radius, vertical inset, gap. Motion is duration, bounce, button slant.
        #[rustfmt::skip]
        let (backdrop, strength, colors, shape, motion) = match self {
            Self::Pacific     => (B::Waves,         0.76, [0x062442,0x082b49,0x72f4d0,0x80caff], [22.,19.,18.,16.], [0.46,0.22,-0.05]),
            Self::Sandstone   => (B::Dunes,         0.83, [0xf8e8d0,0xfff5df,0x923c1d,0xc58237], [ 8., 4.,20.,12.], [0.31,0.02, 0.00]),
            Self::Porcelain   => (B::Marble,        0.72, [0xf6f5f0,0xfdfcf8,0x31548b,0x897041], [18., 9.,17.,18.], [0.54,0.05, 0.00]),
            Self::DeepSpace   => (B::Swirl,         0.68, [0x090c22,0x111332,0xc5acff,0x74edff], [28.,22.,22.,18.], [0.62,0.28, 0.00]),
            Self::Cathedral   => (B::StainedGlass,  0.56, [0x170e20,0x251830,0xffda87,0x57ddbd], [ 3., 2.,20.,20.], [0.44,0.05, 0.00]),
            Self::IceFloe     => (B::Cells,         0.94, [0x0c2343,0x122c50,0x9fe5ff,0xabbaff], [12., 3.,12., 9.], [0.23,0.02, 0.08]),
            Self::MintJelly   => (B::Metaballs,     0.70, [0x092926,0x0d322e,0x9cffa7,0x70e2ff], [32.,24.,21.,17.], [0.52,0.48, 0.00]),
            Self::RoseQuartz  => (B::Dusk,          0.70, [0xffe6ec,0xfff0f3,0x97345d,0x945daa], [24.,19.,19.,16.], [0.45,0.18, 0.00]),
            Self::Ultraviolet => (B::Orchid,        0.65, [0x21113a,0x2a1540,0xeaff5f,0xfe82f6], [ 4., 0.,14., 9.], [0.28,0.32,-0.13]),
            Self::Abyss       => (B::Lagoon,        0.84, [0x03141e,0x041c2b,0x50eee5,0x5795fa], [16., 8.,16.,14.], [0.64,0.00, 0.00]),
            Self::Spectrum    => (B::Sweep,         0.58, [0x151321,0x191925,0xfff678,0xff87a2], [20.,10.,15.,12.], [0.37,0.25,-0.08]),
            Self::Newsprint   => (B::Halftone,      0.30, [0xfbf3df,0xfff9e9,0x9c201d,0x272221], [ 0., 0.,12., 7.], [0.14,0.00, 0.00]),
            Self::Blueprint   => (B::Blueprint,     0.86, [0x0b2548,0x0d305c,0xe8f5ff,0x68c8ff], [ 0., 2.,10., 6.], [0.20,0.00, 0.00]),
            Self::CopperWire  => (B::RoseMetal,     0.43, [0x201818,0x271e1e,0xffb486,0x74ccca], [ 6., 6.,15.,14.], [0.29,0.15, 0.04]),
            Self::DesertBloom => (B::FlutedGlass,   0.80, [0x402032,0x391b29,0xffcd93,0xff93ad], [26., 6.,20.,18.], [0.55,0.20, 0.00]),
            Self::HighContrast=> (B::Solid,         1.00, [0x000000,0x000000,0xffff00,0xffffff], [ 0., 0.,18.,14.], [0.12,0.00, 0.00]),
            _ => unreachable!("hand-authored palettes are resolved first"),
        };
        let [bg, surface, accent, alternate] = colors.map(Color::srgb);
        let dark = bg.luminance() < 0.4;
        let mut p = if dark {
            Self::MidnightAmber
        } else {
            Self::TactilePlastic
        }
        .palette();
        let ink = if dark {
            Color::WHITE
        } else {
            Color::srgb(0x19171c)
        };
        let [radius, control, padding, gap] = shape;
        let [duration, bounce, slant] = motion;
        let crisp = matches!(self, Self::HighContrast | Self::Newsprint | Self::Blueprint);
        p.theme = self;
        p.backdrop = backdrop;
        p.backdrop_strength = strength;
        p.bg = bg;
        p.bg_header = surface.alpha(0.96);
        p.surface = surface.alpha(if crisp { 1.0 } else { 0.91 });
        p.surface_elevated = surface.mix(ink, 0.06);
        p.surface_hover = surface.mix(accent, 0.075);
        p.surface_press = surface.mix(accent, 0.13);
        p.text = ink;
        p.text_secondary = ink.mix(
            surface,
            if crisp {
                0.0
            } else if dark {
                0.26
            } else {
                0.06
            },
        );
        p.text_muted = ink.mix(
            surface,
            if crisp {
                0.0
            } else if dark {
                0.44
            } else {
                0.13
            },
        );
        p.set_accent(accent);
        p.accent_secondary = alternate;
        p.border = ink.alpha(if crisp { 0.85 } else { 0.20 });
        p.border_strong = ink.alpha(0.6);
        p.border_top = accent.alpha(0.74);
        p.border_bottom = alternate.alpha(0.30);
        p.separator = ink.alpha(0.16);
        p.gradient_border = radius >= 12.0;
        p.control_off = surface.mix(ink, 0.18);
        p.control_track = bg;
        p.radius_card = radius;
        p.radius_control = control;
        p.radius_pill = control;
        p.card_padding = padding;
        p.card_gap = gap;
        p.mono_headings = matches!(
            self,
            Self::Blueprint | Self::IceFloe | Self::Abyss | Self::Ultraviolet
        );
        p.title_size = match self {
            Self::Newsprint | Self::HighContrast => 20.,
            Self::Blueprint | Self::IceFloe => 14.,
            _ => 16.5,
        };
        p.outline_buttons = matches!(
            self,
            Self::Porcelain | Self::Blueprint | Self::Cathedral | Self::Abyss
        );
        p.card_blur = if radius >= 16.0 { 10.0 } else { 0.0 };
        p.hud_blur = p.card_blur;
        p.continuous_corners = radius >= 8.0;
        p.border_width_mul = if crisp { 2.0 } else { 1.0 };
        p.spring = Spring::new(duration, bounce);
        p.button_slant = slant;
        p.hover_scale = 1.0 + bounce * 0.1;
        p.press_scale = 0.985 - bounce * 0.12;
        p.press_offset_y = if crisp { 2.0 } else { 0.0 };
        p.fx = FxTuning::for_theme(self);
        p
    }
}

impl GameConfig {
    pub fn palette(&self) -> ThemePalette {
        self.palette_for(self.theme)
    }

    pub fn palette_for(&self, theme: MenuTheme) -> ThemePalette {
        let mut p = theme.palette();
        if let Some(tuning) = self.theme_tuning.get(&theme) {
            p.apply(tuning);
        }
        p
    }
}

impl ThemePalette {
    pub fn studio_lighting(self) -> bool {
        self.fx.raytraced_lighting && self.backdrop == Backdrop::Solid
    }

    fn set_accent(&mut self, accent: Color) {
        self.accent = accent;
        self.accent_text = if accent.luminance() > 0.18 {
            Color::BLACK
        } else {
            Color::WHITE
        };
        self.accent_hover = accent.mix(self.accent_text, 0.08);
        self.accent_soft = accent.alpha(0.19);
    }

    fn apply(&mut self, t: &ThemeTuning) {
        if let Some([h, s, v]) = t.accent_hsv {
            self.set_accent(Hsv::new(h, s, v).to_color());
        }
        if let Some([h, s, v]) = t.surface_hsv {
            let surface = Hsv::new(h, s, v).to_color();
            self.surface = surface.alpha(self.surface.a);
            self.bg_header = surface.alpha(self.bg_header.a);
            self.surface_hover = surface.mix(self.accent, 0.08);
            self.surface_press = surface.mix(self.accent, 0.14);
            self.surface_elevated = surface.mix(self.text, 0.06);
        }
        if let Some([h, s, v]) = t.text_hsv {
            self.text = Hsv::new(h, s, v).to_color();
            self.text_secondary = self.text.alpha(0.85);
            self.text_muted = self.text.alpha(0.73);
        }
        self.surface.a = t.surface_opacity.unwrap_or(self.surface.a).clamp(0.0, 1.0);
        self.mono_headings = t.mono_headings.unwrap_or(self.mono_headings);
        self.title_size = t.title_size.unwrap_or(self.title_size).clamp(12., 22.);
        self.outline_buttons = t.outline_buttons.unwrap_or(self.outline_buttons);
        self.backdrop = t.backdrop.unwrap_or(self.backdrop);
        self.backdrop_strength = t
            .backdrop_strength
            .unwrap_or(self.backdrop_strength)
            .clamp(0., 1.);
        self.fx_speed = t.fx_speed.unwrap_or(self.fx_speed).clamp(0., 3.);
        if let Some(v) = t.card_fx {
            self.fx.card_fx = v;
        }
        if let Some(v) = t.button_fx {
            self.fx.button_fx = v;
        }
        if let Some(v) = t.metal_alloy {
            self.fx.metal_alloy = v;
        }
        self.fx.metal_flow = t.metal_flow.unwrap_or(self.fx.metal_flow).clamp(0., 1.5);
        self.fx.metal_tube_width = t
            .metal_tube_width
            .unwrap_or(self.fx.metal_tube_width)
            .clamp(1., 8.);
        self.fx.metal_iridescence = t
            .metal_iridescence
            .unwrap_or(self.fx.metal_iridescence)
            .clamp(0., 1.);
        self.fx.metal_dome = t.metal_dome.unwrap_or(self.fx.metal_dome).clamp(0., 1.);
        self.fx.metal_contrast = t
            .metal_contrast
            .unwrap_or(self.fx.metal_contrast)
            .clamp(0.5, 2.0);
        self.fx.glass_frost = t.glass_frost.unwrap_or(self.fx.glass_frost).clamp(0., 1.);
        self.fx.glass_dispersion = t
            .glass_dispersion
            .unwrap_or(self.fx.glass_dispersion)
            .clamp(0., 0.5);
        self.fx.glass_bevel = t
            .glass_bevel
            .unwrap_or(self.fx.glass_bevel)
            .clamp(4., 32.);
        self.fx.glass_veil = t.glass_veil.unwrap_or(self.fx.glass_veil).clamp(0., 0.85);
        self.fx.fluted_rib = t.fluted_rib.unwrap_or(self.fx.fluted_rib).clamp(4., 36.);
        self.fx.plastic_roughness = t
            .plastic_roughness
            .unwrap_or(self.fx.plastic_roughness)
            .clamp(0.05, 1.0);
        self.fx.plastic_dome = t
            .plastic_dome
            .unwrap_or(self.fx.plastic_dome)
            .clamp(-0.8, 0.8);
        self.fx.plastic_bevel = t
            .plastic_bevel
            .unwrap_or(self.fx.plastic_bevel)
            .clamp(1., 16.);
        self.fx.glow_intensity = t
            .glow_intensity
            .unwrap_or(self.fx.glow_intensity)
            .clamp(0., 2.2);
        self.fx.glow_radius = t
            .glow_radius
            .unwrap_or(self.fx.glow_radius)
            .clamp(4., 36.);
        self.fx.electric_amplitude = t
            .electric_amplitude
            .unwrap_or(self.fx.electric_amplitude)
            .clamp(0.5, 12.);
        if let Some(on) = t.raytraced_lighting {
            self.fx.raytraced_lighting = on;
            if on && t.backdrop.is_none() {
                self.backdrop = Backdrop::Solid;
            }
        }
        self.fx.cursor_lamp = t.cursor_lamp.unwrap_or(self.fx.cursor_lamp);
        self.fx.gi_enabled = t.gi_enabled.unwrap_or(self.fx.gi_enabled);
        self.fx.lamp_intensity = t
            .lamp_intensity
            .unwrap_or(self.fx.lamp_intensity)
            .clamp(0., 3.0);
        self.fx.lamp_height = t
            .lamp_height
            .unwrap_or(self.fx.lamp_height)
            .clamp(20., 180.);
        self.fx.lamp_radius = t
            .lamp_radius
            .unwrap_or(self.fx.lamp_radius)
            .clamp(4., 50.);
        self.fx.light_ambient = t
            .light_ambient
            .unwrap_or(self.fx.light_ambient)
            .clamp(0.04, 0.60);
        self.fx.light_rim = t.light_rim.unwrap_or(self.fx.light_rim).clamp(0., 2.5);
        self.fx.card_elevation = t
            .card_elevation
            .unwrap_or(self.fx.card_elevation)
            .clamp(2., 18.);
        self.radius_card = t.card_radius.unwrap_or(self.radius_card).clamp(0., 40.);
        if let Some(r) = t.control_radius {
            self.radius_control = r.clamp(0., 24.);
            self.radius_pill = self.radius_control;
        }
        self.continuous_corners = t.continuous_corners.unwrap_or(self.continuous_corners);
        self.gradient_border = t.gradient_border.unwrap_or(self.gradient_border);
        self.border_width_mul = t
            .border_width
            .unwrap_or(self.border_width_mul)
            .clamp(0., 4.);
        self.card_blur = t.card_blur.unwrap_or(self.card_blur).clamp(0., 32.);
        self.hud_blur = t.hud_blur.unwrap_or(self.hud_blur).clamp(0., 32.);
        self.shadow.a = t.shadow.unwrap_or(self.shadow.a).clamp(0., 1.);
        self.scrim.a = t.pause_dim.unwrap_or(self.scrim.a).clamp(0., 1.);
        self.card_padding = t.card_padding.unwrap_or(self.card_padding).clamp(6., 30.);
        self.card_gap = t.card_gap.unwrap_or(self.card_gap).clamp(4., 32.);
        self.spring = Spring::new(
            t.duration.unwrap_or(self.spring.duration).clamp(0.1, 1.),
            t.bounce.unwrap_or(self.spring.bounce).clamp(-0.3, 0.7),
        );
        self.hover_scale = t.hover_scale.unwrap_or(self.hover_scale).clamp(1., 1.1);
        self.press_scale = t.press_scale.unwrap_or(self.press_scale).clamp(0.8, 1.);
        self.press_offset_y = t.press_offset.unwrap_or(self.press_offset_y).clamp(0., 6.);
        self.button_slant = t.slant.unwrap_or(self.button_slant).clamp(-0.2, 0.2);
    }

    pub fn kit(self) -> rune_kit::Kit {
        let mut k = rune_kit::Kit::neutral(self.dark);
        k.c.bg_base = self.bg;
        k.c.layer_01 = self.surface;
        k.c.layer_02 = self.surface_elevated;
        k.c.bg_accent = self.accent;
        k.c.border_focus = self.accent;
        k.c.text_base = self.text;
        k.c.text_muted = self.text_secondary;
        k
    }

    #[inline]
    pub fn stroke(self, hair: f32) -> f32 {
        hair * self.border_width_mul
    }
}
