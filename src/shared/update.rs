// Frozen PktType::kFirmwareUpdate transport. Offsets are relative to one slot.
// Metadata must be provisioned independently of received packets. The ELF ID
// identifies a transfer only. Authorization is over all bytes including signature.
use super::journal::{Error, Flash};
pub const CHUNK: usize = 1400;
pub const FRAME: usize = CHUNK + 39;
pub const SLOT: u32 = 0x3e0000;
const BLOCK: u32 = 4096;
const WORDS: usize = (SLOT as usize).div_ceil(CHUNK * 32);
type Result<T> = core::result::Result<T, Error>;
struct Image {
    id: [u8; 32],
    length: u32,
    chunks: u16,
}
impl Image {
    fn new(id: [u8; 32], length: u32) -> Result<Self> {
        if !(2 * BLOCK..=SLOT).contains(&length)
            || length % BLOCK != 0
            || id == [0; 32]
            || id == [255; 32]
        {
            return Err(Error::Range);
        }
        Ok(Self {
            id,
            length,
            chunks: length.div_ceil(CHUNK as u32) as u16,
        })
    }
    fn len(&self, index: u16) -> usize {
        CHUNK.min(self.length as usize - index as usize * CHUNK)
    }
}
pub struct Seed {
    image: Image,
    index: u16,
    passes: u8,
    beacon: u32,
}
impl Seed {
    pub fn new(now: u32, id: [u8; 32], length: u32) -> Result<Self> {
        Ok(Self {
            image: Image::new(id, length)?,
            index: 0,
            passes: 3,
            beacon: now,
        })
    }
    /// Invoke only when the radio can accept another broadcast.
    pub fn next(
        &mut self,
        now: u32,
        running: &mut impl Flash,
        out: &mut [u8; FRAME],
    ) -> Result<usize> {
        if self.passes == 0 {
            return Ok(0);
        }
        let beacon = now.wrapping_sub(self.beacon) > 1000;
        let i = if beacon { 0 } else { self.index };
        let n = self.image.len(i);
        out[0] = 16;
        out[1..33].copy_from_slice(&self.image.id);
        out[33..37].copy_from_slice(&self.image.length.to_le_bytes());
        out[37..39].copy_from_slice(&i.to_le_bytes());
        running.read(i as u32 * CHUNK as u32, &mut out[39..39 + n])?;
        if beacon {
            self.beacon = now;
        } else {
            self.index += 1;
            if self.index == self.image.chunks {
                self.index = 0;
                self.passes -= 1;
            }
        }
        Ok(39 + n)
    }
}

/// Lexicographic UTC order of the ESP application descriptor fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct BuildTime(u16, u16, u16, u16, u16, u16);

impl BuildTime {
    pub fn parse(date: &[u8], time: &[u8]) -> Option<Self> {
        fn number(bytes: &[u8]) -> Option<u16> {
            bytes
                .iter()
                .all(u8::is_ascii_digit)
                .then(|| core::str::from_utf8(bytes).ok()?.parse().ok())?
        }
        // IDF uses __DATE__ (including space-padded days), esp-rs defaults to ISO.
        let (year, month, day) = match date {
            [_, _, _, b' ', _, _, b' ', _, _, _, _] => {
                let month = b"JanFebMarAprMayJunJulAugSepOctNovDec"
                    .chunks_exact(3)
                    .position(|m| m == &date[..3])? as u16
                    + 1;
                let d = &date[4..6];
                (
                    number(&date[7..])?,
                    month,
                    number(d.strip_prefix(b" ").unwrap_or(d))?,
                )
            }
            [_, _, _, _, b'-', _, _, b'-', _, _] => (
                number(&date[..4])?,
                number(&date[5..7])?,
                number(&date[8..])?,
            ),
            _ => return None,
        };
        let days = match month {
            2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            1..=12 => 31,
            _ => return None,
        };
        if year == 0 || day == 0 || day > days || !matches!(time, [_, _, b':', _, _, b':', _, _]) {
            return None;
        }
        let (h, m, s) = (
            number(&time[..2])?,
            number(&time[3..5])?,
            number(&time[6..])?,
        );
        (h < 24 && m < 60 && s < 60).then_some(Self(year, month, day, h, m, s))
    }

    fn from_header(data: &[u8]) -> Option<Self> {
        fn field(bytes: &[u8]) -> Option<&[u8]> {
            Some(&bytes[..bytes.iter().position(|&b| b == 0)?])
        }
        Self::parse(field(data.get(128..144)?)?, field(data.get(112..128)?)?)
    }
}

