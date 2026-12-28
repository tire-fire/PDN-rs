use pdn_link::{
    journal::{Error, Flash},
    update::{BuildTime, Receiver, Seed, FRAME, SLOT},
};
const ID: [u8; 32] = [33; 32];
const LEN: u32 = 8192;
fn running() -> BuildTime {
    BuildTime::parse(b"2026-06-10", b"09:10:11").unwrap()
}
struct Slot {
    data: Vec<u8>,
    fault: Option<u32>,
    writes: Vec<u32>,
}
impl Slot {
    fn new() -> Self {
        Self {
            data: vec![0xff; LEN as usize],
            fault: None,
            writes: vec![],
        }
    }
}
impl Flash for Slot {
    fn read(&mut self, off: u32, out: &mut [u8]) -> Result<(), Error> {
        assert_eq!((off as usize | out.len()) % 4, 0);
        out.copy_from_slice(&self.data[off as usize..off as usize + out.len()]);
        Ok(())
    }
    fn erase(&mut self, off: u32, len: u32) -> Result<(), Error> {
        assert_eq!((off, len), (0, LEN));
        self.data.fill(255);
        self.writes.push(off);
        Ok(())
    }
    fn program(&mut self, off: u32, b: &[u8]) -> Result<(), Error> {
        assert_eq!((off as usize | b.len()) % 4, 0);
        if self.fault == Some(off) {
            self.fault = None;
            return Err(Error::Io);
        }
        self.writes.push(off);
        for (a, v) in self.data[off as usize..].iter_mut().zip(b) {
            *a &= *v;
        }
        Ok(())
    }
}
fn stream() -> (Vec<u8>, Vec<Vec<u8>>) {
    let mut src = Slot::new();
    for (i, x) in src.data.iter_mut().enumerate() {
        *x = i as u8;
    }
    src.data[0] = 0xe9;
    src.data[32..36].copy_from_slice(&0xabcd5432u32.to_le_bytes());
    src.data[112..121].copy_from_slice(b"09:10:11\0");
    src.data[128..140].copy_from_slice(b"Jun 11 2026\0");
    src.data[176..208].copy_from_slice(&ID);
    let mut s = Seed::new(0, ID, LEN).unwrap();
    let mut wire = [0; FRAME];
    let mut packets = Vec::new();
    for i in 0..6 {
        let n = s.next(0, &mut src, &mut wire).unwrap();
        assert_eq!(wire[0], 16);
        assert_eq!(&wire[1..33], &ID);
        assert_eq!(wire[37], i);
        packets.push(wire[..n].to_vec());
    }
    assert_eq!(s.next(1001, &mut src, &mut wire).unwrap(), 1439);
    assert_eq!(&wire[..], &packets[0]);
    for _ in 0..12 {
        assert!(s.next(1002, &mut src, &mut wire).unwrap() > 0);
    }
    assert_eq!(s.next(1002, &mut src, &mut wire).unwrap(), 0);
    (src.data, packets)
}
#[test]
fn reorder_loss_duplicate_retransmit_header_last() {
    let (src, p) = stream();
    let mut dst = Slot::new();
    let mut r = Receiver::new(ID, LEN, running()).unwrap();
    for i in [4, 0, 2, 2, 4, 3, 5] {
        assert!(!r.receive(0, &p[i], &mut dst).unwrap());
    }
    assert_eq!(r.progress(), (5, 6));
    assert_eq!(dst.data[0], 255);
    dst.fault = Some(1400);
    assert_eq!(r.receive(1, &p[1], &mut dst), Err(Error::Io));
    assert!(r.receive(2, &p[1], &mut dst).unwrap());
    assert_eq!(dst.data[0], 255);
    let mut bytes = Vec::new();
    assert!(r
        .verify_and_stage(&mut dst, |b, last| {
            bytes.extend(b.iter().copied());
            !last || bytes == src
        })
        .unwrap());
    assert_eq!(src, dst.data);
    assert_eq!(dst.writes.last(), Some(&0));
    assert!(!r.receive(3, &p[0], &mut dst).unwrap());
}
#[test]
fn malformed_missing_unauthorized_and_expiry() {
    let (_, p) = stream();
    let mut dst = Slot::new();
    let mut r = Receiver::new(ID, LEN, running()).unwrap();
    for n in 0..p[0].len() {
        r.receive(0, &p[0][..n], &mut dst).unwrap();
    }
    for off in [0, 1, 33, 37, 38, 39, 71, 215] {
        let mut bad = p[0].clone();
        bad[off] ^= 1;
        r.receive(0, &bad, &mut dst).unwrap();
    }
    assert!(dst.writes.is_empty());
    r.receive(u32::MAX - 100, &p[0], &mut dst).unwrap();
    r.tick(4899);
    assert_eq!(r.progress(), (1, 6));
    r.tick(4900);
    assert_eq!(r.progress(), (0, 6));
    assert!(!r.receive(5000, &p[1], &mut dst).unwrap());
    assert_eq!(r.progress(), (0, 6));
    for len in [0, 4096, 8193, SLOT + 4096, u32::MAX] {
        assert!(Receiver::new(ID, len, running()).is_err());
    }
    assert!(Receiver::new([0; 32], LEN, running()).is_err());
}
#[test]
fn rejection_interruption_and_corrupt_readback_keep_header_blank() {
    let (src, p) = stream();
    for fault in [None, Some(4), Some(0)] {
        let mut r = Receiver::new(ID, LEN, running()).unwrap();
        let mut dst = Slot::new();
        for f in &p {
            r.receive(0, f, &mut dst).unwrap();
        }
        dst.fault = fault;
        if fault.is_none() {
            dst.data[4096] ^= 1;
        }
        let mut offset = 0;
        let ok = r.verify_and_stage(&mut dst, |bytes, _| {
            let good = bytes == &src[offset..offset + bytes.len()];
            offset += bytes.len();
            good
        });
        assert_eq!(
            ok,
            if fault.is_none() {
                Ok(false)
            } else {
                Err(Error::Io)
            }
        );
        assert_eq!(dst.data[0], 255);
        assert!(!r.verify_and_stage(&mut dst, |_, _| true).unwrap());
    }
}

