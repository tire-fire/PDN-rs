// A single outstanding coordinator command fits a serial single-elimination bracket.
use crate::{
    app::game::{mask, Game},
    app::ring::Ring,
    shared::transport::{Frame, Mac, Packet},
};
const BROADCAST: Mac = [255; 6];
#[derive(Default)]
pub struct Head {
    pub(crate) numbered: bool,
    active: bool,
    last: Option<u32>,
    pub(crate) seq: u8,
    pending: Option<PendingCommand>,
    terminal: bool,
}
struct PendingCommand {
    packet: Packet<388>,
    last: u32,
    wait: u64,
    critical: u64,
    start: u32,
    round: u8,
}
impl Head {
    pub fn active(&self) -> bool {
        self.active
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
        let packet = Packet::raw(BROADCAST, b);
        self.pending = Some(PendingCommand {
            packet,
            wait: r.other_members(),
            critical,
            start: now,
            round: 0,
            last: now,
        });
        send(&packet.expand());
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
        if let [12, cmd, seq] = b {
            let pending = self.pending.as_mut()?;
            if pending.packet.data()[1] == *cmd && self.seq == *seq {
                pending.wait &= !(1 << rank);
            }
            return None;
        }
        r.member_command(now, rank, b, g, true)
    }
    fn reset(&mut self, r: &mut Ring) {
        *self = Self {
            numbered: self.numbered,
            seq: self.seq,
            ..Self::default()
        };
        r.reset();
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
        if g.state == 8 {
            if self.active || closed {
                self.reset(r);
            }
            self.active = closed;
        }
        if !self.active {
            return;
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
                if self.numbered {
                    self.seq = self.seq.wrapping_add(1).max(1);
                    r.proposal = self.seq;
                    g.tournament.confirmed = 0;
                }
                r.replace_roster(now, &ids[..n], g);
                self.last = None;
            }
        }
        g.ring(now, closed, true);
        if matches!(g.state, 6 | 8) {
            self.reset(r);
            return;
        }
        if let Some(p) = &mut self.pending {
            // Back off once, then keep retrying until the deadline. An uncapped
            // exponential schedule leaves the final 800 ms unused.
            let delay = if p.round == 0 { 100 } else { 200 };
            if p.wait == 0 {
                self.pending = None;
            } else if now.wrapping_sub(p.start) > 1500 {
                if p.wait & p.critical != 0 {
                    g.abort(now);
                }
                self.pending = None;
            } else if now.wrapping_sub(p.last) > delay {
                // Alternate the last two recipients. Repeating a full broadcast
                // can saturate a crowded ring with ACKs from the same peers.
                let mut retry = p.packet;
                if p.wait.count_ones() <= 2 {
                    let rank = if p.round % 2 == 1 {
                        p.wait.trailing_zeros()
                    } else {
                        63 - p.wait.leading_zeros()
                    };
                    retry.to = r.members[rank as usize];
                }
                send(&retry.expand());
                p.round += 1;
                p.last = now;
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
            let ready = closed && r.count >= 2 && g.tournament.confirmed == mask(r.count);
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
                if self.numbered {
                    bytes[2] = r.proposal;
                    // Current C++ requires cable order with the coordinator last.
                    for (dst, mac) in bytes[4..]
                        .chunks_exact_mut(6)
                        .zip(members.iter().chain([&r.me]))
                    {
                        dst.copy_from_slice(mac);
                    }
                }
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
            let [ma, mb] = r.select_pair([a, b]);
            f[3..9].copy_from_slice(&ma);
            f[9..15].copy_from_slice(&mb);
            f[15] = g.tournament.index.unwrap();
            f[16..].copy_from_slice(&r.snapshot(g.tournament.eliminated).to_le_bytes());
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
