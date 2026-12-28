//! Byte-prefix interruptions on a NOR-like model. Not physical flash timing.
use pdn_link::journal::*;
const OWNER: [u8; 16] = [1; 16];

#[derive(Clone)]
struct Mem {
    bytes: Vec<u8>,
    budget: usize,
    reads: usize,
}
impl Mem {
    fn blank() -> Self {
        Self {
            bytes: vec![0xff; SIZE as usize],
            budget: usize::MAX,
            reads: 0,
        }
    }
    fn reboot(&mut self) -> Journal {
        self.budget = usize::MAX;
        Journal::open(self, OWNER).unwrap()
    }
    fn cut(&mut self, n: usize) -> usize {
        let k = n.min(self.budget);
        self.budget -= k;
        k
    }
}
impl Flash for Mem {
    fn read(&mut self, off: u32, b: &mut [u8]) -> Result<(), Error> {
        self.reads += 1;
        let i = off as usize;
        b.copy_from_slice(&self.bytes[i..i + b.len()]);
        Ok(())
    }
    fn program(&mut self, off: u32, b: &[u8]) -> Result<(), Error> {
        let i = off as usize;
        let n = self.cut(b.len());
        for (dst, v) in self.bytes[i..i + n].iter_mut().zip(b) {
            assert_eq!(*dst & *v, *v, "attempted to flip a zero bit to one");
            *dst = *v;
        }
        if n != b.len() {
            return Err(Error::Io);
        }
        Ok(())
    }
    fn erase(&mut self, off: u32, len: u32) -> Result<(), Error> {
        assert_eq!(off % 4096, 0);
        assert_eq!(len % 4096, 0);
        let i = off as usize;
        let n = self.cut(len as usize);
        self.bytes[i..i + n].fill(255);
        if n != len as usize {
            return Err(Error::Io);
        }
        Ok(())
    }
}
fn row(n: u32) -> Entry {
    let mut r = [0; 72];
    r[..4].copy_from_slice(&n.to_le_bytes());
    r[38] = 7;
    Stats {
        wins: n,
        losses: n + 1,
        streak: n / 2,
    }
    .store(&mut r);
    r
}
fn setup(count: u32) -> (Mem, Journal) {
    let mut f = Mem::blank();
    let mut j = f.reboot();
    for n in 1..=count {
        assert!(j.append(&mut f, &row(n)).unwrap());
    }
    (f, j)
}
fn expect(j: &Journal, f: &mut Mem, ids: &[u32]) {
    assert_eq!(j.count(), ids.len());
    for (i, n) in ids.iter().enumerate() {
        assert_eq!(j.get(f, i), Ok(row(*n)));
    }
    assert_eq!(j.get(f, ids.len()), Err(Error::Range));
}
#[test]
fn owner_and_ack() {
    let (mut f, mut j) = setup(3);
    assert!(matches!(Journal::open(&mut f, [2; 16]), Err(Error::Owner)));
    assert_eq!(j.ack(&mut f, 4), Err(Error::Range));
    j.ack(&mut f, 2).unwrap();
    let mut j = f.reboot();
    expect(&j, &mut f, &[3]);
    let stats = j.stats;
    j.ack(&mut f, 1).unwrap();
    assert_eq!(f.reboot().stats, stats);
    let fresh = Journal::open(&mut f, [2; 16]).unwrap();
    assert_eq!(fresh.stats, Stats::default());
    assert_eq!(fresh.count(), 0);
}
#[test]
fn corruption_fails_closed() {
    let mut f = Mem::blank();
    f.bytes[SIZE as usize - 1] = 0;
    assert!(matches!(Journal::open(&mut f, OWNER), Err(Error::Corrupt)));
    let (mut f, _) = setup(2);
    f.bytes[80 + 2] ^= 1;
    assert!(matches!(Journal::open(&mut f, OWNER), Err(Error::Corrupt)));
}
#[test]
fn dedup_before_capacity() {
    let (mut f, mut j) = setup(LIMIT as u32);
    let mut conflict = row(3);
    conflict[40] = 99;
    assert_eq!(j.append(&mut f, &conflict), Ok(false));
    assert_eq!(j.append(&mut f, &row(256)), Err(Error::Full));
    j.ack(&mut f, 1).unwrap();
    assert_eq!(j.append(&mut f, &row(256)), Ok(true));
    let j = f.reboot();
    assert_eq!(j.count(), LIMIT);
    assert_eq!(j.get(&mut f, 0), Ok(row(2)));
    assert_eq!(j.get(&mut f, LIMIT - 1), Ok(row(256)));
}
#[test]
fn every_append_prefix() {
    let (base, _) = setup(2);
    for cut in 0..=80 {
        let mut f = base.clone();
        let mut j = f.reboot();
        f.budget = cut;
        assert_eq!(
            j.append(&mut f, &row(3)),
            if cut < 80 { Err(Error::Io) } else { Ok(true) }
        );
        let mut j = f.reboot();
        assert_eq!(j.stats.wins, if cut < 80 { 2 } else { 3 });
        assert_eq!(j.append(&mut f, &row(3)), Ok(cut < 80));
        expect(&f.reboot(), &mut f, &[1, 2, 3]);
    }
}
#[test]
fn interrupted_ack_is_atomic() {
    let (base, _) = setup(4);
    let erase = BANK as usize;
    for cut in (0..erase).step_by(4096).chain(erase..=erase + 240) {
        let mut f = base.clone();
        let mut j = f.reboot();
        f.budget = cut;
        let committed = cut == erase + 240;
        assert_eq!(
            j.ack(&mut f, 2),
            if committed { Ok(()) } else { Err(Error::Io) }
        );
        let j = f.reboot();
        assert_eq!(j.stats.wins, 4);
        expect(&j, &mut f, if committed { &[3, 4] } else { &[1, 2, 3, 4] });
    }
}
#[test]
fn failed_append_then_continue() {
    let (mut f, mut j) = setup(1);
    f.budget = 0;
    assert_eq!(j.append(&mut f, &row(2)), Err(Error::Io));
    f.budget = usize::MAX;
    assert_eq!(j.append(&mut f, &row(3)), Ok(true));
    expect(&f.reboot(), &mut f, &[1, 3]);
}
#[test]
fn repeated_torn_rows_force_compaction() {
    let (mut f, mut j) = setup(2);
    for _ in 0..612 {
        f.budget = 1;
        assert_eq!(j.append(&mut f, &row(3)), Err(Error::Io));
    }
    let mut j = f.reboot();
    expect(&j, &mut f, &[1, 2]);
    assert_eq!(j.append(&mut f, &row(3)), Ok(true));
    expect(&f.reboot(), &mut f, &[1, 2, 3]);
}
#[test]
fn every_first_header_prefix() {
    for cut in 0..=80 {
        let mut f = Mem::blank();
        f.budget = cut;
        assert_eq!(Journal::open(&mut f, OWNER).is_ok(), cut == 80);
        let mut j = f.reboot();
        assert_eq!(j.count(), 0);
        assert_eq!(j.append(&mut f, &row(1)), Ok(true));
        expect(&f.reboot(), &mut f, &[1]);
    }
}
#[test]
fn torn_erase_of_previously_committed_bank() {
    let (mut base, mut original) = setup(3);
    original.ack(&mut base, 1).unwrap();
    original.append(&mut base, &row(4)).unwrap();
    for cut in (0..=80).chain((4096..BANK as usize).step_by(4096)) {
        let mut f = base.clone();
        let mut j = f.reboot();
        f.budget = cut;
        assert_eq!(j.ack(&mut f, 2), Err(Error::Io));
        let mut j = f.reboot();
        expect(&j, &mut f, &[2, 3, 4]);
        j.ack(&mut f, 2).unwrap();
        expect(&f.reboot(), &mut f, &[4]);
    }
}
#[test]
fn corrupted_generation_cannot_revive_uploaded_entries() {
    let (mut f, mut j) = setup(3);
    j.ack(&mut f, 2).unwrap();
    f.bytes[BANK as usize + 4] ^= 1;
    assert!(matches!(Journal::open(&mut f, OWNER), Err(Error::Corrupt)));
}
#[test]
fn registered_duel_recovers_and_uploads_matching_wire_ids() {
    use pdn_link::{
        node::Node,
        radio::{Frame, Profile},
        server::*,
    };
    let mut nodes: [Node; 2] = core::array::from_fn(|i| {
        let mut body = vec![10, 16];
        body.extend([0xab + i as u8; 16]);
        body.extend(if i == 0 {
            b"\x3a\x06Hunter"
        } else {
            b"\x3a\x06Bounty"
        });
        let player = decode_player(&body).unwrap();
        assert_eq!(player.hunter, i == 0);
        let mut n = Node::new(
            [2 + (i * 2) as u8; 6],
            Profile {
                hunter: player.hunter,
                number: 65535,
            },
        );
        n.wire_id = player.legacy_id();
        n.wire_profile = Some(player.wire_profile());
        n
    });
    let mut queue = Vec::<(usize, Frame)>::new();
    let mut saved = [None; 2];
    for now in (0..8000).step_by(5) {
        for i in 0..2 {
            if let Some(b) = nodes[i].links.hello(now) {
                nodes[1 - i].links.feed(1 - i, now, &b)
            }
        }
        for (i, f) in queue.drain(..) {
            nodes[1 - i].receive(now, [2 + (i * 2) as u8; 6], f.data());
        }
        for (i, n) in nodes.iter_mut().enumerate() {
            n.tick(
                now,
                (now == [6250, 6510][i]) as u8,
                || [11; 16],
                |f| {
                    queue.push((i, *f));
                    true
                },
            );
            if let Some(m) = n.completed() {
                saved[i] = Some(m);
            }
        }
    }
    assert_eq!(saved[0], saved[1]);
    let record = saved[0].unwrap();
    assert_eq!(record.hunter, *b"abab");
    assert_eq!(record.bounty, *b"acac");
    let mut f = Mem::blank();
    let mut j = f.reboot();
    j.append(
        &mut f,
        &record.pack(Stats {
            wins: 1,
            losses: 0,
            streak: 1,
        }),
    )
    .unwrap();
    let mut j = f.reboot();
    let mut body = [0; 512];
    let restored = Legacy::unpack(j.get(&mut f, 0).unwrap());
    assert_eq!(record, restored);
    let len = encode_legacy(&[restored], &mut body).unwrap();
    let mut req = [0; 800];
    let size = put("bench.invalid", &body[..len], &mut req).unwrap();
    assert!(req[..size].ends_with(&body[..len]));
    for code in [503, 200] {
        if code == 200 {
            j.ack(&mut f, 1).unwrap()
        }
        j = f.reboot();
        assert_eq!(j.count(), usize::from(code != 200));
        assert_eq!(j.stats.wins, 1)
    }
}

