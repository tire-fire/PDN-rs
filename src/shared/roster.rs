//! PDN connection announcements (17) and disconnect reports (18).
//! ESP-NOW v2 transfers (19) are older than a directly received announcement.
use super::super::transport::{Filter, Frame, Packet, Retry, Status};
use super::{Discovery, Mac, NONE};
const CAP: usize = 64;
pub(super) struct Roster {
    ids: [Mac; CAP],
    parents: [Mac; CAP],
    len: usize,
    seq: [u8; 3],
    rx: [Filter; 3],
    transfer: Option<Retry<771>>,
    tx: Option<Retry<8>>,
    dest: Mac,
    lost: [Option<(Mac, Option<Retry<8>>)>; CAP],
    confirmed: bool,
    closed: bool,
}
impl Roster {
    pub(super) fn new() -> Self {
        Self {
            ids: [NONE; CAP],
            parents: [NONE; CAP],
            len: 0,
            seq: [0; 3],
            rx: Default::default(),
            transfer: None,
            tx: None,
            dest: NONE,
            lost: [None; CAP],
            confirmed: false,
            closed: false,
        }
    }
    fn prune(&mut self, mut id: Mac) {
        // At most one child per upstream, even if arrivals are out of order.
        loop {
            if let Some(i) = self.ids[..self.len].iter().position(|&m| m == id) {
                self.ids.copy_within(i + 1..self.len, i);
                self.parents.copy_within(i + 1..self.len, i);
                self.len -= 1;
            }
            let Some(i) = self.parents[..self.len].iter().position(|&m| m == id) else {
                break;
            };
            id = self.ids[i];
        }
    }
    fn insert(&mut self, member: Mac, parent: Mac) {
        if let Some(i) = self.parents[..self.len].iter().position(|&m| m == parent) {
            if self.ids[i] == member {
                return;
            }
            self.prune(self.ids[i]);
        }
        match self.ids[..self.len].binary_search(&member) {
            Ok(i) => self.parents[i] = parent,
            Err(i) if self.len < CAP => {
                self.ids.copy_within(i..self.len, i + 1);
                self.parents.copy_within(i..self.len, i + 1);
                self.ids[i] = member;
                self.parents[i] = parent;
                self.len += 1;
            }
            _ => {}
        }
    }
    pub(super) fn detached(&mut self) {
        self.closed = false;
        self.dest = NONE;
        self.transfer = None;
        self.tx = None;
        self.lost.fill(None);
        self.confirmed = false;
    }
    pub(super) fn returned(&mut self, id: Mac) {
        for slot in &mut self.lost {
            if slot.is_some_and(|(mac, _)| mac == id) {
                *slot = None;
            }
        }
    }
    pub(super) fn departure(&mut self, head: Mac, id: Mac) {
        if head == NONE {
            self.len = 0;
        } else if head != id && !self.lost.iter().flatten().any(|(m, _)| *m == id) {
            if let Some(slot) = self.lost.iter_mut().find(|s| s.is_none()) {
                *slot = Some((id, None));
            }
        }
    }
    fn snapshot(&mut self, now: u32) {
        self.transfer = None;
        if self.len == 0 {
            return;
        }
        self.seq[2] = self.seq[2].wrapping_add(1).max(1);
        let mut wire = [0; 771];
        wire[..3].copy_from_slice(&[19, self.seq[2], self.len as u8]);
        for i in 0..self.len {
            let offset = 3 + 6 * i;
            wire[offset..offset + 6].copy_from_slice(&self.ids[i]);
            wire[offset + 384..offset + 390].copy_from_slice(&self.parents[i]);
        }
        self.transfer = Some(Retry::buffer(Packet::raw(self.dest, &wire), now));
        self.len = 0;
    }
    fn merge(&mut self, me: Mac, wire: &[u8]) {
        for i in 0..(wire[2] as usize).min(CAP) {
            if self.len == CAP {
                break;
            }
            let offset = 3 + i * 6;
            let member = wire[offset..offset + 6].try_into().unwrap();
            let parent = wire[offset + 384..offset + 390].try_into().unwrap();
            if member == me
                || member == NONE
                || parent == NONE
                || self.ids[..self.len].contains(&member)
                || self.parents[..self.len].contains(&parent)
            {
                continue;
            }
            self.insert(member, parent);
        }
    }
    fn queue(&mut self, now: u32, channel: usize, id: Mac) -> Retry<8> {
        let seq = &mut self.seq[channel];
        *seq = seq.wrapping_add(1).max(1);
        let mut wire = [0u8; 8];
        wire[0] = 17 + channel as u8;
        wire[1] = *seq;
        wire[2..].copy_from_slice(&id);
        Retry::buffer(Packet::raw(self.dest, &wire), now)
    }
}
impl Discovery {
    pub(crate) fn seed_roster(&mut self, seed: [u8; 3]) {
        self.roster.seq = seed;
    }
    pub fn members(&self) -> &[Mac] {
        if matches!(self.role(), 1 | 3) {
            match &self.path {
                Some(p) => p.members(),
                None => &self.roster.ids[..self.roster.len],
            }
        } else {
            &[]
        }
    }
    pub fn confirmed(&self) -> bool {
        self.head != NONE && self.roster.dest == self.head && self.roster.confirmed
    }
    pub fn roster_rx(&mut self, now: u32, from: Mac, bytes: &[u8]) -> bool {
        if self.path.is_some() || !matches!(bytes.first(), Some(17..=19)) {
            return false;
        }
        if bytes.len() != (if bytes[0] == 19 { 771 } else { 8 }) || from == NONE || from == self.me
        {
            return true;
        }
        let channel = (bytes[0] - 17) as usize;
        if self.roster.rx[channel].duplicate(from, bytes[1], now) {
            return true;
        }
        if channel == 2 {
            if matches!(self.role(), 1 | 3) {
                self.roster.merge(self.me, bytes);
            }
            return true;
        }
        let id: Mac = bytes[2..].try_into().unwrap();
        if id == NONE {
            return true;
        }
        if matches!(self.role(), 1 | 3) {
            if channel == 0 {
                self.roster.insert(from, id);
            } else if id != self.me {
                self.roster.prune(id);
            }
        } else if channel == 1 && id != self.me && self.head != NONE && self.head != from {
            self.roster.departure(self.head, id);
        }
        true
    }
    pub(crate) fn roster_delivered(&mut self, now: u32, to: Mac, bytes: &[u8]) {
        let r = &mut self.roster;
        if r.tx.as_ref().is_some_and(|q| q.matches(now, to, bytes)) {
            r.tx = None;
            r.confirmed = true;
        }
        if r.transfer
            .as_ref()
            .is_some_and(|q| q.matches(now, to, bytes))
        {
            r.transfer = None;
        }
        for slot in &mut r.lost {
            if slot.as_ref().is_some_and(|(_, pending)| {
                pending.as_ref().is_some_and(|q| q.matches(now, to, bytes))
            }) {
                *slot = None;
            }
        }
    }
    pub fn roster_tx(&mut self, now: u32, send: &mut impl FnMut(&Frame) -> bool) {
        if self.path.is_some() {
            return;
        }
        if self.head == NONE {
            self.roster.detached();
            return;
        }
        let Some(upstream) = self.peer(1) else { return };
        // A radio delivery may precede coordinator election on simultaneous
        // startup. Re-announce once as the closed ring reaches this member.
        let closed = self.ring();
        let r = &mut self.roster;
        let just_closed = closed && !r.closed;
        r.closed = closed;
        if r.dest != self.head {
            r.dest = self.head;
            r.confirmed = false;
            for (_, pending) in r.lost.iter_mut().flatten() {
                *pending = None;
            }
            r.snapshot(now);
            r.tx = Some(r.queue(now, 0, upstream));
        } else if just_closed {
            r.confirmed = false;
            r.tx = Some(r.queue(now, 0, upstream));
        }
        if let Some(q) = &mut r.transfer {
            if q.poll(now, send) != Status::Waiting {
                r.transfer = None;
            }
        }
        if let Some(q) = &mut r.tx {
            let status = q.poll(now, send);
            if status != Status::Waiting {
                r.tx = None;
                r.confirmed = status == Status::Delivered;
            }
        }
        for i in 0..CAP {
            let Some((id, pending)) = r.lost[i] else {
                continue;
            };
            let mut q = pending.unwrap_or_else(|| r.queue(now, 1, id));
            r.lost[i] = (q.poll(now, send) == Status::Waiting).then_some((id, Some(q)));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retry_announces_then_disconnect_removes_tail() {
        let mut head = Discovery::new([1; 6]);
        let mut child = Discovery::new([2; 6]);
        for t in [0, 20, 40, 60, 80, 100, 120] {
            head.feed(0, t, &child.hello(t).unwrap());
            child.feed(1, t, &head.hello(t).unwrap());
            head.tick(t);
            child.tick(t);
            if t == 0 {
                head.context(t, [2; 6], 1);
                child.context(t, [1; 6], 1);
            }
            child.roster_tx(t, &mut |_| false);
        }
        assert!(!child.confirmed());
        child.roster_tx(121, &mut |f| {
            assert_eq!(f.to, [1; 6]);
            assert_eq!(f.data(), [17, 1, 1, 1, 1, 1, 1, 1]);
            head.roster_rx(121, [2; 6], f.data())
        });
        assert!(child.confirmed());
        assert_eq!(child.hello(140).unwrap()[16] & 1, 1);
        assert_eq!(head.members(), &[[2; 6]]);
        head.roster_rx(141, [3; 6], &[17, 1, 2, 2, 2, 2, 2, 2]);
        head.roster_rx(141, [4; 6], &[17, 1, 3, 3, 3, 3, 3, 3]);
        head.roster_rx(142, [3; 6], &[18, 2, 1, 1, 1, 1, 1, 1]);
        assert_eq!(head.members().len(), 3);
        head.roster_rx(143, [2; 6], &[18, 3, 3, 3, 3, 3, 3, 3]);
        assert_eq!(head.members(), &[[2; 6]]);
        child.tick(221);
        assert!(!child.confirmed());
    }
    #[test]
    fn sorted_and_bounded_with_eviction() {
        let mut r = Roster::new();
        for i in (1..=65).rev() {
            r.insert([i; 6], [i - 1; 6]);
        }
        assert_eq!(r.len, 64);
        assert_eq!(r.ids[0], [2; 6]);
        r.insert([90; 6], [2; 6]);
        assert_eq!(&r.ids[..r.len], &[[2; 6], [90; 6]]);
    }
}

#[cfg(test)]
mod reporting {
    use super::*;
    #[test]
    fn concurrent_losses_survive_head_change_and_return_independently() {
        let mut d = Discovery::new([4; 6]);
        d.links[1].mac = [3; 6];
        d.links[1].kind = 1;
        d.links[1].matched = true;
        d.links[1].phase = super::super::Phase::Connected;
        d.head = [2; 6];
        d.seed_roster([17, 254, 42]);
        d.roster.departure(d.head, [5; 6]);
        d.roster.departure(d.head, [6; 6]);
        d.roster.departure(d.head, [6; 6]);
        let mut losses = 0;
        d.roster_tx(0, &mut |f| {
            assert_eq!(f.to, [2; 6]);
            if f.data()[0] == 18 {
                assert_eq!(f.data()[1], [255, 1][losses]);
                losses += 1;
            }
            false
        });
        assert_eq!(losses, 2);
        d.head = [1; 6];
        let mut seen = 0;
        d.roster_tx(1, &mut |f| {
            assert_eq!(f.to, [1; 6]);
            if f.data()[0] == 18 {
                seen += 1
            }
            false
        });
        assert_eq!(seen, 2);
        d.roster.returned([5; 6]);
        d.roster_tx(102, &mut |f| {
            if f.data()[0] == 18 {
                assert_eq!(&f.data()[2..], &[6; 6]);
                seen += 1;
            }
            true
        });
        assert_eq!(seen, 3);
        d.roster_tx(300, &mut |_| panic!("Delivered reports should retire"));
    }
}
