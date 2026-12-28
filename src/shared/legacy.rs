// Read the C++ NVS "matches" namespace without changing NVS. Its keys are
// count (u8) and match_N (NUL-terminated strings). Only live entries count.
use super::journal::{checksum, Error, Flash};

const PAGE: u32 = 4096;
pub const RECEIPTS: u32 = 5 * PAGE;
const ITEM: usize = 32;
const MAX: usize = 256;

fn word(b: &[u8]) -> u32 {
    u32::from_le_bytes(b[..4].try_into().unwrap())
}

// ESP-IDF seeds esp_rom_crc32_le with UINT32_MAX.
fn crc(bytes: &[u8]) -> u32 {
    super::journal::crc32(0, bytes)
}

fn find(f: &mut impl Flash, ns: u8, key: &[u8]) -> Result<Option<(u32, [u8; ITEM])>, Error> {
    let mut found = None;
    let mut seq = 0;
    for page in 0..5 {
        let base = page * PAGE;
        let mut h = [0; 64];
        f.read(base, &mut h)?;
        if word(&h) == u32::MAX {
            continue;
        }
        if !matches!(word(&h), 0xfffffffe | 0xfffffffc | 0xfffffff8)
            || crc(&h[4..28]) != word(&h[28..])
        {
            return Err(Error::Corrupt);
        }
        let generation = word(&h[4..]);
        let mut i = 0;
        while i < 126 {
            let live = (h[32 + i / 4] >> (2 * (i % 4))) & 3 == 2;
            if !live {
                i += 1;
                continue;
            }
            let off = base + 64 + i as u32 * 32;
            let mut item = [0; ITEM];
            f.read(off, &mut item)?;
            let span = usize::from(item[2]);
            let mut data = [0; 28];
            data[..4].copy_from_slice(&item[..4]);
            data[4..].copy_from_slice(&item[8..]);
            if span == 0 || i + span > 126 || crc(&data) != word(&item[4..]) {
                return Err(Error::Corrupt);
            }
            if item[0] == ns
                && item[8..24].split(|&b| b == 0).next() == Some(key)
                && (found.is_none() || generation >= seq)
            {
                found = Some((off, item));
                seq = generation;
            }
            i += span;
        }
    }
    Ok(found)
}

fn byte(f: &mut impl Flash, ns: u8, key: &[u8]) -> Result<u8, Error> {
    match find(f, ns, key)? {
        None => Ok(0),
        Some((_, b)) if b[1] == 1 && b[2] == 1 => Ok(b[24]),
        _ => Err(Error::Corrupt),
    }
}

#[derive(Default)]
pub struct Queue {
    ns: u8,
    count: u8,
    index: u8,
}

pub struct Pending {
    pub body: [u8; MAX + 16],
    pub len: usize,
    receipt: [u8; 40],
}

impl Queue {
    pub fn open(nvs: &mut impl Flash) -> Result<Self, Error> {
        let ns = byte(nvs, 0, b"matches")?;
        let count = if ns == 0 { 0 } else { byte(nvs, ns, b"count")? };
        Ok(Self {
            ns,
            count,
            index: 0,
        })
    }

    pub fn pending(&self) -> bool {
        self.index < self.count
    }

    pub fn read(&self, nvs: &mut impl Flash) -> Result<Pending, Error> {
        if !self.pending() {
            return Err(Error::Range);
        }
        let mut key = *b"match_000";
        let mut n = 6;
        for d in [100, 10, 1] {
            if self.index >= d || d == 1 {
                key[n] += (self.index / d) % 10;
                n += 1;
            }
        }
        let (off, item) = find(nvs, self.ns, &key[..n])?.ok_or(Error::Corrupt)?;
        let size = usize::from(u16::from_le_bytes([item[24], item[25]]));
        if item[1] != 0x21
            || !(3..=MAX).contains(&size)
            || size.div_ceil(32) + 1 != item[2] as usize
        {
            return Err(Error::Corrupt);
        }
        let mut raw = [0; MAX];
        nvs.read(off + 32, &mut raw[..size.next_multiple_of(4)])?;
        let json = &raw[..size - 1];
        if crc(&raw[..size]) != word(&item[28..])
            || raw[size - 1] != 0
            || !json.starts_with(br#"{"match_id":""#)
            || !json.ends_with(b"}")
            || json.iter().any(|b| !(32..=126).contains(b))
        {
            return Err(Error::Corrupt);
        }
        // Preserve the original IDs and result, independent of the current PIN.
        let mut body = [0; MAX + 16];
        body[..12].copy_from_slice(br#"{"matches":["#);
        body[12..12 + json.len()].copy_from_slice(json);
        let len = json.len() + 14;
        body[len - 2..len].copy_from_slice(b"]}");
        let id = json[br#"{"match_id":""#.len()..]
            .split(|&b| b == b'"')
            .next()
            .ok_or(Error::Corrupt)?;
        if id.is_empty() || id.len() > 36 {
            return Err(Error::Corrupt);
        }
        let mut receipt = [0; 40];
        receipt[..id.len()].copy_from_slice(id);
        receipt[36..].copy_from_slice(&checksum(json).to_le_bytes());
        Ok(Pending { body, len, receipt })
    }

    // Append only after a 2xx response. Interrupted writes leave a nonmatching
    // receipt. Replaying the same PUT preserves the original match ID.
    pub fn advance(
        &mut self,
        aux: &mut impl Flash,
        row: &Pending,
        accepted: bool,
    ) -> Result<bool, Error> {
        let mut blank = None;
        let mut block = [0; 320];
        for off in (0..RECEIPTS).step_by(320) {
            aux.read(off, &mut block)?;
            for (i, slot) in block.chunks_exact(40).enumerate() {
                if slot == row.receipt {
                    self.index += 1;
                    return Ok(true);
                }
                if slot == [255; 40] && blank.is_none() {
                    blank = Some(off + i as u32 * 40);
                }
            }
        }
        if accepted {
            aux.program(blank.ok_or(Error::Full)?, &row.receipt)?;
            self.index += 1;
        }
        Ok(accepted)
    }
}
