use pdn_link::{
    game::{Draw, SupportEvent, SymbolEvent},
    node::Node,
    radio::Profile,
    ui::{Controls, Ui, View},
};
use std::process::Command;

fn node(faction: u8) -> Node {
    let profile = Profile {
        hunter: faction % 2 == 0,
        number: 9001,
    };
    let mut n = Node::new([1; 6], profile);
    let mut wire = [0; 28];
    wire[3] = faction;
    n.wire_profile = Some(wire);
    n
}

fn frame(v: View) -> [u8; 1024] {
    *Ui::default().render(v).unwrap()
}

#[test]
fn changing_allegiance_invalidates_the_screen_and_unknowns_use_alleycat() {
    let mut ui = Ui::default();
    let mut c = Controls::default();
    let mut n = node(0);
    n.game.state = 7;
    let splash = frame(View::splash());
    assert_eq!(*ui.render(c.view(&n, 9001, 0)).unwrap(), splash);
    for faction in [1, 2, 3] {
        n.wire_profile.as_mut().unwrap()[3] = faction;
        assert_ne!(*ui.render(c.view(&n, 9001, 0)).unwrap(), splash);
    }
    n.wire_profile.as_mut().unwrap()[3] = 255;
    assert_eq!(*ui.render(c.view(&n, 9001, 0)).unwrap(), splash);
    n.wire_profile = None;
    assert!(ui.render(c.view(&n, 9001, 0)).is_none());
}

