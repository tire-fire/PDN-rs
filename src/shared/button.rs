#[derive(Default)]
pub struct Button {
    stable: bool,
    candidate: bool,
    since: u32,
}
impl Button {
    pub fn update(&mut self, now: u32, down: bool) -> Option<bool> {
        if down != self.candidate {
            self.candidate = down;
            self.since = now;
        }
        if down != self.stable && now.wrapping_sub(self.since) >= 10 {
            self.stable = down;
            Some(down)
        } else {
            None
        }
    }
}
