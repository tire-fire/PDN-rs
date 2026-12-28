use pdn_link::{game::Game, head::Head, ring::Ring};
fn mac(n: u8) -> [u8; 6] {
    [2, 0, 0, 0, 0, n]
}
#[test]
fn late_result_g23() {
    let (mut h, mut r, mut g) = (Head::default(), Ring::new(mac(0)), Game::new(false));
    h.tick(
        0,
        true,
        &[mac(1), mac(2), mac(3)],
        false,
        &mut r,
        &mut g,
        &mut |_| true,
    );
    assert!(g.bracket(1, &[1, 2, 0, 3]));
    assert!(g.pairing(6000, 1, [0, 3], 0));
    let mut frame = vec![11, 3, 7];
    frame.extend(mac(1));
    frame.extend(mac(2));
    frame.push(0);
    assert_eq!(
        h.receive(6010, mac(1), &frame, &mut r, &mut g),
        Some([12, 3, 7])
    );
    assert_eq!(g.tournament.pair, Some([0, 3]));
    assert_eq!(
        g.tournament.eliminated,
        1 << 2,
        "ACK sent but earlier loser missing"
    );
}
#[test]
fn replacement_g16() {
    let (mut h, mut r, mut g) = (Head::default(), Ring::new(mac(0)), Game::new(false));
    h.tick(0, true, &[mac(1)], true, &mut r, &mut g, &mut |_| true);
    h.tick(10, true, &[mac(2)], true, &mut r, &mut g, &mut |_| true);
    let mut frame = vec![11, 0, 0];
    frame.extend(mac(1));
    frame.extend([0; 12]);
    h.receive(11, mac(1), &frame, &mut r, &mut g);
    h.tick(12, true, &[mac(2)], true, &mut r, &mut g, &mut |_| true);
    assert_eq!(
        g.state, 22,
        "replaced player must not confirm for replacement"
    );
}

#[test]
fn names_follow_macs_and_surviving_confirmations_move_with_their_owner() {
    let (mut head, mut r, mut g) = (Head::default(), Ring::new(mac(0)), Game::new(false));
    r.set_name(b"Challenger0009");
    let (mut m, mut p) = (Ring::new(mac(2)), Game::new(true));
    m.set_name(b"Ace");
    let mut frames = vec![];
    head.tick(0, true, &[mac(1), mac(2)], true, &mut r, &mut g, &mut |f| {
        frames.push(f.data().to_vec());
        true
    });
    for frame in frames {
        m.receive(0, mac(0), mac(0), &frame, &mut p);
    }
    assert_eq!(&m.name(0), b"Challenger00");
    let confirm = m.tick(1, true, true, &mut p).unwrap();
    assert_eq!(&confirm[9..], b"Ace\0\0\0\0\0\0\0\0\0");
    head.receive(1, mac(2), &confirm, &mut r, &mut g);
    assert_eq!(r.name(2), m.name(2));
    // Add a replacement whose rank is after Ace. Ace changes rank and remains confirmed.
    head.tick(
        2,
        true,
        &[mac(2), mac(3)],
        false,
        &mut r,
        &mut g,
        &mut |_| true,
    );
    assert_eq!(g.state, 22);
    assert_eq!(r.name(1), m.name(2));
    assert_ne!(r.name(2), m.name(2));
    head.receive(3, mac(3), &confirm, &mut r, &mut g);
    head.tick(
        4,
        true,
        &[mac(2), mac(3)],
        false,
        &mut r,
        &mut g,
        &mut |_| true,
    );
    assert_eq!(g.state, 22, "sender does not match confirmed identity");
    head.tick(5, true, &[mac(2)], false, &mut r, &mut g, &mut |_| true);
    assert_eq!(g.state, 23, "all remaining participants confirmed");
}

#[test]
fn blocked_nodes_retry_context_without_admitting_games() {
    use pdn_link::{
        node::Node,
        radio::{Frame, MatchCommand, Message, Profile},
    };
    let a = Profile {
        hunter: true,
        number: 9001,
    };
    let b = Profile {
        hunter: false,
        number: 9002,
    };
    let mut nodes = [Node::new(mac(0), a), Node::new(mac(1), b)];
    let mut queue = Vec::<(usize, Frame)>::new();
    let mut contexts = [0; 2];
    for t in (0..1000).step_by(5) {
        for i in 0..2 {
            nodes[i].blocked = t < 500;
            if let Some(h) = nodes[i].links.hello(t) {
                nodes[1 - i].links.feed(1 - i, t, &h);
            }
        }
        for (i, frame) in queue.drain(..) {
            nodes[1 - i].receive(t, mac(i as u8), frame.data());
        }
        if t == 400 {
            for i in 0..2 {
                assert!(contexts[i] >= 2, "failed context must be retried");
                assert!(nodes[i].links.connected(i));
            }
            let init = Frame::command(
                mac(1),
                a.digits(),
                a.hunter,
                pdn_link::radio::id([1; 16]),
                MatchCommand::Offer { receipts: true },
                1,
            );
            nodes[1].receive(t, mac(0), init.data());
        }
        for (i, node) in nodes.iter_mut().enumerate() {
            node.tick(
                t,
                0,
                || [1; 16],
                |f| {
                    match Message::parse(f.data()) {
                        Some((_, Message::Profile(..))) => {
                            contexts[i] += 1;
                            if contexts[i] == 1 {
                                return false;
                            }
                        }
                        Some((_, Message::Match(..))) => assert!(t >= 500),
                        _ => {}
                    }
                    queue.push((i, *f));
                    true
                },
            );
            if t < 500 {
                assert_eq!(node.game.state, 8);
            }
        }
    }
    for n in nodes {
        assert_eq!(n.game.state, 13);
    }
}
