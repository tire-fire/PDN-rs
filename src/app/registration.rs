use crate::api::{decode_player, Error, Player};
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
    RelayUnavailable,
    Owner,
    Storage,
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
    pub fn storage_failure(&mut self, now: u32, error: crate::shared::journal::Error) {
        self.reset(now);
        self.phase = match error {
            crate::shared::journal::Error::Owner => Phase::Owner,
            _ => Phase::Storage,
        };
    }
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
            Phase::Fetch if elapsed > super::jobs::REQUEST_MS => self.enter(now, Phase::Failure),
            Phase::Owner if elapsed > 5000 => self.reset(now),
            Phase::Firmware | Phase::RelayUnavailable if primary => self.reset(now),
            Phase::Failure if elapsed > 3000 => self.reset(now),
            Phase::Welcome if elapsed > 5000 => self.enter(now, Phase::Ready),
            _ => {}
        }
    }
    pub fn fetched(&mut self, now: u32, pin: [u8; 4], status: u16, body: &[u8]) {
        if self.pin == pin {
            let _ = self.respond(now, status, body);
        }
    }
    pub fn respond(&mut self, now: u32, status: u16, body: &[u8]) -> Result<(), Error> {
        if self.phase != Phase::Fetch {
            return Err(Error::Unexpected);
        }
        let result = if now.wrapping_sub(self.entered) > super::jobs::REQUEST_MS {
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
