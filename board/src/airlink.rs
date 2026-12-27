use esp_radio::{
    esp_now::{EspNowManager as EspNow, EspNowSender, EspNowWifiInterface, PeerInfo},
    wifi::{PowerSaveMode, WifiController},
};
use pdn_link::radio::{Mac, CHANNEL, PEER_LIMIT};

/// Called at boot and at each idle retry after leaving the station network.
/// A successful setter does not guarantee the station has finished scanning.
pub fn pin(wifi: &mut WifiController<'_>, air: &EspNow) -> bool {
    if wifi.set_power_saving(PowerSaveMode::None).is_err() {
        return false;
    }
    let _ = air.set_channel(CHANNEL);
    matches!(wifi.channel(), Ok((CHANNEL, _)))
}

pub fn ensure_peer(air: &EspNow, mac: Mac) -> bool {
    if air.peer_exists(&mac) {
        return true;
    }
    let Ok(count) = air.peer_count() else {
        return false;
    };
    if count.total_count >= PEER_LIMIT {
        // The hardware iterator omits broadcast. Guard it explicitly as well.
        let Ok(peer) = air.fetch_peer(true) else {
            return false;
        };
        if peer.peer_address == [255; 6] || air.remove_peer(&peer.peer_address).is_err() {
            return false;
        }
    }
    air.add_peer(PeerInfo {
        interface: EspNowWifiInterface::Station,
        peer_address: mac,
        lmk: None,
        channel: Some(CHANNEL),
        encrypt: false,
    })
    .is_ok()
}

extern crate alloc;
use alloc::{collections::VecDeque, vec::Vec};
use core::{
    cell::{Cell, RefCell},
    future::poll_fn,
    task::Poll,
};
use pdn_link::{node::Node, radio::MAX_FRAME};

struct Job {
    to: Mac,
    at: u32,
    bytes: Vec<u8>,
}

/// One link-layer send in flight, with a bounded queue. A pending completion
/// never prevents polling the buttons, game, receive FIFO or USB.
pub struct Tx {
    queue: RefCell<VecDeque<Job>>,
    active: Cell<bool>,
    done: Cell<Option<Job>>,
}

impl Tx {
    pub fn new() -> Self {
        Self {
            queue: RefCell::new(VecDeque::new()),
            active: Cell::new(false),
            done: Cell::new(None),
        }
    }
    pub fn idle(&self) -> bool {
        !self.active.get() && self.queue.borrow().is_empty()
    }
    /// Node's closure returns true *only* for confirmed delivery. Pending
    /// frames stay retryable until complete() matches their exact bytes.
    pub fn send(&self, now: u32, to: Mac, data: &[u8]) -> bool {
        if !(1..=MAX_FRAME).contains(&data.len()) {
            return false;
        }
        let mut queue = self.queue.borrow_mut();
        if queue.len() >= 24
            || queue.iter().map(|j| j.bytes.len()).sum::<usize>() + data.len() > 8192
            || queue.iter().any(|job| job.to == to && job.bytes == data)
            || queue.try_reserve(1).is_err()
        {
            return false;
        }
        let mut bytes = Vec::new();
        if bytes.try_reserve_exact(data.len()).is_ok() {
            bytes.extend_from_slice(data);
            queue.push_back(Job { to, at: now, bytes });
        }
        false
    }
    pub async fn run(&self, air: &EspNow, sender: &mut EspNowSender) {
        loop {
            let job = poll_fn(|_| {
                if self.active.get() {
                    return Poll::Pending;
                }
                self.queue
                    .borrow_mut()
                    .pop_front()
                    .map_or(Poll::Pending, Poll::Ready)
            })
            .await;
            if super::millis().wrapping_sub(job.at) > 1500 || !ensure_peer(air, job.to) {
                continue;
            }
            self.active.set(true);
            // The SDK has one global completion flag. Do not cancel a live
            // send future on timeout and attribute a late verdict to a new job.
            if sender.send_async(&job.to, &job.bytes).await.is_ok() && job.to != [255; 6] {
                self.done.set(Some(job));
            } else {
                self.active.set(false);
            }
        }
    }
    pub fn complete(&self, now: u32, node: &mut Node) {
        if let Some(job) = self.done.take() {
            self.active.set(false);
            if now.wrapping_sub(job.at) <= 1500 {
                node.delivered(now, job.to, &job.bytes);
            }
        }
    }
}
