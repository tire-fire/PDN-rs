// Cooperative scheduling. Poll at most once per main loop and never sleep in a request.
use core::{
    future::Future,
    task::{Context, Poll},
};
pub async fn bounded<T>(
    future: impl Future<Output = T>,
    clock: impl Fn() -> u32,
    limit: u32,
) -> Option<T> {
    let start = clock();
    let mut f = core::pin::pin!(future);
    core::future::poll_fn(|cx| {
        if clock().wrapping_sub(start) >= limit {
            Poll::Ready(None)
        } else {
            f.as_mut().poll(cx).map(Some)
        }
    })
    .await
}
pub async fn pause(clock: impl Fn() -> u32, ms: u32) {
    let _ = bounded(core::future::pending::<()>(), clock, ms).await;
}
pub fn drive(f: core::pin::Pin<&mut impl Future<Output = ()>>) {
    let _ = f.poll(&mut Context::from_waker(core::task::Waker::noop()));
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    Crash,
    Fetch([u8; 4]),
    Upload(usize),
}
impl Job {
    /// Time since enqueue includes queueing, attempts, disconnects and backoff.
    /// Reserve 300 ms for the final disconnect and 100 ms for polling. Game
    /// retries also spend 500 ms waiting before dispatch in their 10 s window.
    pub fn exchange_timeout(self, elapsed_ms: u32) -> u32 {
        const BUDGET: u32 = 10_000 - 300 - 100;
        match self {
            Self::Upload(_) => (BUDGET - 500).saturating_sub(elapsed_ms),
            Self::Fetch(_) => BUDGET.saturating_sub(elapsed_ms).min(4_000),
            Self::Crash => 650,
        }
    }

    pub fn retry_delay(self, attempt: u8, status: u16) -> Option<u32> {
        // The game owns HTTP retries for match uploads.
        if matches!(self, Self::Upload(_))
            || attempt >= 2
            || !(matches!(status, 0 | 408 | 429 | 500..=599))
        {
            return None;
        }
        Some(200 << attempt)
    }
}
