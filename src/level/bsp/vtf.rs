/// Decoded RGBA8 image data ready for GPU upload.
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
    let width = read_u16(bytes, 16) as u32;
    let height = read_u16(bytes, 18) as u32;
    let flags = read_u32(bytes, 20);
    let frames = (read_u16(bytes, 24) as usize).max(1);
    let hires_fmt = read_i32(bytes, 52);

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
    let mip0_total_bytes = mip0_face_bytes * face_count * frames;
    if mip0_total_bytes > bytes.len() {
        return Err(format!(
            "VTF truncated: need {mip0_total_bytes} bytes for mip0, got {}",
            bytes.len()
        ));
    }

    // VTF stores mipmaps smallest-to-largest, so mip 0 (frame 0, face 0) starts at the end minus mip0_total_bytes.
    let mip0_start = bytes.len() - mip0_total_bytes;
    let src = &bytes[mip0_start..mip0_start + mip0_face_bytes];

    let rgba = match hires_fmt {
        0 => src.to_vec(), // RGBA8888
        2 => {
            // RGB888
            let mut out = Vec::with_capacity((width * height * 4) as usize);
            for px in src.chunks_exact(3) {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        }
        3 => {
            // BGR888
            let mut out = Vec::with_capacity((width * height * 4) as usize);
            for px in src.chunks_exact(3) {
                out.extend_from_slice(&[px[2], px[1], px[0], 255]);
            }
            out
        }
        12 => {
            // BGRA8888
            let mut out = Vec::with_capacity((width * height * 4) as usize);
            for px in src.chunks_exact(4) {
                out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
            }
            out
        }
        13 => decode_dxt1(src, width as usize, height as usize),
        15 => decode_dxt5(src, width as usize, height as usize),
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
        0 | 12 => Some(wu * hu * 4),
        2 | 3 => Some(wu * hu * 3),
        13 => Some(wu.div_ceil(4).max(1) * hu.div_ceil(4).max(1) * 8),
        15 => Some(wu.div_ceil(4).max(1) * hu.div_ceil(4).max(1) * 16),
        _ => None,
    }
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

/// Generates a faithful, seamless 512x512 recreation of HL2's `concrete/concretefloor039a`
/// (matching its exact BSP reflectivity `(0.184, 0.174, 0.153)` linear -> sRGB `(119, 116, 109)`)
/// along with a matching tangent-space normal map for HL2 3-basis `SURF_BUMPLIGHT` shading.
pub fn synthesize_concretefloor039a() -> (DecodedTexture, DecodedTexture) {
    const SIZE: usize = 512;
    let mut height = vec![0.0_f32; SIZE * SIZE];
    let mut albedo = vec![0u8; SIZE * SIZE * 4];

    for y in 0..SIZE {
        for x in 0..SIZE {
            // Multi-octave tileable value noise matching poured HL2 concrete slabs.
            let n1 = tileable_noise(x, y, SIZE, 8, 101);
            let n2 = tileable_noise(x, y, SIZE, 16, 211);
            let n3 = tileable_noise(x, y, SIZE, 32, 307);
            let n4 = tileable_noise(x, y, SIZE, 64, 409);
            let n5 = tileable_noise(x, y, SIZE, 128, 521);
            let fine = hash2d(x as u32, y as u32, 631);

            let fbm = n1 * 0.34 + n2 * 0.25 + n3 * 0.18 + n4 * 0.12 + n5 * 0.07 + fine * 0.04;

            // Subtle 2x2 poured concrete expansion joints (every 256 px)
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

            // Slight panel-to-panel tonal shift (like HL2 concrete tiles)
            let tile_id = ((x / 256) * 2 + (y / 256)) as u32;
            let tile_shift = (hash2d(tile_id, 7, 911) - 0.5) * 0.05;

            let h_val = (fbm * 0.85 + 0.15) * (0.72 + 0.28 * seam);
            height[y * SIZE + x] = h_val;

            // Target mean sRGB around (119, 116, 109) -> linear reflectivity ~(0.184, 0.174, 0.153)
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

    // Derive subtle tangent-space normal map from heightfield
    let mut normal = vec![0u8; SIZE * SIZE * 4];
    let bump_strength = 1.6_f32;
    for y in 0..SIZE {
        let ym = (y + SIZE - 1) % SIZE;
        let yp = (y + 1) % SIZE;
        for x in 0..SIZE {
            let xm = (x + SIZE - 1) % SIZE;
            let xp = (x + 1) % SIZE;

            let dx = (height[y * SIZE + xp] - height[y * SIZE + xm]) * bump_strength;
            let dy = (height[yp * SIZE + x] - height[ym * SIZE + x]) * bump_strength;
            let nx = -dx;
            let ny = -dy;
            let nz = 1.0_f32;
            let inv_len = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt();

            let dst = (y * SIZE + x) * 4;
            normal[dst] = ((nx * inv_len * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
            normal[dst + 1] = ((ny * inv_len * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
            normal[dst + 2] = ((nz * inv_len * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
            normal[dst + 3] = 255;
        }
    }

    (
        DecodedTexture {
            width: SIZE as u32,
            height: SIZE as u32,
            rgba: albedo,
        },
        DecodedTexture {
            width: SIZE as u32,
            height: SIZE as u32,
            rgba: normal,
        },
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
