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
    let role = a.links.role();
    a.tick(
        101,
        0,
        || [0; 16],
        |f| {
            if f.data()[0] == 15 {
                sent += 1;
                assert_eq!(f.data()[2], role);
                assert_eq!(&f.data()[3..31], &profile);
                b.receive(101, [1; 6], f.data())
            }
            true
        },
    );
    assert_eq!(sent, 2);
    b.tick(101, 0, || [0; 16], |_| true);
    assert!(b.links.connected(1));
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
        *b"1001",
        true,
        id([6; 16]),
        MatchCommand::Offer { receipts: true },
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

#[test]
fn connecting_link_keeps_the_matching_profile_during_eviction() {
    let mut a = Node::new(
        [1; 6],
        Profile {
            number: 1,
            hunter: true,
        },
    );
    let mut b = Node::new(
        [2; 6],
        Profile {
            number: 2,
            hunter: false,
        },
    );
    a.links.feed(0, 0, &b.links.hello(0).unwrap());
    a.tick(0, 0, || [0; 16], |_| true);
    for n in 2..=12 {
        let frame = Frame::profile(
            [1; 6],
            Profile {
                number: n as u16,
                hunter: n != 2,
            },
            0,
            1,
        );
        a.receive(n as u32, [n; 6], frame.data());
    }
    let mut offered = false;
    a.tick(
        20,
        0,
        || [1; 16],
        |f| {
            if let Some((
                _,
                Message::Match(_, true, player, MatchCommand::Offer { receipts: true }),
            )) = Message::parse(f.data())
            {
                assert_eq!(f.to, [2; 6]);
                assert_eq!(player, *b"0001");
                offered = true;
            }
            true
        },
    );
    assert!(a.links.connected(0));
    assert!(offered);
}

#[test]
fn wire_identity_is_separate_from_the_receipt_capability() {
    let player = *b"A125";
    for receipts in [false, true] {
        for cmd in [
            MatchCommand::Offer { receipts },
            MatchCommand::Accept { receipts },
        ] {
            let id = id([7; 16]);
            let f = Frame::command([2; 6], player, true, id, cmd, 29);
            let Some((29, Message::Match(mid, true, other, decoded))) = Message::parse(f.data())
            else {
                panic!("invalid handshake")
            };
            assert_eq!((mid, other, decoded.code()), (id, player, cmd.code()));
            assert!(
                matches!(decoded, MatchCommand::Offer{receipts:r}|MatchCommand::Accept{receipts:r} if r==receipts)
            );
        }
    }
}

#[test]
fn wire_id_keeps_version_variant_and_terminator() {
    let key = id([255; 16]);
    assert_eq!(&key, b"ffffffff-ffff-4fff-bfff-ffffffffffff\0");
    let offer = Frame::command(
        [1; 6],
        *b"A012",
        true,
        key,
        MatchCommand::Offer { receipts: true },
        2,
    );
    assert_eq!(
        &offer.data()[38..],
        b"A012\0\x01\0\0\0\0\0\0\0\x80\x06\0\0\0\x02"
    );
    assert!(
        matches!(Message::parse(offer.data()),Some((2,Message::Match(k,true,player,MatchCommand::Offer{receipts:true}))) if k==key && player==*b"A012")
    );
}
