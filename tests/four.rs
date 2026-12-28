use pdn_link::{node::Node, radio::*};
#[test]
fn two_challengers_and_two_supporters() {
    play(false);
}
#[test]
fn disconnected_supporter_loses_boost() {
    play(true);
}
fn play(disconnect: bool) {
    let mac = |i: usize| [2, 0, 0, 0, 0, i as u8 + 1];
    let mut nodes: [Node; 4] = core::array::from_fn(|i| {
        Node::new(
            mac(i),
            Profile {
                hunter: i < 2,
                number: 9000 + i as u16,
            },
        )
    });
    let mut frames = Vec::<(usize, Frame)>::new();
    let mut confirms = 0;
    for t in (0..8000).step_by(5) {
        for i in 0..4 {
            if let Some(h) = nodes[i].links.hello(t) {
                if i > 0 && !(disconnect && i == 1 && t >= 3000) {
                    nodes[i - 1].links.feed(0, t, &h)
                }
                if i < 3 && !(disconnect && i == 0 && t >= 3000) {
                    nodes[i + 1].links.feed(1, t, &h)
                }
            }
        }
        if t == 3000 {
            assert_eq!(nodes[1].game.supporters, 1);
        }
        for (src, f) in frames.drain(..) {
            for (i, n) in nodes.iter_mut().enumerate() {
                if i != src && (f.to == mac(i) || f.to == [255; 6]) {
                    n.receive(t, mac(src), f.data());
                }
            }
        }
        for (i, n) in nodes.iter_mut().enumerate() {
            let e = n.tick(
                t,
                (t == [1500, 6300, 6500, 2000][i]) as u8,
                || [1; 16],
                |f| {
                    frames.push((i, *f));
                    true
                },
            );
            if e.supporter_confirm {
                confirms += 1
            }
        }
    }
    assert_eq!(confirms, 2);
    assert_eq!((nodes[1].game.wins, nodes[2].game.losses), (1, 1));
    assert_eq!(
        nodes[1].game.last.unwrap().local.unwrap().boost,
        if disconnect { 0 } else { 15 }
    );
    assert_eq!(nodes[2].game.last.unwrap().local.unwrap().boost, 15);
    assert_eq!((nodes[0].game.records, nodes[3].game.records), (0, 0));
}
