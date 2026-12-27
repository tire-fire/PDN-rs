//! Metadata-only reset reporting. No stack, register dump or arbitrary RAM.
use crate::server::{http, Buffer, Error};
pub const MAX_ENCODED_SIZE: usize = 92;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Details<'a> {
    pub pc: u32,
    pub cause: Option<u32>,
    pub task: &'a str,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Record<'a> {
    pub number: u32,
    pub uptime_ms: u32,
    pub reset_reason: u8,
    pub version: &'a str,
    pub details: Option<Details<'a>>,
}
/// Convert ESP32-S3 hardware reset codes to ESP-IDF 5.5.3 esp_reset_reason_t.
/// A software reset alone does not establish a panic. Uptime must refer to
/// the previous boot, with zero used when no saved timestamp is available.
pub fn from_s3(raw: u8, number: u32, uptime_ms: u32, version: &str) -> Option<Record<'_>> {
    let reset_reason = match raw {
        7 => 6,                     // MWDT0, task watchdog
        8 => 5,                     // MWDT1, interrupt watchdog
        9 | 11 | 13 | 16..=18 => 7, // other watchdogs
        15 => 9,                    // brownout
        _ => return None,
    };
    Some(Record {
        number,
        uptime_ms,
        version,
        reset_reason,
        details: None,
    })
}
fn clipped(s: &str, max: usize) -> Result<&[u8], Error> {
    let s = s.split('\0').next().unwrap_or_default();
    let bytes = &s.as_bytes()[..s.len().min(max)];
    if !bytes.iter().all(|v| matches!(v, 32..=126)) {
        return Err(Error::Invalid);
    }
    Ok(bytes)
}
pub fn encode(record: &Record<'_>, mac: Option<[u8; 6]>, out: &mut [u8]) -> Result<usize, Error> {
    let mut w = Buffer { out, used: 0 };
    if let Some(mac) = mac {
        let mut s = [b':'; 17];
        for (i, v) in mac.into_iter().enumerate() {
            s[i * 3] = b"0123456789abcdef"[(v >> 4) as usize];
            s[i * 3 + 1] = b"0123456789abcdef"[(v & 15) as usize];
        }
        w.bytes(1, &s)?;
    }
    w.number(2, record.number.into())?;
    w.number(3, record.uptime_ms.into())?;
    let hash = clipped(record.version, 8)?;
    if !hash.is_empty() {
        w.bytes(4, hash)?;
    }
    w.number(5, record.reset_reason.into())?;
    if let Some(d) = record.details {
        w.push(&[6 * 8 + 5])?;
        w.push(&d.pc.to_le_bytes())?;
        if let Some(c) = d.cause {
            w.number(7, c.into())?;
        }
        w.bytes(8, clipped(d.task, 15)?)?;
    }
    Ok(w.used)
}
pub fn request(
    base: &str,
    record: &Record<'_>,
    mac: [u8; 6],
    out: &mut [u8],
) -> Result<usize, Error> {
    let mut buf = [0; MAX_ENCODED_SIZE];
    let n = encode(record, Some(mac), &mut buf)?;
    http(
        base,
        "POST",
        "/device-logs",
        "Content-Type: application/protobuf",
        &buf[..n],
        out,
    )
}

/// Retain diagnostic fields only. A torn write or unrelated reset must not
/// turn a normal software restart into a panic report.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Fault {
    pub pc: u32,
    pub cause: u32,
    pub task: [u8; 16],
    pub uptime: u32,
    pub check: u32,
}
impl Fault {
    fn checksum(&self) -> u32 {
        self.task.iter().fold(
            0x50444e33 ^ self.pc ^ self.cause.rotate_left(7) ^ self.uptime,
            |a, b| a.rotate_left(5) ^ u32::from(*b),
        )
    }
    pub fn capture(pc: u32, cause: Option<u32>, task: &str, uptime: u32) -> Self {
        let mut f = Self {
            pc,
            cause: cause.unwrap_or(u32::MAX),
            uptime,
            ..Default::default()
        };
        for (o, c) in f.task[..15].iter_mut().zip(task.bytes()) {
            *o = if c.is_ascii_graphic() { c } else { b'_' }
        }
        f.check = f.checksum();
        f
    }
    pub fn report(&self, raw: u8, version: &'static str) -> Option<Record<'_>> {
        if !matches!(raw, 3 | 12) || self.check != self.checksum() {
            return from_s3(raw, 0, 0, version);
        }
        Some(Record {
            number: 0,
            uptime_ms: self.uptime,
            version,
            reset_reason: 4,
            details: Some(Details {
                pc: self.pc,
                cause: (self.cause != u32::MAX).then_some(self.cause),
                task: core::str::from_utf8(&self.task)
                    .ok()?
                    .trim_end_matches('\0'),
            }),
        })
    }
}
