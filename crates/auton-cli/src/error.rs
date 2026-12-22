//! Typed CLI/runtime errors and canonical process exit codes.

use std::fmt;

/// Process exit codes emitted by `auton`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ExitCode {
    Success = 0,
    RuntimeError = 1,
    UsageError = 2,
}

/// Typed CLI and runtime errors mapped deterministically to [`ExitCode`].
#[derive(Debug)]
pub enum CliError {
    /// Invalid argument value, range, or flag combination (`ExitCode::UsageError`).
    Usage(String),
    /// Filesystem or path I/O failure (`ExitCode::RuntimeError`).
    Io { context: String, message: String },
    /// Rayon global thread-pool initialization failure (`ExitCode::RuntimeError`).
    ThreadPool(String),
    /// Simulation or GPU initialization failure (`ExitCode::RuntimeError`).
    Simulation(String),
    /// SQLite archive open/read/write failure (`ExitCode::RuntimeError`).
    Archive(String),
    /// Atomic Zstd snapshot write failure (`ExitCode::RuntimeError`).
    Snapshot(String),
    /// Apache Parquet export or batch summary write failure (`ExitCode::RuntimeError`).
    Export(String),
    /// JSON serialization failure (`ExitCode::RuntimeError`).
    Serialization(String),
    /// Web viewer runtime or HTTP bind/serve failure (`ExitCode::RuntimeError`).
    Server(String),
    /// One or more soundness checks failed (`ExitCode::RuntimeError`).
    SoundnessFailed { failed_checks: usize },
}

impl CliError {
    /// Maps this error to its canonical process [`ExitCode`].
    pub fn exit_code(&self) -> ExitCode {
        match self {
            Self::Usage(_) => ExitCode::UsageError,
            Self::Io { .. }
            | Self::ThreadPool(_)
            | Self::Simulation(_)
            | Self::Archive(_)
            | Self::Snapshot(_)
            | Self::Export(_)
            | Self::Serialization(_)
            | Self::Server(_)
            | Self::SoundnessFailed { .. } => ExitCode::RuntimeError,
        }
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(msg) => write!(f, "{msg}"),
            Self::Io { context, message } => write!(f, "{context}: {message}"),
            Self::ThreadPool(msg) => write!(f, "thread pool initialization failed: {msg}"),
            Self::Simulation(msg) => write!(f, "simulation error: {msg}"),
            Self::Archive(msg) => write!(f, "archive error: {msg}"),
            Self::Snapshot(msg) => write!(f, "snapshot error: {msg}"),
            Self::Export(msg) => write!(f, "export error: {msg}"),
            Self::Serialization(msg) => write!(f, "serialization error: {msg}"),
            Self::Server(msg) => write!(f, "server error: {msg}"),
            Self::SoundnessFailed { failed_checks } => {
                write!(f, "soundness suite failed ({failed_checks} check(s) failed)")
            }
        }
    }
}

impl std::error::Error for CliError {}
