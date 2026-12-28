// Member side of GameSession::onShootoutCommandPacket. Keep the original
// bracket order for snapshots, and sorted MAC ranks for draw-slot selection.
use crate::{
    app::game::{mask, Game},
    app::messages::Id,
    shared::transport::Mac,
};
pub struct Ring {
    pub(crate) me: Mac,
    head: Mac,
    local_name: [u8; 12],
    names: [[u8; 12]; 64],
    pub(crate) members: [Mac; 64],
    pub(crate) count: usize,
    pub(crate) order: [u8; 64],
    pub(crate) proposal: u8,
    confirm_at: Option<u32>,
    pub(crate) opponent: Option<Mac>,
    pub(crate) reported: Option<u8>,
}
impl Ring {
    pub fn new(me: Mac) -> Self {
        Self {
            me,
            head: [0; 6],
            local_name: [0; 12],
            names: [[0; 12]; 64],
            members: [[0; 6]; 64],
            count: 0,
            order: [0; 64],
            proposal: 0,
            confirm_at: None,
            opponent: None,
            reported: None,
        }
    }
    pub fn set_name(&mut self, name: &[u8]) {
        self.local_name = [0; 12];
        for (dst, src) in self
            .local_name
            .iter_mut()
            .zip(name.iter().take_while(|&&b| b != 0))
        {
            *dst = *src;
        }
    }
    pub fn self_rank(&self) -> Option<u8> {
        self.rank(self.me)
    }
    pub(super) fn other_members(&self) -> u64 {
        mask(self.count) & !(1 << self.self_rank().unwrap())
    }
    pub fn name(&self, rank: u8) -> [u8; 12] {
        let i = rank as usize;
        if i >= self.count {
            return [0; 12];
        }
        let m = self.members[i];
        let mut name = if m == self.me {
            self.local_name
        } else {
            self.names[i]
        };
        if name[0] == 0 {
            let hex = b"0123456789ABCDEF";
            name[0] = hex[(m[5] >> 4) as usize];
            name[1] = hex[(m[5] & 15) as usize];
        }
        name
    }
    pub(crate) fn reset(&mut self) {
        *self = Self {
            local_name: self.local_name,
            ..Self::new(self.me)
        };
    }
    pub(crate) fn record_name(&mut self, rank: u8, name: &[u8]) {
        if name.len() == 12 && name[0] != 0 {
            self.names[rank as usize].copy_from_slice(name);
        }
    }
    // A sorted rank can change even for an existing member. Preserve names and
    // confirmations by MAC, never by position or just by roster length.
    pub(crate) fn replace_roster(&mut self, now: u32, roster: &[Mac], game: &mut Game) {
        let mut names = [[0; 12]; 64];
        let mut retained = 0u64;
        for (new, &mac) in roster.iter().enumerate() {
            if let Some(old) = self.rank(mac) {
                names[new] = self.names[old as usize];
                if game.tournament.confirmed & (1 << old) != 0 {
                    retained |= 1 << new;
                }
            }
        }
        self.names = names;
        self.count = roster.len();
        self.members[..self.count].copy_from_slice(roster);
        game.resize_proposal(now, self.self_rank().unwrap(), self.count as u8);
        game.tournament.confirmed = retained;
    }
    pub(crate) fn confirmation(
        &mut self,
        now: u32,
        pressed: bool,
        game: &mut Game,
    ) -> Option<[u8; 21]> {
        // Distinct cadences break persistent collisions after simultaneous presses.
        let period = 1000 + (u32::from(self.me[5]) * 137 % 512);
        if !pressed
            && self
                .confirm_at
                .is_none_or(|t| now.wrapping_sub(t) <= period)
        {
            return None;
        }
        game.confirm(self.self_rank()?);
        self.confirm_at = Some(now);
        let mut frame = [0; 21];
        frame[0] = 11;
        frame[2] = self.proposal;
        frame[3..9].copy_from_slice(&self.me);
        frame[9..].copy_from_slice(&self.local_name);
        Some(frame)
    }
    // A proposal belongs to the coordinator that issued it. Once discovery
    // confirms a replacement (including ourselves), allow a fresh proposal.
    pub(crate) fn reconcile_head(&mut self, now: u32, head: Mac, game: &mut Game) {
        if game.state == 22 && self.head != [0; 6] && self.head != head {
            self.reset();
            game.cancel_proposal(now);
        }
    }
    pub(crate) fn rank(&self, m: Mac) -> Option<u8> {
        self.members[..self.count]
            .binary_search(&m)
            .ok()
            .map(|n| n as u8)
    }
    pub(super) fn select_pair(&mut self, pair: [u8; 2]) -> [Mac; 2] {
        let [a, b] = pair.map(|rank| self.members[rank as usize]);
        self.opponent = match self.me {
            m if m == a => Some(b),
            m if m == b => Some(a),
            _ => None,
        };
        [a, b]
    }
    pub(super) fn snapshot(&self, eliminated: u64) -> u64 {
        let mut bits = 0;
        for (i, &rank) in self.order[..self.count].iter().enumerate() {
            bits |= ((eliminated >> rank) & 1) << i;
        }
        bits
    }
    fn eliminated(&self, bits: u64) -> Option<u64> {
        if bits & !mask(self.count) != 0 {
            return None;
        }
        let mut eliminated = 0;
        for (i, &rank) in self.order[..self.count].iter().enumerate() {
            eliminated |= ((bits >> i) & 1) << rank;
        }
        Some(eliminated)
    }
    pub(super) fn member_command(
        &mut self,
        now: u32,
        sender: u8,
        bytes: &[u8],
        game: &mut Game,
        head: bool,
    ) -> Option<[u8; 3]> {
        let [11, cmd, seq, body @ ..] = bytes else {
            return None;
        };
        match (*cmd, body.len()) {
            (0, 18)
                if game.state == 22
                    && *seq == self.proposal
                    && body[..6] == self.members[sender as usize] =>
            {
                self.record_name(sender, &body[6..]);
                game.confirm(sender);
                return None;
            }
            (5, 0) => game.abort(now),
            (3, 13) if body[..6] == self.members[sender as usize] => {
                let loser = self.rank(body[6..12].try_into().ok()?)?;
                if !game.tournament.accept_report(body[12], sender, loser, head) {
                    return None;
                }
            }
            _ => return None,
        }
        (head || *seq != 0).then_some([12, *cmd, *seq])
    }
    pub fn receive(
        &mut self,
        now: u32,
        head: Mac,
        from: Mac,
        bytes: &[u8],
        game: &mut Game,
    ) -> Option<[u8; 3]> {
        let [11, cmd, seq, payload @ ..] = bytes else {
            return None;
        };
        if head == [0; 6] || head == self.me || from == self.me {
            return None;
        }
        let ack = (*seq != 0).then_some([12, *cmd, *seq]);
        if matches!(*cmd, 1 | 6) && from == head {
            let (&n, body) = payload.split_first()?;
            if !(2..=64).contains(&n) || body.len() != 6 * n as usize {
                return None;
            }
            if *cmd == 6 && *seq != 0 && !body.ends_with(&head) {
                return None;
            }
            if *cmd == 6 && self.head == head && self.proposal != 0 {
                let distance = (u16::from(*seq) + 255 - u16::from(self.proposal)) % 255;
                if *seq == 0 || distance == 0 || distance > 127 {
                    return None;
                }
            }
            let mut list = [[0; 6]; 64];
            let roster = &mut list[..n as usize];
            for (m, raw) in roster.iter_mut().zip(body.chunks_exact(6)) {
                m.copy_from_slice(raw);
            }
            roster.sort_unstable();
            if roster[0] == [0; 6]
                || roster.windows(2).any(|w| w[0] == w[1])
                || !roster.contains(&head)
            {
                return None;
            }
            roster.binary_search(&self.me).ok()?;
            if game.state == 8 {
                self.reset();
                self.head = head;
                self.replace_roster(now, roster, game);
            } else if game.state == 22 && head == self.head && self.members[..self.count] != *roster
            {
                self.replace_roster(now, roster, game);
            }
            if head != self.head || matches!(game.state, 26 | 27) {
                return None;
            }
            if *cmd == 6 {
                if game.state == 22 && *seq != 0 {
                    self.proposal = *seq;
                    game.tournament.confirmed = 0;
                    self.confirm_at = None;
                }
                return None;
            }
            if self.members[..self.count] != list[..n as usize] {
                return None;
            }
            if game.state == 22 {
                for (i, raw) in body.chunks_exact(6).enumerate() {
                    self.order[i] = self.rank(raw.try_into().ok()?)?;
                }
                game.bracket(now, &self.order[..self.count]);
            }
            return ack;
        }
        if self.count == 0 || head != self.head || matches!(game.state, 6..=8 | 27) {
            return None;
        }
        let sender = self.rank(from)?;
        match (*cmd, payload.len()) {
            (2, 21) if from == head && !matches!(game.state, 22 | 26) => {
                let a = self.rank(payload[..6].try_into().ok()?)?;
                let b = self.rank(payload[6..12].try_into().ok()?)?;
                let bits = u64::from_le_bytes(payload[13..].try_into().ok()?);
                if game.pairing(now, payload[12], [a, b], self.eliminated(bits)?) {
                    self.select_pair([a, b]);
                } else if game.tournament.index.is_none_or(|prev| prev < payload[12]) {
                    return None;
                }
                ack
            }
            (4, 6) if from == head && matches!(game.state, 23..=26) => {
                game.standings(now, self.rank(payload.try_into().ok()?)?);
                ack
            }
            _ => self.member_command(now, sender, bytes, game, false),
        }
    }
    pub fn tick(
        &mut self,
        now: u32,
        closed: bool,
        pressed: bool,
        game: &mut Game,
    ) -> Option<[u8; 21]> {
        if self.count == 0 {
            return None;
        }
        game.ring(now, closed, false);
        if matches!(game.state, 6..=8 | 27) {
            self.reset();
            return None;
        }
        if game.state != 22 || !closed {
            return None;
        }
        self.confirmation(now, pressed, game)
    }
    pub fn duel(&self, game: &Game) -> Option<(Mac, Id, bool)> {
        if !(13..=17).contains(&game.state) {
            return None;
        }
        let mut id = [b'0'; 37];
        id[..4].copy_from_slice(b"SHT-");
        id[36] = 0;
        let mut index = game.tournament.index?;
        for d in id[33..36].iter_mut().rev() {
            *d += index % 10;
            index /= 10;
        }
        Some((self.opponent?, id, game.tournament.slot?))
    }
    pub fn result(&mut self, game: &Game, seq: u8) -> Option<[u8; 16]> {
        let index = game.tournament.index?;
        if !matches!(game.state, 17 | 24)
            || self.reported == Some(index)
            || game.tournament.slot.is_none()
        {
            return None;
        }
        let opp = self.opponent?;
        if game.tournament.eliminated & (1 << self.rank(opp)?) == 0 {
            return None;
        }
        let mut f = [0; 16];
        f[..3].copy_from_slice(&[11, 3, seq]);
        f[3..9].copy_from_slice(&self.me);
        f[9..15].copy_from_slice(&opp);
        f[15] = index;
        self.reported = Some(index);
        Some(f)
    }
}

