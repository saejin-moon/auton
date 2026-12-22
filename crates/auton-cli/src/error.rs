//! cli/runtime errors and process exit codes

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ExitCode {
    Success = 0,
    RuntimeError = 1,
    UsageError = 2,
}

/// typed cli errors mapped to [`ExitCode`]
#[derive(Debug)]
pub enum CliError {
    /// maps to `ExitCode::UsageError`
    Usage(String),
    Io { context: String, message: String },
    ThreadPool(String),
    Simulation(String),
    Archive(String),
    Snapshot(String),
    Export(String),
    Serialization(String),
    Server(String),
    SoundnessFailed { failed_checks: usize },
}

impl CliError {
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
