use pdn_link::{
    journal::{Error, Flash},
    update::{Receiver, Seed, FRAME, SLOT},
};
const ID: [u8; 32] = [33; 32];
const LEN: u32 = 8192;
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
    let mut r = Receiver::new(ID, LEN).unwrap();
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
    let mut r = Receiver::new(ID, LEN).unwrap();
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
        assert!(Receiver::new(ID, len).is_err());
    }
    assert!(Receiver::new([0; 32], LEN).is_err());
}
#[test]
fn rejection_interruption_and_corrupt_readback_keep_header_blank() {
    let (src, p) = stream();
    for fault in [None, Some(4), Some(0)] {
        let mut r = Receiver::new(ID, LEN).unwrap();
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
