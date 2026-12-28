// One state transition per loop. Caller authenticates match identity and sender slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Draw {
    pub raw: i32,
    pub boost: u32,
    pub never: bool,
}
impl Draw {
    fn effective(self) -> i32 {
        self.raw - self.boost as i32
    }
}
#[derive(Default, Debug)]
pub struct Effects {
    pub draw: Option<Draw>,
    pub never: Option<Draw>,
    pub upload: bool,
    pub supporter_confirm: bool,
    pub send_symbol: bool,
}
#[derive(Clone, Copy, Debug)]
pub struct Record {
    pub local: Option<Draw>,
    pub remote: Option<Draw>,
    pub hunter_won: bool,
}
pub struct Game {
    pub hunter: bool,
    pub state: u8,
    pub wins: u32,
    pub losses: u32,
    pub streak: u32,
    pub records: u8,
    pub(crate) awaiting_receipt: bool,
    pub local: Option<Draw>,
    pub remote: Option<Draw>,
    pub last: Option<Record>,
    pub countdown: u8,
    pub supporters: u8,
    entered: u32,
    draw_at: u32,
    disconnected: Option<u32>,
    penalty: u32,
    won: bool,
    pub(crate) pulses: u8,
    pub matches_played: u32,
    pub last_reaction: u32,
    total_reaction: u32,
    upload_retries: u8,
    retry_pending: bool,
    pub(crate) symbol_ready: bool,
    pub(crate) symbol_loading: bool,
    pub(crate) symbol_visible: bool,
    pub(crate) symbol_sent: Option<u32>,
    pub tournament: Tournament,
    pub(crate) armed: bool,
    pub(crate) confirmed: bool,
    pub support_result: Option<bool>,
    support_result_at: Option<u32>,
}
impl Game {
    pub fn new(hunter: bool) -> Self {
        Self {
            hunter,
            state: 8,
            wins: 0,
            losses: 0,
            streak: 0,
            records: 0,
            awaiting_receipt: false,
            local: None,
            remote: None,
            last: None,
            countdown: 0,
            supporters: 0,
            entered: 0,
            draw_at: 0,
            disconnected: None,
            penalty: 0,
            won: false,
            pulses: 0,
            matches_played: 0,
            last_reaction: 0,
            total_reaction: 0,
            upload_retries: 0,
            retry_pending: false,
            symbol_ready: false,
            symbol_loading: false,
            symbol_visible: false,
            symbol_sent: None,
            tournament: Tournament::default(),
            armed: false,
            confirmed: false,
            support_result: None,
            support_result_at: None,
        }
    }
    fn enter(&mut self, state: u8, now: u32) {
        self.entered = now;
        self.state = state;
        self.disconnected = None;
        match state {
            7 => self.pulses = 0,
            13 => {
                self.countdown = 3;
                self.penalty = 0;
                self.local = None;
                self.remote = None;
            }
            14 => self.draw_at = now,
            17 => self.finish(),
            20 => {
                self.upload_retries = 0;
                self.retry_pending = false;
            }
            28 => {
                self.symbol_ready = false;
                self.symbol_loading = true;
                self.symbol_visible = false;
                self.symbol_sent = None;
            }
            21 => {
                self.armed = false;
                self.support_result = None;
                self.support_result_at = None;
                self.confirmed = false;
            }
            _ => {}
        }
    }
    pub fn start(&mut self, now: u32) {
        if self.state == 8 {
            self.enter(13, now);
        }
    }
    pub fn average_reaction(&self) -> u32 {
        self.total_reaction
            .checked_div(self.matches_played)
            .unwrap_or(0)
    }
    // Match the PDN's volatile player stats, including pity times and penalties.
    fn record_reaction(&mut self, ms: u32) {
        self.last_reaction = ms;
        self.total_reaction = self.total_reaction.wrapping_add(ms);
    }
    fn finish(&mut self) {
        self.matches_played += 1;
        self.won = match (self.local, self.remote) {
            (_, Some(b)) if b.never => true,
            (Some(a), Some(b)) if !a.never => a.effective() < b.effective(),
            _ => false,
        };
        if self.won {
            self.wins += 1;
            self.streak += 1;
        } else {
            self.losses += 1;
            self.streak = 0;
        }
        let hunter = self.tournament.slot.unwrap_or(self.hunter);
        let tie = matches!((self.local,self.remote),(Some(a),Some(b)) if !a.never&&!b.never&&a.effective()==b.effective());
        self.last = Some(Record {
            local: self.local,
            remote: self.remote,
            hunter_won: !tie && (self.won == hunter),
        });
        if self.tournament.slot.is_none() {
            self.records = self.records.saturating_add(1);
        } else {
            self.tournament.local_result(self.won);
        }
    }
    fn abandoned(&mut self, now: u32, connected: bool) -> bool {
        if connected || self.tournament.slot.is_some() {
            self.disconnected = None;
            return false;
        }
        now.wrapping_sub(*self.disconnected.get_or_insert(now)) > 500
    }
    pub fn step(
        &mut self,
        now: u32,
        connected: bool,
        presses: u8,
        remote: Option<Draw>,
    ) -> Effects {
        let mut out = Effects::default();
        let elapsed = now.wrapping_sub(self.entered);
        if (13..=16).contains(&self.state) {
            if let Some(mut d) = remote.filter(|d| d.raw >= 0) {
                d.boost = d.boost.min(270);
                d.never |= self.remote.is_some_and(|prev| prev.never);
                self.remote = Some(d);
            }
        }
        let reaction = now.wrapping_sub(self.draw_at);
        if matches!(self.state, 14 | 16) && presses > 0 && self.local.is_none() {
            self.local = Some(Draw {
                raw: reaction.wrapping_add(self.penalty) as i32,
                boost: 15 * u32::from(self.supporters.min(18)),
                never: false,
            });
            self.record_reaction(reaction.wrapping_add(self.penalty));
            out.draw = self.local;
        }
        match self.state {
            13 => {
                self.penalty = self.penalty.wrapping_add(u32::from(presses) * 75);
                if elapsed > 2000 {
                    self.countdown -= 1;
                    self.entered = now;
                }
                if self.countdown == 0 {
                    self.enter(14, now);
                } else if self.abandoned(now, connected) {
                    self.enter(8, now);
                }
            }
            14 => {
                if self.remote.is_some() {
                    self.enter(16, now);
                } else if self.local.is_some() {
                    self.enter(15, now);
                } else if elapsed > 4000 && self.tournament.slot.is_some() {
                    let won = self.tournament.slot == Some(false);
                    self.tournament.local_result(won);
                    self.enter(if won { 24 } else { 25 }, now);
                } else if !connected || elapsed > 4000 {
                    self.enter(8, now);
                }
            }
            15 | 16 => {
                let expired = elapsed > if self.state == 15 { 2500 } else { 750 };
                // Preserve the reference's press and NEVER_PRESSED on the same late tick.
                if self.state == 16 && expired {
                    self.local = Some(Draw {
                        raw: reaction as i32,
                        boost: self.local.map_or(0, |d| d.boost),
                        never: true,
                    });
                    self.record_reaction(reaction);
                    out.never = Some(Draw {
                        raw: reaction as i32,
                        boost: 0,
                        never: true,
                    });
                }
                if self.abandoned(now, connected) {
                    self.enter(8, now);
                } else if self.awaiting_receipt && self.state == 16 && self.local.is_some() {
                    self.enter(15, now);
                } else if expired
                    && (self.remote.is_none() || self.awaiting_receipt)
                    && self.tournament.slot.is_none()
                {
                    // A radio timeout is not evidence of a loss.
                    self.enter(8, now);
                } else if expired
                    || (!self.awaiting_receipt && self.remote.is_some() && self.local.is_some())
                {
                    self.enter(17, now);
                }
            }
            17 => {
                let phase = match (self.tournament.slot.is_some(), self.won) {
                    (true, true) => 24,
                    (true, false) => 25,
                    (false, true) => 18,
                    (false, false) => 19,
                };
                self.enter(phase, now);
            }
            18 | 19 if elapsed > 8000 => {
                self.enter(20, now);
                out.upload = true;
            }
            20 if elapsed > 10000 => self.enter(6, now),
            6 if elapsed > 60000 => self.enter(7, now),
            7 if elapsed > 100 => {
                self.pulses += 1;
                self.entered = now;
                if self.pulses > 20 {
                    self.enter(8, now);
                }
            }
            21 if !connected => self.enter(8, now),
            21 if self.support_result.is_some() => {
                if now.wrapping_sub(*self.support_result_at.get_or_insert(now)) > 8000 {
                    self.support_result = None;
                    self.support_result_at = None;
                    self.confirmed = false;
                }
            }
            21 if self.armed && !self.confirmed && presses > 0 => {
                out.supporter_confirm = true;
                self.confirmed = true;
            }
            27 if elapsed > 2000 => {
                self.tournament = Tournament::default();
                self.enter(8, now);
            }
            28 | 29 if !connected => self.enter(8, now),
            28 if self.symbol_ready && presses > 0 => {
                out.send_symbol = true;
                self.symbol_sent = Some(now);
                self.symbol_loading = false;
                self.symbol_visible = true;
            }
            28 if self.symbol_sent.is_none() && elapsed > 500 => {
                self.symbol_loading = false;
                self.symbol_visible = !self.symbol_visible;
                self.entered = now;
            }
            _ => {}
        }
        out
    }
}
#[derive(Clone, Copy)]
pub enum SupportEvent {
    Countdown,
    Draw,
    Win,
    Loss,
}
#[derive(Clone, Copy)]
pub enum SymbolEvent {
    Offered { local: u8, fdn: u8 },
    Refresh,
    Success,
}
impl Game {
    /// Idle inputs are decoded peer profiles and session facts, not raw frames.
    pub fn hub(&mut self, now: u32, opponent_hunter: Option<bool>, fdn: bool) {
        let supporter = opponent_hunter == Some(self.hunter);
        match self.state {
            8 if supporter => self.enter(21, now),
            8 if fdn => self.enter(28, now),
            21 if !supporter => self.enter(8, now),
            _ => {}
        }
    }
    pub fn support_event(&mut self, event: SupportEvent) {
        if self.state != 21 {
            return;
        }
        self.armed = matches!(event, SupportEvent::Countdown);
        match event {
            SupportEvent::Countdown => {
                self.confirmed = false;
                self.support_result = None;
                self.support_result_at = None;
            }
            SupportEvent::Win | SupportEvent::Loss => {
                let won = matches!(event, SupportEvent::Win);
                if self.support_result != Some(won) {
                    self.support_result_at = None;
                }
                self.support_result = Some(won);
            }
            SupportEvent::Draw => {}
        }
    }
    /// MACs are mapped to stable bit positions by the caller.
    pub fn support_roster(&mut self, live: u64, confirmed: u64) {
        self.supporters = (live & confirmed).count_ones().min(18) as u8;
    }
    pub fn symbol(&mut self, now: u32, event: SymbolEvent) {
        match (self.state, event) {
            (28, SymbolEvent::Offered { local, fdn }) if local == fdn => self.symbol_ready = true,
            (28, SymbolEvent::Success) => self.enter(29, now),
            (28 | 29, SymbolEvent::Refresh) => {
                self.enter(28, now);
                self.symbol_loading = false;
                self.symbol_visible = true;
            }
            _ => {}
        }
    }
    pub fn upload_progress(&mut self, now: u32) {
        if self.state == 20 {
            self.entered = now;
        }
    }
    /// Successful upload clears the persisted-count model only for a pending request.
    pub fn upload_response(&mut self, now: u32, success: bool) {
        if self.state != 20 || self.retry_pending {
            return;
        }
        if success {
            self.records = 0;
            self.enter(6, now);
        } else if self.upload_retries < 3 {
            self.upload_retries += 1;
            self.entered = now;
            self.retry_pending = true;
        } else {
            self.enter(6, now);
        }
    }
    pub fn wifi_ready(&mut self) -> bool {
        self.state == 20 && core::mem::take(&mut self.retry_pending)
    }
}

