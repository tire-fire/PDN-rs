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
    s[..36].copy_from_slice(&crate::api::uuid_text(bytes));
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
pub enum MatchCommand {
    Offer { receipts: bool },
    Accept { receipts: bool },
    Reject,
    Result(Draw),
    Receipt,
}
impl MatchCommand {
    pub fn code(self) -> i32 {
        match self {
            Self::Offer { .. } => 6,
            Self::Accept { .. } => 7,
            Self::Reject => 8,
            Self::Result(d) if d.never => 10,
            Self::Result(_) => 9,
            Self::Receipt => 11,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Message {
    Profile(Profile, u8),
    Fdn,
    Match(Id, bool, [u8; 4], MatchCommand),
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
                if raw < 0 {
                    return None;
                }
                let boost = u32::from_le_bytes(b[48..52].try_into().ok()?);
                let receipts = boost == DRAW_RECEIPTS;
                let command = match cmd {
                    6 => MatchCommand::Offer { receipts },
                    7 => MatchCommand::Accept { receipts },
                    8 => MatchCommand::Reject,
                    9 | 10 => MatchCommand::Result(Draw {
                        raw,
                        boost,
                        never: cmd == 10,
                    }),
                    11 => MatchCommand::Receipt,
                    _ => return None,
                };
                Some((
                    b[56],
                    Self::Match(
                        b[1..38].try_into().ok()?,
                        b[43] == 1,
                        b[38..42].try_into().ok()?,
                        command,
                    ),
                ))
            }
            _ => None,
        }
    }
}
impl<const N: usize> Packet<N> {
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
    pub fn command(
        to: Mac,
        player: [u8; 4],
        hunter: bool,
        id: Id,
        cmd: MatchCommand,
        seq: u8,
    ) -> Self {
        let mut b = [0; 57];
        b[0] = 1;
        b[1..38].copy_from_slice(&id);
        b[38..42].copy_from_slice(&player);
        b[43] = hunter as u8;
        match cmd {
            MatchCommand::Result(d) => {
                b[44..48].copy_from_slice(&d.raw.to_le_bytes());
                b[48..52].copy_from_slice(&d.boost.to_le_bytes());
            }
            MatchCommand::Offer { receipts: true } | MatchCommand::Accept { receipts: true } => {
                b[48..52].copy_from_slice(&DRAW_RECEIPTS.to_le_bytes());
            }
            _ => {}
        }
        b[52..56].copy_from_slice(&cmd.code().to_le_bytes());
        b[56] = seq;
        Self::raw(to, &b)
    }
}
