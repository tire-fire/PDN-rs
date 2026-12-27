//! Allocation-free PDN API. All HTTP buffers are supplied by the caller.
//! Wire formats follow lib/alleycat-server/proto/device_api.proto.
use core::{
    fmt::{self, Write},
    str,
};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Error {
    Invalid,
    Full,
    Incomplete,
    Http(u16),
    Unexpected,
}
type Result<T> = core::result::Result<T, Error>;
impl From<fmt::Error> for Error {
    fn from(_: fmt::Error) -> Self {
        Self::Full
    }
}
#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
pub enum Phase {
    #[default]
    Pin,
    Fetch,
    Failure,
    Welcome,
    Ready,
    ChooseTeam,
    Demo,
    Firmware,
}
pub struct Registration {
    pub phase: Phase,
    pub pin: [u8; 4],
    pub cursor: usize,
    pub player: Option<Player>,
    pub hunter_selected: bool,
    entered: u32,
}
impl Default for Registration {
    fn default() -> Self {
        Self {
            phase: Phase::Pin,
            pin: *b"0000",
            cursor: 0,
            player: None,
            hunter_selected: true,
            entered: 0,
        }
    }
}
impl Registration {
    pub fn accepts_firmware(&self, trial: bool) -> bool {
        self.phase == Phase::Pin && !trial
    }
    pub fn reset(&mut self, now: u32) {
        *self = Self {
            entered: now,
            ..Self::default()
        };
    }
    fn enter(&mut self, now: u32, p: Phase) {
        self.entered = now;
        self.phase = p;
    }
    pub fn tick(&mut self, now: u32, primary: bool, secondary: bool, held: u32) {
        let elapsed = now.wrapping_sub(self.entered);
        match self.phase {
            Phase::Pin => {
                if primary {
                    let d = &mut self.pin[self.cursor];
                    *d = b'0' + (*d - b'0' + 1) % 10;
                }
                if secondary {
                    self.cursor += 1;
                    if self.cursor == 4 {
                        self.enter(
                            now,
                            if self.pin == *b"0000" {
                                Phase::ChooseTeam
                            } else {
                                Phase::Fetch
                            },
                        );
                        return;
                    }
                }
                if held >= 5000 && held <= elapsed {
                    self.enter(now, Phase::Firmware);
                }
            }
            Phase::ChooseTeam => {
                if primary {
                    self.hunter_selected = !self.hunter_selected;
                }
                if secondary {
                    self.enter(now, Phase::Demo);
                }
            }
            Phase::Demo if secondary => self.reset(now),
            Phase::Fetch if elapsed > 10000 => self.enter(now, Phase::Failure),
            Phase::Failure if elapsed > 3000 => self.reset(now),
            Phase::Welcome if elapsed > 5000 => self.enter(now, Phase::Ready),
            _ => {}
        }
    }
    pub fn respond(&mut self, now: u32, status: u16, body: &[u8]) -> Result<()> {
        if self.phase != Phase::Fetch {
            return Err(Error::Unexpected);
        }
        let result = if now.wrapping_sub(self.entered) > 10000 {
            Err(Error::Unexpected)
        } else if status != 200 {
            Err(Error::Http(status))
        } else {
            decode_player(body)
        };
        match result {
            Ok(p) => {
                self.player = Some(p);
                self.enter(now, Phase::Welcome);
                Ok(())
            }
            Err(e) => {
                self.enter(now, Phase::Failure);
                Err(e)
            }
        }
    }
}
pub type Uuid = [u8; 16];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Affiliation {
    pub category: Uuid,
    pub category_name: [u8; 36],
    pub id: Uuid,
    pub name: [u8; 36],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Player {
    pub id: Uuid,
    pub team: Option<Uuid>,
    pub hunter: bool,
    pub name: [u8; 36],
    pub team_name: [u8; 36],
    pub affiliations: [Option<Affiliation>; 3],
}
fn text(b: &[u8]) -> Result<&str> {
    str::from_utf8(b).map_err(|_| Error::Invalid)
}
fn take<'a>(src: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (chunk, rest) = src.split_at_checked(n).ok_or(Error::Invalid)?;
    *src = rest;
    Ok(chunk)
}
fn var(src: &mut &[u8]) -> Result<u64> {
    let mut v = 0;
    for shift in (0..64).step_by(7) {
        let b = take(src, 1)?[0];
        if shift == 63 && b > 1 {
            return Err(Error::Invalid);
        }
        v |= u64::from(b & 127) << shift;
        if b < 128 {
            return Ok(v);
        }
    }
    Err(Error::Invalid)
}
enum Value<'a> {
    Bytes(&'a [u8]),
    Number(u64),
    Fixed,
}
impl<'a> Value<'a> {
    fn bytes(self) -> Result<&'a [u8]> {
        match self {
            Self::Bytes(b) => Ok(b),
            _ => Err(Error::Invalid),
        }
    }
    fn uuid(self) -> Result<Uuid> {
        self.bytes()?.try_into().map_err(|_| Error::Invalid)
    }
    fn name(self) -> Result<[u8; 36]> {
        let mut result = [0; 36];
        let b = self.bytes()?;
        let n = b.len().min(36);
        result[..n].copy_from_slice(&b[..n]);
        Ok(result)
    }
    fn number(self) -> Result<u32> {
        match self {
            Self::Number(v) => v.try_into().map_err(|_| Error::Invalid),
            _ => Err(Error::Invalid),
        }
    }
}
fn field<'a>(src: &mut &'a [u8]) -> Result<(u32, Value<'a>)> {
    let key = u32::try_from(var(src)?).map_err(|_| Error::Invalid)?;
    if key < 8 {
        return Err(Error::Invalid);
    }
    Ok((
        key >> 3,
        match key & 7 {
            0 => Value::Number(var(src)?),
            2 => {
                let n = usize::try_from(var(src)?).map_err(|_| Error::Invalid)?;
                Value::Bytes(take(src, n)?)
            }
            wire @ (1 | 5) => {
                take(src, if wire == 1 { 8 } else { 4 })?;
                Value::Fixed
            }
            _ => return Err(Error::Invalid),
        },
    ))
}
fn affiliation(mut b: &[u8]) -> Result<Affiliation> {
    let mut a = Affiliation {
        category: [0; 16],
        id: [0; 16],
        category_name: [0; 36],
        name: [0; 36],
    };
    while !b.is_empty() {
        let (k, v) = field(&mut b)?;
        match k {
            1 => a.category = v.uuid()?,
            2 => a.category_name = v.name()?,
            3 => a.id = v.uuid()?,
            4 => a.name = v.name()?,
            _ => {}
        }
    }
    if a.id == [0; 16] || a.category == [0; 16] {
        return Err(Error::Invalid);
    }
    Ok(a)
}
pub fn decode_player(mut b: &[u8]) -> Result<Player> {
    let mut p = Player {
        id: [0; 16],
        team: None,
        hunter: true,
        name: [0; 36],
        team_name: [0; 36],
        affiliations: [None; 3],
    };
    while !b.is_empty() {
        let (k, v) = field(&mut b)?;
        match k {
            1 => p.id = v.uuid()?,
            4 => p.name = v.name()?,
            6 => p.team = Some(v.uuid()?),
            7 => p.team_name = v.name()?,
            9 => {
                let bytes = v.bytes()?;
                if let Some(slot) = p.affiliations.iter_mut().find(|v| v.is_none()) {
                    *slot = Some(affiliation(bytes)?);
                }
            }
            _ => {}
        }
    }
    if p.id == [0; 16] {
        return Err(Error::Invalid);
    }
    p.hunter = !p
        .team_name
        .split(|c| *c == 0)
        .next()
        .unwrap_or_default()
        .eq_ignore_ascii_case(b"bounty");
    Ok(p)
}

