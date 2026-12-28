// Deterministic host adapter for the same Node, display and journal as pdn-io.
use pdn_link::{
    journal::*,
    node::Node,
    radio::{Frame, Mac, Profile},
    server::{self, Legacy},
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
struct Ram(Vec<u8>);
impl Flash for Ram {
    fn read(&mut self, o: u32, b: &mut [u8]) -> Result<(), Error> {
        b.copy_from_slice(&self.0[o as usize..][..b.len()]);
        Ok(())
    }
    fn erase(&mut self, o: u32, n: u32) -> Result<(), Error> {
        self.0[o as usize..][..n as usize].fill(255);
        Ok(())
    }
    fn program(&mut self, o: u32, b: &[u8]) -> Result<(), Error> {
        for (d, v) in self.0[o as usize..].iter_mut().zip(b) {
            if *d & v != *v {
                return Err(Error::Io);
            }
            *d = *v;
        }
        Ok(())
    }
}
fn mac(i: usize) -> Mac {
    [2, 0, 0, 0, 0, i as u8 + 1]
}
fn storage<T>(x: Result<T, Error>) -> R<T> {
    x.map_err(|e| format!("journal {e:?}"))
}
struct Device {
    node: Node,
    p: Profile,
    flash: Ram,
    j: Journal,
    retry: Option<u32>,
}
impl Device {
    fn boot(i: usize, p: Profile, mut flash: Ram) -> R<Self> {
        let mut owner = [0; 16];
        owner[..2].copy_from_slice(&p.number.to_le_bytes());
        let j = storage(Journal::open(&mut flash, owner))?;
        let mut node = Node::new(mac(i), p);
        node.game.records = j.count() as u8;
        node.game.wins = j.stats.wins;
        node.game.losses = j.stats.losses;
        node.game.streak = j.stats.streak;
        Ok(Self {
            node,
            p,
            flash,
            j,
            retry: None,
        })
    }
    fn links(&self) -> [bool; 2] {
        [0, 1].map(|k| self.node.links.connected(k))
    }
    fn value(&self, key: &str) -> R<u32> {
        let g = &self.node.game;
        Ok(match key {
            "state" => g.state as u32,
            "wins" => g.wins,
            "losses" => g.losses,
            "queued" => self.j.count() as u32,
            "winner" => g.tournament.winner.map_or(255, u32::from),
            "members" => self.node.links.members().len() as u32,
            "boost" => g.last.and_then(|r| r.local).map_or(0, |d| d.boost),
            "links" => self.links().iter().filter(|v| **v).count() as u32,
            _ => return Err("unknown field".into()),
        })
    }
    fn show(&self, i: usize, t: u32) {
        let g = &self.node.game;
        println!(
            "{t:07} #{i} {:04} {} state={} W={} L={} queued={} links={:?} boost={} head={} role={} members={} winner={}",
            self.p.number,
            if self.p.hunter { "Hunter" } else { "Bounty" },
            g.state,
            g.wins,
            g.losses,
            self.j.count(),
            self.links(),
            self.value("boost").unwrap(),self.node.links.head()[5],self.node.links.role(),self.node.links.members().len(),self.value("winner").unwrap()
        );
    }
    fn upload(&mut self, i: usize, online: bool) -> R<bool> {
        if self.j.count() == 0 {
            return Ok(true);
        }
        let mut batch = Vec::new();
        for k in 0..self.j.count().min(16) {
            batch.push(Legacy::unpack(storage(self.j.get(&mut self.flash, k))?));
        }
        let mut body = [0; 4096];
        let n = server::encode_legacy(&batch, &mut body).map_err(|e| format!("{e:?}"))?;
        let mut req = [0; 4608];
        server::put("https://bench.invalid", &body[..n], &mut req).map_err(|e| format!("{e:?}"))?;
        println!(
            "#{i} mock PUT /api/matches {} {}",
            if online { "200" } else { "offline" },
            String::from_utf8_lossy(&body[..n])
        );
        if online {
            storage(self.j.ack(&mut self.flash, batch.len()))?;
            self.node.game.records = self.j.count() as u8;
        }
        Ok(self.j.count() == 0)
    }
}
#[derive(Default)]
struct Sim {
    d: Vec<Device>,
    cables: Vec<(usize, usize)>,
    q: Vec<(usize, Frame)>,
    t: u32,
    blackout: bool,
    rev: bool,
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
        if self.rev && self.q.len() > 1 {
            println!("REVERSED {}", self.q.len());
            self.q.reverse();
        }
        for (src, f) in self.q.drain(..) {
            for (i, d) in self.d.iter_mut().enumerate() {
                if src != i && (f.to == mac(i) || f.to == [255; 6]) {
                    d.node.receive(t, mac(src), f.data());
                    if self.duplicate {
                        d.node.receive(t, mac(src), f.data())
                    }
                }
            }
        }
        for (i, d) in self.d.iter_mut().enumerate() {
            let old = d.node.game.state;
            if old == 8 && d.j.count() == LIMIT {
                continue;
            }
            let pressed = button.is_some_and(|(n, secondary)| n == i && (old != 28 || secondary));
            let e = d.node.tick(
                t,
                pressed as u8,
                || {
                    self.serial += 1;
                    self.serial.to_le_bytes()
                },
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
            );
            if let Some(m) = d.node.completed() {
                let g = &d.node.game;
                storage(d.j.append(
                    &mut d.flash,
                    &m.pack(Stats {
                        wins: g.wins,
                        losses: g.losses,
                        streak: g.streak,
                    }),
                ))?;
                d.node.game.records = d.j.count() as u8;
            }
            if d.node.game.state == 20
                && (e.upload
                    || d.retry.is_some_and(|s| t.wrapping_sub(s) > 500) && d.node.game.wifi_ready())
            {
                let done = d.upload(i, !self.offline)?;
                d.node.game.upload_response(t, done);
                d.retry = (!done).then_some(t);
            }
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
            ["reverse", v] => self.rev = *v == "on",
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
                self.d[i].upload(i, !self.offline)?;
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
