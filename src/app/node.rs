// Single owner of the game, discovery state and bounded reliable sends.
// A false send result may still be queued. The board reports completion via delivered().
use crate::{
    app::game::{Draw, Effects, Game},
    app::messages::*,
    shared::discovery::Discovery,
    shared::transport::*,
};
#[derive(Clone, Copy)]
struct Session {
    other: [u8; 4],
    peer: Mac,
    id: Id,
    since: u32,
    ready: bool,
}
pub struct Node {
    /// Suspend admission during provisioning or storage backpressure. Discovery,
    /// control messages, outstanding retries and active games keep advancing.
    pub blocked: bool,
    pub reception: Reception,
    last_profile: Option<[u8; 28]>,
    pub wire_id: [u8; 4],
    pub symbol: u8,
    pub wire_profile: Option<[u8; 28]>,
    report: Option<crate::app::ring::Report>,
    symbol_tx: Option<Retry>,
    symbol_rx: Filter,
    head: crate::app::head::Head,
    pub ring: crate::app::ring::Ring,
    // A result and the next coordinator command can arrive in one RX batch.
    acks: [Option<Packet<3>>; 4],
    me: Mac,
    posse: crate::app::posse::Posse,
    pub links: Discovery,
    pub game: Game,
    local: Profile,
    context: [Option<Retry>; 2],
    match_tx: Option<Retry>,
    pending_draw: Option<(Mac, Id, bool, Draw, u32)>,
    last_match_send: u32,
    acknowledge_draw: Option<(Mac, Id, bool)>,
    session: Option<Session>,
    duplicate: Filter,
    context_rx: [Filter; 2],
    seq: [u8; 4],
    incoming: Option<Draw>,
    role: u8,
}
impl Node {
    pub fn posse_size(&self) -> u8 {
        self.posse.size()
    }

    pub fn completed(&self) -> Option<crate::api::Legacy> {
        if self.game.state != 17 || self.game.tournament.slot.is_some() {
            return None;
        }
        let s = self.session?;
        let r = self.game.last?;
        let local = (self.wire_id, r.local.map_or(0, |d| d.raw));
        let remote = (s.other, r.remote.map_or(0, |d| d.raw));
        let (h, b) = if self.local.hunter {
            (local, remote)
        } else {
            (remote, local)
        };
        Some(crate::api::Legacy {
            id: s.id,
            hunter: h.0,
            bounty: b.0,
            hunter_won: r.hunter_won,
            hunter_ms: h.1,
            bounty_ms: b.1,
        })
    }

    pub fn new(mac: Mac, local: Profile) -> Self {
        Self {
            me: mac,
            blocked: false,
            reception: Reception::default(),
            last_profile: None,
            wire_id: local.digits(),
            symbol: (local.number % 5) as u8,
            wire_profile: None,
            report: None,
            symbol_tx: None,
            symbol_rx: Default::default(),
            head: Default::default(),
            ring: {
                let mut ring = crate::app::ring::Ring::new(mac);
                ring.set_name(&local.digits());
                ring
            },
            acks: [None; 4],
            posse: Default::default(),
            links: Discovery::new(mac),
            game: Game::new(local.hunter),
            local,
            context: [None; 2],
            match_tx: None,
            pending_draw: None,
            last_match_send: 0,
            acknowledge_draw: None,
            session: None,
            duplicate: Filter::default(),
            context_rx: Default::default(),
            seq: [0; 4],
            incoming: None,
            role: 0,
        }
    }
    /// Select the cable protocol before processing either jack.
    pub fn use_cable_roster(&mut self) {
        self.links.use_cable_roster();
        self.head.numbered = true;
    }

