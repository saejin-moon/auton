//! `auton` CLI binary (`auton-cli`).
//!
//! Clean-slate implementation adhering to `specs/auton-cli/SPEC.md`:
//! typed CLI enums, validated newtypes, deterministic error-to-exit-code mapping,
//! atomic summary writes, safe hash prefix formatting, and zero `unsafe` code.

mod args;
mod batch;
mod commands;
mod error;
mod telemetry;

pub use args::{
    AblationFlags, AblationScenario, AblationSelection, BackendArg, BatchArgs, Cli, Command,
    ExportArgs, GridSize, ProfileArg, ProfileArgs, SeedList, SoundnessArgs, SweepArgs,
    SynopsisArgs, ThreadPolicy, ViewArgs, WorldgenArgs,
};
pub use batch::BatchSummaryRow;
pub use error::{CliError, ExitCode};
pub use telemetry::format_hash_prefix;

use clap::Parser;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Executes the parsed CLI contract and returns a typed result.
pub fn run(cli: Cli) -> Result<(), CliError> {
    let uses_rayon = matches!(
        cli.command,
        Command::Worldgen(_)
            | Command::Sweep(_)
            | Command::Soundness(_)
            | Command::Profile(_)
            | Command::Batch(_)
    );
    if uses_rayon {
        ThreadPolicy::resolve(cli.threads).init_global()?;
    }

    match cli.command {
        Command::Info => {
            commands::run_info();
            Ok(())
        }
        Command::Worldgen(args) => commands::run_worldgen(args, cli.ablations),
        Command::Sweep(args) => commands::run_sweep(args, cli.ablations, cli.no_chronicle_db),
        Command::View(args) => commands::run_view(args),
        Command::Soundness(args) => commands::run_soundness(args),
        Command::Synopsis(args) => commands::run_synopsis(args),
        Command::Profile(args) => commands::run_profile(args, cli.ablations, cli.no_chronicle_db),
        Command::Export(args) => commands::run_export(args),
        Command::Batch(args) => batch::run_batch(args, cli.ablations, cli.no_chronicle_db),
    }
}

fn main() {
    let cli = Cli::parse();
    if let Err(err) = run(cli) {
        eprintln!("error: {err}");
        std::process::exit(err.exit_code() as i32);
    }
}
