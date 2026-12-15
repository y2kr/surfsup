/// Packed Source VRAD lightmap atlas with 4 layers:
/// - layer 0: average radiosity lightmap
/// - layers 1..3: HL2 3-basis directional lightmaps (for `SURF_BUMPLIGHT` normal-mapped surfaces)
///
/// Stored as `Rgba16Float` (4 x u16 IEEE-754 half-floats per texel) so HDR radiosity values > 1.0
/// are preserved faithfully without clipping.
#[derive(Debug, Clone)]
pub struct BspLightmapAtlas {
    pub width: u32,
    pub height: u32,
    pub layers_f16: [Vec<u16>; 4],
}

#[derive(Debug, Clone, Copy)]
pub struct LightmapRect {
    /// Top-left inner pixel coordinate (inside the 1px duplicated border).
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

pub struct LightmapAtlasBuilder {
    width: u32,
    height: u32,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
    layers: [Vec<[f32; 4]>; 4],
}

impl LightmapAtlasBuilder {
    pub fn new(initial_size: u32) -> Self {
        let size = initial_size.next_power_of_two().max(64);
        let texels = (size * size) as usize;
        let neutral = vec![[1.0, 1.0, 1.0, 1.0]; texels];
        Self {
            width: size,
            height: size,
            cursor_x: 1,
            cursor_y: 1,
            row_height: 0,
            layers: [
                neutral.clone(),
                neutral.clone(),
                neutral.clone(),
                neutral,
            ],
        }
    }

    /// Allocates and copies a face's lightmap (`w x h` luxels) from the BSP lighting lump into
    /// the atlas with a 1-texel clamped border so bilinear filtering never bleeds between faces.
    pub fn add_face(
        &mut self,
        lighting_lump: &[u8],
        lightofs: i32,
        w: u32,
        h: u32,
        is_bumplight: bool,
    ) -> Option<LightmapRect> {
        if lightofs < 0 || w == 0 || h == 0 {
            return None;
        }
        let sub_count = if is_bumplight { 4usize } else { 1usize };
        let luxel_count = (w as usize) * (h as usize);
        let needed = (lightofs as usize).checked_add(luxel_count * 4 * sub_count)?;
        if needed > lighting_lump.len() {
            return None;
        }

        // Reserve (w + 2) x (h + 2) for 1px duplicated border on all 4 sides.
        let alloc_w = w + 2;
        let alloc_h = h + 2;
        let (bx, by) = self.allocate(alloc_w, alloc_h);

        let inner_x = bx + 1;
        let inner_y = by + 1;

        for layer_idx in 0..4usize {
            let src_sub = if is_bumplight { layer_idx } else { 0 };
            let sub_ofs = lightofs as usize + src_sub * luxel_count * 4;

            for ly in 0..h {
                for lx in 0..w {
                    let px_ofs = sub_ofs + ((ly * w + lx) as usize) * 4;
                    let rgb = decode_rgb_exp32(
                        lighting_lump[px_ofs],
                        lighting_lump[px_ofs + 1],
                        lighting_lump[px_ofs + 2],
                        lighting_lump[px_ofs + 3] as i8,
                    );
                    let dst = ((inner_y + ly) * self.width + (inner_x + lx)) as usize;
                    self.layers[layer_idx][dst] = [rgb[0], rgb[1], rgb[2], 1.0];
                }
            }

            // Duplicate 1px edge border so linear filtering never samples neighbor faces.
            let aw = self.width;
            for lx in 0..w {
                let top_src = ((inner_y) * aw + (inner_x + lx)) as usize;
                let top_dst = ((inner_y - 1) * aw + (inner_x + lx)) as usize;
                self.layers[layer_idx][top_dst] = self.layers[layer_idx][top_src];

                let bot_src = ((inner_y + h - 1) * aw + (inner_x + lx)) as usize;
                let bot_dst = ((inner_y + h) * aw + (inner_x + lx)) as usize;
                self.layers[layer_idx][bot_dst] = self.layers[layer_idx][bot_src];
            }
            for ly in (inner_y - 1)..=(inner_y + h) {
                let left_src = (ly * aw + inner_x) as usize;
                let left_dst = (ly * aw + inner_x - 1) as usize;
                self.layers[layer_idx][left_dst] = self.layers[layer_idx][left_src];

                let right_src = (ly * aw + inner_x + w - 1) as usize;
                let right_dst = (ly * aw + inner_x + w) as usize;
                self.layers[layer_idx][right_dst] = self.layers[layer_idx][right_src];
            }
        }

        Some(LightmapRect {
            x: inner_x,
            y: inner_y,
            w,
            h,
        })
    }

