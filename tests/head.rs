use pdn_link::{
    game::{Draw, Game},
    head::Head,
    ring::Ring,
};
const H: [u8; 6] = [2, 0, 0, 0, 0, 1];
const M: [u8; 6] = [2, 0, 0, 0, 0, 2];
fn tick(h: &mut Head, r: &mut Ring, g: &mut Game, t: u32) -> Vec<u8> {
    let mut out = vec![];
    h.tick(t, true, &[M], true, r, g, &mut |f| {
        if f.data()[1] == 0 {
            assert_eq!(f.data().len(), 21);
            assert_eq!(&f.data()[3..9], &H);
        } else {
            out = f.data().to_vec();
        }
        true
    });
    out
}
#[test]
fn two_device_round_lost_bracket_ack() {
    let mut h = Head::default();
    let mut r = Ring::new(H);
    let mut g = Game::new(false);
    let mut m = Ring::new(M);
    let mut p = Game::new(true);
    let closed = tick(&mut h, &mut r, &mut g, 0);
    m.receive(0, H, H, &closed, &mut p);
    h.receive(
        1,
        M,
        &m.tick(1, true, true, &mut p).unwrap(),
        &mut r,
        &mut g,
    );
    let bracket = tick(&mut h, &mut r, &mut g, 2);
    m.receive(2, H, H, &bracket, &mut p);
    let retry = tick(&mut h, &mut r, &mut g, 103);
    assert_eq!(retry, bracket);
    let ack = m.receive(103, H, H, &retry, &mut p).unwrap();
    h.receive(104, M, &ack, &mut r, &mut g);
    assert!(tick(&mut h, &mut r, &mut g, 5002).is_empty());
    let start = tick(&mut h, &mut r, &mut g, 5003);
    let ack = m.receive(5003, H, H, &start, &mut p).unwrap();
    h.receive(5004, M, &ack, &mut r, &mut g);
    assert_eq!(r.duel(&g).unwrap().0, M);
    assert_eq!(m.duel(&p).unwrap().0, H);
    for t in [7004, 9005, 11006] {
        g.step(t, true, 0, None);
        p.step(t, true, 0, None);
    }
    let d = p.step(11106, true, 1, None).draw.unwrap();
    g.step(11106, true, 0, Some(d));
    let slow = g.step(11206, true, 1, None).draw.unwrap();
    assert_eq!(
        slow,
        Draw {
            raw: 200,
            boost: 0,
            never: false
        }
    );
    p.step(11206, true, 0, Some(slow));
    let result = m.result(&p, 9).unwrap();
    assert_eq!(
        h.receive(11206, M, &result, &mut r, &mut g),
        Some([12, 3, 9])
    );
    g.step(11207, true, 0, None);
    p.step(11207, true, 0, None);
    let end = tick(&mut h, &mut r, &mut g, 11208);
    assert_eq!(end[1], 4);
    m.receive(11208, H, H, &end, &mut p);
    assert_eq!((g.state, p.state), (26, 26));
    assert_eq!((g.records, p.records), (0, 0));
}
#[test]
fn forged_ack_does_not_prevent_abort() {
    let mut h = Head::default();
    let mut r = Ring::new(H);
    let mut g = Game::new(true);
    tick(&mut h, &mut r, &mut g, 0);
    let mut c = [0; 21];
    c[0] = 11;
    c[3..9].copy_from_slice(&M);
    h.receive(1, M, &c, &mut r, &mut g);
    let bracket = tick(&mut h, &mut r, &mut g, 2);
    h.receive(3, [3; 6], &[12, 1, bracket[2]], &mut r, &mut g);
    h.receive(3, M, &[12, 2, bracket[2]], &mut r, &mut g);
    assert_eq!(tick(&mut h, &mut r, &mut g, 1503)[1], 5);
    assert_eq!(g.state, 27);
}

#[test]
fn reclosure_after_abort_keeps_sequence_and_rearms_terminal_message() {
    let mut h = Head::default();
    let mut r = Ring::new(H);
    let mut g = Game::new(true);
    assert_eq!(tick(&mut h, &mut r, &mut g, 0)[1], 6);
    g.abort(1);
    let first = tick(&mut h, &mut r, &mut g, 2);
    assert_eq!(first[1], 5);
    g.step(2002, true, 0, None);
    assert_eq!(g.state, 8);
    // The cable already closed again when the next proposal first ticks.
    assert_eq!(tick(&mut h, &mut r, &mut g, 2003)[1], 6);
    g.abort(2004);
    let next = tick(&mut h, &mut r, &mut g, 2005);
    assert_eq!(next[1], 5);
    assert_ne!(first[2], next[2]);
}

