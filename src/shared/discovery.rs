//! Both PDN jacks, driven by one owner. 0 is OUTPUT, 1 is INPUT.
//! The radio layer validates and decodes context profiles before calling context().
use super::serial::{encode, Hello, Parser};
#[path = "cable.rs"]
mod cable;
#[path = "roster.rs"]
mod roster;
type Mac = [u8; 6];
const NONE: Mac = [0; 6];
const PDN: u8 = 1;
const SILENCE: u32 = 100;
const EXCHANGE: u32 = 500;
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Phase {
    #[default]
    Idle,
    Armed,
    Connecting,
    Connected,
}
#[derive(Default)]
struct Link {
    phase: Phase,
    mac: Mac,
    kind: u8,
    profile_flag: Option<bool>,
    last: u32,
    started: u32,
    matched: bool,
    reply: bool,
    replied: Option<u32>,
}
#[derive(Default)]
struct Context {
    mac: Mac,
    kind: u8,
    profile_flag: Option<bool>,
    at: u32,
}
pub struct Discovery {
    path: Option<cable::Path>,
    roster: roster::Roster,
    me: Mac,
    links: [Link; 2],
    parsers: [Parser; 2],
    contexts: [Context; 8],
    head: Mac,
    advertised: Mac,
    upstream_ring: bool,
    latched: Option<u32>,
    sent: Option<u32>,
}
impl Discovery {
    pub fn new(mac: Mac) -> Self {
        Self {
            path: None,
            roster: roster::Roster::new(),
            me: mac,
            links: Default::default(),
            parsers: Default::default(),
            contexts: Default::default(),
            head: NONE,
            advertised: NONE,
            upstream_ring: false,
            latched: None,
            sent: None,
        }
    }
    pub fn head(&self) -> Mac {
        self.head
    }
    pub fn ring(&self) -> bool {
        self.latched.is_some() || (self.head != NONE && self.chain(0) && self.upstream_ring)
    }
    pub fn role(&self) -> u8 {
        if self.latched.is_some() {
            3
        } else if self.chain(1) {
            2
        } else if self.chain(0) {
            1
        } else {
            0
        }
    }
    fn chain(&self, j: usize) -> bool {
        self.connected(j) && self.kind(j) == PDN
    }
    pub fn connected(&self, j: usize) -> bool {
        self.links[j].phase == Phase::Connected
    }
    pub fn peer(&self, j: usize) -> Option<Mac> {
        let l = &self.links[j];
        matches!(l.phase, Phase::Connecting | Phase::Connected).then_some(l.mac)
    }
    pub fn kind(&self, j: usize) -> u8 {
        let l = &self.links[j];
        if l.matched {
            l.kind
        } else {
            0
        }
    }
    pub fn hello(&mut self, now: u32) -> Option<[u8; 19]> {
        if self.sent.is_some_and(|t| now.wrapping_sub(t) < 20) {
            return None;
        }
        self.sent = Some(now);
        let mut h = [0; 14];
        h[..6].copy_from_slice(&self.me);
        h[6] = PDN;
        h[7..13].copy_from_slice(&self.head);
        // No roster receipt can be claimed until the head acknowledges our announce.
        h[13] = (u8::from(self.ring()) << 1) | u8::from(self.confirmed());
        Some(encode(h))
    }
    pub fn reset_parser(&mut self, j: usize) {
        self.parsers[j].reset();
    }
    pub fn feed(&mut self, j: usize, now: u32, bytes: &[u8]) {
        for b in bytes {
            let mut received = None;
            self.parsers[j].feed(now, core::slice::from_ref(b), &mut |h| received = Some(h));
            if let Some(h) = received {
                self.receive(j, now, h)
            }
        }
    }
    fn lose(&mut self, j: usize) {
        if let Some(p) = &mut self.path {
            p.detach(j);
        }
        if j == 0 && self.links[j].kind == PDN {
            self.roster.departure(self.head, self.links[j].mac);
        }
        if j == 1 {
            self.roster.detached();
        }
        self.links[j] = Link::default();
        self.reset_parser(j);
        self.latched = None;
        if j == 1 {
            self.head = NONE;
            self.advertised = NONE;
            self.upstream_ring = false;
        }
    }
    fn receive(&mut self, j: usize, now: u32, h: Hello) {
        let mac: Mac = h[..6].try_into().unwrap();
        if mac == NONE || mac == self.me || !matches!(h[6], 1 | 2) {
            return;
        }
        if self.peer(j).is_some_and(|peer| peer != mac) {
            self.lose(j);
        }
        let l = &mut self.links[j];
        l.last = now;
        if matches!(l.phase, Phase::Idle | Phase::Armed) {
            l.phase = Phase::Armed;
            l.mac = mac;
            l.kind = h[6];
        }
        if l.phase == Phase::Connected && l.kind == PDN {
            if let Some(p) = &mut self.path {
                p.receive(self.me, j, h);
            }
        }
        if j == 0 {
            return;
        }
        self.upstream_ring = h[13] & 2 != 0;
        let mut claim: Mac = h[7..13].try_into().unwrap();
        if claim == NONE {
            claim = mac;
        }
        if self.path.is_some() && self.latched.is_some() && claim != self.me {
            self.upstream_ring = false;
        }
        if claim == self.me {
            if self.latched.is_some() {
                self.latched = Some(now);
            } else if self.chain(0) {
                self.latched = Some(now);
                // INPUT can finish its context exchange after our MAC returns.
                // Its pre-closure claim must not demote the elected head.
                self.advertised = NONE;
                self.head = NONE;
            }
            return;
        }
        // In a merge, a lower head takes precedence. Higher heads have to
        // outlast the evidence that our own claim is still circulating.
        if claim > self.me && self.latched.is_some_and(|t| now.wrapping_sub(t) <= 500) {
            return;
        }
        self.latched = None;
        self.advertised = claim;
        if self.chain(1) {
            self.head = claim;
        }
    }
    pub fn context(&mut self, now: u32, mac: Mac, kind: u8) {
        self.context_with_flag(now, mac, kind, None);
    }
    // Keep the caller's profile flag with the radio match through cache eviction.
    pub(crate) fn profile_flag(&self, j: usize) -> Option<bool> {
        self.links[j].profile_flag
    }
    pub(crate) fn context_with_flag(
        &mut self,
        now: u32,
        mac: Mac,
        kind: u8,
        profile_flag: Option<bool>,
    ) {
        if mac == NONE || mac == self.me || !matches!(kind, 1 | 2) {
            return;
        }
        // Radio may beat the cable, including on the other jack of a ring.
        let mut oldest = 0;
        let mut slot = None;
        for (i, c) in self.contexts.iter().enumerate() {
            if c.mac == mac && c.kind == kind {
                slot = Some(i);
                break;
            }
            if slot.is_none() && (c.mac == NONE || now.wrapping_sub(c.at) > SILENCE) {
                slot = Some(i);
            }
            if now.wrapping_sub(c.at) > now.wrapping_sub(self.contexts[oldest].at) {
                oldest = i;
            }
        }
        self.contexts[slot.unwrap_or(oldest)] = Context {
            mac,
            kind,
            at: now,
            profile_flag,
        };
        let mut connecting = false;
        for l in &mut self.links {
            if l.mac == mac && l.kind == kind {
                l.profile_flag = profile_flag;
                if l.phase == Phase::Connecting {
                    l.matched = true;
                    connecting = true;
                }
            }
        }
        if !connecting {
            for l in &mut self.links {
                if l.phase == Phase::Connected
                    && l.mac == mac
                    && l.kind == kind
                    && l.replied.is_none_or(|t| now.wrapping_sub(t) > EXCHANGE)
                {
                    l.reply = true;
                    l.replied = Some(now);
                }
            }
        }
    }
    /// Run once after each input batch. Each new peer needs our wireless
    /// context. Pending-send suppression across ticks belongs to the radio.
    pub fn tick(&mut self, now: u32) -> [Option<Mac>; 2] {
        let mut sends = [None; 2];
        // Retire expired identities even if no new peer arrives for a
        // full clock period. A later wrap must not make a stale match fresh.
        for c in &mut self.contexts {
            if c.mac != NONE && now.wrapping_sub(c.at) > SILENCE {
                c.mac = NONE;
            }
        }
        for j in 0..2 {
            let l = &mut self.links[j];
            match l.phase {
                Phase::Armed => {
                    l.phase = Phase::Connecting;
                    l.started = now;
                    l.reply = true;
                    if let Some(c) = self
                        .contexts
                        .iter()
                        .find(|c| c.mac == l.mac && c.kind == l.kind)
                    {
                        l.matched = true;
                        l.profile_flag = c.profile_flag;
                    }
                }
                // Original transition order gives completion priority over timeout.
                Phase::Connecting if l.matched => {
                    l.phase = Phase::Connected;
                    if j == 0 {
                        self.roster.returned(l.mac);
                    }
                    if j == 1 && l.kind == PDN && self.advertised != NONE {
                        self.head = self.advertised;
                    }
                }
                Phase::Connected | Phase::Connecting
                    if now.wrapping_sub(l.last) > SILENCE
                        || (l.phase == Phase::Connecting
                            && now.wrapping_sub(l.started) > EXCHANGE) =>
                {
                    self.lose(j);
                    continue;
                }
                _ => {}
            }
            if core::mem::take(&mut l.reply) && sends[0] != Some(l.mac) {
                sends[j] = Some(l.mac);
            }
        }
        sends
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn late_input_cannot_revive_a_previous_head() {
        let mut a = Discovery::new([1; 6]);
        let mut up = Discovery::new([3; 6]);
        let mut down = Discovery::new([2; 6]);
        a.feed(0, 0, &down.hello(0).unwrap());
        a.feed(1, 0, &up.hello(0).unwrap());
        a.tick(0);
        a.context(1, [2; 6], PDN);
        a.tick(1);
        up.head = a.me;
        a.feed(1, 20, &up.hello(20).unwrap());
        assert_eq!(a.role(), 3);
        a.context(21, [3; 6], PDN);
        a.tick(21);
        assert!(a.connected(1));
        assert_eq!(a.head(), NONE);
        assert!(a.ring());
    }
    #[test]
    fn paired_ring_and_rollover() {
        let mut a = Discovery::new([1; 6]);
        let mut b = Discovery::new([2; 6]);
        let t = u32::MAX - 10;
        let ha = a.hello(t).unwrap();
        let hb = b.hello(t).unwrap();
        for j in 0..2 {
            a.feed(j, t, &hb);
            b.feed(j, t, &ha);
        }
        assert_eq!(a.tick(t), [Some([2; 6]), None]);
        assert_eq!(b.tick(t), [Some([1; 6]), None]);
        a.context(t, [2; 6], PDN);
        b.context(t, [1; 6], PDN);
        a.tick(t);
        b.tick(t);
        assert!(a.hello(8).is_none());
        for t in [9, 29, 49] {
            let ha = a.hello(t).unwrap();
            let hb = b.hello(t).unwrap();
            for j in 0..2 {
                a.feed(j, t, &hb);
                b.feed(j, t, &ha);
            }
            a.tick(t);
            b.tick(t);
        }
        assert!(a.ring() && b.ring());
        assert_eq!((a.role(), b.role()), (3, 2));
        a.tick(150);
        assert_eq!(a.role(), 0);
        assert!(!a.ring());
    }
}
