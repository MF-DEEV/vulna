//! Work that outlives what started it: removals on the device after a
//! mirror is dropped, and setups that run to the end once begun. Shutdown
//! waits for them, so quitting doesn't cut them short.

use std::{
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

/// Setups and removals still running on their own, which shutdown waits for.
static CLEANING: AtomicUsize = AtomicUsize::new(0);

/// Counts as cleaning while held.
pub(crate) struct Busy;

impl Busy {
    pub(crate) fn new() -> Self {
        CLEANING.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        CLEANING.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Waits, up to `limit`, for setups and removals still running after a
/// device was dropped (a cancelled start, say).
pub(crate) async fn settle(limit: Duration) {
    let deadline = tokio::time::Instant::now() + limit;
    while CLEANING.load(Ordering::Acquire) > 0 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}
