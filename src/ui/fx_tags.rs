//! Shared effect-slot and lighting-material tag constants exchanged between
//! `src/ui/` (`El::effect` / `El::mark`) and `src/renderer/ui_fx.rs`.

/// `El::effect(mark)` slot IDs interpreted by `UiFxCompositor`.
pub mod fx {
    /// `data = [preset (0=chrome,1=gold,2=rose,3=gunmetal,4=iridescent,5=obsidian), border_pt, flow_mul, element_anchor]`
    pub const LIQUID_METAL: u32 = 1;
    /// `data = [preset (0=lagoon,1=dusk,2=orchid,3=graphite,4=abyss), speed, seed, drift]`
    pub const MESH_GRADIENT: u32 = 2;
    /// `data = [frost, bevel_pt, dispersion, veil]` (requires `effect_backdrop(true)`)
    pub const LENS: u32 = 3;
    /// `data = [rib_pt, refraction_pt, frost, dispersion]` (requires `effect_backdrop(true)`)
    pub const FLUTED_GLASS: u32 = 4;
    /// `data = [color_idx, roughness, dome, bevel_pt]`
    pub const PLASTIC: u32 = 5;
    /// `data = [style (0=soft,1=neon,2=aura), color_idx, intensity, radius_pt]`
    pub const GLOW: u32 = 6;
    /// `data = [intensity, amplitude, charged (>0.5), color_idx]`
    pub const ELECTRIC: u32 = 7;
    /// `data = [preset (0=emerald_bayer8,1=amber_bayer4,2=blue_noise), pixel_pt, contrast, speed]`
    pub const DITHER: u32 = 8;
    /// `data = [cell_pt, angle_rad, ink_color_idx, base_color_idx]`
    pub const HALFTONE: u32 = 9;
    /// `data = [preset (0=ember,1=halo_neon,2=sweep,3=obsidian_radial), amount, angle_rad, fps]`
    pub const GRAIN_GRADIENT: u32 = 10;
    /// `data = [preset (0=lava,1=mint), count, speed, gloss]`
    pub const METABALLS: u32 = 11;
    /// `data = [intensity, period, band_pt, angle_rad]`
    pub const SHIMMER: u32 = 12;
    /// `data = [style (0=radar,1=breathe,2=heartbeat), color_idx, period, reach_pt]`
    pub const PULSE: u32 = 13;
    /// `data = [intensity, speed, scale, feather]`
    pub const AURORA: u32 = 14;
    /// `data = [amount, fps, 0, 0]`
    pub const GRAIN: u32 = 15;
    /// data[0] selects sea or dunes.
    pub const WAVE: u32 = 16;
    /// data[0] selects ink or marble.
    pub const SWIRL: u32 = 17;
    /// data = [stained, cell size, 0, 0]
    pub const VORONOI: u32 = 18;
}

/// Colour table indexed by `effect_data` color slots.
pub const FX_COLORS: [u32; 16] = [
    0xffffff, // 0: white
    0x22d3ee, // 1: neon cyan
    0xf43f5e, // 2: neon crimson/rose
    0x7c5cff, // 3: electric violet
    0x10cc8a, // 4: emerald phosphor
    0xebb748, // 5: warm amber
    0xff6b2b, // 6: teenage-engineering vermilion orange
    0xe6e1d6, // 7: warm ceramic keycap
    0x2d3038, // 8: dark charcoal matte plastic
    0xd9d3c5, // 9: dished stone keycap
    0x1e222b, // 10: deep gunmetal
    0xff8a3d, // 11: solar ember orange
    0x0c1424, // 12: deep glass slate
    0x09120e, // 13: dark phosphor base
    0x4f8dff, // 14: studio cobalt
    0xff5ca8, // 15: synth magenta
];

/// `El::mark(mark)` tags interpreted by `rune-light` when `MenuTheme::StudioLight` is active.
pub mod lit {
    /// Elevated course card casting medium soft shadows with bevelled rim highlights.
    pub const CARD: u32 = 101;
    /// Tall sidebar / modal panel casting deeper shadows.
    pub const PANEL: u32 = 102;
    /// Interactive control / pill raised slightly on top of a card.
    pub const CONTROL: u32 = 103;
    /// Glowing emissive CTA button (casts coloured bounce light via Radiance-Cascade GI).
    pub const EMISSIVE: u32 = 104;
    /// Header bar slab.
    pub const HEADER: u32 = 105;
}