    fn allocate(&mut self, alloc_w: u32, alloc_h: u32) -> (u32, u32) {
        if self.cursor_x + alloc_w > self.width {
            self.cursor_x = 1;
            self.cursor_y += self.row_height;
            self.row_height = 0;
        }
        while self.cursor_y + alloc_h > self.height || self.cursor_x + alloc_w > self.width {
            self.grow();
        }
        let pos = (self.cursor_x, self.cursor_y);
        self.cursor_x += alloc_w;
        self.row_height = self.row_height.max(alloc_h);
        pos
    }

    fn grow(&mut self) {
        let old_w = self.width;
        let old_h = self.height;
        let new_w = old_w * 2;
        let new_h = old_h * 2;
        for layer in &mut self.layers {
            let mut next = vec![[1.0, 1.0, 1.0, 1.0]; (new_w * new_h) as usize];
            for y in 0..old_h {
                let src_row = (y * old_w) as usize;
                let dst_row = (y * new_w) as usize;
                next[dst_row..dst_row + old_w as usize]
                    .copy_from_slice(&layer[src_row..src_row + old_w as usize]);
            }
            *layer = next;
        }
        self.width = new_w;
        self.height = new_h;
    }

    pub fn build(self) -> BspLightmapAtlas {
        let convert = |layer: Vec<[f32; 4]>| -> Vec<u16> {
            let mut out = Vec::with_capacity(layer.len() * 4);
            for px in layer {
                out.push(f32_to_f16(px[0]));
                out.push(f32_to_f16(px[1]));
                out.push(f32_to_f16(px[2]));
                out.push(f32_to_f16(px[3]));
            }
            out
        };

        let [l0, l1, l2, l3] = self.layers;
        BspLightmapAtlas {
            width: self.width,
            height: self.height,
            layers_f16: [convert(l0), convert(l1), convert(l2), convert(l3)],
        }
    }
}

/// Exact Valve Source Engine `TexLightToLinear(c, exp)` decoding for `ColorRGBExp32`.
#[inline]
pub fn decode_rgb_exp32(r: u8, g: u8, b: u8, exp: i8) -> [f32; 3] {
    let scale = 2.0_f32.powi(exp as i32) / 255.0;
    [r as f32 * scale, g as f32 * scale, b as f32 * scale]
}

/// IEEE-754 binary32 -> binary16 encoder (for `Rgba16Float` GPU upload).
#[inline]
pub fn f32_to_f16(val: f32) -> u16 {
    let bits = val.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let frac = bits & 0x007f_ffff;

    if exp == 0xff {
        // Inf or NaN
        return sign | 0x7c00 | if frac != 0 { 0x0200 } else { 0 };
    }

    let new_exp = exp - 127 + 15;
    if new_exp >= 31 {
        return sign | 0x7bff; // clamp finite overflow to max f16 (65504.0)
    }
    if new_exp <= 0 {
        if new_exp < -10 {
            return sign;
        }
        let mant = (frac | 0x0080_0000) >> (1 - new_exp + 13);
        return sign | (mant as u16);
    }

    sign | ((new_exp as u16) << 10) | ((frac >> 13) as u16)
}