#[test]
fn full_bank_open_needs_no_extra_row_reads() {
    let (mut empty, _) = setup(0);
    let (mut full, _) = setup(LIMIT as u32);
    empty.reads = 0;
    full.reads = 0;
    assert_eq!(empty.reboot().count(), 0);
    assert_eq!(full.reboot().count(), LIMIT);
    assert!(empty.reads > LIMIT);
    assert_eq!(full.reads, empty.reads);
}

#[test]
fn original_and_extended_partitions_reserve_only_the_known_tail() {
    use pdn_link::shared::layout::*;
    let rows = [
        ("nvs", 1, 2, 0x9000, 0x5000, 0),
        ("otadata", 1, 0, 0xe000, 0x2000, 0),
        ("ota_0", 0, 16, 0x10000, 0x3e0000, 0),
        ("ota_1", 0, 17, 0x3f0000, 0x3e0000, 0),
        ("coredump", 1, 3, 0x7d0000, 0x10000, 0),
        ("nvs_keys", 1, 4, 0x7e0000, 0x1000, 0),
        ("pdnlog", 1, 0x40, 0x7e1000, 0x18000, 0),
    ];
    for n in [6, 7] {
        assert!(supported(0x800000, n, |i, p| rows[i] == p));
        assert!(!supported(0x400000, n, |i, p| rows[i] == p));
        assert!(!supported(0x800000, n, |i, p| i != 5 && rows[i] == p));
    }
    assert!(!supported(0x800000, 9, |_, _| true));
    assert_eq!(AUX - START, SIZE);
    assert_eq!(END - AUX, pdn_link::shared::legacy::RECEIPTS + 2 * 4096);
}

