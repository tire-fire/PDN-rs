//! ESP32-S3 game wire format.
use super::game::Draw;
use crate::shared::transport::{Frame, Mac, Packet};
// The match ID handshake has no boost. Legacy peers send zero.
pub const DRAW_RECEIPTS: u32 = 0x80000000;
pub type Id = [u8; 37];
pub fn id(mut bytes: [u8; 16]) -> Id {
    bytes[6] = (bytes[6] & 15) | 64;
    bytes[8] = (bytes[8] & 63) | 128;
    let mut s = [0; 37];
    let mut i = 0;
    for b in bytes {
        if matches!(i, 8 | 13 | 18 | 23) {
            s[i] = b'-';
            i += 1
        }
        for n in [b >> 4, b & 15] {
            s[i] = b"0123456789abcdef"[n as usize];
            i += 1
        }
    }
    s
}
#[derive(Copy, Clone, Debug)]
pub struct Profile {
    pub number: u16,
    pub hunter: bool,
}
impl Profile {
    pub fn digits(self) -> [u8; 4] {
        let mut n = self.number;
        let mut out = [0; 4];
        for x in out.iter_mut().rev() {
            *x = b'0' + (n % 10) as u8;
            n /= 10;
        }
        out
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Message {
    Profile(Profile, u8),
    Fdn,
    Match(Id, bool, i32, Draw),
}
impl Message {
    pub fn parse(b: &[u8]) -> Option<(u8, Self)> {
        match (b.first()?, b.len()) {
            (15, 31) if b[5] < 2 => Some((
                b[1],
                Self::Profile(
                    Profile {
                        number: u16::from_le_bytes([b[3], b[4]]),
                        hunter: b[5] == 1,
                    },
                    b[2],
                ),
            )),
            (26, 11) => Some((b[1], Self::Fdn)),
            (1, 57) if b[37] == 0 && b[1] != 0 && b[43] < 2 => {
                let cmd = i32::from_le_bytes(b[52..56].try_into().ok()?);
                let raw = i32::from_le_bytes(b[44..48].try_into().ok()?);
                if !(6..=11).contains(&cmd) || raw < 0 {
                    return None;
                }
                Some((
                    b[56],
                    Self::Match(
                        b[1..38].try_into().ok()?,
                        b[43] == 1,
                        cmd,
                        Draw {
                            raw,
                            boost: u32::from_le_bytes(b[48..52].try_into().ok()?),
                            never: cmd == 10,
                        },
                    ),
                ))
            }
            _ => None,
        }
    }
}
impl<const N: usize> Packet<N> {
    pub(crate) fn identity(&mut self, id: [u8; 4]) {
        if self.data().len() == 57 && self.data()[0] == 1 {
            self.data_mut()[38..42].copy_from_slice(&id)
        }
    }
    pub(crate) fn profile_bytes(&mut self, p: [u8; 28]) {
        if self.data().len() == 31 && self.data()[0] == 15 {
            self.data_mut()[3..31].copy_from_slice(&p)
        }
    }
}
impl Frame {
    pub fn profile(to: Mac, p: Profile, role: u8, seq: u8) -> Self {
        let mut b = [0; 57];
        b[0] = 15;
        b[1] = seq;
        b[2] = role;
        b[3..5].copy_from_slice(&p.number.to_le_bytes());
        b[5] = p.hunter as u8;
        b[15..19].copy_from_slice(&p.digits());
        Self::raw(to, &b[..31])
    }
    pub fn command(to: Mac, p: Profile, id: Id, cmd: i32, d: Option<Draw>, seq: u8) -> Self {
        let mut b = [0; 57];
        b[0] = 1;
        b[1..38].copy_from_slice(&id);
        b[38..42].copy_from_slice(&p.digits());
        b[43] = p.hunter as u8;
        if let Some(d) = d {
            b[44..48].copy_from_slice(&d.raw.to_le_bytes());
            b[48..52].copy_from_slice(&d.boost.to_le_bytes());
        }
        if matches!(cmd, 6 | 7) {
            b[48..52].copy_from_slice(&DRAW_RECEIPTS.to_le_bytes());
        }
        b[52..56].copy_from_slice(&cmd.to_le_bytes());
        b[56] = seq;
        Self::raw(to, &b)
    }
}
