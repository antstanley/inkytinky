//! Wall-clock adapter implementing `portal_core::ports::Clock` outside `portal-core`.

use std::time::{SystemTime, UNIX_EPOCH};

use portal_core::ports::Clock;
use portal_types::Timestamp;

/// Production UTC wall-clock implementation backed by `std::time::SystemTime`.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl SystemClock {
    /// Constructs a `SystemClock`.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl Clock for SystemClock {
    fn now_utc(&self) -> Timestamp {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        let ts = Timestamp::from_unix_secs(secs);
        assert!(ts.unix_secs() >= 0);
        assert_ne!(ts.as_str(), "");
        ts
    }
}
