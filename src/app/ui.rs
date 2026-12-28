// SSD1306, horizontal addressing. Each byte covers eight vertical pixels.
use crate::app::game::Game;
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
            28 => {
                v.stat = u32::from(n.symbol);
                v.loading = g.symbol_loading;
                v.blink = !g.symbol_visible;
                v.submitted = g.symbol_sent.is_some();
                v.feedback = g.symbol_sent.is_some_and(|t| now.wrapping_sub(t) <= 100);
            }
            _ => {}
        }
        v
    }
}

fn label(name: &[u8]) -> &[u8] {
    name.split(|&b| b == 0)
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(b"UNKNOWN")
}

// Half, sun, target, gear and aperture in the wire order used by the FDN.
const SYMBOLS: [[u16; 16]; 5] = [
    [
        0x07e0, 0x1ff8, 0x3f0c, 0x7f06, 0x7f06, 0xff03, 0xff03, 0xff03, 0xff03, 0xff03, 0xff03,
        0x7f06, 0x7f06, 0x3f0c, 0x1ff8, 0x07e0,
    ],
    [
        0x0180, 0x0180, 0x2184, 0x1008, 0x07e0, 0x0ff0, 0x0ff0, 0xeff7, 0xeff7, 0x0ff0, 0x0ff0,
        0x07e0, 0x1008, 0x2184, 0x0180, 0x0180,
    ],
    [
        0x07e0, 0x1ff8, 0x381c, 0x67e6, 0x6ff6, 0xdc3b, 0xd99b, 0xdbdb, 0xdbdb, 0xd99b, 0xdc3b,
        0x6ff6, 0x67e6, 0x381c, 0x1ff8, 0x07e0,
    ],
    [
        0x03c0, 0x03c0, 0x33cc, 0x7ffe, 0x3ffc, 0x1c38, 0xfc3f, 0xf81f, 0xf81f, 0xfc3f, 0x1c38,
        0x3ffc, 0x7ffe, 0x33cc, 0x03c0, 0x03c0,
    ],
    [
        0x07e0, 0x1df8, 0x3efc, 0x7e7e, 0x7f7e, 0xdf83, 0xc60f, 0xf807, 0xe01f, 0xf063, 0xc1fb,
        0x7efe, 0x7e7e, 0x3f7c, 0x1fb8, 0x07e0,
    ],
];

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
    boost: u32,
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
            14..=19 => {
                if let Some(d) = g.local.filter(|d| !d.never) {
                    v.raw = Some(d.raw);
                    v.boost = d.boost;
                }
            }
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
        6 => [0; 3],
        28 if v.blink => [0; 3],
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
        18 => {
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
        26 | 29 => [0, 24, 6],
        25 | 27 => [28, 0, 0],
        20 => [7, 0, 15],
        21 if v.support_armed => [21, 10, 0],
        _ => dim(role, 20),
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Rest,
    Pin([u8; 4], u8),
    Welcome([u8; 21], bool),
    Team(u8, bool),
    Update(u16, u16),
    Status(u8),
    Play(View),
}
impl View {
    fn screen(self) -> Screen {
        match self.state {
            1 => Screen::Pin(self.digits, self.cursor),
            6 => Screen::Rest,
            32 => Screen::Welcome(self.welcome, self.hunter),
            33 | 34 => Screen::Team(self.state, self.hunter),
            35 => Screen::Update(self.progress.0, self.progress.1),
            30.. => Screen::Status(self.state),
            _ => Screen::Play(View {
                support_armed: self.support_armed && !self.confirmed && self.result.is_none(),
                feedback: false,
                pulse: 0,
                rank: None,
                digits: if self.number == u16::MAX {
                    self.digits
                } else {
                    [0; 4]
                },
                ..self
            }),
        }
    }
}
pub struct Ui {
    buf: [u8; 1024],
    last: Option<Screen>,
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
            28 if v.feedback => 255,
            7 if v.pulse == 0 => 125,
            7 if v.pulse % 2 == 1 => 255,
            _ => 0,
        };
        let mut display = [[0; 3]; 13];
        let mut grip = [[0; 3]; 6];
        for i in 0..9 {
            let left = pixel(v, age, i, false);
            let right = if matches!(v.state, 18 | 19) {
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
        let visible = v.screen();
        if self.last == Some(visible) {
            return None;
        }
        self.last = Some(visible);
        self.buf.fill(0);
        if v.state == 1 {
            self.centered(2, 1, b"PLAYER PIN");
            for (i, &digit) in v.digits.iter().enumerate() {
                self.text(
                    11 + 30 * i,
                    17,
                    3,
                    &[if digit.is_ascii_digit() {
                        digit
                    } else {
                        b'0' + digit % 10
                    }],
                );
            }
            self.rect(9 + 30 * v.cursor as usize, 41, 19, 2);
            self.centered(54, 1, b"TOP +1  BOTTOM NEXT");
        } else {
            let mut info = Line::default();
            if v.state >= 30 {
                self.centered(1, 1, b"QUICKDRAW");
                self.rect(0, 10, 128, 1);
            } else if v.state != 6 {
                self.text(1, 1, 1, if v.hunter { b"HUNTER" } else { b"BOUNTY" });
                let _ = write!(info, "{:04}", v.number);
                self.text(
                    51,
                    1,
                    1,
                    if v.number == u16::MAX {
                        &v.digits
                    } else {
                        info.bytes()
                    },
                );
                for (i, up) in v.links.into_iter().enumerate() {
                    let x = 98 + 16 * i;
                    self.rect(x, 7, 12, 1);
                    if up {
                        self.rect(x, 1, 12, 5);
                    }
                }
                self.rect(0, 10, 128, 1);
            }
            if v.state == 24 {
                self.centered(13, 1, b"WATCHING");
                self.centered(23, 2, label(&v.names[0]));
                self.centered(38, 1, b"VS");
                self.centered(48, 2, label(&v.names[1]));
                return Some(&self.buf);
            }
            if v.state == 28 || (v.state == 8 && v.page == 7) {
                if v.loading {
                    self.centered(26, 2, b"LOADING");
                } else if !v.blink {
                    if let Some(bits) = SYMBOLS.get(v.stat as usize) {
                        for (y, row) in bits.iter().enumerate() {
                            for x in 0..16 {
                                if row & (0x8000 >> x) != 0 {
                                    self.rect(48 + 2 * x, 16 + 2 * y, 2, 2);
                                }
                            }
                        }
                    }
                }
                self.centered(
                    55,
                    1,
                    if v.state == 8 {
                        b"SYMBOL"
                    } else if v.submitted {
                        b"SUBMITTED"
                    } else if v.symbol_ready {
                        b"BOTTOM BUTTON"
                    } else {
                        b"WAIT FOR FDN"
                    },
                );
                if v.submitted {
                    for b in &mut self.buf {
                        *b = !*b;
                    }
                }
                return Some(&self.buf);
            }
            info = Line::default();
            let title: &[u8] = match v.state {
                45 => b"LOG FULL",
                6 => b"REST",
                7 => b"WAKE",
                8 => match v.page {
                    0 => b"WINS",
                    1 => b"STREAK",
                    2 => b"LOSSES",
                    3 => b"MATCHES",
                    4 => b"LAST",
                    5 => b"AVERAGE",
                    _ => b"POSSE",
                },
                13 => match v.count {
                    3 => b"3",
                    2 => b"2",
                    _ => b"1",
                },
                14 | 16 if v.raw.is_none() => b"DRAW",
                15 | 16 => b"SENT",
                17 => b"RESULT",
                18 => b"WIN",
                19 => b"LOSS",
                20 => b"UPLOAD",
                21 if v.result.is_some() && !v.confirmed => b"MISSED",
                21 if v.result.is_some() => b"POSSE",
                21 if v.confirmed => b"LOCKED",
                21 if v.support_armed => b"PRESS",
                21 => b"POSSE",
                22 => b"JOIN?",
                23 => b"BRACKET",
                24 => b"WATCH",
                25 => b"OUT",
                26 if v.victory => b"VICTORY",
                26 => b"DEFEAT",
                27 => b"ABORT",
                28 if v.symbol_ready => b"PRESS",
                28 => b"SYMBOL",
                29 => b"MATCH",
                30 => b"SYNC",
                31 => b"RETRY",
                32 => b"WELCOME",
                33 | 34 if v.hunter => b"HUNTER",
                33 | 34 => b"BOUNTY",
                35 => b"UPDATE",
                36 => b"STORAGE",
                _ => b"PDN",
            };
            let k = if v.state == 13 {
                5
            } else if title.len() <= 5 {
                4
            } else {
                3
            };
            self.centered(31 - 7 * k / 2, k, title);
            let _ = match v.state {
                6 => write!(info, "COOLDOWN"),
                7 => write!(info, "WAKING UP"),
                8 if matches!(v.page, 4 | 5) => write!(info, "{} MS", v.stat),
                8 => write!(info, "{}", v.stat),
                13 => write!(info, "HOLD FIRE"),
                14 | 16 if v.raw.is_none() => write!(info, "PRESS EITHER BUTTON"),
                15..=19 => match v.raw {
                    Some(ms) => write!(info, "{} MS  BOOST {}", ms, v.boost),
                    None => write!(info, "NO PRESS"),
                },
                20 => write!(info, "{} PENDING", v.records),
                21 if v.result == Some(true) => write!(info, "CHALLENGER WON"),
                21 if v.result == Some(false) => write!(info, "CHALLENGER LOST"),
                21 if v.confirmed => write!(info, "SUPPORT SENT"),
                21 if v.support_armed => write!(info, "BACK YOUR PLAYER"),
                21 => write!(info, "READY"),
                22 => write!(info, "PRESS TO CONFIRM"),
                23 => write!(info, "SHOOTOUT"),
                25 => write!(info, "PAIR {}", v.round.unwrap_or(0) as u16 + 1),
                26 => write!(info, "WINNER"),
                27 => write!(info, "TOURNAMENT STOPPED"),
                28 if v.symbol_ready => write!(info, "BOTTOM BUTTON"),
                28 => write!(info, "WAIT FOR FDN"),
                29 => write!(info, "SYMBOL ACCEPTED"),
                30 => write!(info, "LOADING PLAYER"),
                31 => write!(info, "FETCH FAILED"),
                32 if v.hunter => write!(info, "HUNTER"),
                32 => write!(info, "BOUNTY"),
                33 => write!(info, "TOP SWAP  BOTTOM OK"),
                34 => write!(info, "DEMO   BOTTOM EXIT"),
                35 if v.progress.1 > 0 => {
                    write!(info, "{} OF {} CHUNKS", v.progress.0, v.progress.1)
                }
                35 => write!(info, "WAIT FOR IMAGE"),
                36 => write!(info, "CHECK FLASH + REBOOT"),
                _ => Ok(()),
            };
            if v.state == 32 {
                self.centered(53, 1, label(&v.welcome));
            } else if v.state == 26 {
                self.centered(46, 1, info.bytes());
                self.centered(56, 1, label(&v.names[0]));
            } else {
                self.centered(55, 1, info.bytes());
            }
        }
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
