#![no_std]
#![forbid(unsafe_code)]
pub type Hello = [u8; 14];
fn crc(bytes: &[u8]) -> [u8; 2] {
    let mut n = 0u16;
    for &b in bytes {
        n ^= (b as u16) << 8;
        for _ in 0..8 {
            n = (n << 1) ^ if n & 0x8000 != 0 { 0x1021 } else { 0 };
        }
    }
    n.to_be_bytes()
}
pub fn encode(payload: Hello) -> [u8; 19] {
    let mut frame = [0; 19];
    frame[..2].copy_from_slice(&[0xaa, 0x55]);
    frame[3..17].copy_from_slice(&payload);
    let sum = crc(&frame[2..17]);
    frame[17..].copy_from_slice(&sum);
    frame
}
#[derive(Default)]
pub struct Parser {
    frame: [u8; 19],
    used: usize,
    last: u32,
}
impl Parser {
    pub fn reset(&mut self) {
        self.used = 0;
    }
    pub fn feed(&mut self, now: u32, bytes: &[u8], emit: &mut dyn FnMut(Hello)) {
        if now.wrapping_sub(self.last) > 50 {
            self.reset();
        }
        self.last = now;
        for &b in bytes {
            match self.used {
                0 if b != 0xaa => continue,
                1 if b == 0xaa => continue,
                1 if b != 0x55 => {
                    self.reset();
                    continue;
                }
                2 if b != 0 => {
                    self.reset();
                    continue;
                }
                _ => {}
            }
            self.frame[self.used] = b;
            self.used += 1;
            if self.used == 19 {
                self.reset();
                if self.frame[17..] == crc(&self.frame[2..17]) {
                    emit(self.frame[3..17].try_into().unwrap());
                } else {
                    // The consumed suffix can contain a new partial frame. At most 16
                    // bytes remain, so a second complete frame cannot occur during replay.
                    let replay = self.frame;
                    self.feed(now, &replay[3..], emit);
                }
            }
        }
    }
}
#[derive(Default)]
pub struct Button {
    stable: bool,
    candidate: bool,
    since: u32,
}
impl Button {
    pub fn update(&mut self, now: u32, down: bool) -> Option<bool> {
        if down != self.candidate {
            self.candidate = down;
            self.since = now;
        }
        if down != self.stable && now.wrapping_sub(self.since) >= 10 {
            self.stable = down;
            Some(down)
        } else {
            None
        }
    }
}
pub mod discovery;
pub mod game;
pub mod head;
pub mod node;
mod posse;
pub mod radio;
pub mod ring;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bouncing_across_wrap() {
        let mut b = Button::default();
        for (t, v, e) in [
            (u32::MAX - 9, true, None),
            (u32::MAX - 8, false, None),
            (u32::MAX - 5, true, None),
            (3, true, None),
            (4, true, Some(true)),
            (8, true, None),
            (9, false, None),
            (19, false, Some(false)),
        ] {
            assert_eq!(b.update(t, v), e);
        }
    }
    #[test]
    fn rollover_and_independent_jacks() {
        let mut a = Parser::default();
        let mut b = Parser::default();
        let frame = encode([0xaa; 14]);
        let mut count = 0;
        let mut emit = |v| {
            assert_eq!(v, [0xaa; 14]);
            count += 1;
        };
        a.feed(u32::MAX - 25, &frame[..8], &mut emit);
        b.feed(u32::MAX - 25, &frame[..8], &mut emit);
        b.feed(25, &frame[8..], &mut |_| panic!("expired frame"));
        a.feed(24, &frame[8..], &mut emit);
        assert_eq!(count, 1);
    }
}
pub mod ui;
pub mod journal;
pub mod server;
pub mod update;
pub mod crash;
pub mod service;
