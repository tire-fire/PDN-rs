pub type Mac = [u8; 6];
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
    pub(crate) fn data_mut(&mut self) -> &mut [u8] {
        &mut self.b[..self.len as usize]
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