pub struct Receiver {
    running: BuildTime,
    image: Image,
    first: [u8; CHUNK],
    written: [u32; WORDS],
    count: u16,
    last: u32,
    stopped: bool,
}
impl Receiver {
    pub fn new(
        expected_elf_id: [u8; 32],
        expected_length: u32,
        running: BuildTime,
    ) -> Result<Self> {
        Ok(Self {
            image: Image::new(expected_elf_id, expected_length)?,
            running,
            first: [0; CHUNK],
            written: [0; WORDS],
            count: 0,
            last: 0,
            stopped: false,
        })
    }
    pub fn ready(&self) -> bool {
        !self.stopped && self.count == self.image.chunks
    }
    pub fn progress(&self) -> (u16, u16) {
        (self.count, self.image.chunks)
    }
    /// This receiver is pinned to one image. Ignore subsequent passes until
    /// the sender goes quiet, then allow a fresh attempt.
    pub fn refuse(&mut self, now: u32) {
        self.stopped = true;
        self.last = now;
        self.count = 0;
    }
    pub fn tick(&mut self, now: u32) {
        if self.count < self.image.chunks
            && (self.stopped || self.count != 0)
            && now.wrapping_sub(self.last) > 5000
        {
            self.stopped = false;
            self.count = 0;
            self.written.fill(0);
        }
    }
    /// Pass only a bounded, inactive app slot. Recreating the receiver discards
    /// progress without making a partial image bootable.
    pub fn receive(&mut self, now: u32, wire: &[u8], inactive: &mut impl Flash) -> Result<bool> {
        self.tick(now);
        if self.ready()
            || wire.len() <= 39
            || wire[0] != 16
            || wire[1..33] != self.image.id
            || wire[33..37] != self.image.length.to_le_bytes()
        {
            return Ok(false);
        }
        let index = u16::from_le_bytes([wire[37], wire[38]]);
        let data = &wire[39..];
        if index >= self.image.chunks || data.len() != self.image.len(index) {
            return Ok(false);
        }
        if self.stopped || self.count != 0 {
            // Duplicates still prove this broadcast is active.
            self.last = now;
        }
        if self.stopped {
            return Ok(false);
        }
        let word = index as usize / 32;
        let bit = 1u32 << (index % 32);
        if self.written[word] & bit != 0 {
            return Ok(false);
        }
        if index == 0 {
            // ESP image header + first segment header + esp_app_desc_t.
            if data[0] != 0xe9
                || data[32..36] != 0xabcd5432u32.to_le_bytes()
                || data[176..208] != self.image.id
                || BuildTime::from_header(data).is_none_or(|stamp| stamp <= self.running)
            {
                return Ok(false);
            }
            inactive.erase(0, self.image.length)?;
            self.first.copy_from_slice(data);
        } else {
            if self.count == 0 {
                return Ok(false);
            }
            inactive.program(index as u32 * CHUNK as u32, data)?;
        }
        self.last = now;
        self.count += 1;
        self.written[word] |= bit;
        Ok(self.ready())
    }
    /// The callback must check the full transfer pin and the signature over the
    /// payload preceding the signature sector. Staging does not select a boot slot.
    pub fn verify_and_stage(
        &mut self,
        inactive: &mut impl Flash,
        mut verify: impl FnMut(&[u8], bool) -> bool,
    ) -> Result<bool> {
        if !self.ready() {
            return Ok(false);
        }
        self.stopped = true;
        if !verify(&self.first, false) {
            return Ok(false);
        }
        let mut scratch = [0; 256];
        let mut offset = CHUNK as u32;
        while offset < self.image.length {
            let n = scratch.len().min((self.image.length - offset) as usize);
            inactive.read(offset, &mut scratch[..n])?;
            offset += n as u32;
            if !verify(&scratch[..n], offset == self.image.length) {
                return Ok(false);
            }
        }
        // Program the magic word last. Check the rest of chunk zero before exposing it.
        inactive.program(4, &self.first[4..])?;
        for (i, chunk) in self.first[4..].chunks(256).enumerate() {
            inactive.read(4 + 256 * i as u32, &mut scratch[..chunk.len()])?;
            if &scratch[..chunk.len()] != chunk {
                return Err(Error::Corrupt);
            }
        }
        inactive.program(0, &self.first[..4])?;
        Ok(true)
    }
}

