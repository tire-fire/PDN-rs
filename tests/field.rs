// Host contract tests. The flash model and verifier decisions do not exercise
// S3 flash, ROM signature verification, reset persistence or real Wi-Fi.
use pdn_link::{
    crash::{Details, Fault},
    journal::{Error, Flash},
    service::{bounded, drive, pause, Job},
    update::{running_image, trial_ready, BuildTime, Receiver, Seed, CHUNK, FRAME, SLOT},
};
use std::{cell::Cell, future::poll_fn, task::Poll};

const ID: [u8; 32] = [0x41; 32];
const LEN: usize = 8192;
fn running() -> BuildTime {
    BuildTime::parse(b"2026-06-10", b"09:10:11").unwrap()
}
struct Slot(Vec<u8>);
impl Flash for Slot {
    fn read(&mut self, off: u32, out: &mut [u8]) -> Result<(), Error> {
        let start = off as usize;
        out.copy_from_slice(self.0.get(start..start + out.len()).ok_or(Error::Range)?);
        Ok(())
    }
    fn program(&mut self, off: u32, b: &[u8]) -> Result<(), Error> {
        let start = off as usize;
        for (dst, src) in self.0[start..start + b.len()].iter_mut().zip(b) {
            *dst &= *src;
        }
        Ok(())
    }
    fn erase(&mut self, off: u32, len: u32) -> Result<(), Error> {
        self.0[off as usize..(off + len) as usize].fill(0xff);
        Ok(())
    }
}
fn image() -> Slot {
    let mut data = vec![0; LEN];
    data[0] = 0xe9;
    data[1] = 1;
    data[28..32].copy_from_slice(&256u32.to_le_bytes());
    data[32..36].copy_from_slice(&0xabcd5432u32.to_le_bytes());
    data[112..121].copy_from_slice(b"09:10:11\0");
    data[128..140].copy_from_slice(b"Jun 11 2026\0");
    data[176..208].copy_from_slice(&ID);
    data[4096..4098].copy_from_slice(&[0xe7, 2]);
    Slot(data)
}
#[test]
fn running_image_handles_segment_padding_and_hash_boundary() {
    let mut slot = image();
    assert_eq!(running_image(&mut slot), Ok((ID, LEN as u32)));
    slot.0.resize(12288, 0);
    slot.0[1] = 2;
    slot.0[28..32].copy_from_slice(&4032u32.to_le_bytes());
    slot.0[4068..4072].copy_from_slice(&16u32.to_le_bytes());
    assert_eq!(running_image(&mut slot), Ok((ID, LEN as u32)));
    // The optional 32-byte hash moves the signature sector to the next page.
    slot.0[23] = 1;
    assert_eq!(running_image(&mut slot), Err(Error::Corrupt));
    slot.0[8192..8194].copy_from_slice(&[0xe7, 2]);
    assert_eq!(running_image(&mut slot), Ok((ID, 12288)));
}
#[test]
fn malformed_running_images_cannot_seed() {
    for (at, value) in [
        (0, 0),
        (1, 0),
        (1, 17),
        (23, 2),
        (32, 0),
        (4096, 0xff),
        (4097, 1),
    ] {
        let mut s = image();
        s.0[at] = value;
        assert!(running_image(&mut s).is_err(), "offset {at}");
    }
    for n in [257, SLOT - 32, SLOT, u32::MAX] {
        let mut s = image();
        s.0[28..32].copy_from_slice(&n.to_le_bytes());
        assert_eq!(running_image(&mut s), Err(Error::Range));
    }
}
#[test]
fn exactly_three_passes_plus_beacons_across_clock_wrap() {
    let mut src = image();
    let (id, len) = running_image(&mut src).unwrap();
    let mut t = u32::MAX - 900;
    let mut seed = Seed::new(t, id, len).unwrap();
    let mut packet = [0; FRAME];
    for _ in 0..3 {
        for i in 0..LEN.div_ceil(CHUNK) {
            if i == 2 {
                t = t.wrapping_add(1001);
                assert_eq!(seed.next(t, &mut src, &mut packet).unwrap(), FRAME);
                assert_eq!(&packet[37..39], &[0, 0]);
                assert_eq!(&packet[39..], &src.0[..CHUNK]);
            }
            let n = seed.next(t, &mut src, &mut packet).unwrap();
            assert_eq!(&packet[37..39], &(i as u16).to_le_bytes());
            assert_eq!(
                &packet[39..n],
                &src.0[i * CHUNK..((i + 1) * CHUNK).min(LEN)]
            );
        }
    }
    assert_eq!(seed.next(t + 1001, &mut src, &mut packet), Ok(0));
}
fn frames() -> Vec<Vec<u8>> {
    let mut s = image();
    let mut seed = Seed::new(0, ID, LEN as u32).unwrap();
    let mut out = [0; FRAME];
    (0..LEN.div_ceil(CHUNK))
        .map(|_| {
            let n = seed.next(0, &mut s, &mut out).unwrap();
            out[..n].to_vec()
        })
        .collect()
}
#[test]
fn interrupted_transfer_restarts_at_header_after_every_cut() {
    let packets = frames();
    for cut in 1..=packets.len() {
        let mut slot = Slot(vec![0; LEN]);
        let mut rx = Receiver::new(ID, LEN as u32, running()).unwrap();
        for f in &packets[..cut] {
            rx.receive(0, f, &mut slot).unwrap();
        }
        assert_eq!(&slot.0[..4], &[0xff; 4]);
        // Simulate resetting the receiver with only the inactive flash retained.
        let mut boot = Receiver::new(ID, LEN as u32, running()).unwrap();
        for f in &packets[cut..] {
            boot.receive(1, f, &mut slot).unwrap();
        }
        assert_eq!(boot.progress().0, 0);
        assert!(!boot
            .verify_and_stage(&mut slot, |_, _| panic!("premature verification"))
            .unwrap());
        for f in &packets {
            boot.receive(2, f, &mut slot).unwrap();
        }
        let mut assembled = Vec::new();
        assert!(boot
            .verify_and_stage(&mut slot, |b, last| {
                assembled.extend_from_slice(b);
                !last || assembled == image().0
            })
            .unwrap());
        assert_eq!(slot.0, image().0);
    }
}
#[test]
fn mock_verifier_rejection_keeps_unsigned_and_wrong_key_slots_unbootable() {
    // The mock accepts only one byte-for-byte fixture. No actual key operations.
    let trusted = image().0;
    for kind in ["unsigned", "wrong-key", "accepted"] {
        let mut slot = Slot(vec![0xff; LEN]);
        let mut rx = Receiver::new(ID, LEN as u32, running()).unwrap();
        let mut packets = frames();
        match kind {
            "unsigned" => packets[4096 / CHUNK][39 + 4096 % CHUNK] = 0xff,
            "wrong-key" => packets[4100 / CHUNK][39 + 4100 % CHUNK] = 1,
            _ => {}
        }
        for p in packets {
            rx.receive(0, &p, &mut slot).unwrap();
        }
        let mut body = Vec::new();
        let ok = rx
            .verify_and_stage(&mut slot, |b, last| {
                body.extend_from_slice(b);
                !last || body == trusted
            })
            .unwrap();
        assert_eq!(body.len(), LEN);
        assert_eq!(ok, kind == "accepted");
        assert_eq!(slot.0[0], if ok { 0xe9 } else { 0xff });
        assert!(!rx.verify_and_stage(&mut slot, |_, _| true).unwrap());
    }
}
#[test]
fn trial_confirmation_requires_full_elapsed_time() {
    let start = u32::MAX - 4000;
    for elapsed in [0, 4001, 9999, 10000, 10001, 12000, 14999, 15000, 15001] {
        assert_eq!(
            trial_ready(start, start.wrapping_add(elapsed)),
            elapsed > 10000
        );
    }
}
#[test]
fn fault_report_is_reset_specific_and_rejects_torn_records() {
    let f = Fault::capture(0x12345678, Some(0), "network thread excess", 123);
    for raw in [3, 12] {
        let r = f.report(raw, "rev").unwrap();
        assert_eq!((r.reset_reason, r.uptime_ms), (4, 123));
        assert_eq!(
            r.details,
            Some(Details {
                pc: 0x12345678,
                cause: Some(0),
                task: "network_thread_"
            })
        );
    }
    assert_eq!(
        Fault::capture(0, None, "boot", 0)
            .report(3, "v")
            .unwrap()
            .details
            .unwrap()
            .cause,
        None
    );
    assert!(f.report(1, "rev").is_none());
    assert!(f.report(7, "rev").unwrap().details.is_none());
    for bad in [
        Fault { pc: 0, ..f },
        Fault { uptime: 0, ..f },
        Fault { cause: 1, ..f },
        Fault { task: [0; 16], ..f },
        Fault {
            check: f.check ^ 1,
            ..f
        },
    ] {
        assert!(bad.report(3, "rev").is_none());
        assert!(bad.report(12, "rev").is_none());
    }
}
#[test]
fn stalled_request_yields_once_per_loop_and_expires_across_wrap() {
    let start = u32::MAX - 2;
    let clock = Cell::new(start);
    let polls = Cell::new(0);
    let done = Cell::new(false);
    let mut run = std::pin::pin!(async {
        let stalled = poll_fn(|_| {
            polls.set(polls.get() + 1);
            Poll::<()>::Pending
        });
        assert_eq!(bounded(stalled, || clock.get(), 6).await, None);
        pause(|| clock.get(), 2).await;
        assert_eq!(
            bounded(std::future::ready(123), || clock.get(), 2).await,
            Some(123)
        );
        done.set(true);
    });
    for elapsed in 0..=8 {
        clock.set(start.wrapping_add(elapsed));
        drive(run.as_mut());
        assert_eq!(polls.get(), (elapsed + 1).min(6));
        assert_eq!(done.get(), elapsed == 8);
    }
}
#[test]
fn slow_transfers_and_reconnects_share_a_single_deadline() {
    let fetch = Job::Fetch(*b"0007");
    let upload = Job::Upload(1);
    assert!(fetch.exchange_timeout(0) > 3000);
    assert!(upload.exchange_timeout(0) > 9000);
    for elapsed in [0, 1_000, 8_000, 9_100] {
        assert!(elapsed + fetch.exchange_timeout(elapsed) + 300 < 10_000);
        assert!(elapsed + upload.exchange_timeout(elapsed) + 300 + 510 < 10_000);
    }
    assert_eq!(fetch.exchange_timeout(10_000), 0);
    assert_eq!(upload.exchange_timeout(10_000), 0);
}

