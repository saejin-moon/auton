//! Canonical simulation clock (10 sim-minutes per tick across all profiles).

use serde::{Deserialize, Serialize};

/// Canonical simulated minutes represented by one simulation tick.
pub const MINUTES_PER_TICK: u64 = 10;

/// Number of canonical ticks per simulated hour (`60 / 10 = 6`).
pub const TICKS_PER_HOUR: u64 = 6;

/// Number of canonical ticks per simulated day (`1440 / 10 = 144`).
pub const TICKS_PER_DAY: u64 = 144;

/// Number of canonical ticks per simulated 365-day year (`144 * 365 = 52_560`).
pub const TICKS_PER_YEAR: u64 = TICKS_PER_DAY * 365;

/// Canonical monotonic simulation tick counter (`dt = 10 sim-minutes`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
pub struct Tick(pub u64);

impl Tick {
    /// Zero tick (simulation founding).
    pub const ZERO: Self = Self(0);

    /// Advance by one canonical 10-minute tick.
    #[inline]
    pub fn next(self) -> Self {
        Self(self.0 + 1)
    }

    /// Returns `true` on the medium-rate physical clock boundary (every 1 sim-hour).
    #[inline]
    pub fn is_hour_boundary(self) -> bool {
        self.0 % TICKS_PER_HOUR == 0
    }

    /// Returns `true` on the slow-rate physical/demographic boundary (every 1 sim-day).
    #[inline]
    pub fn is_day_boundary(self) -> bool {
        self.0 % TICKS_PER_DAY == 0
    }

    /// Returns the simulated year index (0-based).
    #[inline]
    pub fn year(self) -> u64 {
        self.0 / TICKS_PER_YEAR
    }

    /// Returns the day within the current year (`0..365`).
    #[inline]
    pub fn day_of_year(self) -> u64 {
        (self.0 / TICKS_PER_DAY) % 365
    }

    /// Returns the tick within the current day (`0..144`).
    #[inline]
    pub fn tick_of_day(self) -> u64 {
        self.0 % TICKS_PER_DAY
    }
}
