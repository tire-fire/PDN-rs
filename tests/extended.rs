use pdn_link::{discovery::Discovery, game::Game, head::Head, node::Node, radio::*, ring::Ring};
fn mac(i: usize) -> Mac {
    [2, 0, 0, 0, 0, i as u8 + 1]
}

#[test]
fn eighteen_supporters_cascade_and_retry() {
    // Seat the supporter chain first, then attach the opponent.
    let mut nodes: Vec<_> = (0..20)
        .map(|i| {
            Node::new(
                mac(i),
                Profile {
                    hunter: i < 19,
                    number: 9000 + i as u16,
                },
            )
        })
        .collect();
    println!("Host node bytes {}", core::mem::size_of::<Node>());
    let mut queue: Vec<(usize, Frame)> = vec![];
    let mut drops = [true; 3];
    let mut confirms = 0;
    for t in (0..9600).step_by(5) {
        for i in 0..20 {
            if let Some(h) = nodes[i].links.hello(t) {
                if i > 0 && (i != 19 || t >= 1000) {
                    nodes[i - 1].links.feed(0, t, &h)
                }
                if i < 19 && (i != 18 || t >= 1000) {
                    nodes[i + 1].links.feed(1, t, &h)
                }
            }
        }
        for (src, f) in queue.drain(..) {
            for (i, n) in nodes.iter_mut().enumerate() {
                if i != src && (f.to == mac(i) || f.to == [255; 6]) {
                    if f.data()[0] == 6 && f.data()[1] >= 2 && i == 0 && drops[2] {
                        drops[2] = false;
                        continue;
                    }
                    n.receive(t, mac(src), f.data());
                }
            }
        }
        for (i, n) in nodes.iter_mut().enumerate() {
            let when = match i {
                18 => 7400,
                19 => 7600,
                _ => 2000,
            };
            let e = n.tick(
                t,
                (t == when) as u8,
                || [1; 16],
                |f| {
                    if i == 9 && f.data()[0] == 8 && drops[0] {
                        drops[0] = false;
                        return false;
                    }
                    if i == 0 && f.data()[0] == 7 && drops[1] {
                        drops[1] = false;
                        return false;
                    }
                    queue.push((i, *f));
                    true
                },
            );
            confirms += usize::from(e.supporter_confirm);
        }
    }
    assert_eq!(confirms, 18);
    assert_eq!(drops, [false; 3]);
    assert_eq!(nodes[18].game.wins, 1);
    assert_eq!(nodes[18].game.last.unwrap().local.unwrap().boost, 270);
}
#[test]
fn full_bracket_and_last_ack() {
    let mut g = Game::new(true);
    let mut head = Head::default();
    let mut r = Ring::new(mac(0));
    let members: Vec<_> = (1..64).map(mac).collect();
    let mut frames = vec![];
    let mut send = |f: &Frame| {
        frames.push(*f);
        true
    };
    head.tick(0, true, &members, true, &mut r, &mut g, &mut send);
    for &m in &members {
        let mut b = [0; 21];
        b[0] = 11;
        b[3..9].copy_from_slice(&m);
        head.receive(1, m, &b, &mut r, &mut g);
    }
    head.tick(2, true, &members, false, &mut r, &mut g, &mut send);
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[0].data().len(), 388);
    assert_eq!(&frames[1].data()[..3], &[11, 0, 0]);
    assert_eq!(&frames[1].data()[3..9], &mac(0));
    assert_eq!(frames[1].data().len(), 21);
    let bracket = frames[2].data();
    assert_eq!(bracket.len(), 388);
    let mut last = Ring::new(mac(63));
    let mut game = Game::new(false);
    let ack = last.receive(3, mac(0), mac(0), bracket, &mut game).unwrap();
    for &m in &members[..62] {
        head.receive(4, m, &ack, &mut r, &mut g);
    }
    let mut sends = 0;
    head.tick(103, true, &members, false, &mut r, &mut g, &mut |f| {
        assert_eq!(f.data(), bracket);
        sends += 1;
        true
    });
    assert_eq!(sends, 1);
    head.receive(104, mac(63), &ack, &mut r, &mut g);
    head.tick(1504, true, &members, false, &mut r, &mut g, &mut |_| {
        panic!("unexpected timeout")
    });
    assert_eq!(g.state, 23);
}
fn link(a: &mut Discovery, b: &mut Discovery, x: usize, y: usize, t: u32) {
    a.feed(0, t, &b.hello(t).unwrap());
    b.feed(1, t, &a.hello(t).unwrap());
    a.tick(t);
    b.tick(t);
    a.context(t, mac(y), 1);
    b.context(t, mac(x), 1);
    a.tick(t);
    b.tick(t);
}
#[test]
fn merge_chains_retries_transfer_and_preserves_newer_claim() {
    let mut a = Discovery::new(mac(0));
    let mut b = Discovery::new(mac(1));
    let mut c = Discovery::new(mac(2));
    link(&mut b, &mut c, 1, 2, 0);
    c.roster_tx(1, &mut |f| b.roster_rx(1, mac(2), f.data()));
    assert_eq!(b.members(), &[mac(2)]);
    link(&mut a, &mut b, 0, 1, 20);
    let mut transfers = 0;
    b.roster_tx(21, &mut |f| {
        if f.data()[0] == 19 {
            transfers += 1;
            return false;
        }
        a.roster_rx(21, mac(1), f.data())
    });
    assert_eq!(a.members(), &[mac(1)]);
    b.roster_tx(122, &mut |f| {
        assert_eq!(f.data().len(), 771);
        transfers += 1;
        a.roster_rx(122, mac(1), f.data())
    });
    assert_eq!(transfers, 2);
    assert_eq!(a.members(), &[mac(1), mac(2)]);
    let mut news = [17, 7, 0, 0, 0, 0, 0, 0];
    news[2..].copy_from_slice(&mac(1));
    a.roster_rx(123, mac(3), &news);
    let mut old = [0; 771];
    old[..3].copy_from_slice(&[19, 10, 1]);
    old[3..9].copy_from_slice(&mac(2));
    old[387..393].copy_from_slice(&mac(1));
    a.roster_rx(124, mac(1), &old);
    assert_eq!(a.members(), &[mac(1), mac(3)]);
}
#[test]
fn sixty_four_players_live_bracket() {
    const N: usize = 64;
    let mut nodes: Vec<_> = (0..N)
        .map(|i| {
            Node::new(
                mac(i),
                Profile {
                    hunter: true,
                    number: 9000 + i as u16,
                },
            )
        })
        .collect();
    let mut queue = Vec::<(usize, Frame)>::new();
    let mut reaction = [None; N];
    let mut highest = 0;
    for t in (0..660000).step_by(20) {
        // Form an open chain, then close its final cable after discovery.
        for i in 0..N {
            if let Some(h) = nodes[i].links.hello(t) {
                if i != 0 || t >= 2000 {
                    nodes[(i + N - 1) % N].links.feed(0, t, &h)
                }
                if i != N - 1 || t >= 2000 {
                    nodes[(i + 1) % N].links.feed(1, t, &h)
                }
            }
        }
        for (src, f) in queue.drain(..) {
            for (i, n) in nodes.iter_mut().enumerate() {
                if i != src && (f.to == mac(i) || f.to == [255; 6]) {
                    n.receive(t, mac(src), f.data());
                }
            }
        }
        for (i, n) in nodes.iter_mut().enumerate() {
            let press = match n.game.state {
                22 => t >= 6000 && t % 500 == 0,
                14 | 16 => t - *reaction[i].get_or_insert(t) == 100 + 20 * i as u32,
                _ => {
                    reaction[i] = None;
                    false
                }
            };
            n.tick(
                t,
                u8::from(press),
                || [1; 16],
                |f| {
                    if f.data().starts_with(&[11, 2]) {
                        highest = highest.max(f.data()[15]);
                    }
                    queue.push((i, *f));
                    true
                },
            );
        }
        if nodes.iter().all(|n| n.game.state == 26) {
            break;
        }
        if t == 10000 {
            assert_eq!(nodes[0].links.members().len(), 63);
            assert!(nodes.iter().all(|n| n.links.ring() && n.game.state == 23));
        }
    }
    assert_eq!(highest, 62);
    assert!(nodes.iter().all(|n| n.game.tournament.winner == Some(0)));
}
