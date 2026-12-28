pub(crate) const REQUEST_MS: u32 = 10_000;
pub(crate) const RETRY_MS: u32 = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    Crash,
    Legacy,
    Fetch([u8; 4]),
    Upload(usize),
}
impl Job {
    pub const DISCONNECT_MS: u32 = 300;

    /// Fetch and upload budgets include queueing, attempts, disconnects and backoff.
    /// Reserve 300 ms for the final disconnect and 100 ms for polling. Game
    /// retries also spend 500 ms waiting before dispatch in their 10 s window.
    pub fn exchange_timeout(self, elapsed_ms: u32) -> u32 {
        const BUDGET: u32 = REQUEST_MS - Job::DISCONNECT_MS - 100;
        match self {
            Self::Upload(_) | Self::Legacy => (BUDGET - RETRY_MS).saturating_sub(elapsed_ms),
            Self::Fetch(_) => BUDGET.saturating_sub(elapsed_ms).min(4_000),
            Self::Crash => 650,
        }
    }

    pub fn retry_delay(self, attempt: u8, status: u16) -> Option<u32> {
        // The game owns HTTP retries for match uploads.
        if matches!(self, Self::Upload(_) | Self::Legacy)
            || attempt >= 2
            || !(matches!(status, 0 | 408 | 429 | 500..=599))
        {
            return None;
        }
        Some(200 << attempt)
    }
}
