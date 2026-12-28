// SSD1306, horizontal addressing. Each byte covers eight vertical pixels.
use crate::app::game::{Game, SymbolDisplay};
use core::fmt::{self, Write};

/// Debounced edges arrive independently from the two physical buttons.
#[derive(Default)]
pub struct Controls {
    page: u8,
    clicked: [Option<u8>; 2],
}
impl Controls {
    pub fn button(&mut self, state: u8, index: usize, down: Option<bool>) -> u8 {
        if self.clicked[index] != Some(state) {
            self.clicked[index] = None;
        }
        match down {
            Some(true) => {
                self.clicked[index] = Some(state);
                u8::from(matches!(state, 13 | 14 | 16 | 21))
            }
            Some(false) if self.clicked[index].take() == Some(state) => match state {
                8 => {
                    self.page = (self.page + 1) % 8;
                    0
                }
                22 => 1,
                28 if index == 1 => 1,
                _ => 0,
            },
            _ => 0,
        }
    }
    pub fn view(&mut self, n: &crate::app::node::Node, number: u16, now: u32) -> View {
        let g = &n.game;
        let mut v = View::game(g, number, [n.links.connected(0), n.links.connected(1)]);
        // Packed PlayerProfile byte 3 is the local allegiance, independent of role.
        v.faction = n
            .wire_profile
            .as_ref()
            .map_or(0, |profile| match profile[3] {
                id @ 1..=3 => id,
                _ => 0,
            });
        if g.state != 8 {
            self.page = 0;
        }
        match g.state {
            8 => {
                v.page = self.page;
                v.stat = match self.page {
                    0 => g.wins,
                    1 => g.streak,
                    2 => g.losses,
                    3 => g.matches_played,
                    4 => g.last_reaction,
                    5 => g.average_reaction(),
                    6 => u32::from(n.posse_size()),
                    _ => u32::from(n.symbol),
                };
            }
            24 => {
                if let Some([a, b]) = g.tournament.pair {
                    v.names = [n.ring.name(a), n.ring.name(b)];
                }
            }
            26 => {
                if let Some(rank) = v.rank {
                    v.names[0] = n.ring.name(rank);
                    v.victory = n.ring.self_rank() == Some(rank);
                }
            }
            29 => {
                let age = now.wrapping_sub(g.entered);
                v.stat = u32::from(n.symbol);
                v.submitted = true;
                v.blink = age < 3000 && age / 150 % 2 == 1;
                v.feedback = age < 3000 && !v.blink;
            }
            28 => {
                v.stat = u32::from(n.symbol);
                match g.display {
                    SymbolDisplay::Loading => v.loading = true,
                    SymbolDisplay::Blinking(on) => v.blink = !on,
                    SymbolDisplay::Submitted(at) => {
                        v.submitted = true;
                        v.feedback = now.wrapping_sub(at) <= 100;
                    }
                }
            }
            _ => {}
        }
        v.animated(now)
    }
}

fn label(name: &[u8]) -> &[u8] {
    name.split(|&b| b == 0)
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(b"UNKNOWN")
}