/// IDs are ranks in the sorted MAC roster. The order array holds the shuffled
/// bracket supplied by the coordinator. Network authentication lives upstream.
#[derive(Default)]
pub struct Tournament {
    pub slot: Option<bool>,
    me: u8,
    size: u8,
    pub(crate) confirmed: u64,
    broken: Option<u32>,
    short: Option<u32>,
    order: Round,
    cursor: usize,
    pub eliminated: u64,
    pub pair: Option<[u8; 2]>,
    pub index: Option<u8>,
    pub winner: Option<u8>,
}
struct Round {
    ids: [u8; 64],
    len: usize,
}
impl Default for Round {
    fn default() -> Self {
        Self {
            ids: [0; 64],
            len: 0,
        }
    }
}
fn mask(size: u8) -> u64 {
    if size == 64 {
        u64::MAX
    } else {
        (1u64 << size) - 1
    }
}
impl Tournament {
    fn local_result(&mut self, won: bool) {
        if let Some([a, b]) = self.pair {
            if won {
                self.eliminated |= 1 << if a == self.me { b } else { a };
                self.pair = None;
            }
        }
    }
    /// Caller supplies an authenticated result. Only the head folds in late results.
    pub fn result(&mut self, index: u8, winner: u8, loser: u8, head: bool) -> bool {
        let Some(current) = self.index else {
            return false;
        };
        if self.winner.is_some()
            || winner >= self.size
            || loser >= self.size
            || index > current
            || (!head && index != current)
            || self.eliminated & (1 << loser) != 0
        {
            return false;
        }
        self.eliminated |= 1 << loser;
        if index == current {
            self.pair = None;
        }
        true
    }
}
impl Game {
    pub fn propose(&mut self, now: u32, me: u8, size: u8) {
        if self.state != 8 || size == 0 || me >= size {
            return;
        }
        if size > 64 {
            self.enter(27, now);
            return;
        }
        self.resize_proposal(now, me, size);
    }
    pub(crate) fn cancel_proposal(&mut self, now: u32) {
        self.tournament = Tournament::default();
        self.enter(8, now);
    }
    pub(crate) fn resize_proposal(&mut self, now: u32, me: u8, size: u8) {
        self.tournament = Tournament {
            me,
            size,
            ..Tournament::default()
        };
        self.enter(22, now);
    }
    pub fn confirm(&mut self, member: u8) -> bool {
        let t = &mut self.tournament;
        if self.state != 22 || member >= t.size {
            return false;
        }
        t.confirmed |= 1 << member;
        t.size >= 2 && t.confirmed == mask(t.size)
    }
    /// The head calls this after all confirms, peers on receipt of its bracket.
    pub fn bracket(&mut self, now: u32, order: &[u8]) -> bool {
        let t = &mut self.tournament;
        if self.state != 22 || order.len() != t.size as usize || t.size < 2 {
            return false;
        }
        let mut used = 0u64;
        for &id in order {
            if id >= t.size || used & (1 << id) != 0 {
                return false;
            }
            used |= 1 << id;
        }
        t.order.ids[..order.len()].copy_from_slice(order);
        t.order.len = order.len();
        self.enter(23, now);
        true
    }
    pub fn abort(&mut self, now: u32) {
        if self.tournament.size != 0 && !matches!(self.state, 26 | 27) {
            self.tournament = Tournament::default();
            self.enter(27, now);
        }
    }
    pub fn ring(&mut self, now: u32, closed: bool, head: bool) {
        if self.state == 26 && !closed {
            self.tournament = Tournament::default();
            self.enter(6, now);
            return;
        }
        let t = &mut self.tournament;
        if t.size == 0 || self.state == 26 {
            return;
        }
        if closed {
            t.broken = None;
        } else if now.wrapping_sub(*t.broken.get_or_insert(now)) > 500 {
            self.abort(now);
            return;
        }
        if head && self.state == 22 && t.size < 2 && t.confirmed != 0 {
            if now.wrapping_sub(*t.short.get_or_insert(now)) > 3000 {
                self.abort(now);
            }
        } else {
            t.short = None;
        }
    }
    pub fn standings(&mut self, now: u32, winner: u8) {
        if winner < self.tournament.size && matches!(self.state, 23..=25) {
            self.tournament.winner = Some(winner);
            self.enter(26, now);
        }
    }
    pub fn pairing(&mut self, now: u32, index: u8, [a, b]: [u8; 2], snapshot: u64) -> bool {
        let t = &mut self.tournament;
        if !matches!(self.state, 23..=25)
            || t.index.is_some_and(|prev| index <= prev)
            || a >= t.size
            || b >= t.size
            || a == b
            || snapshot & (!mask(t.size) | (1 << a) | (1 << b)) != 0
        {
            return false;
        }
        t.eliminated = snapshot;
        t.index = Some(index);
        t.pair = Some([a, b]);
        if t.me == a || t.me == b {
            t.slot = Some(t.me == a.min(b));
            self.enter(13, now);
        } else {
            t.slot = None;
            if self.state != 25 || snapshot & (1 << t.me) == 0 {
                self.enter(24, now);
            }
        }
        true
    }
    /// Head only. Pending bracket deliveries block progression. Each round
    /// preserves the order of survivors, including an odd final player's bye.
    pub fn advance(&mut self, now: u32, acks_pending: bool) -> Option<[u8; 2]> {
        if acks_pending
            || !matches!(self.state, 23..=25)
            || (self.state == 23 && now.wrapping_sub(self.entered) <= 5000)
        {
            return None;
        }
        let t = &mut self.tournament;
        if t.pair.is_some() {
            return None;
        }
        let ids = &mut t.order.ids;
        let pair = loop {
            if t.cursor + 1 < t.order.len {
                let [a, b] = [ids[t.cursor], ids[t.cursor + 1]];
                t.cursor += 2;
                if t.eliminated & ((1 << a) | (1 << b)) == 0 {
                    break [a, b];
                }
            } else {
                let mut n = 0;
                for i in 0..t.order.len {
                    if t.eliminated & (1 << ids[i]) == 0 {
                        ids[n] = ids[i];
                        n += 1;
                    }
                }
                if n == 0 {
                    self.abort(now);
                    return None;
                }
                if n == 1 {
                    let winner = ids[0];
                    self.standings(now, winner);
                    return None;
                }
                t.order.len = n;
                t.cursor = 0;
            }
        };
        let index = t.index.map_or(0, |i| i + 1);
        let snapshot = t.eliminated;
        self.pairing(now, index, pair, snapshot).then_some(pair)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn countdown(g: &mut Game, now: u32) -> u32 {
        let mut t = now;
        for _ in 0..3 {
            t = t.wrapping_add(2001);
            g.step(t, true, 0, None);
        }
        assert_eq!(g.state, 14);
        t
    }
    fn normal(raw: i32) -> Draw {
        Draw {
            raw,
            boost: 0,
            never: false,
        }
    }
    #[test]
    fn grace_legacy_dual_emission_across_wrap() {
        let mut g = Game::new(true);
        let t = u32::MAX - 6100;
        g.start(t);
        let draw = countdown(&mut g, t);
        g.step(draw + 1, true, 0, Some(normal(1000)));
        let events = g.step(draw.wrapping_add(752), true, 1, None);
        assert_eq!(events.draw, Some(normal(752)));
        assert!(events.never.unwrap().never);
        assert_eq!((g.state, g.losses, g.records), (17, 1, 1));
    }
    #[test]
    fn timed_out_duel_is_unscored_without_peer_evidence() {
        for hunter in [false, true] {
            let mut g = Game::new(hunter);
            g.start(0);
            let t = countdown(&mut g, 0);
            g.step(t + 150, true, 1, None);
            assert_eq!(g.state, 15);
            g.step(t + 2651, true, 0, None);
            assert_eq!((g.state, g.wins, g.losses, g.records), (8, 0, 0, 0));
            assert!(g.last.is_none());
        }
    }
    #[test]
    fn tied_display_and_record() {
        for hunter in [false, true] {
            let mut g = Game::new(hunter);
            g.start(0);
            let t = countdown(&mut g, 0);
            g.step(t + 12, true, 1, Some(normal(12)));
            g.step(t + 13, true, 0, None);
            assert_eq!(g.losses, 1);
            assert!(!g.last.unwrap().hunter_won);
        }
    }
    #[test]
    fn upload_retries_and_sleep() {
        let mut g = Game::new(true);
        g.records = 2;
        g.enter(20, 0);
        for i in 1..=3 {
            g.upload_response(i, false);
            assert!(g.wifi_ready());
            assert!(!g.wifi_ready());
        }
        g.upload_response(4, false);
        assert_eq!((g.state, g.records), (6, 2));
        g.upload_response(5, true);
        assert_eq!(g.records, 2);
        g.step(60004, true, 0, None);
        assert_eq!(g.state, 6);
        g.step(60005, true, 0, None);
        assert_eq!(g.state, 7);
        for i in 1..=21 {
            g.step(60005 + 101 * i, true, 0, None);
        }
        assert_eq!(g.state, 8);
        g.enter(20, 64000);
        g.upload_response(64001, true);
        assert_eq!((g.state, g.records), (6, 0));
    }
    #[test]
    fn supporter_and_symbol() {
        let mut g = Game::new(false);
        g.hub(0, Some(false), false);
        assert_eq!(g.state, 21);
        assert!(!g.step(1, true, 1, None).supporter_confirm);
        g.support_event(SupportEvent::Countdown);
        assert!(g.step(2, true, 1, None).supporter_confirm);
        assert!(!g.step(3, true, 1, None).supporter_confirm);
        g.support_event(SupportEvent::Draw);
        g.hub(4, None, false);
        g.hub(5, None, true);
        assert_eq!(g.state, 28);
        g.symbol(6, SymbolEvent::Offered { local: 4, fdn: 4 });
        assert!(g.step(7, true, 1, None).send_symbol);
        g.symbol(8, SymbolEvent::Success);
        g.step(5000, true, 0, None);
        assert_eq!(g.state, 29);
        g.symbol(5001, SymbolEvent::Refresh);
        assert_eq!(g.state, 28);
        assert!(!g.step(5002, true, 1, None).send_symbol);
        g.step(5003, false, 0, None);
        assert_eq!(g.state, 8);
    }
    #[test]
    fn supporter_filter_and_cap() {
        let mut g = Game::new(true);
        g.support_roster(0b1011, 0b1101);
        assert_eq!(g.supporters, 2);
        g.support_roster(u64::MAX, u64::MAX);
        g.start(0);
        let t = countdown(&mut g, 0);
        assert_eq!(g.step(t + 100, true, 1, None).draw.unwrap().boost, 270);
    }
    #[test]
    fn odd_bracket_and_tournament_roles() {
        let mut g = Game::new(false);
        g.propose(0, 0, 3);
        assert_eq!(g.state, 22);
        assert!(!g.confirm(1));
        assert!(!g.confirm(1));
        assert!(!g.confirm(0));
        assert!(g.confirm(2));
        assert!(!g.bracket(1, &[0, 0, 2]));
        assert!(g.bracket(1, &[1, 2, 0]));
        assert_eq!(g.advance(5001, false), None);
        assert_eq!(g.advance(5002, true), None);
        assert_eq!(g.advance(5003, false), Some([1, 2]));
        assert_eq!(g.state, 24);
        assert!(!g.tournament.result(1, 1, 2, true));
        assert!(g.tournament.result(0, 1, 2, true));
        assert!(!g.tournament.result(0, 1, 2, true));
        assert_eq!(g.advance(5004, false), Some([1, 0]));
        assert_eq!(g.tournament.slot, Some(true));
        assert!(!g.hunter);
        let t = countdown(&mut g, 5004);
        g.step(t + 100, true, 1, Some(normal(200)));
        g.step(t + 101, true, 0, None);
        g.step(t + 102, true, 0, None);
        assert_eq!((g.state, g.records, g.wins), (24, 0, 1));
        assert_eq!(g.advance(t + 103, false), None);
        assert_eq!(g.state, 26);
        assert_eq!(g.tournament.winner, Some(0));
        g.abort(t + 104);
        assert_eq!(g.state, 26);
        g.ring(t + 105, false, true);
        assert_eq!(g.state, 6);
    }
    #[test]
    fn aborted_and_short_ring() {
        let mut g = Game::new(true);
        g.propose(0, 0, 1);
        g.confirm(0);
        g.ring(1, true, true);
        g.ring(3001, true, true);
        assert_eq!(g.state, 22);
        g.ring(3002, true, true);
        assert_eq!(g.state, 27);
        g.step(5003, false, 0, None);
        assert_eq!(g.state, 8);
        g.propose(5004, 0, 2);
        g.ring(5005, false, false);
        g.ring(5505, false, false);
        assert_eq!(g.state, 22);
        g.ring(5506, false, false);
        assert_eq!(g.state, 27);
    }
    #[test]
    fn stale_and_invalid_pairings() {
        let mut g = Game::new(false);
        g.propose(0, 0, 2);
        g.bracket(1, &[0, 1]);
        assert!(!g.pairing(2, 0, [0, 1], 4));
        assert!(!g.pairing(2, 0, [0, 1], 2));
        assert!(g.pairing(2, 1, [0, 1], 0));
        let t = countdown(&mut g, 2);
        g.step(t + 4001, true, 0, None);
        assert_eq!(g.state, 25);
        assert!(!g.pairing(t + 4002, 0, [0, 1], 0));
        assert_eq!(g.records, 0);
    }
}
