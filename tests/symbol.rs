use pdn_link::{encode, node::Node, radio::Profile};
#[test]
fn symbol_offer_refresh_and_success() {
    let peer = [2; 6];
    let mut n = Node::new(
        [4; 6],
        Profile {
            hunter: true,
            number: 9001,
        },
    );
    let mut h = [0; 14];
    h[..6].copy_from_slice(&peer);
    h[6] = 2;
    n.links.feed(0, 0, &encode(h));
    n.receive(0, peer, &[26, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    for t in 0..4 {
        n.tick(t, 0, || [0; 16], |_| true);
    }
    assert_eq!(n.game.state, 28);
    for (seq, cmd, symbol, ready) in [
        (1, 0, 4, false),
        (2, 0, 1, true),
        (3, 0, 4, false),
        (4, 0, 1, true),
        (5, 2, 0, false),
        (6, 0, 1, true),
        (7, 1, 1, false),
    ] {
        n.receive(10, peer, &[13, seq, cmd, 0, 0, 0, symbol, 0, 0, 0]);
        let mut sent = false;
        n.tick(
            10,
            1,
            || [0; 16],
            |f| {
                if f.data()[0] == 13 {
                    assert_eq!(&f.data()[2..], &[0, 0, 0, 0, 1, 0, 0, 0]);
                    sent = true
                }
                true
            },
        );
        assert_eq!(sent, ready);
    }
    assert_eq!(n.game.state, 29);
}

#[test]
fn fdn_display_timing_and_secondary_submission() {
    use pdn_link::ui::{Controls, Ui};
    let peer = [2; 6];
    let mut n = Node::new(
        [4; 6],
        Profile {
            hunter: true,
            number: 9001,
        },
    );
    let mut hello = [0; 14];
    hello[..6].copy_from_slice(&peer);
    hello[6] = 2;
    let mut c = Controls::default();
    let mut ui = Ui::default();
    let mut shots = vec![];
    let mut motor = vec![];
    let mut sends = vec![];
    for t in 0..=4751 {
        if t % 50 == 0 {
            n.links.feed(0, t, &encode(hello));
        }
        match t {
            0 => n.receive(0, peer, &[26, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            100 => n.receive(t, peer, &[13, 1, 0, 0, 0, 0, 4, 0, 0, 0]),
            1100 => n.receive(t, peer, &[13, 2, 2, 0, 0, 0, 0, 0, 0, 0]),
            1250 => n.receive(t, peer, &[13, 3, 0, 0, 0, 0, 1, 0, 0, 0]),
            1750 => n.receive(t, peer, &[13, 4, 1, 0, 0, 0, 1, 0, 0, 0]),
            _ => {}
        }
        let edge = match t {
            200 | 1270 | 1300 => Some(true),
            230 | 1290 | 1320 => Some(false),
            _ => None,
        };
        let action = c.button(n.game.state, usize::from(!(1270..=1290).contains(&t)), edge);
        n.tick(
            t,
            action,
            || [0; 16],
            |f| {
                if f.data()[0] == 13 {
                    assert_eq!(f.to, peer);
                    assert_eq!(&f.data()[2..], &[0, 0, 0, 0, 1, 0, 0, 0]);
                    sends.push(t);
                }
                true
            },
        );
        let v = c.view(&n, 9001, t);
        let cues = ui.cues(t, v);
        if t == 100 {
            assert_eq!(cues.grip, [[0; 3]; 6]);
        }
        if cues.motor != 0 {
            motor.push(t);
        }
        if let Some(frame) = ui.render(v) {
            if matches!(n.game.state, 28 | 29) {
                shots.push((t, *frame));
            }
        }
    }
    assert_eq!(sends, [1320]);
    let mut expected: Vec<_> = (1320..=1420).collect();
    for start in (1750..4750).step_by(300) {
        expected.extend(start..start + 150);
    }
    assert_eq!(motor, expected);
    let at = |t| &shots.iter().rev().find(|s| s.0 <= t).unwrap().1;
    let start = shots[0].0;
    assert_ne!(at(start), at(start + 50));
    assert_ne!(at(start + 450), at(start + 500));
    assert_ne!(at(start), at(start + 501));
    assert_ne!(at(start + 501), at(start + 1002));
    assert_eq!(at(start + 501), at(1100)); // refresh interrupts dark phase
    assert_ne!(at(1319), at(1320));
    assert_eq!(at(1320), at(1749));
    assert_eq!(at(1749), at(1750));
    assert_eq!(at(1900), &[255; 1024]);
    assert_eq!(at(2050), at(1750));
    assert_eq!(at(4749), &[255; 1024]);
    assert_eq!(at(4750), at(1750));
    assert_eq!(n.game.state, 29);
}
