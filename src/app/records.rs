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

pub struct UploadBatch {
    rows: [crate::api::Legacy; 16],
    count: usize,
}
impl UploadBatch {
    pub fn read(
        journal: &crate::shared::journal::Journal,
        flash: &mut impl crate::shared::journal::Flash,
    ) -> Result<Self, crate::shared::journal::Error> {
        let mut rows = [crate::api::Legacy::unpack([0; 72]); 16];
        let count = journal.count().min(rows.len());
        for (i, row) in rows[..count].iter_mut().enumerate() {
            *row = crate::api::Legacy::unpack(journal.get(flash, i)?);
        }
        Ok(Self { rows, count })
    }
    pub fn rows(&self) -> &[crate::api::Legacy] {
        &self.rows[..self.count]
    }
    /// Return the body range. Its end is the complete request length.
    pub fn request(
        &self,
        host: &str,
        out: &mut [u8],
    ) -> Result<core::ops::Range<usize>, crate::api::Error> {
        let mut body = [0; 4096];
        let n = crate::api::encode_legacy(self.rows(), &mut body)?;
        let end = crate::api::put(host, &body[..n], out)?;
        Ok(end - n..end)
    }
}
