use crate::net::hash;
use esp_bootloader_esp_idf::{
    ota::{Ota, OtaImageState},
    partitions::{
        AppPartitionSubType::{Ota0, Ota1},
        *,
    },
};
use pdn_link::shared::layout::{self, AUX, END, START};
use pdn_link::{
    journal::{self, Error, Flash},
    update::{BuildTime, Receiver, SLOT},
};
use sha2::{Digest, Sha256};
pub struct Region<'a, 'd>(FlashRegion<'a, 'd>);
impl Flash for Region<'_, '_> {
    fn read(&mut self, offset: u32, b: &mut [u8]) -> Result<(), Error> {
        self.0.read(offset, b).map_err(|_| Error::Io)
    }
    fn program(&mut self, offset: u32, b: &[u8]) -> Result<(), Error> {
        self.0.write(offset, b).map_err(|_| Error::Io)
    }
    fn erase(&mut self, offset: u32, len: u32) -> Result<(), Error> {
        self.0
            .erase(offset, offset.checked_add(len).ok_or(Error::Range)?)
            .map_err(|_| Error::Io)
    }
}
pub struct Store<'d> {
    flash: FlashStorage<'d>,
    tail: bool,
    log: Option<PartitionEntry>,
    running: Option<PartitionEntry>,
    inactive: Option<PartitionEntry>,
    metadata: Option<PartitionEntry>,
}
impl<'d> Store<'d> {
    pub fn new(p: esp_hal::peripherals::FLASH<'d>) -> Option<Self> {
        let mut flash = FlashStorage::new(p, Default::default()).ok()?;
        let mut buf = [0; PARTITION_TABLE_MAX_LEN];
        let table = read_partition_table(&mut flash, &mut buf).ok()?;
        let tail = layout::supported(flash.capacity(), table.len(), |i, entry| {
            table.get_partition(i).is_ok_and(|p| {
                (
                    p.label_as_str(),
                    p.raw_type(),
                    p.raw_subtype(),
                    p.offset(),
                    p.len(),
                    p.flags(),
                ) == entry
            })
        });
        let log = table.iter().find(|e| {
            e.label_as_str() == "pdnlog"
                && e.raw_type() == 1
                && e.raw_subtype() == 0x40
                && e.offset() == 0x7e1000
                && e.len() == journal::SIZE
                && !e.is_read_only()
                && !table.iter().any(|q| {
                    q.label_as_str() != "pdnlog"
                        && q.offset() < 0x7f9000
                        && q.offset().saturating_add(q.len()) > 0x7e1000
                })
        });
        let running = table.booted_partition().ok().flatten();
        let inactive = running
            .and_then(|r| match r.partition_type() {
                PartitionType::App(Ota0) => Some((Ota1, 0x3f0000)),
                PartitionType::App(Ota1) => Some((Ota0, 0x10000)),
                _ => None,
            })
            .and_then(|(id, offset)| {
                table
                    .find_partition(PartitionType::App(id))
                    .ok()
                    .flatten()
                    .filter(|e| e.len() == SLOT && e.offset() == offset)
            });
        let metadata = table
            .find_partition(PartitionType::Data(DataPartitionSubType::Ota))
            .ok()?;
        if let Some(m) = metadata {
            let active = running?;
            let slots = table
                .iter()
                .filter(|e| e.raw_type() == 0 && (0x10..=0x1f).contains(&e.raw_subtype()))
                .count();
            if m.offset() != 0xe000
                || m.len() != 8192
                || inactive.is_none()
                || !pdn_link::update::supported_slots(
                    slots,
                    active.raw_subtype(),
                    active.offset(),
                    active.len(),
                )
            {
                return None;
            }
        }
        Some(Self {
            flash,
            tail,
            log,
            running,
            inactive,
            metadata,
        })
    }
    pub fn log(&mut self) -> Option<Window<'_, 'd>> {
        if self.tail {
            Some(Window::Tail(&mut self.flash, START, AUX))
        } else {
            let region = self.log?.as_flash_region(&mut self.flash).ok()?;
            Some(Window::Partition(Region(region)))
        }
    }
    pub fn aux(&mut self) -> Option<Window<'_, 'd>> {
        self.tail.then_some(Window::Tail(&mut self.flash, AUX, END))
    }
    pub fn nvs(&mut self) -> Option<Window<'_, 'd>> {
        self.tail
            .then_some(Window::Tail(&mut self.flash, 0x9000, 0xe000))
    }
    pub fn running(&mut self) -> Option<Region<'_, 'd>> {
        Some(Region(self.running?.as_flash_region(&mut self.flash).ok()?))
    }
    fn ota(&mut self) -> Option<Ota<'_, 'd>> {
        Ota::new(self.metadata?.as_auto_flash_region(&mut self.flash), 2).ok()
    }
    pub fn boot_mode(&mut self) -> pdn_link::update::BootMode {
        pdn_link::update::BootMode::from_metadata(self.metadata.is_some(), self.pending())
    }
    fn pending(&mut self) -> Option<bool> {
        let running = self.running?.partition_type();
        let mut ota = self.ota()?;
        let selected = ota.current_app_partition().ok()?;
        // Erased otadata reports Factory even on the initial OTA0 boot.
        if selected == AppPartitionSubType::Factory && running == PartitionType::App(Ota0) {
            return Some(false);
        }
        if running != PartitionType::App(selected) {
            return None;
        }
        match ota.current_ota_state().ok()? {
            OtaImageState::PendingVerify => Some(true),
            OtaImageState::New => None,
            _ => Some(false),
        }
    }
    pub fn confirm(&mut self) -> Option<()> {
        let running = self.running?.partition_type();
        let mut ota = self.ota()?;
        if running == PartitionType::App(ota.current_app_partition().ok()?)
            && matches!(ota.current_ota_state(), Ok(OtaImageState::PendingVerify))
        {
            ota.set_current_ota_state(OtaImageState::Valid).ok()?;
            return (ota.current_ota_state().ok()? == OtaImageState::Valid).then_some(());
        }
        None
    }
    pub fn receive(&mut self, rx: &mut Receiver, now: u32, data: &[u8]) -> Option<bool> {
        let pin = hash(option_env!("PDN_UPDATE_SHA256")?)?;
        let key = hash(option_env!("PDN_SIGNING_KEY_DIGEST")?)?;
        let length = option_env!("PDN_UPDATE_LENGTH")?.parse::<u32>().ok()?;
        let part = self.inactive?;
        let mut dest = Region(part.as_flash_region(&mut self.flash).ok()?);
        if !rx.receive(now, data, &mut dest).ok()? {
            return Some(false);
        }
        let mut signature = crate::verify::Check::new(length, key)?;
        let mut h = Sha256::new();
        let ok = rx
            .verify_and_stage(&mut dest, |chunk, last| {
                h.update(chunk);
                signature.feed(chunk, last) && (!last || h.clone().finalize()[..] == pin)
            })
            .ok()?;
        if !ok {
            return None;
        }
        if cfg!(feature = "activate") {
            let running = match self.running?.partition_type() {
                PartitionType::App(Ota0) => 0,
                PartitionType::App(Ota1) => 1,
                _ => return None,
            };
            let mut meta = Region(self.metadata?.as_flash_region(&mut self.flash).ok()?);
            pdn_link::update::select_trial(&mut meta, running).ok()?;
            esp_hal::system::software_reset()
        }
        Some(true)
    }
}
pub fn receiver() -> Option<Receiver> {
    hash(option_env!("PDN_SIGNING_KEY_DIGEST")?)?;
    hash(option_env!("PDN_UPDATE_SHA256")?)?;
    Receiver::new(
        hash(option_env!("PDN_UPDATE_ELF")?)?,
        option_env!("PDN_UPDATE_LENGTH")?.parse().ok()?,
        BuildTime::parse(
            crate::ESP_APP_DESC.date().as_bytes(),
            crate::ESP_APP_DESC.time().as_bytes(),
        )?,
    )
    .ok()
}