mod art;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub struct View {
    state: u8,
    number: u16,
    hunter: bool,
    links: [bool; 2],
    progress: (u16, u16),
    count: u8,
    records: u8,
    raw: Option<i32>,
    faction: u8,
    times: Option<(i32, i32, u32, u32)>,
    rank: Option<u8>,
    round: Option<u8>,
    support_armed: bool,
    symbol_ready: bool,
    confirmed: bool,
    digits: [u8; 4],
    cursor: u8,
    page: u8,
    stat: u32,
    result: Option<bool>,
    victory: bool,
    names: [[u8; 12]; 2],
    welcome: [u8; 21],
    blink: bool,
    loading: bool,
    submitted: bool,
    feedback: bool,
    pulse: u8,
}
impl View {
    pub fn holding_splash(start: u32, now: u32) -> bool {
        now.wrapping_sub(start) < 3000
    }
    pub fn animated(mut self, now: u32) -> Self {
        if matches!(self.state, 20 | 30) || self.loading {
            self.pulse = (now / 100) as u8;
        }
        self
    }
    pub fn splash() -> Self {
        Self {
            state: 0,
            ..Self::default()
        }
    }
    pub fn recovery() -> Self {
        Self {
            state: 36,
            ..Default::default()
        }
    }
    pub fn full() -> Self {
        Self {
            state: 45,
            ..Default::default()
        }
    }
    pub fn identified(mut self, id: [u8; 4]) -> Self {
        self.digits = id.map(|x| x.to_ascii_uppercase());
        self
    }
    pub fn game(g: &Game, number: u16, links: [bool; 2]) -> Self {
        let mut v = Self {
            state: g.state,
            number,
            hunter: g.hunter,
            links,
            ..Default::default()
        };
        match g.state {
            7 => v.pulse = g.pulses,
            8 => v.stat = g.wins,
            13 => v.count = g.countdown,
            14 | 16 => v.raw = g.local.filter(|d| !d.never).map(|d| d.raw),
            18 | 19 => v.times = g.result_times(),
            20 => v.records = g.records,
            21 => {
                v.support_armed = g.armed;
                v.confirmed = g.confirmed;
                v.result = g.support_result;
            }
            25 => v.round = g.tournament.index,
            26 => v.rank = g.tournament.winner,
            28 => v.symbol_ready = g.symbol_ready,
            _ => {}
        }
        v
    }
    pub fn registration(r: &crate::app::registration::Registration) -> Self {
        use crate::app::registration::Phase;
        let mut v = Self::pin(r.pin, r.cursor as u8);
        v.state = match r.phase {
            Phase::Pin => 1,
            Phase::Fetch => 30,
            Phase::Failure => 31,
            Phase::Welcome | Phase::Ready => 32,
            Phase::ChooseTeam => 33,
            Phase::Demo => 34,
            Phase::Firmware => 35,
            Phase::RelayUnavailable => 37,
            Phase::Owner => 38,
            Phase::Storage => 36,
        };
        if let Some(p) = r.player {
            v.welcome.copy_from_slice(&p.name[..21]);
        }
        v.hunter = r.player.as_ref().map_or(r.hunter_selected, |p| p.hunter);
        v
    }
    pub fn firmware(done: u16, total: u16) -> Self {
        Self {
            state: 35,
            progress: (done, total),
            ..Default::default()
        }
    }
    pub fn pin(digits: [u8; 4], cursor: u8) -> Self {
        Self {
            state: 1,
            digits,
            cursor: cursor.min(3),
            ..Default::default()
        }
    }
}
type Rgb = [u8; 3];
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cues {
    pub motor: u8,
    pub display: [Rgb; 13],
    pub grip: [Rgb; 6],
}

fn dim(rgb: Rgb, level: u32) -> Rgb {
    rgb.map(|v| (v as u32 * level / 255) as u8)
}

fn palette(hunter: bool, i: usize) -> Rgb {
    if hunter {
        [[0, 255, 0], [0, 237, 75], [0, 200, 100], [0, 180, 180]][i % 4]
    } else {
        [[255, 2, 1], [237, 75, 0], [255, 51, 0], [222, 97, 7]][i % 4]
    }
}

