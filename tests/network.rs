use pdn_link::{node::Node, radio::*};
#[test]
fn closed_ring() {
    run(0, false);
    run(1, false);
    run(4, false);
    run(1, true);
}
fn run(mut drops: u8, current: bool) {
    let mac = |i: usize| [2, 0, 0, 0, 0, i as u8 + 1];
    let mut nodes: [Node; 4] = core::array::from_fn(|i| {
        Node::new(
            mac(i),
            Profile {
                hunter: true,
                number: 9000 + i as u16,
            },
        )
    });
    if current {
        for n in &mut nodes {
            n.use_cable_roster();
        }
    }
    let mut frames = Vec::<(usize, Frame)>::new();
    let mut reaction = [None; 4];
    let mut old = [0; 4];
    for t in (0..40000).step_by(10) {
        for i in 0..4 {
            if let Some([down, up]) = nodes[i].links.jack_frames(t) {
                nodes[(i + 3) % 4].links.feed(0, t, &up);
                nodes[(i + 1) % 4].links.feed(1, t, &down);
            }
        }
        for (src, f) in frames.drain(..) {
            if current {
                assert!(!matches!(f.data()[0], 17..=19));
                if f.data().starts_with(&[11, 6]) {
                    assert_eq!(f.data()[3], 4);
                    assert!(f.data().ends_with(&mac(src)));
                    assert_ne!(f.data()[2], 0);
                }
                if f.data().starts_with(&[11, 0]) {
                    assert_ne!(f.data()[2], 0);
                }
            }
            if drops > 0 && f.data().starts_with(&[11, 3]) {
                drops -= 1;
                continue;
            }
            for (i, n) in nodes.iter_mut().enumerate() {
                if i != src && (f.to == mac(i) || f.to == [255; 6]) {
                    n.receive(t, mac(src), f.data());
                }
            }
        }
        for (i, n) in nodes.iter_mut().enumerate() {
            let press = match n.game.state {
                22 => t >= 1500 && t % 500 == 0,
                14 | 16 => t - *reaction[i].get_or_insert(t) == 100 + 100 * i as u32,
                _ => {
                    reaction[i] = None;
                    false
                }
            };
            n.tick(
                t,
                press as u8,
                || [1; 16],
                |f| {
                    frames.push((i, *f));
                    true
                },
            );
        }
        let states = nodes.each_ref().map(|x| x.game.state);
        if states != old {
            println!(
                "{t} {states:?} {:?}",
                nodes
                    .each_ref()
                    .map(|x| (x.links.role(), x.links.ring(), x.links.members().len()))
            );
            old = states
        }
        if states == [26; 4] {
            break;
        }
    }
    assert_eq!(old, [26; 4]);
    assert_eq!(drops, 0);
    for n in nodes {
        assert_eq!(n.game.tournament.winner, Some(0));
    }
}
