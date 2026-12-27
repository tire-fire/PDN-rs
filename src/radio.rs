// ESP32-S3 wire ABI. Host C++ long is 64 bits, target long is 32.
use crate::game::Draw;
pub type Mac = [u8; 6];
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
/// ESP-NOW v2 head transfers include the one-byte type and 770-byte body.
/// Keep the common retry slots compact even when long messages are enabled.
pub const MAX_FRAME: usize = 1470;
pub const CHANNEL: u8 = 6;
pub const PEER_LIMIT: i32 = 20;
pub type Frame = Packet<MAX_FRAME>;
#[derive(Clone, Copy)]
pub struct Packet<const N: usize> {
    pub to: Mac,
    b: [u8; N],
    len: u16,
}
impl<const N: usize> Packet<N> {
    pub(crate) fn identity(&mut self, id: [u8; 4]) {
        if self.len == 57 && self.b[0] == 1 {
            self.b[38..42].copy_from_slice(&id)
        }
    }
    pub(crate) fn profile_bytes(&mut self, p: [u8; 28]) {
        if self.len == 31 && self.b[0] == 15 {
            self.b[3..31].copy_from_slice(&p)
        }
    }
    pub fn data(&self) -> &[u8] {
        &self.b[..self.len as usize]
    }
    pub fn try_raw(to: Mac, bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() || bytes.len() > N.min(MAX_FRAME) {
            return None;
        }
        Some(Self::raw(to, bytes))
    }
    // Internal fixed-width encoders use statically bounded layouts.
    pub(crate) fn raw(to: Mac, bytes: &[u8]) -> Self {
        let mut b = [0; N];
        b[..bytes.len()].copy_from_slice(bytes);
        Self {
            to,
            b,
            len: bytes.len() as u16,
        }
    }
    pub fn expand(&self) -> Frame {
        Frame::raw(self.to, self.data())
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
#[derive(Default)]
pub struct Filter {
    entries: [Option<(Mac, u8, u32)>; 32],
    cursor: usize,
}
impl Filter {
    pub fn duplicate(&mut self, mac: Mac, seq: u8, now: u32) -> bool {
        if seq == 0 {
            return false;
        }
        if let Some((_, s, t)) = self
            .entries
            .iter_mut()
            .flatten()
            .find(|(m, _, _)| *m == mac)
        {
            if *s == seq && now.wrapping_sub(*t) <= 2000 {
                return true;
            }
            *s = seq;
            *t = now;
        } else {
            self.entries[self.cursor] = Some((mac, seq, now));
            self.cursor = (self.cursor + 1) % self.entries.len();
        }
        false
    }
}
#[derive(Clone, Copy)]
pub struct Retry<const N: usize = 57> {
    pub frame: Packet<N>,
    start: u32,
    last: u32,
    attempt: u8,
}
#[derive(PartialEq, Debug)]
pub enum Status {
    Waiting,
    Delivered,
    Abandoned,
}
impl Retry {
    pub fn try_new(frame: Frame, now: u32) -> Option<Self> {
        Some(Self::buffer(Packet::try_raw(frame.to, frame.data())?, now))
    }
    pub(crate) fn new(frame: Frame, now: u32) -> Self {
        Self::buffer(Packet::raw(frame.to, frame.data()), now)
    }
}
impl<const N: usize> Retry<N> {
    pub fn buffer(frame: Packet<N>, now: u32) -> Self {
        Self {
            frame,
            start: now,
            last: now,
            attempt: 0,
        }
    }
    pub(crate) fn matches(&self, now: u32, to: Mac, bytes: &[u8]) -> bool {
        now.wrapping_sub(self.start) <= 1500 && self.frame.to == to && self.frame.data() == bytes
    }
    pub fn poll(&mut self, now: u32, send: &mut impl FnMut(&Frame) -> bool) -> Status {
        if now.wrapping_sub(self.start) > 1500 {
            return Status::Abandoned;
        }
        if self.attempt > 0 && now.wrapping_sub(self.last) <= 100 << (self.attempt - 1) {
            return Status::Waiting;
        }
        self.last = now;
        self.attempt += 1;
        if send(&self.frame.expand()) {
            Status::Delivered
        } else {
            Status::Waiting
        }
    }
}

/// ESP-Radio 1.0.0-rc.0 holds 10 frames in its deferred FIFO (14,700 B
/// maximum). Also bound bytes dispatched if callbacks refill during a tick.
pub const RX_BUDGET: usize = 16_384;
#[derive(Default)]
pub struct Reception {
    peers: [Option<(Mac, i32)>; 32],
    used: usize,
    pub last: Option<i32>,
    pub dropped: u32,
}
impl Reception {
    pub fn begin_tick(&mut self) {
        self.used = 0;
    }
    pub fn accept(&mut self, peer: Mac, rssi: i32, len: usize) -> bool {
        if !(1..=MAX_FRAME).contains(&len) || self.used + len > RX_BUDGET {
            self.dropped = self.dropped.saturating_add(1);
            return false;
        }
        self.used += len;
        self.last = Some(rssi);
        let end = self
            .peers
            .iter()
            .position(|slot| slot.is_none_or(|(id, _)| id == peer))
            .unwrap_or(self.peers.len() - 1);
        self.peers[..=end].rotate_right(1);
        self.peers[0] = Some((peer, rssi));
        true
    }
    pub fn rssi(&self, peer: Mac) -> Option<i32> {
        self.peers
            .iter()
            .flatten()
            .find(|(id, _)| *id == peer)
            .map(|(_, v)| *v)
    }
}
