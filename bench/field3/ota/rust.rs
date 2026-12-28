use pdn_link::{
    journal::{Error, Flash},
    server::{Phase, Registration},
    update::{select_trial, Receiver},
};
use std::io::{BufRead, Read};
struct Mem {
    data: Vec<u8>,
    erases: usize,
    fail: bool,
}
impl Mem {
    fn new(fail: bool) -> Self {
        Self {
            data: vec![255; 8192],
            erases: 0,
            fail,
        }
    }
}
impl Flash for Mem {
    fn read(&mut self, at: u32, out: &mut [u8]) -> Result<(), Error> {
        let i = at as usize;
        out.copy_from_slice(&self.data[i..i + out.len()]);
        Ok(())
    }
    fn program(&mut self, at: u32, b: &[u8]) -> Result<(), Error> {
        if self.fail && at == 0 {
            return Err(Error::Io);
        }
        let i = at as usize;
        for (a, b) in self.data[i..i + b.len()].iter_mut().zip(b) {
            *a &= *b
        }
        Ok(())
    }
    fn erase(&mut self, at: u32, n: u32) -> Result<(), Error> {
        self.data[at as usize..(at + n) as usize].fill(255);
        self.erases += 1;
        Ok(())
    }
}
mod storage {
    use super::*;
    pub fn receiver() -> Option<Receiver> {
        // The running descriptor matches current.date and current.time in cpp.cpp.
        let running = pdn_link::update::BuildTime::parse(b"Jun 10 2026", b"09:10:11")?;
        Receiver::new([65; 32], 8192, running).ok()
    }
}
struct Store {
    bank: Mem,
    meta: Mem,
    trusted: Vec<u8>,
    fault: String,
    switched: bool,
}
impl Store {
    fn receive(&mut self, r: &mut Receiver, now: u32, wire: &[u8]) -> Option<bool> {
        if !r.receive(now, wire, &mut self.bank).ok()? {
            return Some(false);
        }
        let mut bytes = Vec::new();
        let accepted = r
            .verify_and_stage(&mut self.bank, |b, last| {
                bytes.extend_from_slice(b);
                !last || (self.fault != "reject" && bytes == self.trusted)
            })
            .ok()?;
        if !accepted {
            return None;
        }
        select_trial(&mut self.meta, 0).ok()?;
        assert_eq!(&self.meta.data[..4], &2u32.to_le_bytes());
        assert_eq!(&self.meta.data[24..28], &[0; 4]);
        assert_eq!(&self.meta.data[28..32], &0x55f63774u32.to_le_bytes());
        self.switched = true;
        Some(true)
    }
    fn confirm(&mut self) -> Option<()> {
        (self.fault != "confirm").then_some(())
    }
}
struct Watchdog(bool);
impl Watchdog {
    fn disable(&mut self) {
        self.0 = false
    }
    fn feed(&mut self) {
        assert!(self.0)
    }
}
struct Msg(Vec<u8>);
impl Msg {
    fn data(&self) -> &[u8] {
        &self.0
    }
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let trusted = std::fs::read(&args[1]).unwrap();
    let fault = &args[2];
    let mut store = Some(Store {
        bank: Mem::new(false),
        meta: Mem::new(fault == "select"),
        trusted,
        fault: fault.clone(),
        switched: false,
    });
    let mut reg = Registration::default();
    let mut firmware = storage::receiver();
    let playing = false;
    let mut trial = fault == "pending";
    let mut input = std::io::stdin().lock();
    loop {
        let mut line = String::new();
        if input.read_line(&mut line).unwrap() == 0 {
            break;
        }
        let (t, n) = line.trim_end().split_once(' ').unwrap();
        let now: u32 = t.parse().unwrap();
        let len: i32 = n.parse().unwrap();
        if len == -1 {
            reg.phase = Phase::Fetch;
            firmware = None;
            continue;
        }
        if let Some(r) = &mut firmware {
            r.tick(now)
        }
        if len < 0 {
            continue;
        }
        let mut wire = vec![0; len as usize];
        input.read_exact(&mut wire).unwrap();
        let msg = Msg(wire);
        {
            // Ignore the board's UART logging to keep stdout machine readable.
            macro_rules! println {
                ($($arg:tt)*) => {};
            }
            include!("receive.rs");
        }
        if store.as_ref().unwrap().switched {
            break;
        }
    }
    let mut mark = 0;
    let mut guarded = false;
    trial = store.as_ref().unwrap().switched;
    if trial {
        let mut watchdog = Watchdog(true);
        let start = 0;
        for now in 0..=16000 {
            include!("confirm.rs");
            if now == 4000 {
                guarded = watchdog.0
            }
            if !trial {
                mark = now;
                break;
            }
        }
    }
    let st = store.unwrap();
    println!(
        "{} {} {} {} {}",
        st.switched as u8,
        st.bank.erases,
        (st.bank.data[0] == 0xe9) as u8,
        guarded as u8,
        mark
    );
}