#[test]
fn cpp_queue_replays_only_unacknowledged_matches_after_power_loss() {
    use pdn_link::shared::legacy::Queue;
    // First 512 bytes of an ESP-IDF v5.2.2 nvs_partition_gen.py image.
    let mut nvs = Mem::blank();
    nvs.bytes[..512].copy_from_slice(include_bytes!("fixtures/matches.bin"));
    let original = nvs.bytes.clone();
    let mut aux = Mem::blank();
    let mut q = Queue::open(&mut nvs).unwrap();
    let first = q.read(&mut nvs).unwrap();
    assert!(first.body[..first.len].starts_with(br#"{"matches":[{"match_id":"first""#));
    assert!(!q.advance(&mut aux, &first, false).unwrap());
    aux.budget = 4;
    assert_eq!(q.advance(&mut aux, &first, true), Err(Error::Io));
    aux.budget = usize::MAX;
    let mut q = Queue::open(&mut nvs).unwrap();
    assert!(!q.advance(&mut aux, &first, false).unwrap());
    assert!(q.advance(&mut aux, &first, true).unwrap());
    let mut q = Queue::open(&mut nvs).unwrap();
    assert!(q.advance(&mut aux, &first, false).unwrap());
    let second = q.read(&mut nvs).unwrap();
    assert!(second.body[..second.len].starts_with(br#"{"matches":[{"match_id":"second""#));
    assert!(q.advance(&mut aux, &second, true).unwrap());
    assert!(!q.pending());
    assert_eq!(nvs.bytes, original);
    nvs.bytes[170] ^= 1;
    let q = Queue::open(&mut nvs).unwrap();
    assert!(matches!(q.read(&mut nvs), Err(Error::Corrupt)));
}

#[test]
fn crash_history_survives_power_loss_and_retains_last_ten() {
    use pdn_link::app::history::{Command, History};
    use pdn_link::crash::from_s3;
    let mut f = Mem::blank();
    let mut h = History::open(&mut f).unwrap();
    let r = from_s3(7, 0, 900, "build").unwrap();
    h.append(&mut f, &r).unwrap();
    f.budget = 20;
    assert_eq!(h.append(&mut f, &r), Err(Error::Io));
    f.budget = usize::MAX;
    let mut h = History::open(&mut f).unwrap();
    h.append(&mut f, &r).unwrap();
    assert_eq!(h.pending(&mut f).unwrap().unwrap().record().number, 1);
    h.ack(&mut f, 1).unwrap();
    let mut h = History::open(&mut f).unwrap();
    assert_eq!(h.pending(&mut f).unwrap().unwrap().record().number, 3);
    for _ in 4..=25 {
        h.append(&mut f, &r).unwrap();
    }
    let h = History::open(&mut f).unwrap();
    assert_eq!(h.numbers(), 16..=25);
    for i in h.numbers() {
        let saved = h.get(&mut f, i).unwrap().unwrap();
        assert_eq!(saved.record().number, i);
        assert_eq!(saved.record().uptime_ms, 900);
        h.ack(&mut f, i).unwrap();
    }
    assert!(h.pending(&mut f).unwrap().is_none());
    let mut cmd = Command::default();
    assert_eq!(
        b"badcrashlog\ncrashlog\r\nCRASHLOG\n"
            .iter()
            .filter(|&&b| cmd.feed(b))
            .count(),
        2
    );
}
