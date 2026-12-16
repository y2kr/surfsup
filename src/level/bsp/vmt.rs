use super::zip::{normalize_pak_path, PakZip};
use std::borrow::Cow;
use std::collections::HashMap;

/// Abstract read-only lookup for Source virtual filesystem paths (e.g. `materials/...`, `models/...`).
pub trait AssetLookup {
    fn get_bytes(&self, path: &str) -> Option<Cow<'_, [u8]>>;
}

impl<'a> AssetLookup for PakZip<'a> {
    fn get_bytes(&self, path: &str) -> Option<Cow<'_, [u8]>> {
        self.get(path)
    }
}

#[derive(Debug, Clone)]
pub struct ParsedVmt {
    pub shader: String,
    pub surface_prop: String,
    pub surface_prop2: String,
    pub base_texture: Option<String>,
    pub base_texture2: Option<String>,
    pub bump_map: Option<String>,
    pub bump_map2: Option<String>,
    pub detail_texture: Option<String>,
    pub detail_scale: f32,
    pub detail_blend_factor: f32,
    pub alpha: f32,
    pub translucent: bool,
    pub alpha_test: bool,
    pub alpha_test_ref: f32,
    pub self_illum: bool,
    pub additive: bool,
    pub no_cull: bool,
    pub no_fog: bool,
    pub color_tint: [f32; 3],
    pub scroll_rate_uv: [f32; 2],
    pub is_water: bool,
    pub water_fog_color: Option<[f32; 3]>,
}

impl Default for ParsedVmt {
    fn default() -> Self {
        Self {
            shader: "lightmappedgeneric".to_string(),
            surface_prop: String::new(),
            surface_prop2: String::new(),
            base_texture: None,
            base_texture2: None,
            bump_map: None,
            bump_map2: None,
            detail_texture: None,
            detail_scale: 4.0,
            detail_blend_factor: 1.0,
            alpha: 1.0,
            translucent: false,
            alpha_test: false,
            alpha_test_ref: 0.5,
            self_illum: false,
            additive: false,
            no_cull: false,
            no_fog: false,
            color_tint: [1.0, 1.0, 1.0],
            scroll_rate_uv: [0.0, 0.0],
            is_water: false,
            water_fog_color: None,
        }
    }
}

/// Resolves and parses a VMT (including `patch` / `include` inheritance) from any `AssetLookup`.
pub fn load_vmt<A: AssetLookup + ?Sized>(assets: &A, material_name: &str) -> Option<ParsedVmt> {
    let clean = normalize_pak_path(material_name);
    let path = if clean.starts_with("materials/") && clean.ends_with(".vmt") {
        clean
    } else if clean.starts_with("materials/") {
        format!("{clean}.vmt")
    } else {
        format!("materials/{clean}.vmt")
    };
    load_vmt_recursive(assets, &path, 0)
}

fn load_vmt_recursive<A: AssetLookup + ?Sized>(
    assets: &A,
    vmt_path: &str,
    depth: usize,
) -> Option<ParsedVmt> {
    if depth > 8 {
        return None;
    }
    let norm = normalize_pak_path(vmt_path);
    let raw = assets.get_bytes(&norm)?;
    let text = String::from_utf8_lossy(&raw);
    let tokens = tokenize_kv(&text);
    if tokens.len() < 2 {
        return None;
    }

    let shader = tokens[0].to_ascii_lowercase();
    let mut idx = 1;
    let root = parse_block(&tokens, &mut idx);

    if shader == "patch" {
        let include = root.scalars.get("include")?;
        let mut base = load_vmt_recursive(assets, include, depth + 1)?;
        if let Some(replace) = root.children.get("replace") {
            apply_vmt_kv(&mut base, replace);
        }
        if let Some(insert) = root.children.get("insert") {
            apply_vmt_kv(&mut base, insert);
        }
        return Some(base);
    }

    let is_water = shader == "water" || shader == "refract";
    let mut vmt = ParsedVmt {
        shader,
        is_water,
        ..Default::default()
    };
    apply_vmt_kv(&mut vmt, &root);
    if vmt.is_water {
        vmt.translucent = true;
        if vmt.alpha >= 0.999 {
            vmt.alpha = 0.78;
        }
    }
    Some(vmt)
}

