use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{Read, Write};

#[derive(Debug, Clone, Copy)]
struct ZipEntryLoc {
    method: u16,
    data_start: usize,
    comp_size: usize,
    uncomp_size: usize,
}

/// Lightweight ZIP reader supporting both STORED (method 0) and DEFLATE (method 8) entries.
/// Used for Source BSP `LUMP_PAKFILE`, imported GameBanana `.zip` archives, and `.srff` bundles.
pub struct PakZip<'a> {
    data: &'a [u8],
    /// Normalized lowercase forward-slash path -> entry location.
    entries: HashMap<String, ZipEntryLoc>,
    /// Preserves original entry order for clean re-packing / inspection.
    names: Vec<String>,
}

impl<'a> PakZip<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, String> {
        let mut entries = HashMap::new();
        let mut names = Vec::new();
        if data.len() < 22 {
            return Ok(Self {
                data,
                entries,
                names,
            });
        }

        // Locate End of Central Directory (EOCD) signature 0x06054b50 near the end of the archive.
        let search_start = data.len().saturating_sub(65_557);
        let mut eocd_pos = None;
        for i in (search_start..=data.len() - 22).rev() {
            if &data[i..i + 4] == b"PK\x05\x06" {
                eocd_pos = Some(i);
                break;
            }
        }
        let Some(eocd) = eocd_pos else {
            return Err("ZIP archive missing EOCD record".to_string());
        };

        let total_entries = read_u16(data, eocd + 10) as usize;
        let cd_size = read_u32(data, eocd + 12) as usize;
        let cd_offset = read_u32(data, eocd + 16) as usize;

        if cd_offset.saturating_add(cd_size) > data.len() {
            return Err("ZIP central directory out of bounds".to_string());
        }

        let mut cursor = cd_offset;
        for _ in 0..total_entries {
            if cursor + 46 > data.len() || &data[cursor..cursor + 4] != b"PK\x01\x02" {
                break;
            }
            let method = read_u16(data, cursor + 10);
            let comp_size = read_u32(data, cursor + 20) as usize;
            let uncomp_size = read_u32(data, cursor + 24) as usize;
            let name_len = read_u16(data, cursor + 28) as usize;
            let extra_len = read_u16(data, cursor + 30) as usize;
            let comment_len = read_u16(data, cursor + 32) as usize;
            let local_hdr_ofs = read_u32(data, cursor + 42) as usize;

            let name_start = cursor + 46;
            let name_end = name_start + name_len;
            if name_end > data.len() {
                break;
            }
            let raw_name = String::from_utf8_lossy(&data[name_start..name_end]);
            let norm_name = normalize_pak_path(&raw_name);

            if (method == 0 || method == 8)
                && local_hdr_ofs + 30 <= data.len()
                && &data[local_hdr_ofs..local_hdr_ofs + 4] == b"PK\x03\x04"
            {
                let lh_name_len = read_u16(data, local_hdr_ofs + 26) as usize;
                let lh_extra_len = read_u16(data, local_hdr_ofs + 28) as usize;
                let data_start = local_hdr_ofs + 30 + lh_name_len + lh_extra_len;
                let raw_len = if method == 0 {
                    comp_size.min(uncomp_size)
                } else {
                    comp_size
                };
                if data_start.saturating_add(raw_len) <= data.len() {
                    if !entries.contains_key(&norm_name) {
                        names.push(norm_name.clone());
                    }
                    entries.insert(
                        norm_name,
                        ZipEntryLoc {
                            method,
                            data_start,
                            comp_size: raw_len,
                            uncomp_size,
                        },
                    );
                }
            } else if method != 0 && method != 8 {
                log::warn!(
                    "Skipping ZIP entry '{}' with unsupported compression method {}",
                    raw_name,
                    method
                );
            }

            cursor = name_end + extra_len + comment_len;
        }

        Ok(Self {
            data,
            entries,
            names,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn contains(&self, path: &str) -> bool {
        let key = normalize_pak_path(path);
        self.entries.contains_key(&key)
    }

    /// Reads an entry as borrowed bytes (STORED) or decompressed owned bytes (DEFLATE).
    pub fn get(&self, path: &str) -> Option<Cow<'a, [u8]>> {
        let key = normalize_pak_path(path);
        let loc = *self.entries.get(&key)?;
        let slice = &self.data[loc.data_start..loc.data_start + loc.comp_size];
        match loc.method {
            0 => Some(Cow::Borrowed(slice)),
            8 => {
                let mut decoder = DeflateDecoder::new(slice);
                let mut out = Vec::with_capacity(loc.uncomp_size);
                decoder.read_to_end(&mut out).ok()?;
                Some(Cow::Owned(out))
            }
            _ => None,
        }
    }

    /// Reads raw compressed bytes + metadata so unmodified entries can be copied verbatim
    /// when rewriting a single entry (e.g. updating `zones.json` inside a `.srff` archive).
    pub fn get_raw_entry(&self, path: &str) -> Option<(u16, &'a [u8], usize, u32)> {
        let key = normalize_pak_path(path);
        let loc = *self.entries.get(&key)?;
        let slice = &self.data[loc.data_start..loc.data_start + loc.comp_size];
        let crc = match loc.method {
            0 => crc32fast::hash(slice),
            8 => {
                let dec = self.get(&key)?;
                crc32fast::hash(&dec)
            }
            _ => return None,
        };
        Some((loc.method, slice, loc.uncomp_size, crc))
    }
}

