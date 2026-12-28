// ESP32-S3 Secure Boot V2 ROM ABI, esp-idf v5.5.3
// components/esp_rom/esp32s3/include/esp32s3/rom/secure_boot.h
use sha2::{Digest, Sha256};
#[repr(C, align(4))]
struct Sector([u8; 4096]);
#[repr(C)]
struct Keys {
    digests: [*const u8; 3],
    revoke: bool,
}
unsafe extern "C" {
    fn ets_secure_boot_verify_signature(
        sig: *const Sector,
        digest: *const u8,
        keys: *const Keys,
        verified: *mut u8,
    ) -> u32;
}
pub struct Check {
    hash: Sha256,
    sector: Sector,
    offset: usize,
    limit: usize,
    key: [u32; 8],
}
impl Check {
    pub fn new(length: u32, key: [u8; 32]) -> Option<Self> {
        if length < 8192 || !length.is_multiple_of(4096) || key == [0; 32] || key == [255; 32] {
            return None;
        }
        Some(Self {
            hash: Sha256::new(),
            sector: Sector([0; 4096]),
            offset: 0,
            limit: length as usize - 4096,
            key: core::array::from_fn(|i| {
                u32::from_le_bytes(key[4 * i..4 * i + 4].try_into().unwrap())
            }),
        })
    }
    pub fn feed(&mut self, data: &[u8], last: bool) -> bool {
        let n = self.limit.saturating_sub(self.offset).min(data.len());
        self.hash.update(&data[..n]);
        self.offset += n;
        if n < data.len() {
            let start = self.offset - self.limit;
            let Some(dst) = self.sector.0.get_mut(start..start + data.len() - n) else {
                return false;
            };
            dst.copy_from_slice(&data[n..]);
            self.offset += data.len() - n;
        }
        if !last {
            return true;
        }
        if self.offset != self.limit + 4096 {
            return false;
        }
        let hash = self.hash.clone().finalize();
        let digest: [u32; 8] = core::array::from_fn(|i| {
            u32::from_le_bytes(hash[4 * i..4 * i + 4].try_into().unwrap())
        });
        let mut verified = [0u32; 8];
        let keys = Keys {
            digests: [
                self.key.as_ptr().cast(),
                core::ptr::null(),
                core::ptr::null(),
            ],
            revoke: false,
        };
        // ROM takes an aligned 4096-byte sector, three optional key digest pointers
        // and separate aligned 32-byte input and output buffers. No key revocation.
        let status = unsafe {
            ets_secure_boot_verify_signature(
                &self.sector,
                digest.as_ptr().cast(),
                &keys,
                verified.as_mut_ptr().cast(),
            )
        };
        status == 0x3A5A5AA5 && digest == verified
    }
}