// Result broadcasts require explicit acknowledgments. A missing coordinator
// gets one additional retry span, even if a different round is on screen.
pub(crate) struct Report {
    pub pending: crate::shared::transport::Retry,
    wait: u64,
    head: u64,
    repeated: bool,
}
impl Report {
    pub fn start(now: u32, ring: &Ring, head: Mac, b: [u8; 16]) -> Self {
        Self {
            pending: crate::shared::transport::Retry::new(
                crate::shared::transport::Frame::raw([255; 6], &b),
                now,
            ),
            wait: ring.other_members(),
            head: ring.rank(head).map_or(0, |i| 1 << i),
            repeated: false,
        }
    }
    pub fn ack(&mut self, r: &Ring, from: Mac, seq: u8) {
        if self.pending.frame.data()[2] == seq {
            if let Some(i) = r.rank(from) {
                self.wait &= !(1 << i);
            }
        }
    }
    pub fn done(
        &mut self,
        now: u32,
        seq: &mut u8,
        send: &mut impl FnMut(&crate::shared::transport::Frame) -> bool,
    ) -> bool {
        if self.wait == 0 {
            return true;
        }
        if self.pending.poll(now, &mut |f| {
            send(f);
            false
        }) != crate::shared::transport::Status::Abandoned
        {
            return false;
        }
        if self.repeated || self.wait & self.head == 0 {
            return true;
        }
        let mut packet = self.pending.frame;
        *seq = seq.wrapping_add(1).max(1);
        packet.data_mut()[2] = *seq;
        self.repeated = true;
        self.pending = crate::shared::transport::Retry::buffer(packet, now);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shuffled_snapshots_roundtrip() {
        let mut r = Ring::new([1; 6]);
        for n in [3, 5, 7, 64] {
            r.count = n;
            for i in 0..n {
                r.order[i] = ((i * (n - 1) + 1) % n) as u8;
            }
            assert_eq!(mask(n).count_ones() as usize, n);
            assert_eq!(r.snapshot(2), 1);
            for bits in [0, 1, 1 << (n - 1), mask(n), mask(n) & 0xaaaa_5555_aaaa_5555] {
                assert_eq!(r.eliminated(r.snapshot(bits)), Some(bits));
            }
            if n < 64 {
                assert_eq!(r.eliminated(1 << n), None);
            }
        }
    }
}
