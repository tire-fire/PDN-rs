use pdn_link::{
    game::Game,
    ui::{Ui, View},
};
#[test]
fn screens_are_bounded_and_cached() {
    let mut g = Game::new(true);
    let mut ui = Ui::default();
    for state in [
        6, 7, 8, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29,
    ] {
        g.state = state;
        g.wins = u32::MAX;
        let v = View::game(&g, 9001, [true, false]);
        let b = ui.render(v).unwrap();
        // C++ MatchResult clears the screen before entering Win or Lose.
        assert_eq!(b.iter().all(|&x| x == 0), state == 17);
        assert!(ui.render(v).is_none());
    }
    let a = *ui.render(View::pin(*b"1234", 0)).unwrap();
    assert_eq!(a, *ui.render(View::pin([1, 2, 3, 4], 0)).unwrap());
    assert_ne!(a, *ui.render(View::pin([1, 2, 3, 4], 1)).unwrap());
}
#[test]
fn motor_cues() {
    let mut g = Game::new(false);
    let mut ui = Ui::default();
    let now = u32::MAX - 50;
    g.start(now);
    let view = View::game(&g, 9002, [false, true]);
    assert_eq!(ui.cues(now, view).motor, 255);
    assert_eq!(ui.cues(24, view).motor, 255);
    assert_eq!(ui.cues(25, view).motor, 0);
    for t in [2001, 4002, 6003] {
        g.step(t, true, 0, None);
    }
    assert_eq!(
        ui.cues(6003, View::game(&g, 9002, [false, true])).motor,
        175
    );
    g.step(6103, true, 1, None);
    assert_eq!(ui.cues(6103, View::game(&g, 9002, [false, true])).motor, 0);
}
#[test]
fn registration_and_firmware() {
    use pdn_link::server::{Phase, Registration};
    let mut r = Registration::default();
    let mut ui = Ui::default();
    for p in [
        Phase::Pin,
        Phase::Fetch,
        Phase::Failure,
        Phase::Welcome,
        Phase::ChooseTeam,
        Phase::Demo,
        Phase::Firmware,
    ] {
        r.phase = p;
        assert!(ui.render(View::registration(&r)).is_some());
    }
    assert!(ui.render(View::firmware(234, 1500)).is_some());
}

use pdn_link::{
    game::{Draw, SupportEvent},
    node::Node,
    radio::Profile,
    ui::Controls,
};
fn device() -> Node {
    Node::new(
        [2, 0, 0, 0, 0, 3],
        Profile {
            number: 9001,
            hunter: true,
        },
    )
}
fn screen(view: View) -> [u8; 1024] {
    *Ui::default().render(view).unwrap()
}

