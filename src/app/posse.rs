//! A role travels downstream one cable at a time. Joins, confirmations and
//! event acknowledgements travel directly to the named challenger by radio.
use crate::{
    app::game::{Game, SupportEvent},
    shared::transport::*,
};
const MAX: usize = 18;
#[derive(Default, Clone)]
struct Roll {
    macs: [Mac; MAX],
    len: usize,
    cursor: usize,
}
impl Roll {
    fn contains(&self, id: Mac) -> bool {
        self.macs[..self.len].contains(&id)
    }
    fn add(&mut self, id: Mac) -> Option<usize> {
        if self.contains(id) {
            return None;
        }
        let slot = if self.len < MAX {
            self.len += 1;
            self.len - 1
        } else {
            let slot = self.cursor;
            self.cursor = (slot + 1) % MAX;
            slot
        };
        self.macs[slot] = id;
        Some(slot)
    }
}
#[derive(Default)]
pub struct Posse {
    upstream: Option<Mac>,
    downstream: Option<Mac>,
    challenger: Option<Mac>,
    joined: Roll,
    confirmed: Roll,
    pub(crate) seq: [u8; 4],
    phase: u8,
    new_joins: u32,
    cascade: bool,
    renew: bool,
    refresh: Option<u32>,
    announce: Option<Retry>,
    join: Option<Retry>,
    confirm: Option<Retry>,
    result: Option<Retry>,
    waiting: [Mac; MAX + 1],
    pending: usize,
    ack: Option<(Mac, u8)>,
    last_result: Option<(Mac, u8, u32)>,
    filters: [Filter; 3],
}
impl Posse {
    pub(crate) fn delivered(&mut self, now: u32, to: Mac, bytes: &[u8]) {
        for slot in [&mut self.confirm, &mut self.join, &mut self.announce] {
            if slot.as_ref().is_some_and(|q| q.matches(now, to, bytes)) {
                *slot = None;
            }
        }
    }
    pub fn topology(&mut self, up: Option<Mac>, down: Option<Mac>, game: &mut Game) {
        if self.upstream != up {
            self.upstream = up;
            self.challenger = None;
            game.reset_support();
            self.join = None;
            self.confirm = None;
            self.last_result = None;
            self.announce = None;
            self.cascade = true;
            self.result = None;
        }
        if self.downstream != down {
            if self.downstream.is_some() {
                self.joined = Roll::default();
                self.new_joins = 0;
                self.confirmed = Roll::default();
                self.result = None;
            }
            self.downstream = down;
            self.announce = None;
            self.cascade = true;
            self.renew = true;
        }
    }
    pub fn receive(&mut self, now: u32, me: Mac, from: Mac, b: &[u8], game: &mut Game) {
        if from == me || from == [0; 6] {
            return;
        }
        match b {
            [8, rest @ ..] if rest.len() == 7 && self.upstream == Some(from) => {
                if self.filters[0].duplicate(from, rest[6], now) {
                    return;
                }
                let root: Mac = rest[..6].try_into().unwrap();
                let next = (root != [0; 6] && root != me).then_some(root);
                if next != self.challenger {
                    game.reset_support();
                    self.join = None;
                    self.confirm = None;
                    self.announce = None;
                    self.challenger = next;
                }
                self.cascade = self.announce.is_none();
                self.renew = true;
            }
            [20, rest @ ..] if rest.len() == 7 && rest[..6] == me => {
                if !self.filters[1].duplicate(from, rest[6], now) {
                    if let Some(slot) = self.joined.add(from) {
                        self.new_joins |= 1 << slot;
                    }
                }
            }
            [7, rest @ ..] if rest.len() == 7 && rest[..6] == from => {
                // The matching join may arrive later. Count only their intersection.
                if !self.filters[2].duplicate(from, rest[6], now) {
                    self.confirmed.add(from);
                }
            }
            [6, event, seq, mac @ ..] if self.challenger == Some(from) && mac == from => {
                let e = match event {
                    0 => SupportEvent::Countdown,
                    1 => SupportEvent::Draw,
                    2 => SupportEvent::Win,
                    3 => SupportEvent::Loss,
                    _ => return,
                };
                if *event >= 2 && *seq != 0 {
                    self.ack = Some((from, *seq));
                    if self.last_result.is_some_and(|(m, s, t)| {
                        m == from && s == *seq && now.wrapping_sub(t) <= 2000
                    }) {
                        return;
                    }
                    self.last_result = Some((from, *seq, now));
                }
                self.confirm = None;
                game.support_event(e);
            }
            [10, seq] if self.result.is_some_and(|r| r.frame.data()[2] == *seq) => {
                if let Some(i) = self.waiting[..self.pending].iter().position(|&m| m == from) {
                    self.pending -= 1;
                    self.waiting[i] = self.waiting[self.pending];
                    if self.pending == 0 {
                        self.result = None;
                    }
                }
            }
            _ => {}
        }
    }
    fn next(&mut self, channel: usize) -> u8 {
        let seq = &mut self.seq[channel];
        *seq = seq.wrapping_add(1).max(1);
        *seq
    }
    fn directed(&mut self, now: u32, kind: u8, to: Mac, id: Mac) -> Retry {
        let mut b = [0; 8];
        b[0] = kind;
        b[1..7].copy_from_slice(&id);
        b[7] = self.next(match kind {
            20 => 0,
            7 => 1,
            _ => 2,
        });
        Retry::new(Frame::raw(to, &b), now)
    }
    pub fn size(&self) -> u8 {
        match (self.upstream, self.downstream) {
            (None, Some(m)) => self.joined.len as u8 + u8::from(!self.joined.contains(m)),
            _ => 0,
        }
    }
    pub fn count(&self) -> u8 {
        if self.upstream.is_some() || self.downstream.is_none() {
            return 0;
        }
        self.confirmed.macs[..self.confirmed.len]
            .iter()
            .filter(|&&m| self.downstream == Some(m) || self.joined.contains(m))
            .count() as u8
    }
    pub fn tick(
        &mut self,
        now: u32,
        me: Mac,
        state: u8,
        support: Option<bool>,
        send: &mut impl FnMut(&Frame) -> bool,
    ) {
        if let Some((to, s)) = self.ack.take() {
            send(&Frame::raw(to, &[10, s]));
        }
        if self.upstream.is_some() {
            if support.is_none() {
                self.confirm = None;
            }
            if let Some(root) = self.challenger {
                if self.renew {
                    self.join = Some(self.directed(now, 20, root, root));
                }
                if support.is_some_and(|press| press || self.renew) {
                    self.confirm = Some(self.directed(now, 7, root, me));
                }
            }
        }
        self.renew = false;
        let root = if self.upstream.is_some() {
            self.challenger
        } else {
            Some(me)
        };
        if let (Some(root), Some(to)) = (root, self.downstream) {
            if self.cascade || self.refresh.is_none_or(|t| now.wrapping_sub(t) > 2000) {
                self.refresh = Some(now);
                self.cascade = false;
                self.announce = Some(self.directed(now, 8, to, root));
            }
        }
        for slot in [&mut self.confirm, &mut self.join, &mut self.announce] {
            if let Some(q) = slot {
                if q.poll(now, send) != Status::Waiting {
                    *slot = None;
                }
            }
        }
        if self.upstream.is_none()
            && self.phase != state
            && (self.phase == 13 || matches!(state, 13 | 14 | 18 | 19))
        {
            let event = match state {
                13 => 0,
                // Dismounting countdown disarms supporters even on cancellation.
                _ if self.phase == 13 => 1,
                14 => 1,
                18 => 2,
                _ => 3,
            };
            if event == 0 {
                self.confirmed = Roll::default();
                self.result = None;
            }
            if let Some(direct) = self.downstream {
                let mut b = [0; 9];
                b[0] = 6;
                b[1] = event;
                b[3..].copy_from_slice(&me);
                if event < 2 {
                    send(&Frame::raw([255; 6], &b));
                } else {
                    self.pending = 1;
                    self.waiting[0] = direct;
                    for &m in &self.joined.macs[..self.joined.len] {
                        if m != direct {
                            self.waiting[self.pending] = m;
                            self.pending += 1;
                        }
                    }
                    b[2] = self.next(3);
                    self.result = Some(Retry::new(Frame::raw([255; 6], &b), now));
                }
            }
        }
        // The countdown broadcast may beat the role cascade down a long chain.
        // A first join proves that the player can now recognize this challenger.
        if self.phase == 13 && state == 13 && self.upstream.is_none() && self.downstream.is_some() {
            while self.new_joins != 0 {
                let peer = self.joined.macs[self.new_joins.trailing_zeros() as usize];
                self.new_joins &= self.new_joins - 1;
                let mut countdown = [0; 9];
                countdown[0] = 6;
                countdown[3..].copy_from_slice(&me);
                send(&Frame::raw(peer, &countdown));
            }
        }
        self.new_joins = 0;
        self.phase = state;
        if let Some(q) = &mut self.result {
            if q.poll(now, &mut |f| {
                send(f);
                false
            }) == Status::Abandoned
            {
                self.result = None;
            }
        }
    }
}

