use pdn_link::{
    journal::*,
    node::Node,
    radio::{Frame, Mac, Profile},
    server::{self, Legacy},
};
type R<T> = Result<T, String>;
enum Batch {
    Progress,
    Drained,
    Failed,
}
pub(super) struct Ram(pub(super) Vec<u8>);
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
pub(super) fn mac(i: usize) -> Mac {
    [2, 0, 0, 0, 0, i as u8 + 1]
}
fn storage<T>(x: Result<T, Error>) -> R<T> {
    x.map_err(|e| format!("journal {e:?}"))
}
pub(super) struct Device {
    pub(super) node: Node,
    pub(super) p: Profile,
    pub(super) flash: Ram,
    pub(super) j: Journal,
    draining: bool,
}
impl Device {
    pub(super) fn boot(i: usize, p: Profile, mut flash: Ram) -> R<Self> {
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
            draining: false,
        })
    }
    pub(super) fn links(&self) -> [bool; 2] {
        [0, 1].map(|k| self.node.links.connected(k))
    }
    pub(super) fn value(&self, key: &str) -> R<u32> {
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
    pub(super) fn show(&self, i: usize, t: u32) {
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
    fn upload(&mut self, online: bool, received: impl FnMut(&Legacy)) -> R<Batch> {
        if self.j.count() == 0 {
            return Ok(Batch::Drained);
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
            "{:04} mock PUT /api/matches {} {}",
            self.p.number,
            if online { "200" } else { "offline" },
            String::from_utf8_lossy(&body[..n])
        );
        if !online {
            return Ok(Batch::Failed);
        }
        batch.iter().for_each(received);
        storage(self.j.ack(&mut self.flash, batch.len()))?;
        self.node.game.records = self.j.count() as u8;
        Ok(if self.j.count() == 0 {
            Batch::Drained
        } else {
            Batch::Progress
        })
    }

    pub(super) fn flush(&mut self, online: bool, mut received: impl FnMut(&Legacy)) -> R<()> {
        while matches!(self.upload(online, &mut received)?, Batch::Progress) {}
        Ok(())
    }

    fn admission(&mut self) {
        self.node.blocked = self.node.game.state == 8 && self.j.count() == LIMIT;
    }

    pub(super) fn receive(&mut self, t: u32, from: Mac, data: &[u8]) {
        self.admission();
        self.node.receive(t, from, data);
    }

    pub(super) fn tick(
        &mut self,
        t: u32,
        pressed: bool,
        serial: &mut u128,
        online: bool,
        send: impl FnMut(&Frame) -> bool,
        received: impl FnMut(&Legacy),
    ) -> R<()> {
        self.admission();
        let e = self.node.tick(
            t,
            pressed as u8,
            || {
                *serial += 1;
                serial.to_le_bytes()
            },
            send,
        );
        if let Some(m) = self.node.completed() {
            let g = &self.node.game;
            storage(self.j.append(
                &mut self.flash,
                &m.pack(Stats {
                    wins: g.wins,
                    losses: g.losses,
                    streak: g.streak,
                }),
            ))?;
            self.node.game.records = self.j.count() as u8;
        }
        if self.node.game.state == 20 && (e.upload || self.draining) {
            let result = self.upload(online, received)?;
            self.draining = matches!(result, Batch::Progress);
            match result {
                Batch::Progress => self.node.game.upload_progress(t),
                Batch::Drained => self.node.game.upload_response(t, true),
                Batch::Failed => self.node.game.upload_response(t, false),
            }
        }
        Ok(())
    }
}
