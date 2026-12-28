use pdn_link::{
    game::Game,
    server,
    service::{bounded, drive, pause, Job},
};
use std::{
    cell::{Cell, RefCell},
    task::Poll,
};
include!("build/flash.rs");
thread_local! {static CLOCK:Cell<u32>=Cell::new(0);static ATTEMPTS:Cell<usize>=Cell::new(0);}
fn millis() -> u32 {
    CLOCK.with(Cell::get)
}
mod esp_radio {
    pub mod esp_now {
        pub struct EspNowManager;
    }
}
mod airlink {
    pub fn pin(
        _: &mut super::WifiController<'_>,
        _: &super::esp_radio::esp_now::EspNowManager,
    ) -> bool {
        true
    }
}
mod wifi {
    pub enum Config {
        Station(()),
    }
}
struct WifiController<'a>(&'a [String]);
impl WifiController<'_> {
    fn is_connected(&self) -> bool {
        false
    }
    fn set_config(&mut self, _: &wifi::Config) -> Result<(), ()> {
        Ok(())
    }
    async fn disconnect_async(&mut self) {}
}
async fn exchange(wifi: &mut WifiController<'_>, req: &[u8], out: &mut [u8]) -> Option<usize> {
    let get = req.starts_with(b"GET /device/players/by-pin/0007 ");
    if !get {
        assert!(req.starts_with(b"PUT /api/matches "));
        assert!(req.ends_with(br#"{"matches":[{"match_id":"12345678-aaaa-4aaa-8aaa-000000000000","hunter":"0007","bounty":"7654","winner_is_hunter":false,"hunter_time":145,"bounty_time":0}]}"#));
    }
    let n = ATTEMPTS.with(|i| i.replace(i.get() + 1));
    let (status, ms) = wifi.0[n.min(wifi.0.len() - 1)].split_once(':').unwrap();
    let status = status.parse::<u16>().unwrap();
    pause(millis, ms.parse().unwrap()).await;
    if status == 0 {
        return None;
    }
    let mut body = vec![10, 16];
    body.extend([1; 16]);
    body.extend(b"\x22\x03Ada\x32\x10");
    body.extend([2; 16]);
    body.extend(b"\x3a\x06BoUnTy");
    if !get {
        body = b"{}".to_vec();
    }
    if status == 299 {
        body.truncate(4)
    }
    if status == 204 {
        body.clear()
    }
    let code = if status == 299 { 200 } else { status };
    let wire = format!(
        "HTTP/1.1 {code} Response\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    let n = wire.len() + body.len();
    out[..wire.len()].copy_from_slice(wire.as_bytes());
    out[wire.len()..n].copy_from_slice(&body);
    Some(n)
}
#[allow(dead_code)]
mod queue {
    use super::*;
    const BASE: &str = "https://test";
    include!("build/queue.rs");
}
fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let get = args[0] == "get";
    let mut wifi = WifiController(&args[1..]);
    let http = queue::ClientQueue::new();
    let mut task = std::pin::pin!(http.run(&mut wifi, &esp_radio::esp_now::EspNowManager));
    let mut reg = server::Registration::default();
    let mut f = Mem::blank();
    let mut j = f.reboot();
    let mut g = Game::new(true);
    let mut retry = None;
    if get {
        for _ in 0..3 {
            reg.tick(0, false, true, 0);
        }
        for _ in 0..7 {
            reg.tick(0, true, false, 0);
        }
        reg.tick(0, false, true, 0);
        http.fetch(&mut reg);
    } else {
        let row = server::Legacy {
            id: *b"12345678-aaaa-4aaa-8aaa-000000000000\0",
            hunter: *b"0007",
            bounty: *b"7654",
            hunter_won: false,
            hunter_ms: 145,
            bounty_ms: 0,
        }
        .pack(Stats::default());
        j.append(&mut f, &row).unwrap();
        g.state = 20;
        g.records = 1;
        http.upload(&j, &mut f).unwrap();
    }
    for t in (0..=65000).step_by(10) {
        CLOCK.with(|x| x.set(t));
        drive(task.as_mut());
        if let Some((count, accepted)) = http.consume(&mut reg) {
            let ok = accepted && j.ack(&mut f, count).is_ok();
            g.upload_response(t, ok);
            if !ok {
                retry = Some(t);
            }
        }
        if get {
            reg.tick(t, false, false, 0);
        } else {
            g.step(t, false, 0, None);
            if retry.is_some_and(|start| t.wrapping_sub(start) > 500) && g.wifi_ready() {
                http.upload(&j, &mut f).unwrap();
                retry = None;
            }
        }
        let good = if get {
            reg.phase == server::Phase::Welcome && reg.player.is_some()
        } else {
            j.count() == 0
        };
        let done = if get {
            reg.phase == server::Phase::Pin
        } else {
            g.state == 6
        };
        if good || done || t == 65000 {
            if !get {
                assert_eq!(j.count(), f.reboot().count());
            }
            println!(
                "{} {} {}",
                if good {
                    "accepted"
                } else if done {
                    "retained"
                } else {
                    "stuck"
                },
                ATTEMPTS.with(Cell::get),
                t
            );
            break;
        }
    }
}