// App-only upgrades cannot add a partition entry. Keep access to the two
// reserved tail ranges behind the same checked interface as a partition.
pub enum Window<'a, 'd> {
    Partition(Region<'a, 'd>),
    Tail(&'a mut FlashStorage<'d>, u32, u32),
}
fn address(start: u32, end: u32, off: u32, len: usize) -> Result<u32, Error> {
    let pos = start.checked_add(off).ok_or(Error::Range)?;
    if !pos.is_multiple_of(4)
        || !len.is_multiple_of(4)
        || pos > end
        || len > (end - pos) as usize
    {
        return Err(Error::Range);
    }
    Ok(pos)
}
impl Flash for Window<'_, '_> {
    fn read(&mut self, off: u32, b: &mut [u8]) -> Result<(), Error> {
        match self {
            Self::Partition(r) => r.read(off, b),
            Self::Tail(f, start, end) => {
                let mut pos = address(*start, *end, off, b.len())?;
                let mut words = [0; 64];
                for chunk in b.chunks_mut(256) {
                    f.read(pos, &mut words[..chunk.len() / 4])
                        .map_err(|_| Error::Io)?;
                    for (dst, w) in chunk.as_chunks_mut::<4>().0.iter_mut().zip(words) {
                        *dst = w.to_le_bytes();
                    }
                    pos += chunk.len() as u32;
                }
                Ok(())
            }
        }
    }
    fn program(&mut self, off: u32, b: &[u8]) -> Result<(), Error> {
        match self {
            Self::Partition(r) => r.program(off, b),
            Self::Tail(f, start, end) if *start >= START => {
                let mut pos = address(*start, *end, off, b.len())?;
                let mut words = [0; 64];
                for chunk in b.chunks(256) {
                    for (src, w) in chunk.as_chunks::<4>().0.iter().zip(&mut words) {
                        *w = u32::from_le_bytes(*src);
                    }
                    // SAFETY: verified layout and bounds exclude both app slots and NVS.
                    unsafe { f.write(pos, &words[..chunk.len() / 4]) }.map_err(|_| Error::Io)?;
                    pos += chunk.len() as u32;
                }
                Ok(())
            }
            _ => Err(Error::Range),
        }
    }
    fn erase(&mut self, off: u32, len: u32) -> Result<(), Error> {
        match self {
            Self::Partition(r) => r.erase(off, len),
            Self::Tail(f, start, end) if *start >= START => {
                let pos = address(*start, *end, off, len as usize)?;
                // SAFETY: same checked, unmapped tail as program().
                unsafe { f.erase(pos, pos + len) }.map_err(|_| Error::Io)
            }
            _ => Err(Error::Range),
        }
    }
}