    /// Hardware provides independent initial counters. Host replays keep deterministic zero seeds.
    pub fn seed_sequences(&mut self, seeds: [u8; 12]) {
        self.seq.copy_from_slice(&seeds[..4]);
        self.posse.seq.copy_from_slice(&seeds[4..8]);
        self.links.seed_roster([seeds[8], seeds[9], seeds[10]]);
        self.head.seq = seeds[11];
    }
    fn next(&mut self, channel: usize) -> u8 {
        let s = &mut self.seq[channel];
        *s = s.wrapping_add(1).max(1);
        *s
    }
    fn opponent(&self) -> Option<Mac> {
        let j = usize::from(!self.local.hunter);
        if self.links.connected(j) && self.links.kind(j) == 1 && !self.links.ring() {
            self.links.peer(j)
        } else {
            None
        }
    }
    fn clear(&mut self) {
        self.session = None;
        self.game.awaiting_receipt = false;
        self.pending_draw = None;
        self.acknowledge_draw = None;
        self.match_tx = None;
        self.incoming = None;
    }
    fn match_retry_due(&self, now: u32) -> bool {
        self.match_tx.is_none() && now.wrapping_sub(self.last_match_send) >= 75
    }
    fn enqueue_offer(&mut self, now: u32, to: Mac, id: Id) {
        self.enqueue(
            now,
            to,
            id,
            self.local.hunter,
            MatchCommand::Offer { receipts: true },
        );
    }
    fn enqueue(&mut self, now: u32, to: Mac, id: Id, slot: bool, cmd: MatchCommand) {
        self.last_match_send = now;
        let frame = Frame::command(to, self.wire_id, slot, id, cmd, self.next(0));
        self.match_tx = Some(Retry::new(frame, now));
    }
    fn receive_draw(&mut self, from: Mac, id: Id, slot: bool, draw: Draw) {
        self.acknowledge_draw = Some((from, id, slot));
        // A late legacy press may arrive after its final NEVER_PRESSED.
        if !self.incoming.is_some_and(|d| d.never) {
            self.incoming = Some(draw);
        }
    }
    fn queue_ack(&mut self, from: Mac, bytes: [u8; 3]) {
        if self
            .acks
            .iter()
            .flatten()
            .any(|p| p.to == from && p.data() == bytes)
        {
            return;
        }
        if let Some(s) = self.acks.iter_mut().find(|s| s.is_none()) {
            *s = Some(Packet::raw(from, &bytes));
        }
    }
    fn finish_match_send(&mut self, now: u32, status: Status) {
        let Some(q) = self.match_tx.take() else {
            return;
        };
        if matches!(
            Message::parse(q.frame.data()),
            Some((_, Message::Match(_, _, _, MatchCommand::Accept { .. })))
        ) {
            if status == Status::Delivered {
                if let Some(s) = self.session.as_mut().filter(|s| !s.ready) {
                    s.ready = true;
                    self.game.start(now);
                }
            } else {
                self.clear()
            }
        }
    }
    /// Asynchronous completions may arrive after supersession or disconnect.
    /// Match the exact peer and payload, including the sequence number.
    pub fn delivered(&mut self, now: u32, to: Mac, bytes: &[u8]) {
        if self
            .match_tx
            .as_ref()
            .is_some_and(|q| q.matches(now, to, bytes))
        {
            self.finish_match_send(now, Status::Delivered);
        }
        for slot in self
            .context
            .iter_mut()
            .chain(core::iter::once(&mut self.symbol_tx))
        {
            if slot.as_ref().is_some_and(|q| q.matches(now, to, bytes)) {
                *slot = None
            }
        }
        self.posse.delivered(now, to, bytes);
        self.links.roster_delivered(now, to, bytes);
    }
    pub fn receive(&mut self, now: u32, from: Mac, bytes: &[u8]) {
        if let [12, 3, seq] = bytes {
            if let Some(q) = &mut self.report {
                q.ack(&self.ring, from, *seq)
            }
            return;
        }
        if let [13, seq, cmd, 0, 0, 0, symbol, 0, 0, 0] = bytes {
            use crate::app::game::SymbolEvent;
            if self.links.peer(0) == Some(from)
                && self.links.connected(0)
                && self.links.kind(0) == 2
                && !self.symbol_rx.duplicate(from, *seq, now)
            {
                let event = match cmd {
                    0 if *symbol < 5 => SymbolEvent::Offered {
                        local: self.symbol,
                        fdn: *symbol,
                    },
                    1 => SymbolEvent::Success,
                    2 => SymbolEvent::Refresh,
                    _ => return,
                };
                self.game.symbol(now, event);
                self.symbol_tx = None;
            }
            return;
        }
        if self.links.roster_rx(now, from, bytes) {
            return;
        }
        if matches!(bytes.first(), Some(11 | 12)) && self.head.active() {
            if let Some(ack) = self
                .head
                .receive(now, from, bytes, &mut self.ring, &mut self.game)
            {
                self.queue_ack(from, ack);
            }
            return;
        }
        if bytes.first() == Some(&11) {
            if !(self.blocked && self.game.state == 8)
                && self.links.ring()
                && self.links.role() != 3
            {
                if let Some(ack) =
                    self.ring
                        .receive(now, self.links.head(), from, bytes, &mut self.game)
                {
                    self.queue_ack(from, ack);
                }
            }
            return;
        }
        self.posse
            .receive(now, self.me, from, bytes, &mut self.game);
        let Some((seq, msg)) = Message::parse(bytes) else {
            return;
        };
        let channel = match msg {
            Message::Profile(..) => Some(0),
            Message::Fdn => Some(1),
            _ => None,
        };
        if channel.is_some_and(|i| self.context_rx[i].duplicate(from, seq, now)) {
            return;
        }
        match msg {
            Message::Fdn => self.links.context(now, from, 2),
            Message::Profile(profile, _) => {
                self.links
                    .context_with_flag(now, from, 1, Some(profile.hunter))
            }
            Message::Match(id, hunter, player, cmd) => {
                if self.blocked && self.game.state == 8 {
                    return;
                }
                if let MatchCommand::Receipt = cmd {
                    if self.pending_draw.is_some_and(|(peer, mid, slot, _, _)| {
                        peer == from && id == mid && slot != hunter
                    }) {
                        self.pending_draw = None;
                        self.match_tx = None;
                        self.game.awaiting_receipt = false;
                    }
                    return;
                }
                if let Some((peer, match_id, slot)) = self.ring.duel(&self.game) {
                    if from == peer
                        && match_id == id
                        && hunter != slot
                        && !self.duplicate.duplicate(from, seq, now)
                    {
                        if let MatchCommand::Result(d) = cmd {
                            self.receive_draw(from, id, slot, d);
                        }
                    }
                    return;
                }
                if self.opponent() != Some(from) || self.duplicate.duplicate(from, seq, now) {
                    return;
                }
                if let MatchCommand::Offer { receipts } = cmd {
                    // A lost match-ID response must not reset a live countdown.
                    let repeated_offer = !self.local.hunter
                        && hunter
                        && self.game.state == 13
                        && self
                            .session
                            .is_some_and(|s| s.ready && s.peer == from && s.id == id);
                    if !repeated_offer {
                        if self.game.state != 8
                            || self.session.is_some()
                            || self.game.records as usize >= crate::shared::journal::LIMIT
                        {
                            return;
                        }
                        if hunter == self.local.hunter {
                            self.enqueue(now, from, id, self.local.hunter, MatchCommand::Reject);
                            return;
                        }
                        self.game.awaiting_receipt = receipts;
                        self.session = Some(Session {
                            other: player,
                            peer: from,
                            id,
                            since: now,
                            ready: false,
                        });
                    }
                    self.enqueue(
                        now,
                        from,
                        id,
                        self.local.hunter,
                        MatchCommand::Accept { receipts: true },
                    );
                    return;
                }
                let Some(s) = self
                    .session
                    .as_mut()
                    .filter(|s| s.peer == from && s.id == id)
                else {
                    return;
                };
                match cmd {
                    // Legacy ACKs are bound to the active MAC and match ID above.
                    // Only the initiator may accept one. Role is checked on initiation.
                    MatchCommand::Accept { receipts } if self.local.hunter && !s.ready => {
                        self.game.awaiting_receipt = receipts;
                        s.other = player;
                        s.ready = true;
                        self.match_tx = None;
                        self.game.start(now);
                    }
                    MatchCommand::Reject if self.local.hunter && !s.ready => self.clear(),
                    MatchCommand::Result(d) if s.ready && hunter != self.local.hunter => {
                        self.receive_draw(from, id, self.local.hunter, d);
                    }
                    _ => {}
                }
            }
        }
    }
    pub fn tick(
        &mut self,
        now: u32,
        presses: u8,
        random: impl FnOnce() -> [u8; 16],
        mut send: impl FnMut(&Frame) -> bool,
    ) -> Effects {
        let requests = self.links.tick(now);
        self.links.roster_tx(now, &mut send);
        for f in self.acks.iter_mut().filter_map(Option::take) {
            send(&f.expand());
        }
        if self.links.ring() {
            self.ring
                .reconcile_head(now, self.links.head(), &mut self.game);
        }
        if self.head.active() || (self.links.roster_ready() && !self.blocked) {
            self.head.tick(
                now,
                self.links.roster_ready(),
                self.links.members(),
                presses > 0,
                &mut self.ring,
                &mut self.game,
                &mut send,
            );
        } else if let Some(b) = self
            .ring
            .tick(now, self.links.ring(), presses > 0, &mut self.game)
        {
            send(&Frame::raw([255; 6], &b));
        }
        if (matches!(self.game.state, 22..=27) || self.game.tournament.slot.is_some())
            && self.session.is_some()
        {
            self.clear();
        }
        let duel = self.ring.duel(&self.game);
        let role = self.links.role();
        let refresh = role != self.role || self.wire_profile != self.last_profile;
        self.last_profile = self.wire_profile;
        for (j, request) in requests.into_iter().enumerate() {
            let peer = self.links.peer(j);
            if self.context[j].is_some_and(|r| Some(r.frame.to) != peer) {
                self.context[j] = None
            }
            if let Some(mac) = peer {
                if refresh && j == 1 && self.links.peer(0) == peer {
                    self.context[j] = None;
                } else if request.is_some() || refresh {
                    let seq = self.next(1);
                    let f = match self.wire_profile {
                        Some(p) => Frame::wire_profile(mac, p, role, seq),
                        None => Frame::profile(mac, self.local, role, seq),
                    };
                    self.context[j] = Some(Retry::new(f, now));
                }
            }
            if let Some(q) = &mut self.context[j] {
                if q.poll(now, &mut send) != Status::Waiting {
                    self.context[j] = None
                }
            }
        }
        self.role = role;
        let peer = self.opponent();
        if self.session.is_some_and(|s| {
            !s.ready && (self.blocked || Some(s.peer) != peer || now.wrapping_sub(s.since) > 3250)
        }) {
            self.clear()
        }
        if !self.blocked
            && self.local.hunter
            && self.links.duel_ready(now)
            && self.game.state == 8
            && self.session.is_none()
            && (self.game.records as usize) < crate::shared::journal::LIMIT
        {
            if let Some(m) = peer.filter(|_| self.links.profile_flag(0) == Some(false)) {
                let id = id(random());
                self.session = Some(Session {
                    peer: m,
                    other: [0; 4],
                    id,
                    since: now,
                    ready: false,
                });
                self.enqueue_offer(now, m, id);
            }
        }
        let j = usize::from(!self.local.hunter);
        let role = peer.and(self.links.profile_flag(j));
        let fdn = self.links.connected(0) && self.links.kind(0) == 2;
        if self.session.is_none() && !(self.blocked && self.game.state == 8) {
            self.game.hub(now, role, fdn);
        }
        let down = self.links.peer(1 - j).filter(|_| {
            self.links.profile_flag(1 - j) == Some(self.local.hunter)
                && self.links.connected(1 - j)
                && !self.links.ring()
        });
        self.posse.topology(
            peer.filter(|_| role == Some(self.local.hunter)),
            down,
            &mut self.game,
        );
        self.game.supporters = self.posse.count();
        let linked = match self.game.state {
            _ if duel.is_some() => true,
            21 => peer.is_some(),
            28 | 29 => fdn,
            _ => self.session.is_some_and(|s| Some(s.peer) == peer),
        };
        let effects = self.game.step(now, linked, presses, self.incoming.take());
        if let Some(b) = self
            .ring
            .result(&self.game, self.seq[3].wrapping_add(1).max(1))
        {
            self.next(3);
            self.report = Some(crate::app::ring::Report::start(
                now,
                &self.ring,
                self.links.head(),
                b,
            ));
        }
        if self
            .report
            .as_mut()
            .is_some_and(|q| q.done(now, &mut self.seq[3], &mut send))
        {
            self.report = None;
        }
        if effects.send_symbol && fdn {
            if let Some(to) = self.links.peer(0) {
                let b = [13, self.next(2), 0, 0, 0, 0, self.symbol, 0, 0, 0];
                self.symbol_tx = Some(Retry::new(Frame::raw(to, &b), now));
            }
        }
        if let Some(q) = &mut self.symbol_tx {
            if !fdn
                || Some(q.frame.to) != self.links.peer(0)
                || q.poll(now, &mut send) != Status::Waiting
            {
                self.symbol_tx = None;
            }
        }
        if let Some(s) = self.session.filter(|s| !s.ready && self.local.hunter) {
            if self.match_retry_due(now) {
                self.enqueue_offer(now, s.peer, s.id);
            }
        }
        if self.session.is_some_and(|s| s.ready) && self.game.state == 8 {
            self.clear();
        }
        if let Some((peer, id, slot)) = self.acknowledge_draw.take() {
            let frame = Frame::command(
                peer,
                self.wire_id,
                slot,
                id,
                MatchCommand::Receipt,
                self.next(0),
            );
            send(&frame);
        }
        // Retry for up to 2 s unless the peer acknowledges the result first.
        let target = duel.or_else(|| {
            self.session
                .filter(|s| s.ready)
                .map(|s| (s.peer, s.id, self.local.hunter))
        });
        if let Some((peer, id, slot)) = target {
            // Receipts identify the match, not an individual outcome. Only legacy
            // peers need a provisional late press before the final NEVER_PRESSED.
            if duel.is_none() && !self.game.awaiting_receipt && effects.never.is_some() {
                if let Some(d) = effects.draw {
                    let frame = Frame::command(
                        peer,
                        self.wire_id,
                        slot,
                        id,
                        MatchCommand::Result(d),
                        self.next(0),
                    );
                    send(&frame);
                }
            }
            if let Some(d) = effects.never.or(effects.draw) {
                self.pending_draw = Some((peer, id, slot, d, now));
                self.enqueue(now, peer, id, slot, MatchCommand::Result(d));
            }
        }
        if let Some((peer, id, slot, draw, start)) = self.pending_draw {
            if now.wrapping_sub(start) > 2000 {
                self.pending_draw = None;
                self.match_tx = None;
            } else if self.match_retry_due(now) {
                self.enqueue(now, peer, id, slot, MatchCommand::Result(draw));
            }
        }
        if let Some(q) = &mut self.match_tx {
            let status = q.poll(now, &mut send);
            if status != Status::Waiting {
                self.finish_match_send(now, status);
            }
        }
        self.posse.tick(
            now,
            self.me,
            self.game.state,
            self.game.active_support(effects.supporter_confirm),
            &mut send,
        );
        effects
    }
}

#[cfg(test)]
mod sequence_tests {
    use super::*;
    #[test]
    fn independently_seeded_nonzero_channels() {
        let mut node = Node::new(
            [1; 6],
            Profile {
                hunter: true,
                number: 5,
            },
        );
        node.seed_sequences([255, 254, 0, 42, 13, 14, 15, 16, 17, 18, 19, 20]);
        assert_eq!(node.next(0), 1);
        assert_eq!(node.next(1), 255);
        assert_eq!(node.next(2), 1);
        assert_eq!(node.next(1), 1);
        assert_eq!(node.next(3), 43);
        assert_eq!(node.posse.seq, [13, 14, 15, 16]);
        assert_eq!(node.head.seq, 20);
    }
}