pub(crate) struct Buffer<'a> {
    pub(crate) out: &'a mut [u8],
    pub(crate) used: usize,
}
impl Buffer<'_> {
    pub(crate) fn push(&mut self, b: &[u8]) -> Result<()> {
        let tail = self.out[self.used..]
            .get_mut(..b.len())
            .ok_or(Error::Full)?;
        tail.copy_from_slice(b);
        self.used += b.len();
        Ok(())
    }
    pub(crate) fn var(&mut self, mut v: u64) -> Result<()> {
        while v >= 128 {
            self.push(&[(v as u8) | 128])?;
            v >>= 7;
        }
        self.push(&[v as u8])
    }
    pub(crate) fn bytes(&mut self, k: u8, b: &[u8]) -> Result<()> {
        self.push(&[k * 8 + 2])?;
        self.var(b.len() as u64)?;
        self.push(b)
    }
    pub(crate) fn number(&mut self, k: u8, n: u64) -> Result<()> {
        self.push(&[k * 8])?;
        self.var(n)
    }
}
impl Write for Buffer<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.push(s.as_bytes()).map_err(|_| fmt::Error)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Legacy {
    pub id: [u8; 37],
    pub hunter: [u8; 4],
    pub bounty: [u8; 4],
    pub hunter_won: bool,
    pub hunter_ms: i32,
    pub bounty_ms: i32,
}
fn legacy_text(input: &[u8]) -> Result<&str> {
    let s = input.split(|c| *c == 0).next().unwrap_or_default();
    if !s.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'-') {
        return Err(Error::Invalid);
    }
    text(s)
}
pub fn encode_legacy(batch: &[Legacy], out: &mut [u8]) -> Result<usize> {
    let mut w = Buffer { out, used: 0 };
    w.push(br#"{"matches":["#)?;
    for (i, m) in batch.iter().enumerate() {
        if i > 0 {
            w.push(b",")?;
        }
        if m.hunter_ms < 0 || m.bounty_ms < 0 {
            return Err(Error::Invalid);
        }
        write!(
            w,
            r#"{{"match_id":"{}","hunter":"{}","bounty":"{}","winner_is_hunter":{},"hunter_time":{},"bounty_time":{}}}"#,
            legacy_text(&m.id)?,
            legacy_text(&m.hunter)?,
            legacy_text(&m.bounty)?,
            m.hunter_won,
            m.hunter_ms,
            m.bounty_ms
        )?;
    }
    w.push(b"]}")?;
    Ok(w.used)
}
pub fn request(host: &str, pin: Option<[u8; 4]>, body: &[u8], out: &mut [u8]) -> Result<usize> {
    if let Some(pin) = pin {
        if !pin.iter().all(u8::is_ascii_digit) || !body.is_empty() {
            return Err(Error::Invalid);
        }
        let mut path = *b"/device/players/by-pin/0000";
        let i = path.len() - 4;
        path[i..].copy_from_slice(&pin);
        http(
            host,
            "GET",
            text(&path)?,
            "Accept: application/protobuf",
            body,
            out,
        )
    } else {
        http(
            host,
            "POST",
            "/quickdraw-matches",
            "Content-Type: application/protobuf",
            body,
            out,
        )
    }
}
pub fn put(host: &str, body: &[u8], out: &mut [u8]) -> Result<usize> {
    http(
        host,
        "PUT",
        "/api/matches",
        "Content-Type: application/json",
        body,
        out,
    )
}
pub(crate) fn http(
    host: &str,
    method: &str,
    path: &str,
    header: &str,
    body: &[u8],
    out: &mut [u8],
) -> Result<usize> {
    let base = host
        .strip_prefix("http://")
        .or_else(|| host.strip_prefix("https://"))
        .unwrap_or(host)
        .trim_end_matches('/');
    let (authority, prefix) = base.split_at(base.find('/').unwrap_or(base.len()));
    if authority.is_empty()
        || !base
            .bytes()
            .all(|v| v.is_ascii_graphic() && !matches!(v, b'?' | b'#' | b'@'))
    {
        return Err(Error::Invalid);
    }
    let mut w = Buffer { out, used: 0 };
    write!(w,"{method} {prefix}{path} HTTP/1.1\r\nHost: {authority}\r\n{header}\r\nConnection: close\r\n")?;
    if method != "GET" {
        write!(w, "Content-Length: {}\r\n", body.len())?;
    }
    w.push(b"\r\n")?;
    w.push(body)?;
    Ok(w.used)
}
fn headers(buf: &[u8]) -> Result<(u16, usize, bool)> {
    let end = buf
        .windows(4)
        .position(|v| v == b"\r\n\r\n")
        .ok_or(Error::Incomplete)?;
    let mut lines = text(&buf[..end])?.split("\r\n");
    let mut status = lines.next().ok_or(Error::Invalid)?.split_ascii_whitespace();
    if !matches!(status.next(), Some("HTTP/1.0" | "HTTP/1.1")) {
        return Err(Error::Invalid);
    }
    let digits = status.next().ok_or(Error::Invalid)?;
    let code = digits.parse::<u16>().map_err(|_| Error::Invalid)?;
    if digits.len() != 3 || !(100..=599).contains(&code) {
        return Err(Error::Invalid);
    }
    let body = &buf[end + 4..];
    let mut length = None;
    let mut chunks = false;
    for line in lines {
        let (name, val) = line.split_once(':').ok_or(Error::Invalid)?;
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(Error::Invalid);
        }
        if name.eq_ignore_ascii_case("transfer-encoding") {
            if chunks || !val.trim().eq_ignore_ascii_case("chunked") {
                return Err(Error::Invalid);
            }
            chunks = true;
        }
        if name.eq_ignore_ascii_case("content-length") {
            if length.is_some() || !val.trim().bytes().all(|c| c.is_ascii_digit()) {
                return Err(Error::Invalid);
            }
            length = Some(val.trim().parse::<usize>().map_err(|_| Error::Invalid)?);
        }
    }
    if let Some(n) = length {
        if chunks {
            return Err(Error::Invalid);
        }
        if n > body.len() {
            return Err(Error::Incomplete);
        }
        if n != body.len() {
            return Err(Error::Invalid);
        }
    }
    if code == 204 && (!body.is_empty() || chunks) {
        return Err(Error::Invalid);
    }
    Ok((code, end + 4, chunks))
}
/// Accepts a fixed-length response, or an EOF-delimited one after a clean close.
pub fn response(buf: &[u8]) -> Result<(u16, &[u8])> {
    let (status, offset, chunks) = headers(buf)?;
    if chunks {
        return Err(Error::Invalid);
    }
    Ok((status, &buf[offset..]))
}
/// Decode a complete HTTP response in caller storage. The validation pass
/// leaves a partial response intact for a future receive.
pub fn response_in_place(buf: &mut [u8]) -> Result<(u16, &[u8])> {
    let (status, offset, chunks) = headers(buf)?;
    let body = &mut buf[offset..];
    if !chunks {
        return Ok((status, body));
    }
    let mut len = 0;
    for compact in [false, true] {
        let mut cur = 0;
        len = 0;
        loop {
            let end = body[cur..]
                .windows(2)
                .position(|s| s == b"\r\n")
                .ok_or(Error::Incomplete)?
                + cur;
            let count = text(&body[cur..end])?.split(';').next().unwrap_or_default();
            if !count.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err(Error::Invalid);
            }
            let n = usize::from_str_radix(count, 16).map_err(|_| Error::Invalid)?;
            cur = end + 2;
            if n == 0 {
                let trailers = &body[cur..];
                if trailers == b"\r\n" {
                    break;
                }
                if !trailers.ends_with(b"\r\n\r\n") {
                    return Err(Error::Incomplete);
                }
                for field in text(&trailers[..trailers.len() - 4])?.split("\r\n") {
                    if !field.contains(':') {
                        return Err(Error::Invalid);
                    }
                }
                break;
            }
            if body.len() - cur < n || body.len() - cur - n < 2 {
                return Err(Error::Incomplete);
            }
            if &body[cur + n..cur + n + 2] != b"\r\n" {
                return Err(Error::Invalid);
            }
            if compact {
                body.copy_within(cur..cur + n, len);
            }
            len += n;
            cur += n + 2;
        }
    }
    Ok((status, &body[..len]))
}

