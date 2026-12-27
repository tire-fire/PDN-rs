// Each bank starts with a committed generation. Compaction writes its header
// last so the previous complete bank stays authoritative after interruption.
pub const BANK: u32 = 48 * 1024;
pub const SIZE: u32 = 2 * BANK;
const ROW: u32 = 80;
pub const LIMIT: usize = 255;
pub type Entry = [u8; 72];
pub trait Flash {
    fn read(&mut self, offset: u32, b: &mut [u8]) -> Result<(), Error>;
    fn program(&mut self, offset: u32, b: &[u8]) -> Result<(), Error>;
    fn erase(&mut self, offset: u32, len: u32) -> Result<(), Error>;
}
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Error {
    Io,
    Corrupt,
    Full,
    Range,
    Owner,
}
fn checksum(b: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &v in b {
        crc ^= v as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ if crc & 1 != 0 { 0xedb88320 } else { 0 }
        }
    }
    !crc
}
fn write(f: &mut impl Flash, off: u32, e: &Entry) -> Result<(), Error> {
    let mut buf = [0; 76];
    buf[..72].copy_from_slice(e);
    buf[72..].copy_from_slice(&checksum(e).to_le_bytes());
    f.program(off, &buf)?;
    f.program(off + 76, b"PDN!")
}
fn read(f: &mut impl Flash, off: u32) -> Result<Option<Entry>, Error> {
    let mut b = [0; 80];
    f.read(off, &mut b)?;
    if &b[76..] != b"PDN!" {
        return Ok(None);
    }
    if b[72..76] != checksum(&b[..72]).to_le_bytes() {
        return Err(Error::Corrupt);
    }
    Ok(Some(b[..72].try_into().unwrap()))
}
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub wins: u32,
    pub losses: u32,
    pub streak: u32,
}
impl Stats {
    pub fn store(self, e: &mut Entry) {
        for (i, n) in [self.wins, self.losses, self.streak].iter().enumerate() {
            e[60 + 4 * i..64 + 4 * i].copy_from_slice(&n.to_le_bytes())
        }
    }
    fn load(e: &Entry) -> Self {
        let n = |i: usize| u32::from_le_bytes(e[i..i + 4].try_into().unwrap());
        Self {
            wins: n(60),
            losses: n(64),
            streak: n(68),
        }
    }
}
pub struct Journal {
    bank: u32,
    generation: u32,
    next: u32,
    slots: [u16; LIMIT],
    len: usize,
    owner: [u8; 16],
    pub stats: Stats,
}
impl Journal {
    fn header(&self, generation: u32) -> Entry {
        let mut h = [0; 72];
        h[..4].copy_from_slice(b"PDN1");
        h[4..8].copy_from_slice(&generation.to_le_bytes());
        h[8..24].copy_from_slice(&self.owner);
        self.stats.store(&mut h);
        h
    }
    pub fn open(f: &mut impl Flash, owner: [u8; 16]) -> Result<Self, Error> {
        let mut s = Self {
            bank: 0,
            generation: 0,
            next: ROW,
            slots: [0; LIMIT],
            len: 0,
            owner,
            stats: Stats::default(),
        };
        let mut chosen = None;
        for bank in [0, BANK] {
            let header = match read(f, bank) {
                Err(Error::Corrupt) => {
                    // An interrupted erase starts at the bank boundary. Do
                    // not treat damage to an intact header as an old bank.
                    let mut magic = [0; 4];
                    f.read(bank, &mut magic)?;
                    if magic[0] != 255 {
                        return Err(Error::Corrupt);
                    }
                    continue;
                }
                other => other?,
            };
            if let Some(h) = header {
                if &h[..4] != b"PDN1" {
                    return Err(Error::Corrupt);
                }
                let v = u32::from_le_bytes(h[4..8].try_into().unwrap());
                if chosen.is_none() || (v.wrapping_sub(s.generation) as i32) > 0 {
                    s.bank = bank;
                    s.generation = v;
                    chosen = Some(h)
                }
            }
        }
        let Some(h) = chosen else {
            // Resume a torn first header only if it is an exact prefix
            // of this owner's initial metadata and all other space is erased.
            let h = s.header(0);
            let mut init = [0; 80];
            init[..72].copy_from_slice(&h);
            init[72..76].copy_from_slice(&checksum(&h).to_le_bytes());
            init[76..].copy_from_slice(b"PDN!");
            let mut buf = [0; 256];
            let mut partial = false;
            for off in (0..SIZE).step_by(256) {
                f.read(off, &mut buf)?;
                if off == 0 {
                    let n = buf[..80]
                        .iter()
                        .rposition(|&b| b != 255)
                        .map_or(0, |i| i + 1);
                    if buf[..n] != init[..n] {
                        return Err(Error::Corrupt);
                    }
                    partial = n > 0;
                    buf[..80].fill(255);
                }
                if buf.iter().any(|&b| b != 255) {
                    return Err(Error::Corrupt);
                }
            }
            if partial {
                f.erase(0, 4096)?;
            }
            write(f, 0, &s.header(0))?;
            return Ok(s);
        };
        s.stats = Stats::load(&h);
        for idx in 1..BANK / ROW {
            let off = s.bank + idx * ROW;
            let mut b = [0; 80];
            f.read(off, &mut b)?;
            if b == [255; 80] {
                continue;
            }
            s.next = (idx + 1) * ROW;
            if let Some(e) = read(f, off)? {
                if s.len == LIMIT {
                    return Err(Error::Corrupt);
                }
                s.slots[s.len] = (idx * ROW) as u16;
                s.len += 1;
                s.stats = Stats::load(&e);
            }
        }
        if h[8..24] != owner {
            if s.len != 0 {
                return Err(Error::Owner);
            }
            s.stats = Stats::default();
            s.ack(f, 0)?;
        }
        Ok(s)
    }
    pub fn count(&self) -> usize {
        self.len
    }
    pub fn get(&self, f: &mut impl Flash, index: usize) -> Result<Entry, Error> {
        if index >= self.len {
            return Err(Error::Range);
        }
        read(f, self.bank + self.slots[index] as u32)?.ok_or(Error::Corrupt)
    }
    pub fn append(&mut self, f: &mut impl Flash, e: &Entry) -> Result<bool, Error> {
        for i in 0..self.len {
            if self.get(f, i)?[..37] == e[..37] {
                return Ok(false);
            }
        }
        if self.len == LIMIT {
            return Err(Error::Full);
        }
        if self.next + ROW > BANK {
            self.ack(f, 0)?
        }
        let off = self.next;
        self.next += ROW;
        write(f, self.bank + off, e)?;
        self.slots[self.len] = off as u16;
        self.len += 1;
        self.stats = Stats::load(e);
        Ok(true)
    }
    pub fn ack(&mut self, f: &mut impl Flash, n: usize) -> Result<(), Error> {
        if n > self.len {
            return Err(Error::Range);
        }
        let dest = BANK - self.bank;
        f.erase(dest, BANK)?;
        for i in n..self.len {
            let e = self.get(f, i)?;
            write(f, dest + ROW * (1 + (i - n) as u32), &e)?
        }
        let generation = self.generation.wrapping_add(1);
        write(f, dest, &self.header(generation))?;
        self.len -= n;
        self.bank = dest;
        self.generation = generation;
        self.next = (1 + self.len as u32) * ROW;
        for i in 0..self.len {
            self.slots[i] = (ROW * (1 + i as u32)) as u16
        }
        Ok(())
    }
}
impl crate::server::Legacy {
    pub fn pack(&self, stats: Stats) -> Entry {
        let mut b = [0; 72];
        b[..37].copy_from_slice(&self.id);
        b[37..41].copy_from_slice(&self.hunter);
        b[41..45].copy_from_slice(&self.bounty);
        b[45] = self.hunter_won as u8;
        b[46..50].copy_from_slice(&self.hunter_ms.to_le_bytes());
        b[50..54].copy_from_slice(&self.bounty_ms.to_le_bytes());
        stats.store(&mut b);
        b
    }
    pub fn unpack(b: Entry) -> Self {
        Self {
            id: b[..37].try_into().unwrap(),
            hunter: b[37..41].try_into().unwrap(),
            bounty: b[41..45].try_into().unwrap(),
            hunter_won: b[45] != 0,
            hunter_ms: i32::from_le_bytes(b[46..50].try_into().unwrap()),
            bounty_ms: i32::from_le_bytes(b[50..54].try_into().unwrap()),
        }
    }
}