#[test]
fn bracket_retries_after_a_one_second_blackout() {
    let mut h = Head::default();
    let mut r = Ring::new(H);
    let mut g = Game::new(true);
    tick(&mut h, &mut r, &mut g, 0);
    let mut confirm = [0; 21];
    confirm[0] = 11;
    confirm[3..9].copy_from_slice(&M);
    h.receive(1, M, &confirm, &mut r, &mut g);
    let bracket = tick(&mut h, &mut r, &mut g, 2);
    assert_eq!(bracket[1], 1);
    let mut recovered = false;
    for t in (7..1502).step_by(5) {
        let retry = tick(&mut h, &mut r, &mut g, t);
        if t > 1157 && retry == bracket {
            recovered = true;
            h.receive(t, M, &[12, 1, bracket[2]], &mut r, &mut g);
            break;
        }
    }
    assert!(recovered);
    assert_eq!(tick(&mut h, &mut r, &mut g, 5003)[1], 2);
}

#[test]
fn missing_winner_reports_abort_and_reopen_without_unplugging() {
    let mut h = Head::default();
    let mut r = Ring::new(H);
    let mut g = Game::new(true);
    tick(&mut h, &mut r, &mut g, 0);
    let mut confirm = [0; 21];
    confirm[0] = 11;
    confirm[3..9].copy_from_slice(&M);
    h.receive(1, M, &confirm, &mut r, &mut g);
    let bracket = tick(&mut h, &mut r, &mut g, 2);
    h.receive(3, M, &[12, 1, bracket[2]], &mut r, &mut g);
    let start = tick(&mut h, &mut r, &mut g, 5003);
    assert_eq!(start[1], 2);
    h.receive(5004, M, &[12, 2, start[2]], &mut r, &mut g);
    for t in [7004, 9005, 11006] {
        g.step(t, true, 0, None);
    }
    g.step(
        11206,
        true,
        1,
        Some(Draw {
            raw: 100,
            boost: 0,
            never: false,
        }),
    );
    g.step(11207, true, 0, None);
    g.step(11208, true, 0, None);
    assert_eq!(g.state, 25);
    assert!(tick(&mut h, &mut r, &mut g, 25003).is_empty());
    assert_eq!(tick(&mut h, &mut r, &mut g, 25004)[1], 5);
    assert_eq!(g.state, 27);
    g.step(27005, true, 0, None);
    assert_eq!(tick(&mut h, &mut r, &mut g, 27006)[1], 6);
    assert_eq!(g.state, 22);
}

#[test]
fn silent_winner_and_head_rejoin_after_lost_reports() {
    let (mut head, mut ring, mut game) = (Head::default(), Ring::new(H), Game::new(true));
    let (mut member, mut peer) = (Ring::new(M), Game::new(false));
    let closed = tick(&mut head, &mut ring, &mut game, 0);
    member.receive(0, H, H, &closed, &mut peer);
    let confirm = member.tick(1, true, true, &mut peer).unwrap();
    head.receive(1, M, &confirm, &mut ring, &mut game);
    for now in [2, 5003] {
        let packet = tick(&mut head, &mut ring, &mut game, now);
        let ack = member.receive(now, H, H, &packet, &mut peer).unwrap();
        head.receive(now, M, &ack, &mut ring, &mut game);
    }
    for t in [7004, 9005, 11006, 15007] {
        game.step(t, true, 0, None);
        peer.step(t, true, 0, None);
    }
    // The member won on silence. Drop all copies of its report.
    assert!(member.result(&peer, 9).is_some());
    assert!(tick(&mut head, &mut ring, &mut game, 25003).is_empty());
    let abort = tick(&mut head, &mut ring, &mut game, 25004);
    assert_eq!(abort[1], 5);
    member.receive(25004, H, H, &abort, &mut peer);
    assert_eq!((game.state, peer.state), (27, 27));
    game.step(27005, true, 0, None);
    peer.step(27005, true, 0, None);
    let proposal = tick(&mut head, &mut ring, &mut game, 27006);
    member.receive(27006, H, H, &proposal, &mut peer);
    assert_eq!((game.state, peer.state), (22, 22));
}

#[test]
fn echo_current_cpp_proposal_and_ignore_stale_confirmations() {
    let mut r = Ring::new(M);
    let mut g = Game::new(true);
    let mut offer = vec![11, 6, 254, 2];
    offer.extend(M);
    offer.extend(H);
    r.receive(1, H, H, &offer, &mut g);
    assert_eq!(r.tick(2, true, true, &mut g).unwrap()[2], 254);
    offer[2] = 1;
    r.receive(3, H, H, &offer, &mut g);
    let mut confirm = vec![11, 0, 254];
    confirm.extend(H);
    confirm.resize(21, 0);
    r.receive(4, H, H, &confirm, &mut g);
    assert!(!g.confirm(1));
    offer[2] = 254;
    r.receive(5, H, H, &offer, &mut g);
    assert_eq!(r.tick(6, true, true, &mut g).unwrap()[2], 1);
    confirm[2] = 1;
    r.receive(7, H, H, &confirm, &mut g);
    assert!(g.confirm(1));
}
