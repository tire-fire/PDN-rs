// A single outstanding coordinator command fits a serial single-elimination bracket.
use crate::{
    app::game::Game,
    app::ring::Ring,
    shared::transport::{Frame, Mac, Packet},
};
const BROADCAST: Mac = [255; 6];
#[derive(Default)]
pub struct Head {
    active: bool,
    last: Option<u32>,
    pub(crate) seq: u8,
    pending: Option<Packet<388>>,
    wait: u64,
    critical: u64,
    start: u32,
    round: u8,
    terminal: bool,
}
impl Head {
    pub fn active(&self) -> bool {
        self.active
    }
    fn all(&self, r: &Ring) -> u64 {
        ((1u128 << r.count) - 1) as u64
    }
    fn issue(
        &mut self,
        now: u32,
        r: &Ring,
        critical: u64,
        b: &mut [u8],
        send: &mut impl FnMut(&Frame) -> bool,
    ) {
        self.seq = self.seq.wrapping_add(1).max(1);
        b[2] = self.seq;
        let frame = Frame::raw(BROADCAST, b);
        self.wait = self.all(r) & !(1 << r.rank(r.me).unwrap());
        self.critical = critical;
        self.start = now;
        self.round = 0;
        self.last = Some(now);
        self.pending = Some(Packet::raw(BROADCAST, b));
        send(&frame);
    }
    pub fn receive(
        &mut self,
        now: u32,
        from: Mac,
        b: &[u8],
        r: &mut Ring,
        g: &mut Game,
    ) -> Option<[u8; 3]> {
        if !self.active || from == r.me {
            return None;
        }
        let rank = r.rank(from)?;
        match b {
            [12, cmd, seq]
                if self
                    .pending
                    .is_some_and(|f| f.data()[1] == *cmd && self.seq == *seq) =>
            {
                self.wait &= !(1 << rank);
            }
            [11, 0, 0, body @ ..] if g.state == 22 && body.len() == 18 && body[..6] == from => {
                r.record_name(rank, &body[6..]);
                g.confirm(rank);
            }
            [11, 3, s, body @ ..] if body.len() == 13 && body[..6] == from => {
                let loser = r.rank(body[6..12].try_into().ok()?)?;
                let index = body[12];
                let current = g.tournament.index?;
                if rank == loser {
                    return None;
                }
                if current == index {
                    if let Some([a, b]) = g.tournament.pair {
                        if [a, b] != [rank, loser] && [b, a] != [rank, loser] {
                            return None;
                        }
                        g.tournament.result(index, rank, loser, true);
                    }
                }
                if index < current && !matches!(g.state, 26 | 27) {
                    // Mark only the earlier loser. The current pair remains active.
                    g.tournament.result(index, rank, loser, true);
                }
                return Some([12, 3, *s]);
            }
            [11, 5, s] => {
                g.abort(now);
                return Some([12, 5, *s]);
            }
            _ => {}
        }
        None
    }
    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        now: u32,
        closed: bool,
        members: &[Mac],
        pressed: bool,
        r: &mut Ring,
        g: &mut Game,
        send: &mut impl FnMut(&Frame) -> bool,
    ) {
        // A just-reclosed ring may start its next proposal before an idle tick
        // clears the aborted tournament's terminal flag and pending commands.
        if self.active && g.state == 8 {
            *self = Self {
                seq: self.seq,
                ..Self::default()
            };
            r.reset();
        }
        if !self.active {
            if !closed || g.state != 8 {
                return;
            }
            r.reset();
            self.active = true;
        }
        if g.state == 8 || g.state == 22 && closed {
            let mut ids = [[0; 6]; 64];
            ids[0] = r.me;
            let mut n = 1;
            for &m in members {
                if m == [0; 6] || ids[..n].contains(&m) {
                    continue;
                }
                if n == 64 {
                    if g.state == 8 {
                        g.propose(now, 0, 65);
                    } else {
                        g.abort(now);
                    }
                    break;
                }
                ids[n] = m;
                n += 1;
            }
            ids[..n].sort_unstable();
            if matches!(g.state, 8 | 22) && ids[..n] != r.members[..r.count] {
                r.replace_roster(now, &ids[..n], g);
                self.last = None;
            }
        }
        g.ring(now, closed, true);
        if matches!(g.state, 6 | 8) {
            r.reset();
            *self = Self {
                seq: self.seq,
                ..Self::default()
            };
            return;
        }
        if let Some(f) = self.pending {
            // Back off once, then keep retrying until the deadline. An uncapped
            // exponential schedule leaves the final 800 ms unused.
            let delay = if self.round == 0 { 100 } else { 200 };
            if self.wait == 0 {
                self.pending = None;
            } else if now.wrapping_sub(self.start) > 1500 {
                if self.wait & self.critical != 0 {
                    g.abort(now);
                }
                self.pending = None;
            } else if now.wrapping_sub(self.last.unwrap()) > delay {
                // Alternate the last two recipients. Repeating a full broadcast
                // can saturate a crowded ring with ACKs from the same peers.
                let mut retry = f;
                if self.wait.count_ones() <= 2 {
                    let rank = if self.round % 2 == 1 {
                        self.wait.trailing_zeros()
                    } else {
                        63 - self.wait.leading_zeros()
                    };
                    retry.to = r.members[rank as usize];
                }
                send(&retry.expand());
                self.round += 1;
                self.last = Some(now);
            }
        }
        if g.state == 27 {
            if !self.terminal && r.count >= 2 {
                self.terminal = true;
                self.issue(now, r, 0, &mut [11, 5, 0], send);
            }
            return;
        }
        if g.state == 22 {
            let confirmation = r
                .confirmation(now, pressed, g)
                .map(|f| Frame::raw(BROADCAST, &f));
            let ready = closed && r.count >= 2 && g.tournament.confirmed == self.all(r);
            let announce = !ready && self.last.is_none_or(|t| now.wrapping_sub(t) > 1000);
            if !announce {
                if let Some(f) = &confirmation {
                    send(f);
                }
                if !ready {
                    return;
                }
            }
            self.last = Some(now);
            let mut b = [0u8; 4 + 64 * 6];
            b[0] = 11;
            b[1] = if ready { 1 } else { 6 };
            b[3] = r.count as u8;
            for i in 0..r.count {
                r.order[i] = i as u8;
            }
            // The head chooses a permutation. Peers receive the actual order on wire.
            if ready {
                let mut seed = now;
                for x in r.me {
                    seed = seed.wrapping_mul(31).wrapping_add(x as u32);
                }
                for i in (1..r.count).rev() {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    r.order
                        .swap(i, ((seed as u64 * (i + 1) as u64) >> 32) as usize);
                }
            }
            let bytes = &mut b[..4 + r.count * 6];
            for (i, c) in bytes[4..].chunks_exact_mut(6).enumerate() {
                c.copy_from_slice(&r.members[r.order[i] as usize]);
            }
            if ready {
                g.bracket(now, &r.order[..r.count]);
                self.issue(now, r, u64::MAX, bytes, send);
            } else if r.count > 1 {
                send(&Frame::raw(BROADCAST, bytes));
                // Members only record names during proposal. Open it before
                // broadcasting the head's own confirmation on this tick.
                if let Some(f) = &confirmation {
                    send(f);
                }
            }
            return;
        }
        if self.pending.is_some() {
            return;
        }
        if let Some([a, b]) = g.advance(now, false) {
            let mut f = [0; 24];
            f[0] = 11;
            f[1] = 2;
            let ma = r.members[a as usize];
            let mb = r.members[b as usize];
            f[3..9].copy_from_slice(&ma);
            f[9..15].copy_from_slice(&mb);
            f[15] = g.tournament.index.unwrap();
            r.opponent = if ma == r.me {
                Some(mb)
            } else if mb == r.me {
                Some(ma)
            } else {
                None
            };
            for (i, &rank) in r.order[..r.count].iter().enumerate() {
                if g.tournament.eliminated & (1 << rank) != 0 {
                    f[16 + i / 8] |= 1 << (i % 8);
                }
            }
            self.issue(now, r, (1 << a) | (1 << b), &mut f, send);
        } else if let Some(w) = g.tournament.winner {
            if !self.terminal {
                self.terminal = true;
                let mut f = [0; 9];
                f[0] = 11;
                f[1] = 4;
                f[3..].copy_from_slice(&r.members[w as usize]);
                self.issue(now, r, 0, &mut f, send);
            }
        }
    }
}
