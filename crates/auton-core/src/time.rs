//! monotonic sim clock (`dt = 10` sim-minutes)

use core::fmt;
use serde::{Deserialize, Serialize};

pub const MINUTES_PER_TICK: u64 = 10;
pub const TICKS_PER_HOUR: u64 = 6;
pub const TICKS_PER_DAY: u64 = 144;
pub const DAYS_PER_YEAR: u64 = 365;
pub const TICKS_PER_YEAR: u64 = TICKS_PER_DAY * DAYS_PER_YEAR;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeError {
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

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub struct Tick(pub u64);

impl Tick {
    pub const ZERO: Self = Self(0);
    pub const MAX: Self = Self(u64::MAX);

    #[inline]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    #[inline]
    pub const fn get(self) -> u64 {
        self.0
    }

    pub fn checked_next(self) -> Result<Self, TimeError> {
        self.0.checked_add(1).map(Self).ok_or(TimeError::Overflow)
    }

    pub fn saturating_next(self) -> Self {
        Self(self.0.saturating_add(1))
    }

    pub fn checked_add(self, delta: u64) -> Result<Self, TimeError> {
        self.0
            .checked_add(delta)
            .map(Self)
            .ok_or(TimeError::Overflow)
    }

    pub fn is_hour_boundary(self) -> bool {
        self.0.is_multiple_of(TICKS_PER_HOUR)
    }

    pub fn is_day_boundary(self) -> bool {
        self.0.is_multiple_of(TICKS_PER_DAY)
    }

    pub fn is_year_boundary(self) -> bool {
        self.0.is_multiple_of(TICKS_PER_YEAR)
    }

    pub fn year(self) -> u64 {
        self.0 / TICKS_PER_YEAR
    }

    pub fn day_of_year(self) -> u64 {
        (self.0 % TICKS_PER_YEAR) / TICKS_PER_DAY
    }

    pub fn tick_of_day(self) -> u64 {
        self.0 % TICKS_PER_DAY
    }
}
