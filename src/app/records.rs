use crate::shared::journal::{Entry, Stats};
impl crate::api::Legacy {
    pub fn pack(&self, stats: Stats) -> Entry {
        let mut b = [0; 72];
        b[..37].copy_from_slice(&self.id);
        b[37..41].copy_from_slice(&self.hunter);
        b[41..45].copy_from_slice(&self.bounty);
        b[45] = self.hunter_won as u8;
        b[46..50].copy_from_slice(&self.hunter_ms.to_le_bytes());
        b[50..54].copy_from_slice(&self.bounty_ms.to_le_bytes());
        stats.store(&mut b);
        b
    }
    pub fn unpack(b: Entry) -> Self {
        Self {
            id: b[..37].try_into().unwrap(),
            hunter: b[37..41].try_into().unwrap(),
            bounty: b[41..45].try_into().unwrap(),
            hunter_won: b[45] != 0,
            hunter_ms: i32::from_le_bytes(b[46..50].try_into().unwrap()),
            bounty_ms: i32::from_le_bytes(b[50..54].try_into().unwrap()),
        }
    }
}
