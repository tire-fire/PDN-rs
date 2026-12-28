// The first five auxiliary sectors hold migration receipts. Two alternating
// sectors keep the previous ten crashes readable while starting a new page.
use crate::{
    api::crash::{Details, Record},
    shared::journal::{checksum, Error, Flash},
};
const KEEP: u32 = 10;
const SIZE: usize = 64;
fn offset(number: u32) -> u32 {
    let i = number - 1;
    crate::shared::legacy::RECEIPTS + 4096 * (i / KEEP % 2) + i % KEEP * SIZE as u32
}
fn word(b: &[u8]) -> u32 {
    u32::from_le_bytes(b[..4].try_into().unwrap())
}
fn text(b: &[u8]) -> &str {
    core::str::from_utf8(b.split(|&v| v == 0).next().unwrap_or_default()).unwrap_or_default()
}

pub struct Saved([u8; SIZE]);
impl Saved {
    fn valid(&self) -> bool {
        self.0[56..60] == *b"LOG!" && checksum(&self.0[..52]) == word(&self.0[52..])
    }

    pub fn sent(&self) -> bool {
        self.0[60..] == [0; 4]
    }

    pub fn record(&self) -> Record<'_> {
        let b = &self.0;
        Record {
            number: word(b),
            uptime_ms: word(&b[4..]),
            reset_reason: b[8],
            version: text(&b[12..20]),
            details: (b[9] != 0).then(|| Details {
                pc: word(&b[20..]),
                cause: (b[10] != 0).then(|| word(&b[24..])),
                task: text(&b[28..43]),
            }),
        }
    }
}

#[derive(Default)]
pub struct History {
    last: u32,
}

impl History {
    pub fn open(f: &mut impl Flash) -> Result<Self, Error> {
        let mut last = 0;
        for i in 1..=KEEP * 2 {
            let mut s = Saved([0; SIZE]);
            f.read(offset(i), &mut s.0)?;
            if s.valid() {
                last = last.max(word(&s.0));
            }
        }
        Ok(Self { last })
    }

    pub fn append(&mut self, f: &mut impl Flash, record: &Record<'_>) -> Result<(), Error> {
        let mut b = [0; SIZE];
        let mut n = self.last.checked_add(1).ok_or(Error::Full)?;
        loop {
            let pos = offset(n);
            if pos % 4096 == 0 {
                f.erase(pos, 4096)?;
                break;
            }
            f.read(pos, &mut b)?;
            if b == [255; SIZE] {
                break;
            }
            // Skip an interrupted write without erasing adjacent good records.
            n = n.checked_add(1).ok_or(Error::Full)?;
        }
        b.fill(0);
        b[..4].copy_from_slice(&n.to_le_bytes());
        b[4..8].copy_from_slice(&record.uptime_ms.to_le_bytes());
        b[8] = record.reset_reason;
        let len = record.version.len().min(8);
        b[12..12 + len].copy_from_slice(&record.version.as_bytes()[..len]);
        if let Some(d) = record.details {
            b[9] = 1;
            b[10] = u8::from(d.cause.is_some());
            b[20..24].copy_from_slice(&d.pc.to_le_bytes());
            b[24..28].copy_from_slice(&d.cause.unwrap_or_default().to_le_bytes());
            let len = d.task.len().min(15);
            b[28..28 + len].copy_from_slice(&d.task.as_bytes()[..len]);
        }
        let crc = checksum(&b[..52]);
        b[52..56].copy_from_slice(&crc.to_le_bytes());
        f.program(offset(n), &b[..56])?;
        f.program(offset(n) + 56, b"LOG!")?;
        self.last = n;
        Ok(())
    }

    pub fn numbers(&self) -> core::ops::RangeInclusive<u32> {
        self.last.saturating_sub(KEEP - 1).max(1)..=self.last
    }

    pub fn get(&self, f: &mut impl Flash, n: u32) -> Result<Option<Saved>, Error> {
        if !self.numbers().contains(&n) {
            return Ok(None);
        }
        let mut s = Saved([0; SIZE]);
        f.read(offset(n), &mut s.0)?;
        Ok((s.valid() && word(&s.0) == n).then_some(s))
    }

    pub fn pending(&self, f: &mut impl Flash) -> Result<Option<Saved>, Error> {
        for n in self.numbers() {
            if let Some(s) = self.get(f, n)? {
                if !s.sent() {
                    return Ok(Some(s));
                }
            }
        }
        Ok(None)
    }

    pub fn ack(&self, f: &mut impl Flash, number: u32) -> Result<(), Error> {
        self.get(f, number)?.ok_or(Error::Range)?;
        f.program(offset(number) + 60, &[0; 4])
    }
}

#[derive(Default)]
pub struct Command(usize);
impl Command {
    pub fn feed(&mut self, byte: u8) -> bool {
        let cmd = b"CRASHLOG";
        if matches!(byte, b'\r' | b'\n') {
            return core::mem::take(&mut self.0) == cmd.len();
        }
        if cmd.get(self.0) == Some(&byte.to_ascii_uppercase()) {
            self.0 += 1;
        } else {
            self.0 = cmd.len() + 1;
        }
        false
    }
}
