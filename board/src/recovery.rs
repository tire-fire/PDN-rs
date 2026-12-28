use crate::{net::ClientQueue, storage::Store};
use esp_println::println;
use pdn_link::{
    app::history::{Command, History},
    crash::Record,
    journal::Error,
    service::Job,
    shared::legacy::{Pending, Queue},
};

#[derive(Default)]
pub struct Recovery {
    history: History,
    command: Command,
    queue: Queue,
    row: Option<Pending>,
    crash: Option<u32>,
    retry: Option<u32>,
    drained: bool,
}

impl Recovery {
    pub fn start(store: &mut Store<'_>, report: Option<Record<'_>>) -> Result<Self, Error> {
        let mut f = store.aux().ok_or(Error::Io)?;
        let mut history = History::open(&mut f)?;
        if let Some(record) = report {
            history.append(&mut f, &record)?;
        }
        let queue = Queue::open(&mut store.nvs().ok_or(Error::Io)?).unwrap_or_else(|_| {
            println!("C++ matches unreadable. Preserve NVS for recovery.");
            Queue::default()
        });
        Ok(Self {
            history,
            queue,
            ..Self::default()
        })
    }

    pub fn serial(&mut self, store: &mut Store<'_>, bytes: &[u8]) {
        for &byte in bytes {
            if self.command.feed(byte) {
                if let Some(mut f) = store.aux() {
                    for n in self.history.numbers() {
                        if let Ok(Some(s)) = self.history.get(&mut f, n) {
                            println!("sent={} {:?}", s.sent(), s.record());
                        }
                    }
                    println!("(crash log dump complete)");
                }
            }
        }
    }

    pub fn complete(&mut self, store: &mut Store<'_>, now: u32, job: Job, ok: bool) {
        let Some(mut f) = store.aux() else {
            return;
        };
        let saved = match job {
            Job::Crash => self
                .crash
                .take()
                .is_some_and(|n| ok && self.history.ack(&mut f, n).is_ok()),
            Job::Legacy => self
                .row
                .take()
                .is_some_and(|r| ok && self.queue.advance(&mut f, &r, true).is_ok()),
            _ => return,
        };
        if !saved {
            self.retry = Some(now);
        }
    }

    pub fn pump(&mut self, store: &mut Store<'_>, now: u32, http: &ClientQueue, mac: [u8; 6]) {
        if self.drained || http.busy() || self.retry.is_some_and(|t| now.wrapping_sub(t) < 30000) {
            return;
        }
        self.retry = None;
        if self.queue.pending() {
            let row = store
                .nvs()
                .ok_or(Error::Io)
                .and_then(|mut f| self.queue.read(&mut f));
            match row {
                Ok(row) => {
                    if let Some(mut f) = store.aux() {
                        if self.queue.advance(&mut f, &row, false) == Ok(false)
                            && http.legacy(&row.body[..row.len])
                        {
                            self.row = Some(row);
                        }
                    }
                    return;
                }
                Err(_) => {
                    println!("C++ record unreadable. Preserve NVS for recovery.");
                    self.queue = Queue::default();
                }
            }
        }
        if let Some(mut f) = store.aux() {
            match self.history.pending(&mut f) {
                Ok(Some(s)) => {
                    let report = s.record();
                    if http.crash(&report, mac) {
                        self.crash = Some(report.number);
                    } else {
                        self.retry = Some(now);
                    }
                }
                Ok(None) => self.drained = true,
                Err(_) => self.retry = Some(now),
            }
        }
    }
}
