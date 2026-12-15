use super::zip::{normalize_pak_path, PakZip};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct ParsedVmt {
    pub shader: String,
    pub surface_prop: String,
    pub base_texture: Option<String>,
    pub detail_texture: Option<String>,
    pub detail_scale: f32,
    pub detail_blend_factor: f32,
    pub alpha: f32,
    pub translucent: bool,
    pub no_fog: bool,
    pub scroll_rate_uv: [f32; 2],
}

impl Default for ParsedVmt {
    fn default() -> Self {
        Self {
            shader: "unlitgeneric".to_string(),
            surface_prop: String::new(),
            base_texture: None,
            detail_texture: None,
            detail_scale: 4.0,
            detail_blend_factor: 1.0,
            alpha: 1.0,
            translucent: false,
            no_fog: false,
            scroll_rate_uv: [0.0, 0.0],
        }
    }
}

/// Resolves and parses a VMT (including `patch` / `include` inheritance) from the BSP's PAKFILE.
pub fn load_vmt(pak: &PakZip<'_>, material_name: &str) -> Option<ParsedVmt> {
    load_vmt_recursive(pak, &format!("materials/{}.vmt", normalize_pak_path(material_name)), 0)
}

fn load_vmt_recursive(pak: &PakZip<'_>, vmt_path: &str, depth: usize) -> Option<ParsedVmt> {
    if depth > 6 {
        return None;
    }
    let raw = pak.get(vmt_path)?;
    let text = String::from_utf8_lossy(raw);
    let tokens = tokenize_kv(&text);
    if tokens.len() < 2 {
        return None;
    }

    let shader = tokens[0].to_ascii_lowercase();
    let mut idx = 1;
    let root = parse_block(&tokens, &mut idx);

    if shader == "patch" {
        let include = root.scalars.get("include")?;
        let mut base = load_vmt_recursive(pak, include, depth + 1)?;
        if let Some(replace) = root.children.get("replace") {
            apply_vmt_kv(&mut base, replace);
        }
        if let Some(insert) = root.children.get("insert") {
            apply_vmt_kv(&mut base, insert);
        }
        return Some(base);
    }

    let mut vmt = ParsedVmt {
        shader,
        ..Default::default()
    };
    apply_vmt_kv(&mut vmt, &root);
    Some(vmt)
}

fn apply_vmt_kv(vmt: &mut ParsedVmt, block: &KvBlock) {
    if let Some(prop) = block.scalars.get("$surfaceprop") {
        vmt.surface_prop = prop.to_ascii_lowercase();
    }
    if let Some(bt) = block.scalars.get("$basetexture") {
        vmt.base_texture = Some(normalize_pak_path(bt));
    }
    if let Some(dt) = block.scalars.get("$detail") {
        vmt.detail_texture = Some(normalize_pak_path(dt));
    }
    if let Some(ds) = block.scalars.get("$detailscale").and_then(|s| s.parse::<f32>().ok()) {
        vmt.detail_scale = ds;
    }
    if let Some(dbf) = block
        .scalars
        .get("$detailblendfactor")
        .and_then(|s| s.parse::<f32>().ok())
    {
        vmt.detail_blend_factor = dbf;
    }
    if let Some(a) = block.scalars.get("$alpha").and_then(|s| s.parse::<f32>().ok()) {
        vmt.alpha = a.clamp(0.0, 1.0);
        if vmt.alpha < 0.999 {
            vmt.translucent = true;
        }
    }
    if let Some(tr) = block.scalars.get("$translucent") {
        if tr.trim() == "1" {
            vmt.translucent = true;
        }
    }
    if let Some(nf) = block.scalars.get("$nofog") {
        if nf.trim() == "1" {
            vmt.no_fog = true;
        }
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
            // Source `CTextureScrollMaterialProxy`:
            // sOffset = rate * cos(angle) * time; tOffset = rate * sin(angle) * time
            let rad = angle_deg.to_radians();
            vmt.scroll_rate_uv = [rate * rad.cos(), rate * rad.sin()];
        }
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