#[test]
fn newer_before_erase_requires_a_valid_descriptor_timestamp() {
    let (_, mut packets) = stream();
    let header = &mut packets[0];
    for (date, time, admitted) in [
        ("Jun  9 2026", "23:59:59", false),
        ("Jun 10 2026", "09:10:11", false),
        ("2026-06-10", "09:10:11", false),
        ("Jun 10 2026", "09:10:12", true),
        ("2026-06-10", "09:11:00", true),
        ("Feb 29 2027", "00:00:00", false),
        ("Feb 29 2028", "00:00:00", true),
        ("Dec 31 2027", "24:00:00", false),
        ("Jun 11 2026!", "09:10:11", false),
        ("", "", false),
    ] {
        let data = &mut header[39..];
        data[112..144].fill(0);
        data[112..112 + time.len()].copy_from_slice(time.as_bytes());
        data[128..128 + date.len()].copy_from_slice(date.as_bytes());
        let mut dst = Slot::new();
        let mut r = Receiver::new(ID, LEN, running()).unwrap();
        r.receive(0, header, &mut dst).unwrap();
        assert_eq!(dst.writes.len(), usize::from(admitted), "{date} {time}");
    }
}

#[test]
fn refused_pass_rearms_only_after_quiet_including_across_clock_wrap() {
    let (_, p) = stream();
    let mut dst = Slot::new();
    let mut r = Receiver::new(ID, LEN, running()).unwrap();
    let start = u32::MAX - 1000;
    for frame in &p {
        r.receive(start, frame, &mut dst).unwrap();
    }
    assert!(!r.verify_and_stage(&mut dst, |_, _| false).unwrap());
    r.refuse(start);
    assert_eq!(r.progress().0, 0);
    let writes = dst.writes.len();
    for (t, i) in [(5000, 2), (10000, 0), (15000, 4)] {
        r.receive(start.wrapping_add(t), &p[i], &mut dst).unwrap();
        assert_eq!(dst.writes.len(), writes);
    }
    r.receive(start.wrapping_add(20001), &p[0], &mut dst)
        .unwrap();
    assert_eq!(dst.writes.len(), writes + 1);
    assert_eq!(r.progress().0, 1);
}
#[test]
fn only_a_confirmable_trial_arms_rollback() {
    use pdn_link::update::BootMode;
    assert_eq!(BootMode::from_metadata(false, None), BootMode::Standalone);
    assert_eq!(BootMode::from_metadata(true, None), BootMode::Recovery);
    assert_eq!(BootMode::from_metadata(true, Some(false)), BootMode::Normal);
    assert_eq!(BootMode::from_metadata(true, Some(true)), BootMode::Trial);
}

#[test]
fn ota_slot_count_and_active_layout_must_match() {
    use pdn_link::update::{supported_slots, SLOT};
    assert!(supported_slots(2, 0x10, 0x10000, SLOT));
    assert!(supported_slots(2, 0x11, 0x3f0000, SLOT));
    assert!(!supported_slots(3, 0x10, 0x10000, SLOT));
    assert!(!supported_slots(3, 0x12, 0x10000, SLOT));
    assert!(!supported_slots(2, 0x11, 0x10000, SLOT));
    assert!(!supported_slots(2, 0x10, 0x10000, SLOT - 1));
}
