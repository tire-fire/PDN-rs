mod device;
use device::{mac, Device, Ram};
use pdn_link::{
    journal::SIZE,
    radio::{Frame, Profile},
    ui::{Ui, View},
};
use std::io::{self, BufRead, IsTerminal, Write};
type R<T> = Result<T, String>;
const HELP: &str = "Times are simulated milliseconds in 5 ms steps. Devices are zero-based.
add hunter|bounty   role all   state [N]   display N   reboot N
cable A B   cable -d A B   cable -l   disconnect N
wait MS   press N   b N   b2 N   advance-to N STATE LIMIT_MS   play LIMIT_MS
radio online|offline   drop COUNT   duplicate on|off   http online|offline
upload N   expect N FIELD VALUE   quit
Fields: state wins losses queued boost links members winner
Example with one initial hunter: add bounty, cable 0 1, advance-to 0 14 8000,
wait 150, press 0, wait 200, press 1, wait 200, state (one command per line).";
#[derive(Default)]
struct Sim {
    d: Vec<Device>,
    cables: Vec<(usize, usize)>,
    q: Vec<(usize, Frame)>,
    t: u32,
    blackout: bool,
    offline: bool,
    duplicate: bool,
    drop: usize,
    serial: u128,
}
impl Sim {
    fn add(&mut self, hunter: bool) -> R<()> {
        let i = self.d.len();
        if i >= 64 {
            return Err("64 device limit".into());
        }
        let p = Profile {
            number: 10 + i as u16,
            hunter,
        };
        self.d
            .push(Device::boot(i, p, Ram(vec![255; SIZE as usize]))?);
        self.d[i].show(i, self.t);
        Ok(())
    }
    fn step(&mut self, button: Option<(usize, bool)>) -> R<()> {
        let t = self.t;
        for i in 0..self.d.len() {
            if let Some(h) = self.d[i].node.links.hello(t) {
                for &(a, b) in &self.cables {
                    if a == i {
                        self.d[b].node.links.feed(1, t, &h)
                    }
                    if b == i {
                        self.d[a].node.links.feed(0, t, &h)
                    }
                }
            }
        }
        for (src, f) in self.q.drain(..) {
            for (i, d) in self.d.iter_mut().enumerate() {
                if src != i && (f.to == mac(i) || f.to == [255; 6]) {
                    d.receive(t, mac(src), f.data());
                    if self.duplicate {
                        d.receive(t, mac(src), f.data())
                    }
                }
            }
        }
        for (i, d) in self.d.iter_mut().enumerate() {
            let old = d.node.game.state;
            let pressed = button.is_some_and(|(n, secondary)| n == i && (old != 28 || secondary));
            d.tick(
                t,
                pressed,
                &mut self.serial,
                !self.offline,
                |f| {
                    if self.blackout {
                        return false;
                    }
                    if self.drop > 0 {
                        self.drop -= 1;
                        println!("{t:07} dropped frame from #{i}");
                        return false;
                    }
                    self.q.push((i, *f));
                    true
                },
                |_| {},
            )?;
            if d.node.game.state != old {
                d.show(i, t)
            }
        }
        self.t = self.t.wrapping_add(5);
        Ok(())
    }
    fn run(&mut self, line: &str) -> R<bool> {
        let w: Vec<_> = line.split_whitespace().collect();
        let n = self.d.len();
        let id = |x: &str| {
            x.parse::<usize>()
                .ok()
                .filter(|&i| i < n)
                .ok_or_else(|| format!("invalid device {x}"))
        };
        let time = |s: &str| {
            s.parse::<u32>()
                .ok()
                .filter(|v| *v <= 3600000 && v % 5 == 0)
                .ok_or("use a multiple of 5 up to 3600000 ms")
        };
        match w.as_slice() {
            [] => (),
            ["help"] => println!("{HELP}"),
            ["quit" | "q" | "exit"] => return Ok(false),
            ["add", role @ ("hunter" | "bounty")] => self.add(*role == "hunter")?,
            ["state"] | ["role", "all"] | ["list"] => {
                for (i, d) in self.d.iter().enumerate() {
                    d.show(i, self.t)
                }
            }
            ["state", a] => self.d[id(a)?].show(id(a)?, self.t),
            ["cable", "-l"] => println!("{:?}", self.cables),
            ["cable", a, b] => {
                let (a, b) = (id(a)?, id(b)?);
                if a == b || self.cables.iter().any(|&(x, y)| a == x || b == y) {
                    return Err("self or occupied jack".into());
                }
                self.cables.push((a, b))
            }
            ["cable", "-d", a, b] => {
                let pair = (id(a)?, id(b)?);
                let k = self
                    .cables
                    .iter()
                    .position(|p| *p == pair)
                    .ok_or("no such cable")?;
                self.cables.remove(k);
            }
            ["disconnect", a] => {
                let i = id(a)?;
                self.cables.retain(|&(x, y)| x != i && y != i)
            }
            ["play", ms] => {
                // Distinct response times keep the simulated players reproducible.
                let mut due = vec![None; n];
                for _ in 0..time(ms)? / 5 {
                    if self.d.iter().all(|d| d.node.game.state == 26) {
                        break;
                    }
                    let mut button = None;
                    for (i, d) in self.d.iter().enumerate() {
                        let g = &d.node.game;
                        if matches!(g.state, 14 | 16) && g.local.is_none() {
                            let start = *due[i].get_or_insert(self.t);
                            if self.t.wrapping_sub(start) >= 100 + 20 * i as u32 && button.is_none()
                            {
                                button = Some((i, false));
                            }
                        } else {
                            due[i] = None;
                        }
                    }
                    self.step(button)?;
                }
                if !self.d.iter().all(|d| d.node.game.state == 26) {
                    return Err("bracket timed out".into());
                }
            }
            ["wait", ms] => {
                for _ in 0..time(ms)? / 5 {
                    self.step(None)?
                }
            }
            ["advance-to", a, s, ms] => {
                let i = id(a)?;
                let state = s.parse::<u8>().map_err(|_| "bad state")?;
                for _ in 0..time(ms)? / 5 {
                    if self.d[i].node.game.state == state {
                        break;
                    }
                    self.step(None)?
                }
                if self.d[i].node.game.state != state {
                    return Err(format!("device {i} timed out waiting for {state}"));
                }
            }
            ["press" | "b" | "b2", a] => self.step(Some((id(a)?, w[0] == "b2")))?,
            ["http", v @ ("online" | "offline")] => self.offline = *v == "offline",
            ["radio", v @ ("online" | "offline")] => self.blackout = *v == "offline",
            ["duplicate", v @ ("on" | "off")] => self.duplicate = *v == "on",
            ["drop", v] => self.drop = v.parse().map_err(|_| "bad count")?,
            ["reboot", a] => {
                let i = id(a)?;
                let d = &mut self.d[i];
                let flash = std::mem::replace(&mut d.flash, Ram(vec![]));
                *d = Device::boot(i, d.p, flash)?;
                d.show(i, self.t)
            }
            ["upload", a] => {
                let i = id(a)?;
                self.d[i].flush(!self.offline, |_| {})?;
            }
            ["display", a] => {
                let d = &self.d[id(a)?];
                let view = View::game(&d.node.game, d.p.number, d.links());
                let mut ui = Ui::default();
                let b = ui.render(view).unwrap();
                for y in (0..64).step_by(2) {
                    for x in 0..128 {
                        print!(
                            "{}",
                            [' ', '▀', '▄', '█'][((b[128 * (y / 8) + x] >> (y % 8)) & 3) as usize]
                        )
                    }
                    println!()
                }
            }
            ["expect", a, k, v] => {
                let val = self.d[id(a)?].value(k)?;
                if val != v.parse::<u32>().map_err(|_| "bad value")? {
                    return Err(format!("{line}, got {val}"));
                }
                println!("PASS {line}")
            }
            _ => return Err("invalid command, type help".into()),
        }
        Ok(true)
    }
}
fn main() -> R<()> {
    let mut args = std::env::args().skip(1);
    let mut a = args.next();
    if matches!(a.as_deref(), Some("-h" | "--help")) {
        println!("pdn-cli [-n COUNT]\n{HELP}");
        return Ok(());
    }
    if matches!(a.as_deref(), Some("-n" | "--count")) {
        a = Some(args.next().ok_or("missing count")?)
    }
    let n = a
        .as_deref()
        .unwrap_or("1")
        .parse::<usize>()
        .ok()
        .filter(|i| (1..=64).contains(i))
        .ok_or("count must be 1..64")?;
    if args.next().is_some() {
        return Err("unexpected arguments".into());
    }
    let mut sim = Sim::default();
    for _ in 0..n {
        sim.add(true)?
    }
    let tty = io::stdin().is_terminal();
    let mut lines = io::stdin().lock().lines();
    loop {
        if tty {
            print!("pdn {} ms > ", sim.t);
            io::stdout().flush().unwrap()
        }
        let Some(line) = lines.next() else { break };
        let line = line.map_err(|e| e.to_string())?;
        match sim.run(line.split('#').next().unwrap().trim()) {
            Ok(false) => break,
            Err(e) if tty => eprintln!("{e}"),
            Err(e) => return Err(e),
            _ => (),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdn_link::{
        journal::{Stats, LIMIT},
        server::Legacy,
    };
    fn queued(count: usize) -> Sim {
        let mut sim = Sim::default();
        sim.add(true).unwrap();
        let d = &mut sim.d[0];
        for i in 1..=count {
            let mut id = [0; 37];
            id[..36].copy_from_slice(format!("{i:036}").as_bytes());
            let row = Legacy {
                id,
                hunter: *b"0010",
                bounty: *b"0011",
                hunter_won: true,
                hunter_ms: 100,
                bounty_ms: 200,
            }
            .pack(Stats::default());
            assert!(d.j.append(&mut d.flash, &row).unwrap());
        }
        sim.run("reboot 0").unwrap();
        sim
    }
    #[test]
    fn successful_batches_do_not_spend_failure_retries() {
        for count in [64, 65, LIMIT] {
            for interrupt in [false, true] {
                let mut sim = queued(count);
                sim.d[0].node.game.state = 18;
                sim.t = 8005;
                sim.step(None).unwrap();
                assert_eq!(sim.d[0].j.count(), count - 16);
                if interrupt {
                    sim.offline = true;
                    sim.step(None).unwrap();
                    assert_eq!(sim.d[0].j.count(), count - 16);
                    sim.offline = false;
                }
                sim.run("wait 1000").unwrap();
                assert_eq!((sim.d[0].node.game.state, sim.d[0].j.count()), (6, 0));
                sim.run("reboot 0").unwrap();
                sim.run("expect 0 queued 0").unwrap();
            }
        }
    }
    #[test]
    fn full_journal_keeps_discovery_live_without_admission() {
        let mut sim = queued(LIMIT);
        sim.add(false).unwrap();
        for _ in 0..2 {
            sim.run("cable 0 1").unwrap();
            sim.run("wait 2000").unwrap();
            sim.run("expect 0 links 1").unwrap();
            sim.run("expect 0 state 8").unwrap();
            sim.run("disconnect 0").unwrap();
            sim.run("wait 2000").unwrap();
            sim.run("expect 0 links 0").unwrap();
            assert_eq!(sim.d[0].j.count(), LIMIT);
        }
        sim.run("upload 0").unwrap();
        sim.run("cable 0 1").unwrap();
        sim.run("advance-to 0 13 3000").unwrap();
    }
}
