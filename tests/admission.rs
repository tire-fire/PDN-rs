// No board adapter. A full journal must block either end of a new duel.
use pdn_link::{
    journal::LIMIT,
    node::Node,
    radio::{Frame, Profile},
};

#[test]
fn no_duel_until_both_players_have_room() {
    for full in 0..2 {
        let mac = [[2, 0, 0, 0, 0, 1], [2, 0, 0, 0, 0, 2]];
        let mut pair = [0, 1].map(|i| {
            Node::new(
                mac[i],
                Profile {
                    hunter: i == 0,
                    number: 10 + i as u16,
                },
            )
        });
        pair[full].game.records = LIMIT as u8;
        let mut frames: Vec<(usize, Frame)> = vec![];
        for now in (0..14000).step_by(5) {
            for i in 0..2 {
                if let Some(wire) = pair[i].links.hello(now) {
                    pair[1 - i].links.feed(1 - i, now, &wire);
                }
            }
            for (i, f) in frames.drain(..) {
                pair[1 - i].receive(now, mac[i], f.data());
            }
            if now == 5000 {
                assert!(pair[0].links.connected(0) && pair[1].links.connected(1));
                pair[full].game.records = 0;
            }
            for (i, node) in pair.iter_mut().enumerate() {
                node.tick(
                    now,
                    0,
                    || [1; 16],
                    |f| {
                        frames.push((i, *f));
                        true
                    },
                );
                if now < 5000 {
                    assert_eq!(node.game.state, 8);
                    assert!(node.completed().is_none());
                }
            }
            if pair.iter().all(|n| n.game.state == 13) {
                break;
            }
        }
        assert!(pair.iter().all(|n| n.game.state == 13));
    }
}
