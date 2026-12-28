use pdn_link::{
    game::{Draw, Game},
    ring::Ring,
};
// Captured via StubPeerComms::sendData from 4f33f50 ShootoutManager, native
// clock 10000 ms, head 02:00:00:00:00:00, all three confirmed, reveal +5001 ms.
// Prefix each payload with PktType::kShootoutCommand.
const CLOSED: [u8; 22] = [
    11, 6, 0, 3, 2, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 1, 2, 0, 0, 0, 0, 2,
];
const BRACKET: [u8; 22] = [
    11, 1, 1, 3, 2, 0, 0, 0, 0, 1, 2, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 2,
];
const START: [u8; 24] = [
    11, 2, 2, 2, 0, 0, 0, 0, 1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];
const H: [u8; 6] = [2, 0, 0, 0, 0, 0];
const M: [u8; 6] = [2, 0, 0, 0, 0, 1];
#[test]
fn replay_ring_member() {
    let mut r = Ring::new(M);
    let mut g = Game::new(true);
    r.receive(0, H, H, &CLOSED, &mut g);
    assert_eq!(g.state, 22);
    assert_eq!(
        &r.tick(1, true, true, &mut g).unwrap()[..9],
        &[11, 0, 0, 2, 0, 0, 0, 0, 1]
    );
    // The MAC ending in 01 has a 137 ms stagger on its one-second retry.
    assert!(r.tick(1138, true, false, &mut g).is_none());
    assert!(r.tick(1139, true, false, &mut g).is_some());
    assert_eq!(r.receive(1140, H, H, &BRACKET, &mut g), Some([12, 1, 1]));
    assert_eq!(r.receive(6004, H, H, &START, &mut g), Some([12, 2, 2]));
    assert_eq!(g.state, 13);
    assert_eq!(
        r.duel(&g),
        Some((H, *b"SHT-00000000000000000000000000000000\0", false))
    );
    g.step(8005, true, 0, None);
    r.receive(8006, H, H, &START, &mut g);
    assert_eq!(g.countdown, 2);
    g.step(10006, true, 0, None);
    g.step(12007, true, 0, None);
    g.step(
        12107,
        true,
        1,
        Some(Draw {
            raw: 150,
            boost: 0,
            never: false,
        }),
    );
    g.step(12108, true, 0, None);
    assert_eq!(
        r.result(&g, 9),
        Some([11, 3, 9, 2, 0, 0, 0, 0, 1, 2, 0, 0, 0, 0, 0, 0])
    );
    assert!(r.result(&g, 10).is_none());
    assert_eq!((g.records, g.wins), (0, 1));
    g.step(12109, true, 0, None);
    assert_eq!(
        r.receive(12110, H, H, &[11, 4, 8, 2, 0, 0, 0, 0, 1], &mut g),
        Some([12, 4, 8])
    );
    assert_eq!(g.state, 26);
    r.tick(12111, false, false, &mut g);
    assert_eq!(g.state, 6);
}
#[test]
fn invalid_frames_and_snapshot_order() {
    let mut r = Ring::new(M);
    let mut g = Game::new(false);
    for i in 0..BRACKET.len() {
        r.receive(0, H, H, &BRACKET[..i], &mut g);
    }
    r.receive(0, H, [9; 6], &BRACKET, &mut g);
    let mut invalid = BRACKET;
    invalid[21] = 1;
    r.receive(0, H, H, &invalid, &mut g);
    assert_eq!(g.state, 8);
    r.receive(1, H, H, &BRACKET, &mut g);
    for i in 0..START.len() {
        r.receive(2, H, H, &START[..i], &mut g);
    }
    let mut start = START;
    start[16] = 8;
    r.receive(2, H, H, &start, &mut g);
    assert_eq!(g.state, 23);
    start[16] = 1;
    start[8] = 2;
    r.receive(3, H, H, &start, &mut g);
    assert_eq!(g.tournament.eliminated, 2);
    assert_eq!(g.state, 24);
    assert!(r.duel(&g).is_none());
    r.tick(10, false, false, &mut g);
    r.tick(510, false, false, &mut g);
    assert_eq!(g.state, 24);
    r.tick(511, false, false, &mut g);
    assert_eq!(g.state, 27);
}

