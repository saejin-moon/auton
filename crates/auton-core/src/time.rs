//! Deterministic monotonic simulation clock (`dt = 10` sim-minutes).

use core::fmt;
use serde::{Deserialize, Serialize};

/// Canonical clock interval in simulated minutes.
pub const MINUTES_PER_TICK: u64 = 10;
/// Number of simulation ticks per simulated hour.
pub const TICKS_PER_HOUR: u64 = 6;
/// Number of simulation ticks per simulated day.
pub const TICKS_PER_DAY: u64 = 144;
/// Number of simulated days per simulated year.
pub const DAYS_PER_YEAR: u64 = 365;
/// Number of simulation ticks per simulated year.
pub const TICKS_PER_YEAR: u64 = TICKS_PER_DAY * DAYS_PER_YEAR;

/// Errors returned by checked clock transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeError {
    /// Advancing the clock would exceed `u64::MAX`.
    Overflow,
}

impl fmt::Display for TimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Overflow => f.write_str("simulation tick overflowed u64::MAX"),
        }
    }
}

impl std::error::Error for TimeError {}

/// Monotonic simulation tick counter (`dt = 10` sim-minutes).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub struct Tick(pub u64);

impl Tick {
    /// Epoch tick (`0`).
    pub const ZERO: Self = Self(0);
    /// Maximum representable tick (`u64::MAX`).
    pub const MAX: Self = Self(u64::MAX);

    /// Constructs a `Tick` from a raw tick index.
    #[inline]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the raw `u64` tick index.
    #[inline]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Advances by one tick, returning [`TimeError::Overflow`] at `u64::MAX`.
    pub fn checked_next(self) -> Result<Self, TimeError> {
        self.0.checked_add(1).map(Self).ok_or(TimeError::Overflow)
    }

    /// Advances by one tick, saturating at [`Tick::MAX`].
    pub fn saturating_next(self) -> Self {
        Self(self.0.saturating_add(1))
    }

    /// Advances by `delta` ticks, returning [`TimeError::Overflow`] on overflow.
    pub fn checked_add(self, delta: u64) -> Result<Self, TimeError> {
        self.0
            .checked_add(delta)
            .map(Self)
            .ok_or(TimeError::Overflow)
    }

    /// Returns `true` if `self` falls on an hour boundary (`tick % TICKS_PER_HOUR == 0`).
    pub fn is_hour_boundary(self) -> bool {
        self.0.is_multiple_of(TICKS_PER_HOUR)
    }

    /// Returns `true` if `self` falls on a day boundary (`tick % TICKS_PER_DAY == 0`).
    pub fn is_day_boundary(self) -> bool {
        self.0.is_multiple_of(TICKS_PER_DAY)
    }

    /// Returns `true` if `self` falls on a year boundary (`tick % TICKS_PER_YEAR == 0`).
    pub fn is_year_boundary(self) -> bool {
        self.0.is_multiple_of(TICKS_PER_YEAR)
    }

    /// Returns the zero-based simulated year index.
    pub fn year(self) -> u64 {
        self.0 / TICKS_PER_YEAR
    }

    /// Returns the zero-based day of the year in `0..DAYS_PER_YEAR`.
    pub fn day_of_year(self) -> u64 {
        (self.0 % TICKS_PER_YEAR) / TICKS_PER_DAY
    }

    /// Returns the zero-based tick within the day in `0..TICKS_PER_DAY`.
    pub fn tick_of_day(self) -> u64 {
        self.0 % TICKS_PER_DAY
    }
}
