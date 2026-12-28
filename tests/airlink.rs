// Exercise the actual board adapter with a controllable ESP-NOW callback.
extern crate self as esp_radio;
use pdn_link::{
    node::Node,
    radio::{Mac, Profile},
};
use std::{
    cell::{Cell, RefCell},
    future::{poll_fn, Future},
    rc::Rc,
    task::{Context, Poll, Waker},
};
#[path = "../board/src/airlink.rs"]
mod airlink;
fn millis() -> u32 {
    10
}
#[derive(Debug)]
pub struct MockError;
pub mod wifi {
    pub enum PowerSaveMode {
        None,
    }
    pub struct WifiController<'a>(pub &'a std::cell::Cell<u8>);
    impl WifiController<'_> {
        pub fn set_power_saving(&mut self, _: PowerSaveMode) -> Result<(), crate::MockError> {
            Ok(())
        }
        pub fn channel(&self) -> Result<(u8, ()), crate::MockError> {
            Ok((self.0.get(), ()))
        }
    }
}
pub mod esp_now {
    use super::*;
    pub enum EspNowWifiInterface {
        Station,
    }
    pub struct PeerInfo {
        pub interface: EspNowWifiInterface,
        pub peer_address: Mac,
        pub lmk: Option<[u8; 16]>,
        pub channel: Option<u8>,
        pub encrypt: bool,
    }
    pub struct Count {
        pub total_count: i32,
    }
    #[derive(Default)]
    pub struct EspNowManager(RefCell<Vec<PeerInfo>>);
    impl EspNowManager {
        pub fn set_channel(&self, c: u8) -> Result<(), crate::MockError> {
            assert_eq!(c, 6);
            Ok(())
        }
        pub fn peer_exists(&self, m: &Mac) -> bool {
            self.0.borrow().iter().any(|p| p.peer_address == *m)
        }
        pub fn peer_count(&self) -> Result<Count, crate::MockError> {
            Ok(Count {
                total_count: self.0.borrow().len() as i32,
            })
        }
        pub fn fetch_peer(&self, _: bool) -> Result<PeerInfo, crate::MockError> {
            let m = self
                .0
                .borrow()
                .iter()
                .find(|p| p.peer_address != [255; 6])
                .ok_or(MockError)?
                .peer_address;
            Ok(PeerInfo {
                interface: EspNowWifiInterface::Station,
                peer_address: m,
                lmk: None,
                channel: Some(6),
                encrypt: false,
            })
        }
        pub fn add_peer(&self, p: PeerInfo) -> Result<(), crate::MockError> {
            assert_eq!(p.channel, Some(6));
            assert!(!p.encrypt);
            assert!(self.0.borrow().len() < 20);
            self.0.borrow_mut().push(p);
            Ok(())
        }
        pub fn remove_peer(&self, m: &Mac) -> Result<(), crate::MockError> {
            assert_ne!(*m, [255; 6]);
            self.0.borrow_mut().retain(|p| p.peer_address != *m);
            Ok(())
        }
    }
    pub struct EspNowSender(pub Rc<Cell<bool>>);
    impl EspNowSender {
        pub async fn send_async(&mut self, _: &Mac, _: &[u8]) -> Result<(), crate::MockError> {
            poll_fn(|_| {
                if self.0.get() {
                    Poll::Ready(Ok(()))
                } else {
                    Poll::Pending
                }
            })
            .await
        }
    }
}

#[test]
fn channel_verification_and_table_capacity() {
    let air = esp_now::EspNowManager::default();
    let channel = Cell::new(11);
    let mut wifi = wifi::WifiController(&channel);
    assert!(!airlink::pin(&mut wifi, &air));
    channel.set(6);
    assert!(airlink::pin(&mut wifi, &air));
    assert!(airlink::ensure_peer(&air, [255; 6]));
    for i in 1..=19 {
        assert!(airlink::ensure_peer(&air, [i; 6]));
    }
    assert!(air.peer_exists(&[1; 6]));
    assert!(airlink::ensure_peer(&air, [20; 6]));
    assert_eq!(air.peer_count().unwrap().total_count, 20);
    assert!(air.peer_exists(&[255; 6]));
    assert!(!air.peer_exists(&[1; 6]));
}

#[test]
fn pending_radio_does_not_block_main_loop_or_confirm_early() {
    let mut node = Node::new(
        [2; 6],
        Profile {
            hunter: false,
            number: 42,
        },
    );
    let air = esp_now::EspNowManager::default();
    let callback = Rc::new(Cell::new(false));
    let mut sender = esp_now::EspNowSender(callback.clone());
    let tx = airlink::Tx::new();
    let mut task = std::pin::pin!(tx.run(&air, &mut sender));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(!tx.send(0, [1; 6], &[2; 1471]));
    assert!(tx.idle());
    assert!(!tx.send(0, [1; 6], &[2; 1470]));
    for tick in 1..10 {
        assert!(task.as_mut().poll(&mut cx).is_pending());
        tx.complete(tick, &mut node);
        assert!(!tx.idle());
        node.tick(tick, 0, || [0; 16], |_| false);
    }
    callback.set(true);
    assert!(task.as_mut().poll(&mut cx).is_pending());
    assert!(!tx.idle());
    tx.complete(10, &mut node);
    assert!(tx.idle());
}