/// Simple ZIP archive writer supporting STORED (fast) and DEFLATE (compact) entries.
#[derive(Default)]
pub struct ZipWriter {
    buf: Vec<u8>,
    central_dir: Vec<CentralDirRecord>,
}

struct CentralDirRecord {
    name: Vec<u8>,
    method: u16,
    crc32: u32,
    comp_size: u32,
    uncomp_size: u32,
    local_header_offset: u32,
}

impl ZipWriter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_stored(&mut self, name: &str, data: &[u8]) {
        let crc32 = crc32fast::hash(data);
        self.add_raw(name, 0, data, data.len(), crc32);
    }

    pub fn add_deflated(&mut self, name: &str, data: &[u8]) {
        let crc32 = crc32fast::hash(data);
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
        if encoder.write_all(data).is_ok() {
            if let Ok(compressed) = encoder.finish() {
                if compressed.len() < data.len() {
                    self.add_raw(name, 8, &compressed, data.len(), crc32);
                    return;
                }
            }
        }
        self.add_raw(name, 0, data, data.len(), crc32);
    }

    pub fn add_raw(
        &mut self,
        name: &str,
        method: u16,
        payload: &[u8],
        uncomp_size: usize,
        crc32: u32,
    ) {
        let norm = normalize_pak_path(name);
        let name_bytes = norm.into_bytes();
        let local_header_offset = self.buf.len() as u32;
        let comp_size = payload.len() as u32;
        let uncomp_u32 = uncomp_size as u32;

        // Local file header
        self.buf.extend_from_slice(b"PK\x03\x04");
        self.buf.extend_from_slice(&20u16.to_le_bytes()); // version needed
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // flags
        self.buf.extend_from_slice(&method.to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // mod time
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // mod date
        self.buf.extend_from_slice(&crc32.to_le_bytes());
        self.buf.extend_from_slice(&comp_size.to_le_bytes());
        self.buf.extend_from_slice(&uncomp_u32.to_le_bytes());
        self.buf
            .extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // extra len
        self.buf.extend_from_slice(&name_bytes);
        self.buf.extend_from_slice(payload);

        self.central_dir.push(CentralDirRecord {
            name: name_bytes,
            method,
            crc32,
            comp_size,
            uncomp_size: uncomp_u32,
            local_header_offset,
        });
    }

    pub fn finish(mut self) -> Vec<u8> {
        let cd_offset = self.buf.len() as u32;
        for rec in &self.central_dir {
            self.buf.extend_from_slice(b"PK\x01\x02");
            self.buf.extend_from_slice(&20u16.to_le_bytes()); // version made by
            self.buf.extend_from_slice(&20u16.to_le_bytes()); // version needed
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // flags
            self.buf.extend_from_slice(&rec.method.to_le_bytes());
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // mod time
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // mod date
            self.buf.extend_from_slice(&rec.crc32.to_le_bytes());
            self.buf.extend_from_slice(&rec.comp_size.to_le_bytes());
            self.buf.extend_from_slice(&rec.uncomp_size.to_le_bytes());
            self.buf
                .extend_from_slice(&(rec.name.len() as u16).to_le_bytes());
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // extra len
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // comment len
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // disk number
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
            self.buf.extend_from_slice(&0u32.to_le_bytes()); // external attrs
            self.buf
                .extend_from_slice(&rec.local_header_offset.to_le_bytes());
            self.buf.extend_from_slice(&rec.name);
        }
        let cd_size = (self.buf.len() as u32) - cd_offset;
        let count = self.central_dir.len() as u16;

        // End of Central Directory (EOCD)
        self.buf.extend_from_slice(b"PK\x05\x06");
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // disk num
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // cd start disk
        self.buf.extend_from_slice(&count.to_le_bytes());
        self.buf.extend_from_slice(&count.to_le_bytes());
        self.buf.extend_from_slice(&cd_size.to_le_bytes());
        self.buf.extend_from_slice(&cd_offset.to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // comment len
        self.buf
    }
}

/// Replaces or inserts `replacements` in an existing ZIP archive without recompressing
/// untouched entries.
pub fn replace_zip_entries(
    existing_zip: &[u8],
    replacements: &[(&str, &[u8], bool)],
) -> Result<Vec<u8>, String> {
    let reader = PakZip::parse(existing_zip)?;
    let replace_keys: HashMap<String, (&[u8], bool)> = replacements
        .iter()
        .map(|&(name, data, compress)| (normalize_pak_path(name), (data, compress)))
        .collect();

    let mut writer = ZipWriter::new();
    for name in reader.names() {
        if let Some(&(data, compress)) = replace_keys.get(name) {
            if compress {
                writer.add_deflated(name, data);
            } else {
                writer.add_stored(name, data);
            }
        } else if let Some((method, raw_slice, uncomp_size, crc)) = reader.get_raw_entry(name) {
            writer.add_raw(name, method, raw_slice, uncomp_size, crc);
        }
    }
    for &(name, data, compress) in replacements {
        let norm = normalize_pak_path(name);
        if !reader.contains(&norm) {
            if compress {
                writer.add_deflated(&norm, data);
            } else {
                writer.add_stored(&norm, data);
            }
        }
    }
    Ok(writer.finish())
}

pub fn normalize_pak_path(path: &str) -> String {
    path.trim()
        .replace('\\', "/")
        .trim_start_matches('/')
        .to_ascii_lowercase()
}

#[inline]
fn read_u16(buf: &[u8], ofs: usize) -> u16 {
    u16::from_le_bytes([buf[ofs], buf[ofs + 1]])
}

#[inline]
fn read_u32(buf: &[u8], ofs: usize) -> u32 {
    u32::from_le_bytes([buf[ofs], buf[ofs + 1], buf[ofs + 2], buf[ofs + 3]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_roundtrip_stored_deflated_and_replace() {
        let mut w = ZipWriter::new();
        w.add_stored("manifest.json", br#"{"version":1}"#);
        let big = vec![b'A'; 4096];
        w.add_deflated("geometry.bin", &big);
        let bytes = w.finish();

        let z = PakZip::parse(&bytes).expect("parse written zip");
        assert_eq!(z.get("manifest.json").unwrap().as_ref(), br#"{"version":1}"#);
        assert_eq!(z.get("geometry.bin").unwrap().as_ref(), big.as_slice());

        let updated = replace_zip_entries(&bytes, &[("zones.json", br#"{"stages":[]}"#, true)])
            .expect("replace entries");
        let z2 = PakZip::parse(&updated).expect("reparse updated zip");
        assert_eq!(z2.get("zones.json").unwrap().as_ref(), br#"{"stages":[]}"#);
        assert_eq!(z2.get("geometry.bin").unwrap().as_ref(), big.as_slice());
    }
}