/// Read segment headers only from the running partition. The last sector of a
/// signed ESP-IDF image is the Secure Boot V2 signature sector.
pub fn running_image(f: &mut impl Flash) -> Result<([u8; 32], u32)> {
    let mut hdr = [0; 208];
    f.read(0, &mut hdr)?;
    if hdr[0] != 0xe9
        || !(1..=16).contains(&hdr[1])
        || hdr[32..36] != 0xabcd5432u32.to_le_bytes()
        || hdr[23] > 1
    {
        return Err(Error::Corrupt);
    }
    let mut off = 24u32;
    for _ in 0..hdr[1] {
        let mut b = [0; 8];
        if off > SLOT - 8 {
            return Err(Error::Range);
        }
        f.read(off, &mut b)?;
        let len = u32::from_le_bytes(b[4..].try_into().unwrap());
        if len % 4 != 0 || len > SLOT - 8 - off {
            return Err(Error::Range);
        }
        off += 8 + len;
    }
    let signed = ((off + 1).next_multiple_of(16) + 32 * hdr[23] as u32).next_multiple_of(BLOCK);
    if signed > SLOT - BLOCK {
        return Err(Error::Range);
    }
    let mut signature = [0; 4];
    f.read(signed, &mut signature)?;
    if signature[..2] != [0xe7, 2] {
        return Err(Error::Corrupt);
    }
    let id = hdr[176..208].try_into().unwrap();
    let img = Image::new(id, signed + BLOCK)?;
    Ok((img.id, img.length))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootMode {
    Standalone,
    Normal,
    Trial,
    Recovery,
}
impl BootMode {
    pub fn from_metadata(has_ota: bool, pending: Option<bool>) -> Self {
        match (has_ota, pending) {
            (false, _) => Self::Standalone,
            (true, Some(false)) => Self::Normal,
            (true, Some(true)) => Self::Trial,
            (true, None) => Self::Recovery,
        }
    }
}
/// The ESP-IDF sequence-to-slot mapping depends on the actual OTA slot count.
pub fn supported_slots(count: usize, active: u8, offset: u32, len: u32) -> bool {
    count == 2 && len == SLOT && matches!((active, offset), (0x10, 0x10000) | (0x11, 0x3f0000))
}
pub fn trial_ready(start: u32, now: u32) -> bool {
    now.wrapping_sub(start) > 10_000
}

/// ESP-IDF ota_select_entry_t. Keep the prior boot record intact. Publish
/// both sequence and NEW state in the other sector before its CRC is valid.
pub fn select_trial(f: &mut impl Flash, running: u8) -> Result<()> {
    if running > 1 {
        return Err(Error::Range);
    }
    let mut best = None;
    for sector in [0, BLOCK] {
        let mut entry = [0; 32];
        f.read(sector, &mut entry)?;
        let seq = u32::from_le_bytes(entry[..4].try_into().unwrap());
        let state = u32::from_le_bytes(entry[24..28].try_into().unwrap());
        if seq == 0
            || seq == u32::MAX
            || entry[28..] != ota_crc(seq).to_le_bytes()
            || matches!(state, 3 | 4)
        {
            continue;
        }
        if best.is_none_or(|(s, _, _)| seq > s) {
            best = Some((seq, sector, state))
        }
    }
    let (next, target) = match best {
        Some((seq, sector, 2 | u32::MAX)) if (seq - 1) % 2 == u32::from(running) => {
            (seq + 1, BLOCK - sector)
        }
        None if running == 0 => (2, 0),
        _ => return Err(Error::Corrupt),
    };
    if next == u32::MAX {
        return Err(Error::Range);
    }
    let mut entry = [255; 32];
    entry[..4].copy_from_slice(&next.to_le_bytes());
    entry[24..28].fill(0);
    entry[28..].copy_from_slice(&ota_crc(next).to_le_bytes());
    f.erase(target, BLOCK)?;
    f.program(target + 4, &entry[4..])?;
    f.program(target, &entry[..4])?;
    let mut check = [0; 32];
    f.read(target, &mut check)?;
    if check != entry {
        return Err(Error::Corrupt);
    }
    Ok(())
}
fn ota_crc(seq: u32) -> u32 {
    let mut crc = seq;
    for _ in 0..32 {
        crc = (crc >> 1) ^ if crc & 1 != 0 { 0xedb88320 } else { 0 };
    }
    !crc
}
