//! Source Engine VTF (v7.1..v7.5) decoder + procedural fallback texture generator.

/// Decoded RGBA8 image data ready for GPU upload or `.srff` bundling.
#[derive(Debug, Clone)]
pub struct DecodedTexture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

const VTF_FLAG_ENVMAP: u32 = 0x0000_4000;

/// Decodes the highest-resolution mipmap (mip 0, frame 0, face 0) of a Source VTF file (v7.1..v7.5)
/// into tightly packed RGBA8 pixels.
pub fn decode_vtf(bytes: &[u8]) -> Result<DecodedTexture, String> {
    if bytes.len() < 64 || &bytes[0..4] != b"VTF\0" {
        return Err("Invalid VTF signature".to_string());
    }

    let ver_maj = read_u32(bytes, 4);
    let ver_min = read_u32(bytes, 8);
    let header_size = read_u32(bytes, 12) as usize;
    let width = read_u16(bytes, 16) as u32;
    let height = read_u16(bytes, 18) as u32;
    let flags = read_u32(bytes, 20);
    let frames = (read_u16(bytes, 24) as usize).max(1);
    let hires_fmt = read_i32(bytes, 52);
    let mipmap_count = (bytes[56] as usize).max(1);
    let depth = if ver_maj == 7 && ver_min >= 2 && bytes.len() >= 65 {
        (read_u16(bytes, 63) as usize).max(1)
    } else {
        1
    };

    if width == 0 || height == 0 {
        return Err("VTF has zero dimensions".to_string());
    }

    let is_envmap = (flags & VTF_FLAG_ENVMAP) != 0;
    let face_count = if is_envmap {
        if ver_maj == 7 && ver_min < 5 { 7 } else { 6 }
    } else {
        1
    };

    let mip0_face_bytes = format_byte_size(hires_fmt, width, height)
        .ok_or_else(|| format!("Unsupported VTF format {hires_fmt}"))?;
    let mip0_total_bytes = mip0_face_bytes * face_count * frames * depth;

    // For VTF v7.3+, check the resource directory for the exact high-res image resource (`0x30 0x00 0x00`)
    // because some VTFs store CRC/LOD/keyvalues resources *after* the image data.
    let mut image_end = bytes.len();
    if ver_maj == 7 && ver_min >= 3 && bytes.len() >= 80 {
        let num_resources = read_u32(bytes, 76) as usize;
        let res_start = 80usize;
        if res_start + num_resources * 8 <= bytes.len() {
            let mut img_ofs: Option<usize> = None;
            let mut next_ofs = bytes.len();
            let mut offsets = Vec::with_capacity(num_resources);
            for i in 0..num_resources {
                let p = res_start + i * 8;
                let tag = [bytes[p], bytes[p + 1], bytes[p + 2]];
                let rflags = bytes[p + 3];
                let val = read_u32(bytes, p + 4) as usize;
                // Flag 0x02 means inline data (not an offset)
                if (rflags & 0x02) == 0 && val >= header_size && val <= bytes.len() {
                    offsets.push(val);
                    if tag == [0x30, 0x00, 0x00] {
                        img_ofs = Some(val);
                    }
                }
            }
            if let Some(start) = img_ofs {
                // Compute exact total size of all mipmaps to locate mip 0 precisely from `start`.
                let mut total_mips_bytes = 0usize;
                for m in (0..mipmap_count).rev() {
                    let mw = (width >> m).max(1);
                    let mh = (height >> m).max(1);
                    let md = (depth >> m).max(1);
                    if let Some(sz) = format_byte_size(hires_fmt, mw, mh) {
                        total_mips_bytes += sz * face_count * frames * md;
                    }
                }
                if start + total_mips_bytes <= bytes.len() && total_mips_bytes >= mip0_total_bytes {
                    image_end = start + total_mips_bytes;
                } else {
                    for &o in &offsets {
                        if o > start && o < next_ofs {
                            next_ofs = o;
                        }
                    }
                    image_end = next_ofs;
                }
            }
        }
    }

    if mip0_total_bytes > image_end {
        return Err(format!(
            "VTF truncated: need {mip0_total_bytes} bytes for mip0, got {image_end}"
        ));
    }

    // VTF stores mipmaps smallest-to-largest, so mip 0 (frame 0, face 0) starts at `image_end - mip0_total_bytes`.
    let mip0_start = image_end - mip0_total_bytes;
    let src = &bytes[mip0_start..mip0_start + mip0_face_bytes];
    let w = width as usize;
    let h = height as usize;

    let rgba = match hires_fmt {
        0 => src.to_vec(), // RGBA8888
        1 => {
            // ABGR8888
            let mut out = Vec::with_capacity(w * h * 4);
            for px in src.chunks_exact(4) {
                out.extend_from_slice(&[px[3], px[2], px[1], px[0]]);
            }
            out
        }
        2 => {
            // RGB888
            let mut out = Vec::with_capacity(w * h * 4);
            for px in src.chunks_exact(3) {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        }
        3 => {
            // BGR888
            let mut out = Vec::with_capacity(w * h * 4);
            for px in src.chunks_exact(3) {
                out.extend_from_slice(&[px[2], px[1], px[0], 255]);
            }
            out
        }
        4 => {
            // RGB565
            let mut out = Vec::with_capacity(w * h * 4);
            for px in src.chunks_exact(2) {
                let c = rgb565_to_rgb8(u16::from_le_bytes([px[0], px[1]]));
                out.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
            out
        }
        5 => {
            // I8 (grayscale luminance)
            let mut out = Vec::with_capacity(w * h * 4);
            for &l in src {
                out.extend_from_slice(&[l, l, l, 255]);
            }
            out
        }
        6 => {
            // IA88 (luminance + alpha)
            let mut out = Vec::with_capacity(w * h * 4);
            for px in src.chunks_exact(2) {
                out.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
            out
        }
        8 => {
            // A8
            let mut out = Vec::with_capacity(w * h * 4);
            for &a in src {
                out.extend_from_slice(&[255, 255, 255, a]);
            }
            out
        }
        9 => {
            // RGB888_BLUESCREEN (0,0,255 -> alpha 0)
            let mut out = Vec::with_capacity(w * h * 4);
            for px in src.chunks_exact(3) {
                let a = if px[0] == 0 && px[1] == 0 && px[2] == 255 { 0 } else { 255 };
                out.extend_from_slice(&[px[0], px[1], px[2], a]);
            }
            out
        }
        10 => {
            // BGR888_BLUESCREEN
            let mut out = Vec::with_capacity(w * h * 4);
            for px in src.chunks_exact(3) {
                let a = if px[2] == 0 && px[1] == 0 && px[0] == 255 { 0 } else { 255 };
                out.extend_from_slice(&[px[2], px[1], px[0], a]);
            }
            out
        }
        11 => {
            // ARGB8888
            let mut out = Vec::with_capacity(w * h * 4);
            for px in src.chunks_exact(4) {
                out.extend_from_slice(&[px[1], px[2], px[3], px[0]]);
            }
            out
        }
        12 => {
            // BGRA8888
            let mut out = Vec::with_capacity(w * h * 4);
            for px in src.chunks_exact(4) {
                out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
            }
            out
        }
        13 | 20 => decode_dxt1(src, w, h), // DXT1 / DXT1_ONEBITALPHA
        14 => decode_dxt3(src, w, h),      // DXT3
        15 => decode_dxt5(src, w, h),      // DXT5
        16 => {
            // BGRX8888
            let mut out = Vec::with_capacity(w * h * 4);
            for px in src.chunks_exact(4) {
                out.extend_from_slice(&[px[2], px[1], px[0], 255]);
            }
            out
        }
        17 => {
            // BGR565
            let mut out = Vec::with_capacity(w * h * 4);
            for px in src.chunks_exact(2) {
                let c = rgb565_to_rgb8(u16::from_le_bytes([px[0], px[1]]));
                out.extend_from_slice(&[c[2], c[1], c[0], 255]);
            }
            out
        }
        22 => {
            // UV88 (signed du/dv normal offset -> tangent-space normal RGBA)
            let mut out = Vec::with_capacity(w * h * 4);
            for px in src.chunks_exact(2) {
                let u = (px[0] as i8) as f32 / 127.0;
                let v = (px[1] as i8) as f32 / 127.0;
                let z = (1.0 - u * u - v * v).max(0.0).sqrt();
                out.extend_from_slice(&[
                    ((u * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8,
                    ((v * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8,
                    ((z * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8,
                    255,
                ]);
            }
            out
        }
        23 => {
            // UVWQ8888
            let mut out = Vec::with_capacity(w * h * 4);
            for px in src.chunks_exact(4) {
                let u = (px[0] as i8) as f32 / 127.0;
                let v = (px[1] as i8) as f32 / 127.0;
                let z = (1.0 - u * u - v * v).max(0.0).sqrt();
                out.extend_from_slice(&[
                    ((u * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8,
                    ((v * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8,
                    ((z * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8,
                    255,
                ]);
            }
            out
        }
        24 => {
            // RGBA16161616F (HDR cubemap/skybox textures) -> tonemapped RGBA8
            let mut out = Vec::with_capacity(w * h * 4);
            for px in src.chunks_exact(8) {
                let r = f16_to_f32(u16::from_le_bytes([px[0], px[1]]));
                let g = f16_to_f32(u16::from_le_bytes([px[2], px[3]]));
                let b = f16_to_f32(u16::from_le_bytes([px[4], px[5]]));
                let a = f16_to_f32(u16::from_le_bytes([px[6], px[7]]));
                let to_u8 = |v: f32| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8;
                out.extend_from_slice(&[
                    to_u8(r),
                    to_u8(g),
                    to_u8(b),
                    (a.clamp(0.0, 1.0) * 255.0).round() as u8,
                ]);
            }
            out
        }
        25 => {
            // RGBA16161616
            let mut out = Vec::with_capacity(w * h * 4);
            for px in src.chunks_exact(8) {
                out.extend_from_slice(&[px[1], px[3], px[5], px[7]]);
            }
            out
        }
        _ => return Err(format!("Unsupported VTF image format {hires_fmt}")),
    };

    Ok(DecodedTexture {
        width,
        height,
        rgba,
    })
}

fn format_byte_size(fmt: i32, w: u32, h: u32) -> Option<usize> {
    let wu = w as usize;
    let hu = h as usize;
    match fmt {
        0 | 1 | 11 | 12 | 16 | 23 => Some(wu * hu * 4),
        2 | 3 | 9 | 10 => Some(wu * hu * 3),
        4 | 6 | 17 | 22 => Some(wu * hu * 2),
        5 | 8 => Some(wu * hu),
        13 | 20 => Some(wu.div_ceil(4).max(1) * hu.div_ceil(4).max(1) * 8),
        14 | 15 => Some(wu.div_ceil(4).max(1) * hu.div_ceil(4).max(1) * 16),
        24 | 25 => Some(wu * hu * 8),
        _ => None,
    }
}

fn f16_to_f32(bits: u16) -> f32 {
    let sign = ((bits >> 15) & 1) as u32;
    let exp = ((bits >> 10) & 0x1F) as u32;
    let frac = (bits & 0x03FF) as u32;
    let f32_bits = if exp == 0 {
        if frac == 0 {
            sign << 31
        } else {
            let mut m = frac;
            let mut e = 127 - 14;
            while (m & 0x0400) == 0 {
                m <<= 1;
                e -= 1;
            }
            m &= 0x03FF;
            (sign << 31) | (e << 23) | (m << 13)
        }
    } else if exp == 31 {
        (sign << 31) | (0xFF << 23) | (frac << 13)
    } else {
        (sign << 31) | ((exp + (127 - 15)) << 23) | (frac << 13)
    };
    f32::from_bits(f32_bits)
}

fn rgb565_to_rgb8(c: u16) -> [u8; 3] {
    let r = ((c >> 11) & 31) as u32;
    let g = ((c >> 5) & 63) as u32;
    let b = (c & 31) as u32;
    [
        ((r << 3) | (r >> 2)) as u8,
        ((g << 2) | (g >> 4)) as u8,
        ((b << 3) | (b >> 2)) as u8,
    ]
}

fn decode_dxt1(src: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 4];
    let bx_count = w.div_ceil(4).max(1);
    let by_count = h.div_ceil(4).max(1);

    for by in 0..by_count {
        for bx in 0..bx_count {
            let block_ofs = (by * bx_count + bx) * 8;
            if block_ofs + 8 > src.len() {
                continue;
            }
            let c0 = u16::from_le_bytes([src[block_ofs], src[block_ofs + 1]]);
            let c1 = u16::from_le_bytes([src[block_ofs + 2], src[block_ofs + 3]]);
            let bits = u32::from_le_bytes([
                src[block_ofs + 4],
                src[block_ofs + 5],
                src[block_ofs + 6],
                src[block_ofs + 7],
            ]);

            let p0 = rgb565_to_rgb8(c0);
            let p1 = rgb565_to_rgb8(c1);
            let mut palette = [[0u8; 4]; 4];
            palette[0] = [p0[0], p0[1], p0[2], 255];
            palette[1] = [p1[0], p1[1], p1[2], 255];

            if c0 > c1 {
                for ch in 0..3 {
                    palette[2][ch] = ((2 * p0[ch] as u32 + p1[ch] as u32 + 1) / 3) as u8;
                    palette[3][ch] = ((p0[ch] as u32 + 2 * p1[ch] as u32 + 1) / 3) as u8;
                }
                palette[2][3] = 255;
                palette[3][3] = 255;
            } else {
                for ch in 0..3 {
                    palette[2][ch] = ((p0[ch] as u32 + p1[ch] as u32) / 2) as u8;
                }
                palette[2][3] = 255;
                palette[3] = [0, 0, 0, 0];
            }

            for py in 0..4 {
                let y = by * 4 + py;
                if y >= h {
                    continue;
                }
                for px in 0..4 {
                    let x = bx * 4 + px;
                    if x >= w {
                        continue;
                    }
                    let idx = ((bits >> (2 * (py * 4 + px))) & 3) as usize;
                    let dst = (y * w + x) * 4;
                    out[dst..dst + 4].copy_from_slice(&palette[idx]);
                }
            }
        }
    }

    out
}

fn decode_dxt3(src: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 4];
    let bx_count = w.div_ceil(4).max(1);
    let by_count = h.div_ceil(4).max(1);

    for by in 0..by_count {
        for bx in 0..bx_count {
            let block_ofs = (by * bx_count + bx) * 16;
            if block_ofs + 16 > src.len() {
                continue;
            }
            let alpha_bits = u64::from_le_bytes([
                src[block_ofs],
                src[block_ofs + 1],
                src[block_ofs + 2],
                src[block_ofs + 3],
                src[block_ofs + 4],
                src[block_ofs + 5],
                src[block_ofs + 6],
                src[block_ofs + 7],
            ]);

            let c_ofs = block_ofs + 8;
            let c0 = u16::from_le_bytes([src[c_ofs], src[c_ofs + 1]]);
            let c1 = u16::from_le_bytes([src[c_ofs + 2], src[c_ofs + 3]]);
            let cbits = u32::from_le_bytes([
                src[c_ofs + 4],
                src[c_ofs + 5],
                src[c_ofs + 6],
                src[c_ofs + 7],
            ]);

            let p0 = rgb565_to_rgb8(c0);
            let p1 = rgb565_to_rgb8(c1);
            let mut palette = [[0u8; 3]; 4];
            palette[0] = p0;
            palette[1] = p1;
            for ch in 0..3 {
                palette[2][ch] = ((2 * p0[ch] as u32 + p1[ch] as u32 + 1) / 3) as u8;
                palette[3][ch] = ((p0[ch] as u32 + 2 * p1[ch] as u32 + 1) / 3) as u8;
            }

            for py in 0..4 {
                let y = by * 4 + py;
                if y >= h {
                    continue;
                }
                for px in 0..4 {
                    let x = bx * 4 + px;
                    if x >= w {
                        continue;
                    }
                    let pi = py * 4 + px;
                    let c_idx = ((cbits >> (2 * pi)) & 3) as usize;
                    let a4 = ((alpha_bits >> (4 * pi)) & 0xF) as u8;
                    let alpha = (a4 << 4) | a4;
                    let dst = (y * w + x) * 4;
                    out[dst] = palette[c_idx][0];
                    out[dst + 1] = palette[c_idx][1];
                    out[dst + 2] = palette[c_idx][2];
                    out[dst + 3] = alpha;
                }
            }
        }
    }
    out
}

fn decode_dxt5(src: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 4];
    let bx_count = w.div_ceil(4).max(1);
    let by_count = h.div_ceil(4).max(1);

    for by in 0..by_count {
        for bx in 0..bx_count {
            let block_ofs = (by * bx_count + bx) * 16;
            if block_ofs + 16 > src.len() {
                continue;
            }
            // Alpha block (first 8 bytes)
            let a0 = src[block_ofs];
            let a1 = src[block_ofs + 1];
            let mut alpha_lut = [0u8; 8];
            alpha_lut[0] = a0;
            alpha_lut[1] = a1;
            if a0 > a1 {
                for i in 1..=6 {
                    alpha_lut[i + 1] =
                        (((7 - i) as u32 * a0 as u32 + i as u32 * a1 as u32 + 3) / 7) as u8;
                }
            } else {
                for i in 1..=4 {
                    alpha_lut[i + 1] =
                        (((5 - i) as u32 * a0 as u32 + i as u32 * a1 as u32 + 2) / 5) as u8;
                }
                alpha_lut[6] = 0;
                alpha_lut[7] = 255;
            }

            let mut abits: u64 = 0;
            for i in 0..6 {
                abits |= (src[block_ofs + 2 + i] as u64) << (8 * i);
            }

            // Color block (next 8 bytes)
            let c_ofs = block_ofs + 8;
            let c0 = u16::from_le_bytes([src[c_ofs], src[c_ofs + 1]]);
            let c1 = u16::from_le_bytes([src[c_ofs + 2], src[c_ofs + 3]]);
            let cbits = u32::from_le_bytes([
                src[c_ofs + 4],
                src[c_ofs + 5],
                src[c_ofs + 6],
                src[c_ofs + 7],
            ]);

            let p0 = rgb565_to_rgb8(c0);
            let p1 = rgb565_to_rgb8(c1);
            let mut palette = [[0u8; 3]; 4];
            palette[0] = p0;
            palette[1] = p1;
            for ch in 0..3 {
                palette[2][ch] = ((2 * p0[ch] as u32 + p1[ch] as u32 + 1) / 3) as u8;
                palette[3][ch] = ((p0[ch] as u32 + 2 * p1[ch] as u32 + 1) / 3) as u8;
            }

            for py in 0..4 {
                let y = by * 4 + py;
                if y >= h {
                    continue;
                }
                for px in 0..4 {
                    let x = bx * 4 + px;
                    if x >= w {
                        continue;
                    }
                    let pi = py * 4 + px;
                    let c_idx = ((cbits >> (2 * pi)) & 3) as usize;
                    let a_idx = ((abits >> (3 * pi)) & 7) as usize;
                    let dst = (y * w + x) * 4;
                    out[dst] = palette[c_idx][0];
                    out[dst + 1] = palette[c_idx][1];
                    out[dst + 2] = palette[c_idx][2];
                    out[dst + 3] = alpha_lut[a_idx];
                }
            }
        }
    }

    out
}

/// Solid 4x4 RGBA texture (e.g. for stock `LIGHTS/WHITE001` or fallback).
pub fn solid_texture(rgba: [u8; 4]) -> DecodedTexture {
    let mut buf = Vec::with_capacity(4 * 4 * 4);
    for _ in 0..16 {
        buf.extend_from_slice(&rgba);
    }
    DecodedTexture {
        width: 4,
        height: 4,
        rgba: buf,
    }
}

/// Procedurally synthesizes a rich, seamless fallback material texture + tangent-space normal map
/// when local CS:S / HL2 VPKs are not installed. Guided by material path, `$surfaceprop`, and
/// BSP `texdata.reflectivity`.
pub fn synthesize_procedural_material(
    mat_name: &str,
    surface_prop: &str,
    reflectivity: [f32; 3],
) -> (DecodedTexture, Option<DecodedTexture>, bool) {
    let lc = mat_name.to_ascii_lowercase();
    let prop = surface_prop.to_ascii_lowercase();

    if lc.contains("concretefloor039a") {
        let (albedo, normal) = synthesize_concretefloor039a();
        return (albedo, Some(normal), false);
    }
    if lc.starts_with("lights/") || lc.contains("white001") {
        let rgb = reflectivity_to_srgb(reflectivity, [255, 255, 255]);
        return (solid_texture([rgb[0], rgb[1], rgb[2], 255]), None, false);
    }
    if lc.contains("black") || lc == "tools/toolsblack" {
        return (solid_texture([10, 10, 12, 255]), None, false);
    }

    let base_rgb = reflectivity_to_srgb(reflectivity, [132, 134, 138]);
    let seed = fnv1a_32(lc.as_bytes());
    const SIZE: usize = 256;

    // Metal grate / fence with alpha-tested holes
    if lc.contains("grate") || lc.contains("fence") || lc.contains("chainlink") {
        let mut rgba = vec![0u8; SIZE * SIZE * 4];
        for y in 0..SIZE {
            for x in 0..SIZE {
                let cell_x = x % 32;
                let cell_y = y % 32;
                let bar = cell_x < 5 || cell_y < 5 || ((x + y) % 32) < 3;
                let n = tileable_noise(x, y, SIZE, 16, seed);
                let dst = (y * SIZE + x) * 4;
                if bar {
                    let shade = 0.78 + n * 0.34;
                    rgba[dst] = (base_rgb[0] as f32 * shade).clamp(20.0, 240.0) as u8;
                    rgba[dst + 1] = (base_rgb[1] as f32 * shade).clamp(20.0, 240.0) as u8;
                    rgba[dst + 2] = (base_rgb[2] as f32 * shade).clamp(20.0, 240.0) as u8;
                    rgba[dst + 3] = 255;
                } else {
                    rgba[dst + 3] = 0;
                }
            }
        }
        return (
            DecodedTexture {
                width: SIZE as u32,
                height: SIZE as u32,
                rgba,
            },
            None,
            true,
        );
    }

    // Water surface
    if lc.contains("water") || prop == "water" {
        let mut rgba = vec![0u8; SIZE * SIZE * 4];
        let tint = [
            base_rgb[0].clamp(24, 110),
            base_rgb[1].clamp(56, 155),
            base_rgb[2].clamp(74, 185),
        ];
        for y in 0..SIZE {
            for x in 0..SIZE {
                let w1 = tileable_noise(x, y, SIZE, 8, seed ^ 0x1111);
                let w2 = tileable_noise(x, y, SIZE, 24, seed ^ 0x2222);
                let ripple = 0.8 + (w1 * 0.6 + w2 * 0.4) * 0.4;
                let dst = (y * SIZE + x) * 4;
                rgba[dst] = (tint[0] as f32 * ripple).clamp(16.0, 220.0) as u8;
                rgba[dst + 1] = (tint[1] as f32 * ripple).clamp(32.0, 235.0) as u8;
                rgba[dst + 2] = (tint[2] as f32 * ripple).clamp(48.0, 245.0) as u8;
                rgba[dst + 3] = 195;
            }
        }
        return (
            DecodedTexture {
                width: SIZE as u32,
                height: SIZE as u32,
                rgba,
            },
            None,
            false,
        );
    }

    // Determine surface category for procedural heightfield + albedo
    let is_wood = lc.contains("wood") || lc.contains("plank") || prop.contains("wood");
    let is_stone = lc.contains("stone")
        || lc.contains("brick")
        || lc.contains("rock")
        || lc.contains("wall")
        || prop.contains("rock")
        || prop.contains("brick");
    let is_nature = lc.contains("grass")
        || lc.contains("dirt")
        || lc.contains("sand")
        || lc.contains("mud")
        || lc.contains("nature/")
        || prop.contains("grass")
        || prop.contains("dirt");
    let is_metal = lc.contains("metal")
        || lc.contains("steel")
        || lc.contains("train_")
        || prop.contains("metal");

    let mut height = vec![0.0_f32; SIZE * SIZE];
    let mut albedo = vec![0u8; SIZE * SIZE * 4];

    for y in 0..SIZE {
        for x in 0..SIZE {
            let n1 = tileable_noise(x, y, SIZE, 8, seed.wrapping_add(11));
            let n2 = tileable_noise(x, y, SIZE, 16, seed.wrapping_add(23));
            let n3 = tileable_noise(x, y, SIZE, 32, seed.wrapping_add(47));
            let n4 = tileable_noise(x, y, SIZE, 64, seed.wrapping_add(89));
            let fbm = n1 * 0.40 + n2 * 0.30 + n3 * 0.20 + n4 * 0.10;

            let (h_val, shade) = if is_wood {
                let plank_seam = if (y % 64) < 2 { 0.55 } else { 1.0 };
                let grain = tileable_noise(x / 4, y, SIZE / 4, 16, seed ^ 0x55AA);
                let val = (grain * 0.65 + fbm * 0.35) * plank_seam;
                (val, (0.74 + val * 0.48) * plank_seam)
            } else if is_stone {
                let row = y / 32;
                let bx = (x + (row % 2) * 32) % 64;
                let by = y % 32;
                let mortar = if bx < 3 || by < 3 { 0.65 } else { 1.0 };
                let block_var = (hash2d((x / 64) as u32, row as u32, seed) - 0.5) * 0.12;
                let val = (fbm * 0.8 + 0.2) * mortar;
                (val, (0.76 + fbm * 0.44 + block_var) * mortar)
            } else if is_nature {
                let val = fbm * 0.9 + hash2d(x as u32, y as u32, seed) * 0.1;
                (val, 0.72 + val * 0.56)
            } else if is_metal {
                let panel = if (x % 128) < 2 || (y % 128) < 2 { 0.7 } else { 1.0 };
                let brushed = tileable_noise(x, y / 2, SIZE, 32, seed ^ 0x9933);
                let val = (brushed * 0.6 + fbm * 0.4) * panel;
                (val, (0.80 + val * 0.38) * panel)
            } else {
                // Concrete / plaster / generic
                let seam = if (x % 128) < 2 || (y % 128) < 2 { 0.82 } else { 1.0 };
                let val = (fbm * 0.85 + 0.15) * seam;
                (val, (0.76 + fbm * 0.48) * seam)
            };

            height[y * SIZE + x] = h_val;
            let dst = (y * SIZE + x) * 4;
            albedo[dst] = (base_rgb[0] as f32 * shade).clamp(18.0, 242.0) as u8;
            albedo[dst + 1] = (base_rgb[1] as f32 * shade).clamp(18.0, 242.0) as u8;
            albedo[dst + 2] = (base_rgb[2] as f32 * shade).clamp(18.0, 242.0) as u8;
            albedo[dst + 3] = 255;
        }
    }

    let normal = heightfield_to_normal(&height, SIZE, 1.4);
    (
        DecodedTexture {
            width: SIZE as u32,
            height: SIZE as u32,
            rgba: albedo,
        },
        Some(normal),
        false,
    )
}

fn reflectivity_to_srgb(reflectivity: [f32; 3], fallback: [u8; 3]) -> [u8; 3] {
    let sum = reflectivity[0] + reflectivity[1] + reflectivity[2];
    if !sum.is_finite() || sum < 1e-4 {
        return fallback;
    }
    let to_srgb = |c: f32| -> u8 { (c.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8 };
    [
        to_srgb(reflectivity[0]),
        to_srgb(reflectivity[1]),
        to_srgb(reflectivity[2]),
    ]
}

fn fnv1a_32(bytes: &[u8]) -> u32 {
    let mut h = 2_166_136_261u32;
    for &b in bytes {
        h ^= b as u32;
        h = h.wrapping_mul(16_777_619);
    }
    h
}

fn heightfield_to_normal(height: &[f32], size: usize, bump_strength: f32) -> DecodedTexture {
    let mut normal = vec![0u8; size * size * 4];
    for y in 0..size {
        let ym = (y + size - 1) % size;
        let yp = (y + 1) % size;
        for x in 0..size {
            let xm = (x + size - 1) % size;
            let xp = (x + 1) % size;
            let dx = (height[y * size + xp] - height[y * size + xm]) * bump_strength;
            let dy = (height[yp * size + x] - height[ym * size + x]) * bump_strength;
            let nx = -dx;
            let ny = -dy;
            let nz = 1.0_f32;
            let inv_len = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt();
            let dst = (y * size + x) * 4;
            normal[dst] = ((nx * inv_len * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
            normal[dst + 1] = ((ny * inv_len * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
            normal[dst + 2] = ((nz * inv_len * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
            normal[dst + 3] = 255;
        }
    }
    DecodedTexture {
        width: size as u32,
        height: size as u32,
        rgba: normal,
    }
}

/// Generates a faithful, seamless 512x512 recreation of HL2's `concrete/concretefloor039a`
/// (matching its exact BSP reflectivity `(0.184, 0.174, 0.153)` linear -> sRGB `(119, 116, 109)`)
/// along with a matching tangent-space normal map for HL2 3-basis `SURF_BUMPLIGHT` shading.
pub fn synthesize_concretefloor039a() -> (DecodedTexture, DecodedTexture) {
    const SIZE: usize = 512;
    let mut height = vec![0.0_f32; SIZE * SIZE];
    let mut albedo = vec![0u8; SIZE * SIZE * 4];

    for y in 0..SIZE {
        for x in 0..SIZE {
            let n1 = tileable_noise(x, y, SIZE, 8, 101);
            let n2 = tileable_noise(x, y, SIZE, 16, 211);
            let n3 = tileable_noise(x, y, SIZE, 32, 307);
            let n4 = tileable_noise(x, y, SIZE, 64, 409);
            let n5 = tileable_noise(x, y, SIZE, 128, 521);
            let fine = hash2d(x as u32, y as u32, 631);

            let fbm = n1 * 0.34 + n2 * 0.25 + n3 * 0.18 + n4 * 0.12 + n5 * 0.07 + fine * 0.04;

            let gx = x % 256;
            let gy = y % 256;
            let dx = gx.min(256 - gx) as f32;
            let dy = gy.min(256 - gy) as f32;
            let seam_d = dx.min(dy);
            let seam = if seam_d < 2.5 {
                (seam_d / 2.5).clamp(0.0, 1.0)
            } else {
                1.0
            };

            let tile_id = ((x / 256) * 2 + (y / 256)) as u32;
            let tile_shift = (hash2d(tile_id, 7, 911) - 0.5) * 0.05;

            let h_val = (fbm * 0.85 + 0.15) * (0.72 + 0.28 * seam);
            height[y * SIZE + x] = h_val;

            let shade = (0.76 + fbm * 0.48 + tile_shift) * (0.78 + 0.22 * seam);
            let r = (119.0 * shade).clamp(24.0, 225.0) as u8;
            let g = (116.0 * shade).clamp(24.0, 222.0) as u8;
            let b = (109.0 * shade).clamp(22.0, 214.0) as u8;

            let dst = (y * SIZE + x) * 4;
            albedo[dst] = r;
            albedo[dst + 1] = g;
            albedo[dst + 2] = b;
            albedo[dst + 3] = 255;
        }
    }

    let normal = heightfield_to_normal(&height, SIZE, 1.6);
    (
        DecodedTexture {
            width: SIZE as u32,
            height: SIZE as u32,
            rgba: albedo,
        },
        normal,
    )
}

#[inline]
fn hash2d(x: u32, y: u32, seed: u32) -> f32 {
    let mut h = x
        .wrapping_mul(374_761_393)
        .wrapping_add(y.wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(2_246_822_519));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    (h & 0x00ff_ffff) as f32 / 16_777_215.0
}

fn tileable_noise(x: usize, y: usize, size: usize, freq: usize, seed: u32) -> f32 {
    let fx = (x as f32 * freq as f32) / size as f32;
    let fy = (y as f32 * freq as f32) / size as f32;
    let x0 = fx.floor() as usize % freq;
    let y0 = fy.floor() as usize % freq;
    let x1 = (x0 + 1) % freq;
    let y1 = (y0 + 1) % freq;
    let tx = fx - fx.floor();
    let ty = fy - fy.floor();
    let sx = tx * tx * (3.0 - 2.0 * tx);
    let sy = ty * ty * (3.0 - 2.0 * ty);

    let v00 = hash2d(x0 as u32, y0 as u32, seed);
    let v10 = hash2d(x1 as u32, y0 as u32, seed);
    let v01 = hash2d(x0 as u32, y1 as u32, seed);
    let v11 = hash2d(x1 as u32, y1 as u32, seed);

    let a = v00 + (v10 - v00) * sx;
    let b = v01 + (v11 - v01) * sx;
    a + (b - a) * sy
}

#[inline]
fn read_u16(buf: &[u8], ofs: usize) -> u16 {
    u16::from_le_bytes([buf[ofs], buf[ofs + 1]])
}

#[inline]
fn read_u32(buf: &[u8], ofs: usize) -> u32 {
    u32::from_le_bytes([buf[ofs], buf[ofs + 1], buf[ofs + 2], buf[ofs + 3]])
}

#[inline]
fn read_i32(buf: &[u8], ofs: usize) -> i32 {
    i32::from_le_bytes([buf[ofs], buf[ofs + 1], buf[ofs + 2], buf[ofs + 3]])
}
