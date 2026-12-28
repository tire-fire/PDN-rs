use pdn_link::server::*;
fn pin(code: [u8; 4]) -> Registration {
    let mut r = Registration::default();
    for d in code {
        for _ in 0..d {
            r.tick(10, true, false, 0);
        }
        r.tick(10, false, true, 0);
    }
    r
}
fn profile() -> Vec<u8> {
    let mut p = vec![10, 16];
    p.extend([1; 16]);
    p.extend([34, 40]);
    p.extend([b'h'; 40]);
    p.extend([50, 16]);
    p.extend([2; 16]);
    p.extend(b"\x3a\x06BoUnTy");
    for k in 1..=4 {
        p.extend([74, 36, 10, 16]);
        p.extend([k; 16]);
        p.extend([26, 16]);
        p.extend([k + 1; 16]);
    }
    p
}
#[test]
fn registration() {
    let mut r = pin([0, 0, 0, 7]);
    assert_eq!(r.pin, *b"0007");
    assert_eq!(r.phase, Phase::Fetch);
    r.respond(11, 200, &profile()).unwrap();
    let p = r.player.unwrap();
    assert!(!p.hunter);
    assert_eq!(p.name, [b'h'; 36]);
    assert_eq!(p.team, Some([2; 16]));
    assert_eq!(p.affiliations[2].unwrap().id, [4; 16]);
    assert_eq!(r.phase, Phase::Welcome);
    r.tick(5011, false, false, 0);
    assert_eq!(r.phase, Phase::Welcome);
    r.tick(5012, false, false, 0);
    assert_eq!(r.phase, Phase::Ready);
}
#[test]
fn registration_keeps_failed_storage_out_of_play() {
    use pdn_link::journal::Error as StorageError;
    let mut r = pin([1, 2, 3, 4]);
    r.fetched(11, *b"4321", 200, &profile());
    assert_eq!(r.phase, Phase::Fetch);
    r.fetched(12, *b"1234", 200, &profile());
    assert!(r.player.is_some());
    r.storage_failure(6000, StorageError::Owner);
    assert!(r.player.is_none());
    assert_eq!(r.phase, Phase::Owner);
    r.tick(11001, false, false, 0);
    assert_eq!(r.phase, Phase::Pin);
    r.storage_failure(12000, StorageError::Corrupt);
    r.tick(20000, true, true, 0);
    assert_eq!(r.phase, Phase::Storage);
}
#[test]
fn stale_and_invalid_players() {
    let mut r = pin([1, 2, 3, 4]);
    r.tick(10011, false, false, 0);
    assert_eq!(r.phase, Phase::Failure);
    assert_eq!(r.respond(10012, 200, &profile()), Err(Error::Unexpected));
    assert!(r.player.is_none());
    r.tick(13012, false, false, 0);
    assert_eq!(r.phase, Phase::Pin);
    for status in [0, 400, 404, 500] {
        let mut r = pin([0, 7, 0, 0]);
        assert_eq!(r.respond(11, status, b""), Err(Error::Http(status)));
        assert_eq!(r.phase, Phase::Failure);
    }
    let mut p = profile();
    p.pop();
    assert!(decode_player(&p).is_err());
    for malformed in [&[][..], &[0x0a, 0x10], &[0xff; 15], &[10, 0], &[0; 10]] {
        assert!(decode_player(malformed).is_err());
    }
}
#[test]
fn demo_and_update_mode() {
    let mut r = pin([0; 4]);
    assert_eq!(r.phase, Phase::ChooseTeam);
    r.tick(11, true, true, 0);
    assert_eq!(r.phase, Phase::Demo);
    assert!(!r.hunter_selected);
    r.tick(14, false, true, 0);
    r.tick(5000, false, false, 5000);
    assert_eq!(r.phase, Phase::Pin);
    r.tick(5014, false, false, 5000);
    assert_eq!(r.phase, Phase::Firmware);
    for phase in [Phase::Firmware, Phase::RelayUnavailable] {
        r.phase = phase;
        r.tick(5020, true, false, 0);
        assert_eq!(r.phase, Phase::Pin);
    }
}
#[test]
fn http_bounds() {
    let mut out = [0; 256];
    let n = request("http://test:80/base/", Some(*b"0007"), &[], &mut out).unwrap();
    assert_eq!(&out[..n],b"GET /base/device/players/by-pin/0007 HTTP/1.1\r\nHost: test:80\r\nAccept: application/protobuf\r\nConnection: close\r\n\r\n");
    assert!(request("host\r\n", Some(*b"0011"), &[], &mut out).is_err());
    assert!(request("host", Some(*b"001x"), &[], &mut out).is_err());
    assert_eq!(put("host", b"abc", &mut [0; 2]), Err(Error::Full));
    assert_eq!(
        response(b"HTTP/1.1 200 OK\r\ncontent-length: 3\r\n\r\nab"),
        Err(Error::Incomplete)
    );
    assert!(
        response(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nContent-Length: 3\r\n\r\nabc").is_err()
    );
    assert_eq!(
        response(b"HTTP/1.1 204 No Content\r\n\r\n"),
        Ok((204, &[][..]))
    );
}
#[test]
fn native_json() {
    let mut body = [0; 512];
    let m = Legacy {
        id: *b"12345678-aaaa-4aaa-8aaa-000000000000\0",
        hunter: *b"0007",
        bounty: *b"7654",
        hunter_won: false,
        hunter_ms: 145,
        bounty_ms: 0,
    };
    let n = encode_legacy(&[m], &mut body).unwrap();
    assert_eq!(&body[..n],br#"{"matches":[{"match_id":"12345678-aaaa-4aaa-8aaa-000000000000","hunter":"0007","bounty":"7654","winner_is_hunter":false,"hunter_time":145,"bounty_time":0}]}"#);
    let mut wire = [0; 1024];
    let len = put("host", &body[..n], &mut wire).unwrap();
    assert!(wire.starts_with(b"PUT /api/matches HTTP/1.1\r\n"));
    assert!(wire[..len].ends_with(&body[..n]));
}
const M: Match = Match {
    id: [0xaa; 16],
    a: [0xbb; 16],
    b: [0xcc; 16],
    winner: [0xbb; 16],
    a_team: Some([0xdd; 16]),
    b_team: None,
    a_ms: 0,
    b_ms: 300,
    utc_ms: 0,
};
#[test]
fn nanopb_vector() {
    let mut body = [0; 300];
    let n = encode_matches(&[M], &mut body).unwrap();
    // Native QuickdrawMatchCodec::encodeRequest with nanopb 0.4.9.1 and identical record.
    assert_eq!(&body[..n],b"\n\xc5\x01\n$aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa\x12$bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb\x1a$cccccccc-cccc-cccc-cccc-cccccccccccc\"$dddddddd-dddd-dddd-dddd-dddddddddddd0\x008\xac\x02B$bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbbH\x00");
    assert!(encode_matches(&[M; 101], &mut [0; 30000]).is_err());
    assert!(encode_matches(&[M; 100], &mut [0; 30000]).is_ok());
    assert_eq!(encode_matches(&[M], &mut body[..n - 1]), Err(Error::Full));
}
#[test]
fn rejection_atomicity() {
    let b = b"\x0a\x28\x12$aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa\x20\x7f";
    assert_eq!(upload_result(200, b, &[M]), Ok(1));
    assert_eq!(upload_result(204, &[], &[M]), Ok(0));
    assert!(upload_result(404, b, &[M]).is_err());
    let mut calls = 0;
    assert!(upload_rejections(200, &[&b[..], b"\x0a\x00"].concat(), &[M], |_| calls += 1).is_err());
    assert_eq!(calls, 0);
}
#[test]
fn chunked_http() {
    let stream=b"HTTP/1.1 200 OK\r\nTransfer-Encoding: Chunked\r\n\r\n2;a=1\r\nab\r\n3\r\nc\x00d\r\n0\r\n\r\n";
    for cut in 0..stream.len() {
        let mut part = stream[..cut].to_vec();
        assert!(response_in_place(&mut part).is_err());
        assert_eq!(part, &stream[..cut]);
    }
    assert_eq!(
        response_in_place(&mut stream.to_vec()),
        Ok((200, &b"abc\x00d"[..]))
    );
    assert_eq!(response_in_place(&mut b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 0\r\n\r\n0\r\n\r\n".to_vec()),Err(Error::Invalid));
}
#[test]
fn wire_identity_is_not_the_pin() {
    let mut p = decode_player(&profile()).unwrap();
    p.affiliations[0].as_mut().unwrap().name[..10].copy_from_slice(b"HELiX test");
    assert_eq!(p.legacy_id(), *b"0101");
    let wire = p.wire_profile();
    assert_eq!(&wire[..12], b"\xff\xff\x00\x02HELiX t\x00");
    assert_eq!(&wire[12..], b"hhhhhhhhhhhhhhh\x00");
}
