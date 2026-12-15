use std::collections::HashMap;

/// Zero-dependency reader for uncompressed (STORED) ZIP archives used by Source BSP `LUMP_PAKFILE`.
pub struct PakZip<'a> {
    data: &'a [u8],
    /// Normalized lowercase forward-slash path -> (data_offset, byte_len).
    entries: HashMap<String, (usize, usize)>,
}

impl<'a> PakZip<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, String> {
        let mut entries = HashMap::new();
        if data.len() < 22 {
            return Ok(Self { data, entries });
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
            return Err("PAKFILE ZIP missing EOCD record".to_string());
        };

        let total_entries = read_u16(data, eocd + 10) as usize;
        let cd_size = read_u32(data, eocd + 12) as usize;
        let cd_offset = read_u32(data, eocd + 16) as usize;

        if cd_offset.saturating_add(cd_size) > data.len() {
            return Err("PAKFILE ZIP central directory out of bounds".to_string());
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

            if method == 0 && local_hdr_ofs + 30 <= data.len() && &data[local_hdr_ofs..local_hdr_ofs + 4] == b"PK\x03\x04" {
                let lh_name_len = read_u16(data, local_hdr_ofs + 26) as usize;
                let lh_extra_len = read_u16(data, local_hdr_ofs + 28) as usize;
                let file_start = local_hdr_ofs + 30 + lh_name_len + lh_extra_len;
                let file_len = comp_size.min(uncomp_size);
                if file_start.saturating_add(file_len) <= data.len() {
                    entries.insert(norm_name, (file_start, file_len));
                }
            } else if method != 0 {
                log::warn!("Skipping compressed PAKFILE entry '{}' (method {})", raw_name, method);
            }

            cursor = name_end + extra_len + comment_len;
        }

        Ok(Self { data, entries })
    }

    pub fn get(&self, path: &str) -> Option<&'a [u8]> {
        let key = normalize_pak_path(path);
        let &(ofs, len) = self.entries.get(&key)?;
        Some(&self.data[ofs..ofs + len])
    }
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