#[test]
fn retry_budget_is_bounded_and_upload_retries_stay_with_game() {
    for job in [Job::Crash, Job::Fetch(*b"0001")] {
        for status in [0, 408, 429, 500, 503, 599] {
            assert_eq!(job.retry_delay(0, status), Some(200));
            assert_eq!(job.retry_delay(1, status), Some(400));
            assert_eq!(job.retry_delay(2, status), None);
            assert_eq!(Job::Upload(5).retry_delay(0, status), None);
        }
        for status in [200, 301, 400, 401, 404, 600] {
            assert_eq!(job.retry_delay(0, status), None);
        }
    }
}

#[test]
fn trial_selector_preserves_old_boot_and_rejects_nested_updates() {
    use pdn_link::update::select_trial;
    let mut f = Slot(vec![255; 8192]);
    select_trial(&mut f, 0).unwrap();
    assert_eq!(&f.0[..4], &2u32.to_le_bytes());
    assert_eq!(&f.0[24..28], &[0; 4]);
    assert_eq!(&f.0[28..32], &0x55f63774u32.to_le_bytes());
    for state in [0u32, 1] {
        f.0[24..28].copy_from_slice(&state.to_le_bytes());
        let prev = f.0.clone();
        assert!(select_trial(&mut f, 1).is_err());
        assert_eq!(f.0, prev);
    }
    f.0[24..28].copy_from_slice(&2u32.to_le_bytes());
    let prev = f.0.clone();
    select_trial(&mut f, 1).unwrap();
    assert_eq!(&f.0[..4096], &prev[..4096]);
    assert_eq!(&f.0[4096..4100], &3u32.to_le_bytes());
    assert_eq!(&f.0[4120..4124], &[0; 4]);
    assert_eq!(&f.0[4124..4128], &0xed4a5011u32.to_le_bytes());
}
#[test]
fn pin_eligibility_ends_before_lookup_or_relay() {
    use pdn_link::server::{Phase, Registration};
    let mut reg = Registration::default();
    assert!(!reg.accepts_firmware(true));
    assert!(reg.accepts_firmware(false));
    reg.tick(1, true, false, 0);
    for n in 2..6 {
        reg.tick(n, false, true, 0);
    }
    assert_eq!(reg.phase, Phase::Fetch);
    assert!(!reg.accepts_firmware(false));
    reg.reset(6);
    reg.tick(5005, false, false, 4999);
    assert!(reg.accepts_firmware(false));
    reg.tick(5006, false, false, 5000);
    assert_eq!(reg.phase, Phase::Firmware);
    assert!(!reg.accepts_firmware(false));
}
