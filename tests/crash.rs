use pdn_link::{
    crash::*,
    server::{symbol, Error},
};
const MAC: [u8; 6] = [1, 2, 3, 4, 5, 255];
#[test]
fn matches_native_crash_codec() {
    let record = Record {
        number: 7,
        uptime_ms: 257,
        reset_reason: 4,
        version: "abcdabcd",
        details: Some(Details {
            pc: 0x12345678,
            cause: Some(0),
            task: "game",
        }),
    };
    // Captured from CrashCodec::encode at 4f33f50 with the same inputs.
    let expected=b"\x0a\x1101:02:03:04:05:ff\x10\x07\x18\x81\x02\x22\x08abcdabcd\x28\x04\x35\x78\x56\x34\x12\x38\x00\x42\x04game";
    let mut body = [0; MAX_ENCODED_SIZE];
    let n = encode(&record, Some(MAC), &mut body).unwrap();
    assert_eq!(&body[..n], expected);
    assert_eq!(
        encode(&record, Some(MAC), &mut body[..n - 1]),
        Err(Error::Full)
    );
    let mut out = [0; 256];
    let n = request("https://device.example/event", &record, MAC, &mut out).unwrap();
    assert!(out[..n].starts_with(b"POST /event/device-logs HTTP/1.1\r\n"));
    assert!(out[..n].ends_with(expected));
}
#[test]
fn unknown_uptime_and_absent_cause() {
    let mut r = from_s3(7, 0, 0, "").unwrap();
    let mut b = [0; 92];
    let n = encode(&r, None, &mut b).unwrap();
    assert_eq!(&b[..n], b"\x10\x00\x18\x00\x28\x06");
    r.details = Some(Details {
        pc: 0,
        cause: None,
        task: "1234567890123456789",
    });
    let n = encode(&r, None, &mut b).unwrap();
    assert_eq!(&b[6..n], b"\x35\x00\x00\x00\x00\x42\x0f123456789012345");
}
#[test]
fn reset_selection() {
    for raw in [0, 1, 3, 5, 12, 21, 22] {
        assert!(from_s3(raw, 1, 0, "v").is_none());
    }
    for (raw, idf) in [
        (7, 6),
        (8, 5),
        (9, 7),
        (11, 7),
        (13, 7),
        (15, 9),
        (16, 7),
        (17, 7),
        (18, 7),
    ] {
        assert_eq!(from_s3(raw, 1, 0, "v").unwrap().reset_reason, idf);
    }
}
#[test]
fn uuid_symbol() {
    let mut id = [0xaa; 16];
    assert_eq!(symbol(id), 0);
    id[0] = 0x12;
    assert_eq!(symbol(id), 2);
    id[..4].copy_from_slice(&[0x12, 0x34, 0x56, 0x78]);
    assert_eq!(symbol(id), 3);
}
