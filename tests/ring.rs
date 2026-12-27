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