fn apply_vmt_kv(vmt: &mut ParsedVmt, block: &KvBlock) {
    if let Some(prop) = block.scalars.get("$surfaceprop") {
        vmt.surface_prop = prop.to_ascii_lowercase();
    }
    if let Some(prop2) = block.scalars.get("$surfaceprop2") {
        vmt.surface_prop2 = prop2.to_ascii_lowercase();
    }
    if let Some(bt) = block.scalars.get("$basetexture") {
        vmt.base_texture = Some(normalize_pak_path(bt));
    }
    if let Some(bt2) = block.scalars.get("$basetexture2") {
        vmt.base_texture2 = Some(normalize_pak_path(bt2));
    }
    if let Some(bm) = block
        .scalars
        .get("$bumpmap")
        .or_else(|| block.scalars.get("$normalmap"))
    {
        vmt.bump_map = Some(normalize_pak_path(bm));
    }
    if let Some(bm2) = block.scalars.get("$bumpmap2") {
        vmt.bump_map2 = Some(normalize_pak_path(bm2));
    }
    if let Some(dt) = block.scalars.get("$detail") {
        vmt.detail_texture = Some(normalize_pak_path(dt));
    }
    if let Some(ds) = block
        .scalars
        .get("$detailscale")
        .and_then(|s| s.parse::<f32>().ok())
    {
        vmt.detail_scale = ds;
    }
    if let Some(dbf) = block
        .scalars
        .get("$detailblendfactor")
        .and_then(|s| s.parse::<f32>().ok())
    {
        vmt.detail_blend_factor = dbf;
    }
    if let Some(a) = block
        .scalars
        .get("$alpha")
        .and_then(|s| s.parse::<f32>().ok())
    {
        vmt.alpha = a.clamp(0.0, 1.0);
        if vmt.alpha < 0.999 {
            vmt.translucent = true;
        }
    }
    if block
        .scalars
        .get("$translucent")
        .is_some_and(|v| v.trim() == "1")
    {
        vmt.translucent = true;
    }
    if block
        .scalars
        .get("$alphatest")
        .is_some_and(|v| v.trim() == "1")
    {
        vmt.alpha_test = true;
        // Alpha-tested surfaces (grates/fences) are opaque with discard, not alpha-blended
        vmt.translucent = false;
    }
    if let Some(atr) = block
        .scalars
        .get("$alphatestreference")
        .and_then(|s| s.parse::<f32>().ok())
    {
        vmt.alpha_test_ref = atr.clamp(0.01, 0.99);
    }
    if block
        .scalars
        .get("$selfillum")
        .is_some_and(|v| v.trim() == "1")
    {
        vmt.self_illum = true;
    }
    if block
        .scalars
        .get("$additive")
        .is_some_and(|v| v.trim() == "1")
    {
        vmt.additive = true;
        vmt.translucent = true;
    }
    if block
        .scalars
        .get("$nocull")
        .is_some_and(|v| v.trim() == "1")
    {
        vmt.no_cull = true;
    }
    if block
        .scalars
        .get("$nofog")
        .is_some_and(|v| v.trim() == "1")
    {
        vmt.no_fog = true;
    }
    if let Some(col_str) = block
        .scalars
        .get("$color")
        .or_else(|| block.scalars.get("$color2"))
    {
        if let Some(rgb) = parse_vmt_color(col_str) {
            vmt.color_tint = rgb;
        }
    }
    if let Some(fog_str) = block.scalars.get("$fogcolor") {
        if let Some(rgb) = parse_vmt_color(fog_str) {
            vmt.water_fog_color = Some(rgb);
        }
    }
    if block.scalars.contains_key("$abovewater") || block.scalars.contains_key("$bottommaterial") {
        vmt.is_water = true;
    }

    if let Some(proxies) = block.children.get("proxies") {
        if let Some(scroll) = proxies.children.get("texturescroll") {
            let rate = scroll
                .scalars
                .get("texturescrollrate")
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(0.0);
            let angle_deg = scroll
                .scalars
                .get("texturescrollangle")
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(0.0);
            let rad = angle_deg.to_radians();
            vmt.scroll_rate_uv = [rate * rad.cos(), rate * rad.sin()];
        }
    }
}

fn parse_vmt_color(s: &str) -> Option<[f32; 3]> {
    let trimmed = s.trim();
    let is_byte_brace = trimmed.starts_with('{') && trimmed.ends_with('}');
    let inner = trimmed.trim_matches(|c| c == '[' || c == ']' || c == '{' || c == '}');
    let vals: Vec<f32> = inner
        .split_whitespace()
        .filter_map(|t| t.parse::<f32>().ok())
        .collect();
    if vals.len() < 3 {
        return None;
    }
    if is_byte_brace || vals[0] > 1.0 || vals[1] > 1.0 || vals[2] > 1.0 {
        Some([
            (vals[0] / 255.0).clamp(0.0, 2.0),
            (vals[1] / 255.0).clamp(0.0, 2.0),
            (vals[2] / 255.0).clamp(0.0, 2.0),
        ])
    } else {
        Some([
            vals[0].clamp(0.0, 2.0),
            vals[1].clamp(0.0, 2.0),
            vals[2].clamp(0.0, 2.0),
        ])
    }
}

#[derive(Default)]
struct KvBlock {
    scalars: HashMap<String, String>,
    children: HashMap<String, KvBlock>,
}

fn parse_block(tokens: &[String], idx: &mut usize) -> KvBlock {
    let mut block = KvBlock::default();
    if tokens.get(*idx).map(|s| s.as_str()) != Some("{") {
        return block;
    }
    *idx += 1;

    while *idx < tokens.len() {
        let key = tokens[*idx].clone();
        *idx += 1;
        if key == "}" {
            break;
        }
        let key_lc = key.to_ascii_lowercase();
        if tokens.get(*idx).map(|s| s.as_str()) == Some("{") {
            let child = parse_block(tokens, idx);
            block.children.insert(key_lc, child);
        } else if *idx < tokens.len() {
            let val = tokens[*idx].clone();
            *idx += 1;
            block.scalars.insert(key_lc, val);
        }
    }

    block
}

fn tokenize_kv(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'{' || b == b'}' {
            tokens.push((b as char).to_string());
            i += 1;
            continue;
        }
        if b == b'"' {
            i += 1;
            let start = i;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            tokens.push(String::from_utf8_lossy(&bytes[start..i]).into_owned());
            if i < bytes.len() {
                i += 1;
            }
            continue;
        }
        let start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'{'
            && bytes[i] != b'}'
            && bytes[i] != b'"'
        {
            i += 1;
        }
        tokens.push(String::from_utf8_lossy(&bytes[start..i]).into_owned());
    }

    tokens
}
