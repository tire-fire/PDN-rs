use pdn_link::{node::Node, radio::*};
const A: Mac = [2, 1, 2, 3, 4, 5];
const B: Mac = [4, 9, 8, 7, 6, 5];
#[derive(Default)]
struct Fault {
    drop_first: i32,
    duplicate: bool,
    lost_report: i32,
    blackout: bool,
    cut: Option<(u32, u32)>,
    silent: bool,
    omit_ack: bool,
    late: Option<u32>,
    legacy: bool,
}
fn pair(f: Fault) -> [Node; 2] {
    let mut nodes = [
        Node::new(
            A,
            Profile {
                hunter: true,
                number: 9001,
            },
        ),
        Node::new(
            B,
            Profile {
                hunter: false,
                number: 9002,
            },
        ),
    ];
    let mut dropped = false;
    let mut lost = false;
    let mut queue = Vec::<(usize, Frame)>::new();
    let mut draw = [None; 2];
    let mut grace = None;
    let mut late_results = Vec::new();
    let mut draw_receipted = false;
    for t in (0..12_000u32).step_by(5) {
        let now = (u32::MAX - 200).wrapping_add(t);
        for i in 0..2 {
            if let Some(h) = nodes[i].links.hello(now) {
                if !f.cut.is_some_and(|(a, b)| t >= a && t <= b) {
                    nodes[1 - i].links.feed(1 - i, now, &h)
                }
            }
        }
        for (i, frame) in queue.drain(..) {
            let src = [A, B][i];
            assert_eq!(frame.to, [B, A][i]);
            let target = &mut nodes[1 - i];
            target.receive(now, src, frame.data());
            if i == 1
                && matches!(
                    Message::parse(frame.data()),
                    Some((_, Message::Match(_, _, _, MatchCommand::Receipt)))
                )
            {
                draw_receipted = true;
            }
            if f.duplicate {
                target.receive(now, src, frame.data())
            }
        }
        for (i, node) in nodes.iter_mut().enumerate() {
            if matches!(node.game.state, 14 | 16) && draw[i].is_none() {
                draw[i] = Some(t);
            }
            let press = if let (1, Some(delay)) = (i, f.late) {
                u8::from(node.game.state == 16 && t - *grace.get_or_insert(t) == delay)
            } else {
                (!f.silent && draw[i].is_some_and(|d| t - d == [150, 450][i])) as u8
            };
            node.tick(
                now,
                press,
                || [t as u8; 16],
                |frame| {
                    let Some((_, m)) = Message::parse(frame.data()) else {
                        return true;
                    };
                    let cmd = match m {
                        Message::Match(_, _, _, c) => c.code(),
                        _ => 15,
                    };
                    if i == 0 && draw_receipted {
                        assert_ne!(cmd, 9, "draw retried after receipt");
                    }
                    if i == 1 && f.late.is_some() && matches!(cmd, 9 | 10) {
                        late_results.push(cmd);
                    }
                    if f.blackout || f.omit_ack && cmd == 7 {
                        return false;
                    }
                    if !dropped && f.drop_first == cmd {
                        dropped = true;
                        return f.late.is_some();
                    }
                    if f.legacy && matches!(cmd, 6 | 7) {
                        let mut b = frame.data().to_vec();
                        b[48..52].fill(0);
                        queue.push((i, Frame::try_raw(frame.to, &b).unwrap()));
                    } else {
                        queue.push((i, *frame));
                    }
                    if f.lost_report == cmd && !lost {
                        lost = true;
                        return false;
                    }
                    true
                },
            );
        }
    }
    if f.lost_report == 9 {
        assert!(draw_receipted);
    }
    if f.late.is_some() {
        // The first grace-state tick is 5 ms after entry. At +750 the press
        // coincides with expiry. At +755 the outcome was already sent.
        if f.legacy && f.late == Some(750) {
            assert!(late_results.starts_with(&[9, 10]));
        } else if f.legacy {
            assert_eq!(late_results, [10]);
        } else {
            assert!(late_results.len() >= 2 && late_results.iter().all(|&c| c == 10));
        }
    }
    if f.drop_first != 0 {
        assert!(dropped)
    }
    if f.lost_report != 0 {
        assert!(lost)
    }
    nodes
}
fn win(f: Fault) {
    let [a, b] = pair(f);
    assert_eq!((a.game.state, b.game.state), (18, 19));
    assert_eq!(
        (a.game.wins, b.game.losses, a.game.records, b.game.records),
        (1, 1, 1, 1)
    );
}
#[test]
fn paired() {
    win(Fault::default());
}
#[test]
fn packet_loss() {
    for c in [15, 6, 7, 9] {
        println!("case {c}");
        win(Fault {
            drop_first: c,
            ..Default::default()
        })
    }
}
#[test]
fn draw_receipt_cancels_retry_when_send_completion_is_lost() {
    win(Fault {
        lost_report: 9,
        ..Default::default()
    });
}
#[test]
fn late_success_and_duplicates() {
    for c in [15, 6, 7, 9] {
        println!("case {c}");
        win(Fault {
            lost_report: c,
            duplicate: true,
            ..Default::default()
        })
    }
}
#[test]
fn short_cable_outage() {
    win(Fault {
        cut: Some((2000, 2220)),
        ..Default::default()
    })
}
#[test]
fn aborts() {
    for f in [
        Fault {
            cut: Some((2000, 10000)),
            ..Default::default()
        },
        Fault {
            blackout: true,
            ..Default::default()
        },
        Fault {
            omit_ack: true,
            ..Default::default()
        },
        Fault {
            silent: true,
            ..Default::default()
        },
    ] {
        let [a, b] = pair(f);
        assert_eq!((a.game.records, b.game.records), (0, 0));
    }
}
#[test]
fn draw_receipt_keeps_the_match_id_and_role() {
    let profile = Profile {
        hunter: false,
        number: 1234,
    };
    let key = id([42; 16]);
    let receipt = Frame::command(
        A,
        profile.digits(),
        profile.hunter,
        key,
        MatchCommand::Receipt,
        7,
    );
    assert!(matches!(Message::parse(receipt.data()),
        Some((7, Message::Match(k,false,p,MatchCommand::Receipt))) if k==key && p==profile.digits()));
}

#[test]
fn rejects_invalid_frames() {
    let p = Profile {
        hunter: true,
        number: 1234,
    };
    let f = Frame::command(
        B,
        p.digits(),
        p.hunter,
        id([1; 16]),
        MatchCommand::Result(pdn_link::game::Draw {
            raw: 0,
            boost: 0,
            never: false,
        }),
        1,
    );
    for i in 0..57 {
        assert!(Message::parse(&f.data()[..i]).is_none())
    }
    for (i, v) in [(0, 5), (37, 255), (43, 2), (47, 128), (52, 12)] {
        let mut b = f.data().to_vec();
        b[i] = v;
        assert!(Message::parse(&b).is_none());
    }
}

#[test]
fn late_press_retries_only_the_final_result_with_receipts() {
    for delay in [750, 755] {
        for legacy in [false, true] {
            let [a, b] = pair(Fault {
                late: Some(delay),
                legacy,
                drop_first: if legacy { 0 } else { 10 },
                ..Default::default()
            });
            let remote = a.game.last.unwrap().remote.unwrap();
            assert!(remote.never);
            assert_eq!(remote, b.game.last.unwrap().local.unwrap());
            assert_eq!((a.game.wins, b.game.losses), (1, 1));
        }
    }
}