// Logical pairs 0..3 are the grip, 3..9 flank the display. Mirroring is
// performed once, at the boundary between animation and physical order.
fn pixel(v: View, age: u32, i: usize, right: bool) -> Rgb {
    let t = age / 16;
    let id = i as u32 + 9 * u32::from(right);
    let role = palette(v.hunter, i);
    match v.state {
        0 | 6 => [0; 3],
        28 if v.loading || v.blink => [0; 3],
        28 => [24; 3],
        8 if v.hunter => {
            let k = (i + (t / 30) as usize) % 9;
            let a = palette(true, k.min(7));
            let b = palette(true, ((k + 1) % 9).min(7));
            let mix = core::array::from_fn(|j| {
                ((a[j] as u32 * (30 - t % 30) + b[j] as u32 * (t % 30)) / 30) as u8
            });
            dim(mix, if i < 3 { 87 } else { 17 })
        }
        8 => {
            let phase = age % 2345;
            let offset = phase / 65;
            let d = offset as i32 - (8 - i as i32);
            if (0..4).contains(&d) {
                dim(palette(false, d as usize), 100 - d as u32 * 23)
            } else if i < 4 && phase >= 845 {
                dim(role, 48)
            } else {
                [0; 3]
            }
        }
        13 if i < 3 => [0; 3],
        13 => {
            let front = 3 + 2 * usize::from(3u8.saturating_sub(v.count));
            let progress = age
                .saturating_sub(1000 * i.saturating_sub(front) as u32)
                .min(800);
            let intensity = if i < front {
                85
            } else {
                progress * progress * 85 / 640000
            };
            [intensity as u8; 3]
        }
        14 | 16 => [30; 3],
        18 | 29 => {
            // Deterministic twinkles allow replay without consuming match RNG.
            let elapsed = (t + id * 17 + id * id * 7) % 53;
            let strength = if elapsed >= 32 {
                0
            } else {
                (32 - elapsed).pow(2) * 96 / 1024
            };
            dim(if i < 3 { role } else { [222, 97, 7] }, strength)
        }
        19 if age < 250 => {
            if ((t + 1) * (id + 13) * 17) % 7 < 3 {
                [34, 34, 50]
            } else {
                [0; 3]
            }
        }
        19 if age < 1750 => dim([100, 100, 150], (1750 - age) * 96 / 1500),
        19 if i % 3 == 1 => {
            let elapsed = age - 1750;
            let fade = [100, 60, 30, 10][(elapsed / 1000).min(3) as usize];
            let pulse = 500 - (elapsed % 1000).abs_diff(500);
            dim(
                if right { [255, 0, 0] } else { [255, 120, 0] },
                (20 + pulse / 6) * fade / 100,
            )
        }
        19 => [0; 3],
        26 => [0, 24, 6],
        25 | 27 => [28, 0, 0],
        20 => [0; 3],
        21 if v.support_armed => [21, 10, 0],
        _ => dim(role, 20),
    }
}
impl View {
    fn screen(self) -> Self {
        let mut visible = Self {
            state: self.state,
            ..Self::default()
        };
        match self.state {
            1 => {
                visible.digits = self.digits;
                visible.cursor = self.cursor;
            }
            6 | 7 => visible.faction = self.faction,
            30 => visible.pulse = self.pulse,
            32 => visible.welcome = self.welcome,
            33 | 34 => visible.hunter = self.hunter,
            35 => visible.progress = self.progress,
            31 | 36.. => {}
            _ => {
                visible = self;
                visible.support_armed &= !self.confirmed && self.result.is_none();
                visible.feedback = false;
                if self.state != 20 && !self.loading {
                    visible.pulse = 0;
                }
                visible.rank = None;
                if self.number != u16::MAX {
                    visible.digits = [0; 4];
                }
            }
        }
        visible
    }
}
pub struct Ui {
    buf: [u8; 1024],
    last: Option<View>,
    stage: Option<(u8, u8)>,
    entered: u32,
}
impl Default for Ui {
    fn default() -> Self {
        Self {
            buf: [0; 1024],
            last: None,
            stage: None,
            entered: 0,
        }
    }
}
impl Ui {
    pub fn cues(&mut self, now: u32, v: View) -> Cues {
        let key = Some((v.state, v.count));
        if self.stage != key {
            self.stage = key;
            self.entered = now;
        }
        let age = now.wrapping_sub(self.entered);
        let motor = match v.state {
            13 if age <= 75 => 255,
            14 | 16 if v.raw.is_none() && age <= 4000 => 175,
            28 | 29 if v.feedback => 255,
            7 if v.pulse == 0 => 125,
            7 if v.pulse % 2 == 1 => 255,
            _ => 0,
        };
        let mut display = [[0; 3]; 13];
        let mut grip = [[0; 3]; 6];
        for i in 0..9 {
            let left = pixel(v, age, i, false);
            let right = if matches!(v.state, 18 | 19 | 29) {
                pixel(v, age, i, true)
            } else {
                left
            };
            if i < 3 {
                grip[2 - i] = left;
                grip[3 + i] = right;
            } else {
                display[i - 3] = left;
                display[14 - i] = right;
            }
        }
        if v.state == 20 {
            let wave = 1000 - (age % 2000).abs_diff(1000);
            display[12] = dim(palette(false, 0), 5 + wave / 11);
        }
        if v.state == 19 && age >= 1750 && matches!((age-1750)%1000,0..=199|501..=699) {
            display[12] = display[10];
        }
        Cues {
            motor,
            display,
            grip,
        }
    }
    fn rect(&mut self, x: usize, y: usize, w: usize, h: usize) {
        for j in y..(y + h).min(64) {
            for i in x..(x + w).min(128) {
                self.buf[(j / 8) * 128 + i] |= 1 << (j % 8);
            }
        }
    }
    fn text(&mut self, x: usize, y: usize, k: usize, s: &[u8]) {
        for (i, &c) in s.iter().enumerate() {
            let columns = font(c.to_ascii_uppercase());
            for (j, &bits) in columns.iter().enumerate() {
                for line in 0..7 {
                    if bits & (1 << line) != 0 {
                        self.rect(x + (6 * i + j) * k, y + line * k, k, k);
                    }
                }
            }
        }
    }
    fn centered(&mut self, y: usize, max: usize, s: &[u8]) {
        let units = (s.len() * 6).saturating_sub(1).max(1);
        let k = max.min((128 / units).max(1));
        self.text(128usize.saturating_sub(k * units) / 2, y, k, s);
    }
    pub fn render(&mut self, v: View) -> Option<&[u8; 1024]> {
        let v = v.screen();
        if self.last == Some(v) {
            return None;
        }
        self.last = Some(v);
        self.buf.fill(0);
        if self.artwork(v) || v.state == 17 {
            return Some(&self.buf);
        }
        let mut info = Line::default();
        let (title, hint): (&[u8], &[u8]) = match v.state {
            35 if v.progress.1 > 0 => {
                let _ = write!(info, "{} OF {} CHUNKS", v.progress.0, v.progress.1);
                (b"UPDATE", info.bytes())
            }
            35 => (b"UPDATE", b"SENDING  TOP CANCEL"),
            36 => (b"STORAGE", b"CHECK FLASH + REBOOT"),
            37 => (b"NO RELAY", b"TOP TO EXIT"),
            38 => (b"LOG HELD", b"USE PRIOR PLAYER PIN"),
            45 => (b"LOG FULL", b""),
            _ => (b"PDN", b""),
        };
        self.centered(19, 3, title);
        self.centered(55, 1, hint);
        Some(&self.buf)
    }
}
#[derive(Default)]
struct Line {
    buf: [u8; 21],
    len: usize,
}
impl Line {
    fn bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }
}
impl Write for Line {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let n = (self.buf.len() - self.len).min(s.len());
        self.buf[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}
// Five columns per glyph, least significant bit at the top.
fn font(c: u8) -> [u8; 5] {
    match c {
        b'A' => [126, 9, 9, 9, 126],
        b'B' => [127, 73, 73, 73, 54],
        b'C' => [62, 65, 65, 65, 34],
        b'D' => [127, 65, 65, 34, 28],
        b'E' => [127, 73, 73, 73, 65],
        b'F' => [127, 9, 9, 9, 1],
        b'G' => [62, 65, 73, 73, 122],
        b'H' => [127, 8, 8, 8, 127],
        b'I' => [65, 65, 127, 65, 65],
        b'J' => [32, 65, 65, 63, 1],
        b'K' => [127, 8, 20, 34, 65],
        b'L' => [127, 64, 64, 64, 64],
        b'M' => [127, 2, 12, 2, 127],
        b'N' => [127, 4, 8, 16, 127],
        b'O' => [62, 65, 65, 65, 62],
        b'P' => [127, 9, 9, 9, 6],
        b'Q' => [62, 65, 81, 33, 94],
        b'R' => [127, 9, 25, 41, 70],
        b'S' => [38, 73, 73, 73, 50],
        b'T' => [1, 1, 127, 1, 1],
        b'U' => [63, 64, 64, 64, 63],
        b'V' => [31, 32, 64, 32, 31],
        b'W' => [127, 32, 24, 32, 127],
        b'X' => [99, 20, 8, 20, 99],
        b'Y' => [3, 4, 120, 4, 3],
        b'Z' => [97, 81, 73, 69, 67],
        b'0' => [62, 81, 73, 69, 62],
        b'1' => [0, 66, 127, 64, 0],
        b'2' => [98, 81, 73, 73, 70],
        b'3' => [34, 65, 73, 73, 54],
        b'4' => [24, 20, 18, 127, 16],
        b'5' => [39, 69, 69, 69, 57],
        b'6' => [62, 73, 73, 73, 50],
        b'7' => [1, 113, 9, 5, 3],
        b'8' => [54, 73, 73, 73, 54],
        b'9' => [38, 73, 73, 73, 62],
        b'?' => [2, 1, 89, 9, 6],
        b'+' => [8, 8, 62, 8, 8],
        b'-' => [8, 8, 8, 8, 8],
        b' ' => [0; 5],
        b'_' => [64; 5],
        b'.' => [0, 0, 64, 0, 0],
        b'\'' => [0, 0, 3, 0, 0],
        _ => [2, 1, 89, 9, 6],
    }
}
