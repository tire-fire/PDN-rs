use pdn_link::{node::Node, radio::*};

#[test]
fn frame_bound_includes_header() {
    assert!(Frame::try_raw([1; 6], &[]).is_none());
    let largest = Frame::try_raw([1; 6], &[7; 1470]).unwrap();
    assert_eq!(largest.data().len(), 1470);
    assert!(Frame::try_raw([1; 6], &[7; 1471]).is_none());
    assert!(Retry::try_new(largest, 0).is_none());
    assert!(Packet::<8>::try_raw([1; 6], &[1; 9]).is_none());
}

#[test]
fn rx_budget_and_signal_strength() {
    let mut rx = Reception::default();
    for i in 0..11 {
        assert!(rx.accept([i; 6], -48, 1470));
    }
    assert!(rx.accept([11; 6], -53, 214));
    assert!(!rx.accept([12; 6], -20, 1));
    assert_eq!(rx.dropped, 1);
    assert_eq!(rx.last, Some(-53));
    assert_eq!(rx.rssi([12; 6]), None);
    rx.begin_tick();
    assert!(rx.accept([0; 6], -66, 1));
    for i in 12..33 {
        assert!(rx.accept([i; 6], -48, 1));
    }
    assert_eq!(rx.rssi([1; 6]), None);
    assert_eq!(rx.rssi([0; 6]), Some(-66));
}

#[test]
fn live_profile_update_supersedes_stale_retry() {
    let mut a = Node::new(
        [1; 6],
        Profile {
            hunter: true,
            number: 9001,
        },
    );
    let mut b = Node::new(
        [2; 6],
        Profile {
            hunter: true,
            number: 9002,
        },
    );
    for t in (0..100).step_by(20) {
        a.links.feed(0, t, &b.links.hello(t).unwrap());
        b.links.feed(1, t, &a.links.hello(t).unwrap());
        a.tick(
            t,
            0,
            || [0; 16],
            |f| {
                b.receive(t, [1; 6], f.data());
                true
            },
        );
        b.tick(
            t,
            0,
            || [0; 16],
            |f| {
                a.receive(t, [2; 6], f.data());
                true
            },
        );
    }
    assert!(b.links.connected(1));
    let mut profile = [0; 28];
    profile[2] = 1;
    profile[12] = b'A';
    a.wire_profile = Some(profile);
    let mut sent = 0;
    a.tick(
        100,
        0,
        || [0; 16],
        |f| {
            if f.data()[0] == 15 {
                sent += 1;
                return false;
            }
            true
        },
    );
    profile[12] = b'B';
    a.wire_profile = Some(profile);
    a.tick(
        101,
        0,
        || [0; 16],
        |f| {
            if f.data()[0] == 15 {
                sent += 1;
                b.receive(101, [1; 6], f.data())
            }
            true
        },
    );
    assert_eq!(sent, 2);
    b.tick(101, 0, || [0; 16], |_| true);
    assert_eq!(b.peer_context(1).unwrap().player, profile);
    assert_eq!(b.peer_context(1).unwrap().role, a.links.role());
}

#[test]
fn stale_ack_completion_cannot_start_or_replace_current_session() {
    let mut bounty = Node::new(
        [2; 6],
        Profile {
            hunter: false,
            number: 2002,
        },
    );
    let mut hunter = Node::new(
        [1; 6],
        Profile {
            hunter: true,
            number: 1001,
        },
    );
    for t in [0, 20] {
        bounty.links.feed(1, t, &hunter.links.hello(t).unwrap());
        bounty.links.context(t, [1; 6], 1);
        bounty.tick(t, 0, || [0; 16], |_| true);
    }
    let init = Frame::command(
        [2; 6],
        Profile {
            hunter: true,
            number: 1001,
        },
        id([6; 16]),
        6,
        None,
        11,
    );
    bounty.receive(21, [1; 6], init.data());
    let mut ack = None;
    bounty.tick(
        21,
        0,
        || [0; 16],
        |f| {
            if f.data()[0] == 1 {
                ack = Some(*f);
            }
            false
        },
    );
    let ack = ack.unwrap();
    let mut stale = ack.data().to_vec();
    stale[56] = stale[56].wrapping_add(1);
    bounty.delivered(22, [1; 6], &stale);
    bounty.delivered(22, [3; 6], ack.data());
    assert_eq!(bounty.game.state, 8);
    bounty.delivered(23, [1; 6], ack.data());
    assert_eq!(bounty.game.state, 13);
}
