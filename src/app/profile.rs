use crate::api::{uuid_text, Player, Uuid};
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