/// POST uses UUIDs and real UTC. A legacy four-byte player code cannot be
/// promoted to a registration ID. Both team snapshots must be match-time data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Match {
    pub id: Uuid,
    pub a: Uuid,
    pub b: Uuid,
    pub winner: Uuid,
    pub a_team: Option<Uuid>,
    pub b_team: Option<Uuid>,
    pub a_ms: u64,
    pub b_ms: u64,
    pub utc_ms: u64,
}
pub fn uuid_text(uuid: Uuid) -> [u8; 36] {
    let mut out = [b'-'; 36];
    let mut i = 0;
    for v in uuid {
        if matches!(i, 8 | 13 | 18 | 23) {
            i += 1;
        }
        for n in [v >> 4, v & 15] {
            out[i] = b"0123456789abcdef"[n as usize];
            i += 1;
        }
    }
    out
}
pub fn encode_matches(batch: &[Match], out: &mut [u8]) -> Result<usize> {
    if !(1..=100).contains(&batch.len()) {
        return Err(Error::Invalid);
    }
    let mut w = Buffer { out, used: 0 };
    for m in batch {
        if m.id == [0; 16]
            || m.a == [0; 16]
            || m.b == [0; 16]
            || m.a == m.b
            || !(m.winner == m.a || m.winner == m.b)
            || m.a_ms > i64::MAX as u64
            || m.b_ms > i64::MAX as u64
            || m.utc_ms > 253402300799999
        {
            return Err(Error::Invalid);
        }
        // Six UUID strings (228 bytes), two 64-bit times and one UTC timestamp.
        let mut message = [0; 260];
        let mut p = Buffer {
            out: &mut message,
            used: 0,
        };
        p.bytes(1, &uuid_text(m.id))?;
        p.bytes(2, &uuid_text(m.a))?;
        p.bytes(3, &uuid_text(m.b))?;
        for (key, team) in [(4, m.a_team), (5, m.b_team)] {
            if let Some(id) = team.filter(|id| *id != [0; 16]) {
                p.bytes(key, &uuid_text(id))?;
            }
        }
        p.number(6, m.a_ms)?;
        p.number(7, m.b_ms)?;
        p.bytes(8, &uuid_text(m.winner))?;
        p.number(9, m.utc_ms)?;
        w.bytes(1, &p.out[..p.used])?;
    }
    Ok(w.used)
}
/// Bit i means the server rejected entry i. On any malformed or unrelated
/// rejection the entire batch remains pending. Unknown reason codes survive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rejection<'a> {
    pub index: usize,
    pub fields: [Option<&'a str>; 2],
    pub code: u32,
}
fn rejection<'a>(mut b: &'a [u8], batch: &[Match]) -> Result<Rejection<'a>> {
    let mut r = Rejection {
        index: 0,
        fields: [None; 2],
        code: 0,
    };
    let mut id = &[][..];
    while !b.is_empty() {
        let (k, v) = field(&mut b)?;
        match k {
            1 => r.index = v.number()? as usize,
            2 => id = v.bytes()?,
            3 => {
                let s = text(v.bytes()?)?;
                if s.len() > 23 {
                    return Err(Error::Invalid);
                }
                *r.fields
                    .iter_mut()
                    .find(|f| f.is_none())
                    .ok_or(Error::Invalid)? = Some(s);
            }
            4 => r.code = v.number()?,
            _ => {}
        }
    }
    if !id.eq_ignore_ascii_case(&uuid_text(batch.get(r.index).ok_or(Error::Invalid)?.id)) {
        return Err(Error::Invalid);
    }
    Ok(r)
}
pub fn upload_result(status: u16, body: &[u8], batch: &[Match]) -> Result<u128> {
    upload_rejections(status, body, batch, |_| {})
}
pub fn upload_rejections<'a>(
    status: u16,
    body: &'a [u8],
    batch: &[Match],
    mut emit: impl FnMut(Rejection<'a>),
) -> Result<u128> {
    if !(1..=100).contains(&batch.len()) {
        return Err(Error::Invalid);
    }
    match status {
        204 if body.is_empty() => return Ok(0),
        200 if !body.is_empty() => {}
        200 | 204 => return Err(Error::Invalid),
        _ => return Err(Error::Http(status)),
    }
    let mut mask = 0;
    for pass in 0..2 {
        let mut src = body;
        let mut previous = None;
        while !src.is_empty() {
            let (k, v) = field(&mut src)?;
            if k == 1 {
                let r = rejection(v.bytes()?, batch)?;
                if previous.is_some_and(|i| i >= r.index) {
                    return Err(Error::Invalid);
                }
                previous = Some(r.index);
                mask |= 1u128 << r.index;
                if pass == 1 {
                    emit(r);
                }
            }
        }
        if mask == 0 {
            return Err(Error::Invalid);
        }
    }
    Ok(mask)
}