#[test]
fn welcome_renders_registered_name() {
    use pdn_link::server::{decode_player, Phase, Registration};
    let mut r = Registration::default();
    r.phase = Phase::Welcome;
    let mut data = vec![10, 16];
    data.extend([1; 16]);
    data.extend(b"\x22\x04Sean\x32\x10");
    data.extend([2; 16]);
    data.extend(b"\x3a\x06Hunter");
    r.player = Some(decode_player(&data).unwrap());
    let orig = screen(View::registration(&r));
    r.player.as_mut().unwrap().name[..4].copy_from_slice(b"SEAN");
    assert_ne!(orig, screen(View::registration(&r)));
    r.player.as_mut().unwrap().name[..4].copy_from_slice(b"John");
    assert_ne!(orig, screen(View::registration(&r)));
}
#[test]
fn both_clicks_cycle_all_idle_pages_and_only_release_joins() {
    let mut controls = Controls::default();
    let n = device();
    let mut pages = Vec::new();
    for i in 0..8 {
        let before = screen(controls.view(&n, 9001, i));
        assert!(!pages.contains(&before));
        pages.push(before);
        let button = i as usize % 2;
        assert_eq!(controls.button(8, button, Some(true)), 0);
        assert_eq!(before, screen(controls.view(&n, 9001, i)));
        assert_eq!(controls.button(8, button, Some(false)), 0);
    }
    assert_eq!(pages[0], screen(controls.view(&n, 9001, 8)));
    for i in 0..2 {
        controls.button(8, i, Some(true));
        assert_eq!(controls.button(22, i, Some(false)), 0);
        assert_eq!(controls.button(22, i, Some(true)), 0);
        assert_eq!(controls.button(22, i, None), 0);
        assert_eq!(controls.button(22, i, Some(false)), 1);
        assert_eq!(controls.button(22, i, Some(false)), 0);
        assert_eq!(controls.button(14, i, Some(true)), 1);
    }
}
#[test]
fn raw_stats_include_penalties_and_pity_before_boost() {
    let mut g = Game::new(true);
    g.supporters = 2;
    assert_eq!(g.average_reaction(), 0);
    let remote = Draw {
        raw: 175,
        boost: 0,
        never: false,
    };
    for base in [0, 10000] {
        g.state = 8;
        g.start(base);
        g.step(base + 10, true, 1, None);
        for t in [2001, 4002, 6003] {
            g.step(base + t, true, 0, None);
        }
        let hit = g.step(base + 6103, true, u8::from(base == 0), Some(remote));
        if base == 0 {
            assert_eq!(hit.draw.unwrap().boost, 30);
            g.step(6104, true, 0, None);
            assert_eq!(
                (g.last_reaction, g.average_reaction(), g.matches_played),
                (175, 175, 1)
            );
        } else {
            assert_eq!(g.step(base + 6854, true, 0, None).never.unwrap().raw, 851);
            assert_eq!(
                (g.last_reaction, g.average_reaction(), g.matches_played),
                (851, 513, 2)
            );
        }
    }
}
#[test]
fn supporter_feedback_distinguishes_missed_confirmed_and_outcome() {
    let mut g = Game::new(false);
    g.hub(0, Some(false), false);
    let render = |g: &Game| screen(View::game(g, 8, [true, false]));
    let ready = render(&g);
    let mut frames = vec![ready];
    for press in [0, 1] {
        for result in [SupportEvent::Win, SupportEvent::Loss] {
            g.support_event(SupportEvent::Countdown);
            g.step(1, true, press, None);
            g.support_event(result);
            g.step(3, true, 0, None);
            let frame = render(&g);
            assert!(!frames.contains(&frame));
            frames.push(frame);
            g.step(8004, true, 0, None);
            assert_eq!(ready, render(&g));
        }
    }
}
#[test]
fn wake_follows_actual_timer_steps_and_stops_on_idle() {
    let mut g = Game::new(true);
    let mut ui = Ui::default();
    g.state = 6;
    g.step(60001, true, 0, None);
    let motor = |ui: &mut Ui, g: &Game, t| ui.cues(t, View::game(g, 0, [false; 2])).motor;
    assert_eq!(motor(&mut ui, &g, 60001), 125);
    for i in 1..=21 {
        let t = 60001 + i * 101;
        g.step(t, true, 0, None);
        assert_eq!(
            motor(&mut ui, &g, t),
            if i < 21 && i % 2 == 1 { 255 } else { 0 }
        );
    }
    assert_eq!(g.state, 8);
}
#[test]
fn animations_have_role_specific_motion_and_separate_strips() {
    for role in [true, false] {
        let mut g = Game::new(role);
        let mut ui = Ui::default();
        for state in [8, 13, 18, 19] {
            g.state = state;
            g.countdown = 3;
            let v = View::game(&g, 0, [false; 2]);
            let first = ui.cues(0, v);
            let second = ui.cues(440, v);
            assert_ne!(first.display, second.display);
            if state == 13 {
                assert_eq!(second.grip, [[0; 3]; 6]);
                assert_eq!(second.display[0], second.display[11]);
            }
            if state == 8 {
                assert_eq!(first.display[5][0] == 0, role);
            }
        }
    }
}
#[test]
fn five_symbols_are_distinct_and_blink() {
    let mut n = device();
    n.game.hub(0, None, true);
    let mut controls = Controls::default();
    let mut symbols = Vec::new();
    n.game.step(501, true, 0, None);
    for i in 0..5 {
        n.symbol = i;
        let glyph = screen(controls.view(&n, 9001, 501));
        assert!(!symbols.contains(&glyph));
        symbols.push(glyph);
    }
    n.game.step(1002, true, 0, None);
    assert_ne!(symbols[4], screen(controls.view(&n, 9001, 1002)));
    n.game.step(1503, true, 0, None);
    assert_eq!(symbols[4], screen(controls.view(&n, 9001, 1503)));
}