#[test]
#[ignore = "run through bench/artwork/reference.py with the pinned U8g2 checkout"]
fn compare_with_cpp() {
    let exe = std::env::var_os("PDN_DISPLAY_REFERENCE").unwrap();
    let mut count = 0;
    let mut compare = |view: View, case: [i64; 9]| {
        let out = Command::new(&exe)
            .args(case.map(|x| x.to_string()))
            .output()
            .unwrap();
        assert!(out.status.success());
        assert_eq!(out.stdout.len(), 1024);
        let actual = frame(view);
        for (i, (&a, &b)) in actual.iter().zip(&out.stdout).enumerate() {
            if a != b {
                let x = i % 128;
                let y = (i / 128) * 8 + (a ^ b).trailing_zeros() as usize;
                panic!("case {case:?} pixel ({x},{y}) byte {i}: Rust {a:02x} C++ {b:02x}");
            }
        }
        count += 1;
    };
    compare(View::splash(), [0; 9]);
    for faction in 0..4 {
        let f = i64::from(faction);
        let mut c = Controls::default();
        let mut n = node(faction);
        for state in [6, 7, 14, 15, 16, 17] {
            n.game.state = state;
            let screen = if matches!(state, 15 | 16) { 14 } else { state };
            compare(c.view(&n, 9001, 0), [f, screen.into(), 0, 0, 0, 0, 0, 0, 0]);
        }
        n.game.state = 13;
        for digit in 1..=3 {
            n.game.countdown = digit;
            compare(c.view(&n, 9001, 0), [f, 13, digit.into(), 0, 0, 0, 0, 0, 0]);
        }

        n.game.state = 8;
        n.game.wins = 123;
        n.game.streak = 4;
        n.game.losses = 56;
        n.game.matches_played = 789;
        n.game.last_reaction = 1024;
        for (page, value) in [123, 4, 56, 789, 1024, 0, 0].into_iter().enumerate() {
            compare(
                c.view(&n, 9001, 0),
                [f, 8, page as i64, value, 0, 0, 0, 0, 0],
            );
            c.button(8, 0, Some(true));
            c.button(8, 0, Some(false));
        }
        for id in 0..5 {
            n.symbol = id;
            compare(c.view(&n, 9001, 0), [f, 8, 7, 0, id.into(), 0, 0, 0, 0]);
        }
        for page in 0..7 {
            let mut n = node(faction);
            n.game.state = 21;
            if page != 0 {
                n.game.support_event(SupportEvent::Countdown);
            }
            n.game
                .step(1, true, u8::from(matches!(page, 2 | 5 | 6)), None);
            if page >= 3 {
                n.game.support_event(if page % 2 == 1 {
                    SupportEvent::Win
                } else {
                    SupportEvent::Loss
                });
            }
            compare(c.view(&n, 9001, 2), [f, 21, page, 0, 0, 0, 0, 0, 0]);
        }

        for state in [18, 19] {
            for (supporters, presses) in [(0, 0), (18, 0), (0, 2), (3, 1)] {
                let mut n = node(faction);
                n.game.start(0);
                n.game.step(20, true, presses, None);
                for t in [2001, 4002, 6003] {
                    n.game.step(t, true, 0, None);
                }
                n.game.supporters = supporters;
                n.game.step(6103, true, 1, None);
                n.game.remote = Some(Draw {
                    raw: 357,
                    boost: 30,
                    never: false,
                });
                n.game.state = state;
                let pen = i64::from(presses) * 75;
                let boost = i64::from(supporters) * 15;
                let case = [f, state.into(), 0, 0, 0, 100 + pen - boost, 327, boost, pen];
                compare(c.view(&n, 9001, 6200), case);
            }
        }
    }

    for id in 0..5 {
        let mut c = Controls::default();
        let mut n = node(0);
        n.symbol = id;
        n.game.hub(0, None, true);
        n.game
            .symbol(1, SymbolEvent::Offered { local: id, fdn: id });
        for (t, phase) in [(501, 0), (1002, 2), (1010, 1)] {
            n.game.step(t, true, u8::from(phase == 1), None);
            compare(
                c.view(&n, 9001, t),
                [0, 28, phase, 0, id.into(), 0, 0, 0, 0],
            );
        }
        n.game.symbol(1020, SymbolEvent::Success);
        for (t, phase) in [(1020, 0), (1170, 1), (4020, 0)] {
            compare(
                c.view(&n, 9001, t),
                [0, 29, phase, 0, id.into(), 0, 0, 0, 0],
            );
        }
    }
    for digit in 0..10 {
        let digits = core::array::from_fn(|i| (digit + i as u8) % 10);
        for cursor in 0..4 {
            compare(
                View::pin(digits, cursor),
                [0, 1, cursor.into(), 0, digit.into(), 0, 0, 0, 0],
            );
        }
    }
    for state in [22, 23, 25, 27] {
        let mut n = node(0);
        n.game.state = state;
        compare(
            Controls::default().view(&n, 1, 0),
            [0, state.into(), 0, 0, 0, 0, 0, 0, 0],
        );
    }
    use pdn_link::server::{decode_player, Phase, Registration};
    let mut reg = Registration::default();
    for (phase, state, hunter) in [
        (Phase::ChooseTeam, 33, true),
        (Phase::ChooseTeam, 33, false),
        (Phase::Failure, 31, false),
        (Phase::Demo, 34, false),
    ] {
        reg.phase = phase;
        reg.hunter_selected = hunter;
        compare(
            View::registration(&reg),
            [0, state, hunter.into(), 0, 0, 0, 0, 0, 0],
        );
    }
    let mut data = vec![10, 16];
    data.extend([1; 16]);
    data.extend(b"\x22\x04Sean\x32\x10");
    data.extend([2; 16]);
    data.extend(b"\x3a\x06Hunter");
    reg.player = Some(decode_player(&data).unwrap());
    reg.phase = Phase::Welcome;
    compare(View::registration(&reg), [0, 32, 0, 1, 0, 0, 0, 0, 0]);

    for local in [1, 3] {
        let mut n = Node::new(
            [local; 6],
            Profile {
                number: 9001,
                hunter: true,
            },
        );
        n.ring.set_name(b"ALPHA");
        let mut offer = vec![11, 6, 0, 3];
        for id in 1..=3 {
            offer.extend([id; 6]);
        }
        n.ring.receive(0, [2; 6], [2; 6], &offer, &mut n.game);
        for (id, name) in [(1, &b"ALPHA"[..]), (2, &b"BETA"[..])] {
            let mut confirm = vec![11, 0, 0];
            confirm.extend([id; 6]);
            confirm.extend(name);
            confirm.resize(21, 0);
            n.ring.receive(1, [2; 6], [id; 6], &confirm, &mut n.game);
        }
        let mut controls = Controls::default();
        n.game.tournament.pair = Some([0, 1]);
        n.game.state = 24;
        compare(controls.view(&n, 1, 0), [0, 24, 0, 1, 0, 0, 0, 0, 0]);
        n.game.state = 26;
        n.game.tournament.winner = Some(0);
        compare(
            controls.view(&n, 1, 0),
            [0, 26, i64::from(local == 1), 1, 0, 0, 0, 0, 0],
        );
    }
    assert_eq!(count, 228);
    println!("Matched {count} full C++ framebuffers");
}