#[cfg(test)]
mod regression {
    use super::*;
    #[test]
    fn join_after_countdown_notifies_only_the_new_supporter() {
        let (head, first, late) = ([1; 6], [2; 6], [3; 6]);
        let mut p = Posse::default();
        p.topology(None, Some(first), &mut Game::new(true));
        let mut game = Game::new(true);
        let join = [20, 1, 1, 1, 1, 1, 1, 1];
        p.receive(1, head, first, &join, &mut game);
        p.tick(2, head, 13, None, &mut |_| true);
        p.receive(3, head, late, &join, &mut game);
        let mut events = 0;
        p.tick(4, head, 13, None, &mut |frame| {
            if frame.data()[0] == 6 {
                assert_eq!(frame.to, late);
                assert_eq!(frame.data(), &[6, 0, 0, 1, 1, 1, 1, 1, 1]);
                events += 1;
            }
            true
        });
        assert_eq!(events, 1);
        let mut renewed = join;
        renewed[7] = 2;
        p.receive(5, head, late, &renewed, &mut game);
        p.tick(6, head, 13, None, &mut |frame| {
            assert_ne!(frame.data()[0], 6);
            true
        });
        p.receive(7, head, [4; 6], &join, &mut game);
        p.tick(8, head, 14, None, &mut |frame| {
            assert!(!frame.data().starts_with(&[6, 0]));
            true
        });
    }
    #[test]
    fn replacement_during_countdown_is_notified_once() {
        let mut p = Posse::default();
        let head = [1; 6];
        p.topology(None, Some([2; 6]), &mut Game::new(true));
        let mut g = Game::new(true);
        let join = [20, 1, 1, 1, 1, 1, 1, 1];
        for n in 2..=19 {
            p.receive(1, head, [n; 6], &join, &mut g);
        }
        p.tick(2, head, 13, None, &mut |_| true);
        for n in [20, 21] {
            p.receive(3, head, [n; 6], &join, &mut g);
        }
        let mut seen = 0;
        for t in 4..6 {
            p.tick(t, head, 13, None, &mut |f| {
                if f.data()[0] == 6 {
                    assert_eq!(t, 4);
                    assert_eq!(f.to, [20 + seen; 6]);
                    seen += 1;
                }
                true
            });
        }
        assert_eq!(seen, 2);
        p.receive(6, head, [20; 6], &[7, 20, 20, 20, 20, 20, 20, 1], &mut g);
        assert_eq!(p.count(), 1);
        p.topology(None, None, &mut Game::new(true));
        assert_eq!(p.count(), 0);
    }
    #[test]
    fn countdown_cancellation_disarms_supporter() {
        let (head, ally) = ([1; 6], [2; 6]);
        let mut p = Posse::default();
        p.topology(None, Some(ally), &mut Game::new(true));
        let mut receiver = Posse::default();
        receiver.topology(Some(head), None, &mut Game::new(true));
        let mut game = Game::new(true);
        game.state = 21;
        let mut events = 0;
        for (now, state) in [(0, 8), (10, 13), (20, 8), (30, 8)] {
            p.tick(now, head, state, None, &mut |f| {
                if f.data()[0] == 6 {
                    events += 1;
                }
                receiver.receive(now, ally, head, f.data(), &mut game);
                true
            });
            assert_eq!(game.armed, state == 13);
        }
        assert_eq!(events, 2);
        assert!(!game.step(31, true, 1, None).supporter_confirm);
    }
    #[test]
    fn role_renewal_cannot_replay_a_previous_press() {
        let (head, me) = ([1; 6], [2; 6]);
        for event in [1, 2, 3, 4] {
            let mut p = Posse::default();
            let mut g = Game::new(true);
            g.state = 21;
            p.topology(Some(head), None, &mut g);
            p.receive(0, me, head, &[8, 1, 1, 1, 1, 1, 1, 1], &mut g);
            p.receive(1, me, head, &[6, 0, 0, 1, 1, 1, 1, 1, 1], &mut g);
            let press = g.step(2, true, 1, None).supporter_confirm;
            assert!(press);
            p.tick(2, me, 21, g.active_support(press), &mut |_| false);
            assert!(p.confirm.is_some());
            if event != 4 {
                p.receive(3, me, head, &[6, event, 1, 1, 1, 1, 1, 1, 1], &mut g);
            }
            let id = if event == 4 { 3 } else { 1 };
            p.receive(4, me, head, &[8, id, id, id, id, id, id, 2], &mut g);
            assert!(!g.armed);
            p.tick(204, me, 21, g.active_support(false), &mut |f| {
                assert_ne!(f.data()[0], 7);
                true
            });
        }
    }
    #[test]
    fn lost_disarm_does_not_renew_support_forever() {
        let mut g = Game::new(false);
        g.state = 21;
        g.support_event(SupportEvent::Countdown);
        g.step(u32::MAX - 100, true, 1, None);
        assert_eq!(g.active_support(false), Some(false));
        g.step(7900, true, 0, None);
        assert_eq!(g.active_support(false), None);
    }
    #[test]
    fn draw_without_outcome_expires_the_lock() {
        let mut g = Game::new(false);
        g.state = 21;
        g.support_event(SupportEvent::Countdown);
        g.step(0, true, 1, None);
        g.support_event(SupportEvent::Draw);
        g.step(6003, true, 0, None);
        assert!(g.confirmed);
        assert_eq!(g.active_support(false), None);
        g.step(14004, true, 0, None);
        assert!(!g.confirmed);
    }
    #[test]
    fn supporter_outcome_expires_and_clears_lock() {
        let mut g = Game::new(false);
        g.state = 21;
        g.support_event(SupportEvent::Countdown);
        assert!(g.step(100, true, 1, None).supporter_confirm);
        g.support_event(SupportEvent::Win);
        g.step(101, true, 0, None);
        assert_eq!(g.support_result, Some(true));
        assert!(g.confirmed);
        g.step(8102, true, 0, None);
        assert_eq!(g.support_result, None);
        assert!(!g.confirmed);
    }
}
