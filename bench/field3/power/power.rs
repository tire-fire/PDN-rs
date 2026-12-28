use pdn_link::{
    journal::{Error, Flash, Journal, Stats, SIZE},
    server::{encode_legacy, Legacy},
};
struct Media {
    bytes: Vec<u8>,
    fault: String,
    cut: bool,
    first: bool,
}
impl Media {
    fn interrupt(&mut self) -> Result<(), Error> {
        self.cut = true;
        Err(Error::Io)
    }
    fn before(&mut self) -> Result<(), Error> {
        if self.first && self.fault == "before" {
            return self.interrupt();
        }
        self.first = false;
        Ok(())
    }
}
impl Flash for Media {
    fn read(&mut self, off: u32, out: &mut [u8]) -> Result<(), Error> {
        out.copy_from_slice(&self.bytes[off as usize..off as usize + out.len()]);
        Ok(())
    }
    fn program(&mut self, off: u32, b: &[u8]) -> Result<(), Error> {
        self.before()?;
        let marker = b == b"PDN!";
        if self.fault == if marker { "commit-io" } else { "payload-io" } {
            return Err(Error::Io);
        }
        for (v, x) in self.bytes[off as usize..].iter_mut().zip(b) {
            assert_eq!(*v & *x, *x);
            *v &= *x;
        }
        if self.fault == if marker { "published" } else { "prepared" } {
            return self.interrupt();
        }
        Ok(())
    }
    fn erase(&mut self, off: u32, n: u32) -> Result<(), Error> {
        self.before()?;
        self.bytes[off as usize..(off + n) as usize].fill(255);
        Ok(())
    }
}
fn save(j: &mut Journal, m: &mut Media, i: i32) -> Result<bool, Error> {
    let mut id = [0; 37];
    id[..36].copy_from_slice(format!("aaaaaaaa-aaaa-4aaa-8aaa-{i:012}").as_bytes());
    let item = Legacy {
        id,
        hunter: *b"1000",
        bounty: *b"2000",
        hunter_won: true,
        hunter_ms: 100 + i,
        bounty_ms: 500 + i,
    };
    j.append(m, &item.pack(Stats::default()))
}
fn dump(j: &Journal, m: &mut Media) {
    let items: Vec<_> = (0..j.count())
        .map(|i| Legacy::unpack(j.get(m, i).unwrap()))
        .collect();
    let mut bytes = vec![0; 65536];
    let n = encode_legacy(&items, &mut bytes).unwrap();
    println!("{}", std::str::from_utf8(&bytes[..n]).unwrap());
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let n: i32 = args[1].parse().unwrap();
    let mut m = Media {
        bytes: vec![255; SIZE as usize],
        fault: String::new(),
        cut: false,
        first: false,
    };
    let owner = [1; 16];
    {
        let mut j = Journal::open(&mut m, owner).unwrap();
        for i in 1..=n {
            assert!(save(&mut j, &mut m, i).unwrap());
        }
        m.fault = args[3].clone();
        m.first = true;
        let success = if args[2] == "append" {
            save(&mut j, &mut m, n + 1).is_ok()
        } else {
            j.ack(&mut m, n as usize).is_ok()
        };
        println!(
            "{}",
            if m.cut {
                "cut"
            } else if success {
                "ok"
            } else {
                "error"
            }
        );
    }
    m.fault.clear();
    {
        let mut j = Journal::open(&mut m, owner).unwrap();
        dump(&j, &mut m);
        if args[4] == "replay" {
            save(&mut j, &mut m, n + 1).unwrap();
        }
        if j.count() == 255 {
            j.ack(&mut m, 255).unwrap();
        }
        assert!(save(&mut j, &mut m, 999).unwrap());
    }
    let next = Journal::open(&mut m, owner).unwrap();
    dump(&next, &mut m);
}
