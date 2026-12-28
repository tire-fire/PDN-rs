use crate::net::hash;
use esp_bootloader_esp_idf::{
    ota::{Ota, OtaImageState},
    partitions::{
        AppPartitionSubType::{Ota0, Ota1},
        *,
    },
};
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
            log,
            running,
            inactive,
            metadata,
        })
    }
    pub fn log(&mut self) -> Option<Region<'_, 'd>> {
        Some(Region(self.log?.as_flash_region(&mut self.flash).ok()?))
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