#[test]
fn spectator_and_standings_render_names_and_local_result() {
    fn tournament(a: &[u8], b: &[u8], winner: u8) -> ([u8; 1024], [u8; 1024]) {
        let mut n = device();
        let mut c = Controls::default();
        let mac = |id| [2, 0, 0, 0, 0, id];
        let mut roster = vec![11, 6, 0, 3];
        for k in 1..=3 {
            roster.extend(mac(k));
        }
        n.ring.receive(0, mac(1), mac(1), &roster, &mut n.game);
        for (k, name) in [(1, a), (2, b)] {
            let mut confirmation = vec![11, 0, 0];
            confirmation.extend(mac(k));
            confirmation.extend(name);
            confirmation.resize(21, 0);
            n.ring
                .receive(1, mac(1), mac(k), &confirmation, &mut n.game);
        }
        roster[1] = 1;
        roster[2] = 1;
        assert_eq!(
            n.ring.receive(2, mac(1), mac(1), &roster, &mut n.game),
            Some([12, 1, 1])
        );
        let mut start = vec![11, 2, 2];
        start.extend(mac(1));
        start.extend(mac(2));
        start.extend([0; 9]);
        assert_eq!(
            n.ring.receive(6003, mac(1), mac(1), &start, &mut n.game),
            Some([12, 2, 2])
        );
        assert_eq!(n.game.state, 24);
        let watch = screen(c.view(&n, 9001, 6003));
        let mut end = vec![11, 4, 3];
        end.extend(mac(winner));
        assert_eq!(
            n.ring.receive(7003, mac(1), mac(1), &end, &mut n.game),
            Some([12, 4, 3])
        );
        assert_eq!(n.game.state, 26);
        (watch, screen(c.view(&n, 9001, 7003)))
    }
    let (watch, loss) = tournament(b"ALPHA", b"BETA", 1);
    let (rename_a, renamed) = tournament(b"GAMMA", b"BETA", 1);
    let (rename_b, same) = tournament(b"ALPHA", b"GAMMA", 1);
    assert_ne!(watch, rename_a);
    assert_ne!(watch, rename_b);
    assert_ne!(loss, renamed);
    assert_eq!(loss, same);
    let (_, win) = tournament(b"ALPHA", b"BETA", 3);
    assert_ne!(&win[..640], &loss[..640]);
}
#[test]
fn only_visible_changes_redraw() {
    let mut g = Game::new(true);
    g.state = 13;
    let mut ui = Ui::default();
    let view = |g: &Game| View::game(g, 42, [true, false]);
    assert!(ui.render(view(&g)).is_some());
    g.wins += 1;
    g.records = 7;
    assert!(ui.render(view(&g)).is_none());
    g.countdown = 2;
    assert!(ui.render(view(&g)).is_some());
    assert!(ui.render(View::firmware(1, 4)).is_some());
    assert!(ui.render(View::firmware(1, 4)).is_none());
    assert!(ui.render(View::firmware(2, 4)).is_some());
    assert!(ui.render(View::recovery()).is_some());
}
#[test]
fn invisible_links_and_pair_index_do_not_refresh_the_display() {
    let mut g = Game::new(true);
    let mut ui = Ui::default();
    g.state = 6;
    assert!(ui.render(View::game(&g, 1, [true, false])).is_some());
    assert!(ui.render(View::game(&g, 1, [false, false])).is_none());
    g.state = 24;
    g.tournament.index = Some(0);
    assert!(ui.render(View::game(&g, 1, [true, false])).is_some());
    g.tournament.index = Some(1);
    assert!(ui.render(View::game(&g, 1, [true, false])).is_none());
}

#[test]
fn a_locked_supporter_disarms_without_redrawing() {
    use pdn_link::game::SupportEvent;
    let mut g = Game::new(true);
    let mut ui = Ui::default();
    g.state = 21;
    g.support_event(SupportEvent::Countdown);
    g.step(10, true, 1, None);
    let v = View::game(&g, 1, [true, false]);
    assert!(ui.render(v).is_some());
    g.support_event(SupportEvent::Draw);
    assert!(ui.render(View::game(&g, 1, [true, false])).is_none());
}

#[test]
fn splash_then_registration_wakes_with_fresh_session_stats() {
    use pdn_link::server::{Phase, Registration};
    let start = u32::MAX - 100;
    assert!(View::holding_splash(start, start.wrapping_add(2999)));
    assert!(!View::holding_splash(start, start.wrapping_add(3000)));
    let mut r = Registration::default();
    r.tick(0, true, false, 0);
    for t in 1..=4 {
        r.tick(t, false, true, 0);
    }
    let mut data = vec![10, 16];
    data.extend([1; 16]);
    data.extend(b"\x22\x04Sean\x32\x10");
    data.extend([2; 16]);
    data.extend(b"\x3a\x06Hunter");
    r.respond(100, 200, &data).unwrap();
    assert_eq!(r.phase, Phase::Welcome);
    r.tick(5101, false, false, 0);
    assert_eq!(r.phase, Phase::Ready);
    let mut g = Game::registered(true, 5101);
    assert_eq!(g.state, 7);
    for i in 1..=21 {
        g.step(5101 + i * 101, false, 0, None);
    }
    assert_eq!(g.state, 8);
    assert_eq!((g.matches_played, g.wins, g.losses, g.streak), (0, 0, 0, 0));
    assert_eq!((g.average_reaction(), g.last_reaction), (0, 0));
}

#[test]
fn upload_breathes_and_symbol_success_stops_on_refresh() {
    use pdn_link::game::SymbolEvent;
    let mut ui = Ui::default();
    let mut c = Controls::default();
    let mut n = device();
    n.game.state = 20;
    let a = c.view(&n, 1, 0);
    let b = c.view(&n, 1, 470);
    assert_ne!(screen(a), screen(b));
    assert_eq!(ui.cues(0, a).display[12], [0; 3]);
    assert_eq!(ui.cues(470, b).display[12], [255, 0, 0]);
    assert_eq!(ui.cues(1280, a).display[12], [0; 3]);
    n.game.state = 8;
    n.game.hub(0, None, true);
    n.game.symbol(0, SymbolEvent::Success);
    for (t, motor) in [(0, 255), (149, 255), (150, 0), (300, 255), (3000, 0)] {
        let fx = ui.cues(t, c.view(&n, 1, t));
        assert_eq!(fx.motor, motor);
        assert_eq!(fx.display[12], [0; 3]);
    }
    n.game.symbol(3100, SymbolEvent::Refresh);
    assert_eq!(n.game.state, 28);
    n.game.step(3200, false, 0, None);
    assert_eq!(n.game.state, 8);
}
