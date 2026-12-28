// comms-rewrite 2b61a7d. OUTPUT sends the head and cumulative ACK,
// INPUT sends one downstream address or a retained prefix length.
use super::{encode, Discovery, Hello, Mac, NONE};

pub(super) struct Path {
    ids: [Mac; 64],
    len: usize,
    ack: usize,
    cut: bool,
    echo: bool,
    limit: usize,
}
impl Default for Path {
    fn default() -> Self {
        Self {
            ids: [NONE; 64],
            len: 0,
            ack: 0,
            cut: false,
            echo: false,
            limit: 64,
        }
    }
}
impl Path {
    fn trim(&mut self, n: usize) {
        if n < self.len {
            if self.limit == 64 {
                self.cut = !self.cut;
            }
            self.limit = self.limit.min(n);
            self.len = n;
        }
    }

    pub(super) fn detach(&mut self, jack: usize) {
        if jack == 0 {
            self.trim(0);
            self.echo = false;
        } else {
            self.ack = 0;
            self.limit = 64;
        }
    }

    pub(super) fn members(&self) -> &[Mac] {
        &self.ids[..self.len]
    }

    pub(super) fn receive(&mut self, me: Mac, jack: usize, h: Hello) {
        let pos = usize::from(h[13] >> 2);
        let bit = h[13] & 1 != 0;
        if jack == 1 {
            self.ack = pos;
            if bit != self.cut {
                if self.limit == 64 {
                    self.limit = 0;
                }
            } else if pos <= self.limit {
                self.limit = 64;
            }
            return;
        }
        let direct: Mac = h[..6].try_into().unwrap();
        if self.len == 0 || self.ids[0] != direct {
            self.trim(0);
            self.ids[0] = direct;
            self.len = 1;
        }
        if pos == 0 {
            self.echo = bit;
            self.trim(1 + usize::from(h[12]));
        } else if pos == self.len {
            self.echo = bit;
            let id = h[7..13].try_into().unwrap();
            if id != NONE && id != me && !self.members().contains(&id) {
                self.ids[pos] = id;
                self.len += 1;
            }
        }
    }
}

impl Discovery {
    pub fn use_cable_roster(&mut self) {
        self.path = Some(Path::default());
    }

    pub(crate) fn duel_ready(&self, now: u32) -> bool {
        self.path.is_none()
            || self.peer(1).is_none()
            || self.links.iter().all(|l| now.wrapping_sub(l.started) > 500)
    }

    pub fn roster_ready(&self) -> bool {
        self.role() == 3
            && self.path.as_ref().is_none_or(|p| {
                self.upstream_ring
                    && self.chain(1)
                    && p.len < 64
                    && p.members().last().copied() == self.peer(1)
            })
    }

    pub fn jack_frames(&mut self, now: u32) -> Option<[[u8; 19]; 2]> {
        let frame = self.hello(now)?;
        let Some(p) = &self.path else {
            return Some([frame; 2]);
        };
        let mut down: Hello = frame[3..17].try_into().unwrap();
        let count = p.len.saturating_sub(1) as u8;
        down[13] = (count << 2) | (u8::from(self.ring()) << 1) | u8::from(p.echo);
        let mut up = down;
        up[7..].fill(0);
        if self.chain(1) {
            let end = if self.latched.is_some() {
                0
            } else {
                p.len.min(63).min(p.limit)
            };
            up[13] = u8::from(p.cut);
            if p.ack < end {
                up[7..13].copy_from_slice(&p.ids[p.ack]);
                up[13] |= (p.ack as u8 + 1) << 2;
            } else {
                up[12] = end as u8;
            }
        }
        Some([encode(down), encode(up)])
    }
}