#[test]
fn same_index_conflict_cannot_eliminate_the_winner() {
    let observer = [2, 0, 0, 0, 0, 2];
    let mut ring = Ring::new(observer);
    let mut game = Game::new(false);
    ring.receive(0, H, H, &BRACKET, &mut game);
    assert_eq!(
        ring.receive(5001, H, H, &START, &mut game),
        Some([12, 2, 2])
    );
    let mut result = [11, 3, 7, 2, 0, 0, 0, 0, 1, 2, 0, 0, 0, 0, 0, 0];
    for t in [5100, 5200] {
        assert_eq!(ring.receive(t, H, M, &result, &mut game), Some([12, 3, 7]));
    }
    result[8] = 0;
    result[14] = 1;
    assert_eq!(ring.receive(5300, H, H, &result, &mut game), None);
    assert_eq!(game.tournament.eliminated, 1);
}

#[test]
fn never_pressed_supersedes_the_provisional_shootout_press_in_either_order() {
    use pdn_link::{
        node::Node,
        radio::{Frame, MatchCommand, Profile},
    };
    for reversed in [false, true] {
        let mut n = Node::new(
            M,
            Profile {
                number: 1,
                hunter: true,
            },
        );
        n.ring.receive(0, H, H, &CLOSED, &mut n.game);
        n.ring.receive(1140, H, H, &BRACKET, &mut n.game);
        n.ring.receive(6004, H, H, &START, &mut n.game);
        let (_, id, slot) = n.ring.duel(&n.game).unwrap();
        let mut results = [
            Draw {
                raw: 1000,
                boost: 15,
                never: false,
            },
            Draw {
                raw: 925,
                boost: 0,
                never: true,
            },
        ];
        let expected = results[1];
        if reversed {
            results.reverse();
        }
        for d in results {
            let frame = Frame::command(
                M,
                *b"1000",
                !slot,
                id,
                MatchCommand::Result(d),
                if d.never { 2 } else { 1 },
            );
            n.receive(6005, H, frame.data());
        }
        n.tick(6005, 0, || [0; 16], |_| true);
        assert_eq!(n.game.remote, Some(expected));
    }
}

#[test]
fn member_recovers_after_missing_first_pair_and_abort() {
    let mut r = Ring::new(M);
    let mut g = Game::new(true);
    r.receive(10, H, H, &BRACKET, &mut g);
    r.tick(25010, true, false, &mut g);
    assert_eq!(g.state, 23);
    r.tick(25011, true, false, &mut g);
    assert_eq!(g.state, 27);
    g.step(27012, true, 0, None);
    r.receive(27013, H, H, &CLOSED, &mut g);
    assert_eq!(g.state, 22);
}

#[test]
fn late_shootout_press_sends_only_the_final_outcome() {
    use pdn_link::{
        node::Node,
        radio::{MatchCommand, Message, Profile},
    };
    let mut n = Node::new(
        M,
        Profile {
            hunter: true,
            number: 1,
        },
    );
    n.ring.receive(0, H, H, &BRACKET, &mut n.game);
    n.ring.receive(5001, H, H, &START, &mut n.game);
    for t in [7002, 9003, 11004] {
        n.game.step(t, true, 0, None);
    }
    n.game.step(
        11104,
        true,
        0,
        Some(Draw {
            raw: 100,
            boost: 0,
            never: false,
        }),
    );
    let mut results = Vec::new();
    for t in [11855, 11860, 11935] {
        n.tick(
            t,
            u8::from(t == 11855),
            || [0; 16],
            |f| {
                if let Some((_, Message::Match(_, _, _, MatchCommand::Result(d)))) =
                    Message::parse(f.data())
                {
                    results.push(d);
                }
                true
            },
        );
    }
    assert!(!results.is_empty());
    assert!(results.iter().all(|d| d.never));
}