impl Player {
    /// Legacy MatchPacket player IDs are truncated UUID text. Never send
    /// pairing digits as a substitute for this non-unique display field.
    pub fn legacy_id(&self) -> [u8; 4] {
        uuid_text(self.id)[..4].try_into().unwrap()
    }

    /// Packed C++ PlayerProfile after registration. An RFC UUID has dashes,
    /// so the numeric compatibility field is always the non-numeric sentinel.
    pub fn wire_profile(&self) -> [u8; 28] {
        let mut out = [0; 28];
        out[..2].fill(255);
        out[2] = self.hunter as u8;
        if let Some(first) = self.affiliations[0] {
            let name = first.name.split(|&b| b == 0).next().unwrap_or_default();
            for (tag, code) in [
                (b"Endline".as_slice(), 1),
                (b"Helix", 2),
                (b"Resistance", 3),
            ] {
                if name.windows(tag.len()).any(|s| s.eq_ignore_ascii_case(tag)) {
                    out[3] = code;
                    break;
                }
            }
            let n = name.len().min(7);
            out[4..4 + n].copy_from_slice(&name[..n]);
        }
        let n = self.name.iter().position(|&b| b == 0).unwrap_or(36).min(15);
        out[12..12 + n].copy_from_slice(&self.name[..n]);
        out
    }
}

/// Firmware std::stol accepts a leading decimal prefix. For UUIDs beginning
/// with a-f it throws, selecting the ESP32's 32-bit wrapping fallback.
pub fn symbol(id: Uuid) -> u8 {
    let s = uuid_text(id);
    let n = if s[0].is_ascii_digit() {
        s.iter()
            .take_while(|v| v.is_ascii_digit())
            .fold(0u32, |n, v| n * 10 + u32::from(*v - b'0'))
    } else {
        s.iter()
            .fold(0u32, |h, &v| h.wrapping_mul(131).wrapping_add(u32::from(v)))
    };
    (n % 5) as u8
}
