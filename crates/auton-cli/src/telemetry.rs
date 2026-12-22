//! Telemetry formatting, safe hash truncation, and archive size helpers.

use crate::args::GridSize;
use crate::error::CliError;
use auton_sim::{WorldMetrics, YearlySummary};
use std::fs;
use std::path::{Path, PathBuf};

/// Formats a short safe prefix of a hex state hash without panicking on short strings
/// or non-ASCII UTF-8 boundaries.
pub fn format_hash_prefix(hex: &str, chars: usize) -> &str {
    if chars == 0 {
        return "";
    }
    match hex.char_indices().nth(chars) {
        Some((idx, _)) => &hex[..idx],
        None => hex,
    }
}

pub(crate) fn archive_total_kb(archive_path: &Path) -> Result<u64, CliError> {
    let main_bytes = fs::metadata(archive_path)
        .map_err(|e| CliError::Io {
            context: format!("stat {}", archive_path.display()),
            message: e.to_string(),
        })?
        .len();
    let wal_path = PathBuf::from(format!("{}-wal", archive_path.display()));
    let wal_bytes = match fs::metadata(&wal_path) {
        Ok(m) => m.len(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
        Err(e) => {
            return Err(CliError::Io {
                context: format!("stat {}", wal_path.display()),
                message: e.to_string(),
            });
        }
    };
    Ok((main_bytes.saturating_add(wal_bytes)) / 1024)
}

pub(crate) fn print_yearly_telemetry(year: u32, s: &YearlySummary, suffix: &str) {
    println!(
        "[Y{year:03}] t={} pop={} b={} d={} mig={} chunks={} asm={} (max_n={}) Tmax={:.1}C Imax={:.2}A Zmax={:.1}m path={:.3} opts={} depth={:.2} gram={} lex={} div={:.3} val={:.2} att={:.2} fear={:.2}{suffix}",
        s.tick,
        s.population,
        s.total_births,
        s.total_deaths,
        s.total_migrations,
        s.active_chunks,
        s.live_assemblies,
        s.max_assembly_nodes,
        s.max_temp_c,
        s.max_current_a,
        s.max_altitude_m,
        s.peak_pathogen_load,
        s.distinct_options_active,
        s.mean_option_depth,
        s.grammar_nodes_total,
        s.lexicon_bindings_total,
        s.mean_dialect_divergence,
        s.mean_valence,
        s.mean_attachment,
        s.mean_fear,
    );
}

pub(crate) fn print_sweep_summary(
    size: GridSize,
    years: u32,
    elapsed_secs: f64,
    m: &WorldMetrics,
) {
    println!(
        "Sweep {}x{} ({years} yr) in {elapsed_secs:.2}s | pop: {} -> {} (min={}, max={}) | b={} d={} mig={} chunks={}",
        size.get(),
        size.get(),
        m.start_population,
        m.end_population,
        m.min_population,
        m.max_population,
        m.total_births,
        m.total_deaths,
        m.total_migrations,
        m.active_chunks,
    );
    println!(
        "Physics/Ecology: asm_created={} live_asm={} max_nodes={} Tmax={:.1}C Imax={:.2}A Zmax={:.1}m path={:.3} em_pulses={}",
        m.assemblies_created,
        m.live_assemblies,
        m.max_assembly_nodes,
        m.max_temp_c,
        m.max_current_a,
        m.max_altitude_m,
        m.peak_pathogen_load,
        m.em_pulses_emitted,
    );
    println!(
        "Motor/Symbols: social={} prov={} impulse={} sig={} scent={} marks={} (active={}) dig={}",
        m.social_contacts,
        m.provisions,
        m.force_impulses,
        m.signal_exchanges,
        m.scent_emissions,
        m.marks_scratched,
        m.active_marks,
        m.excavations,
    );
    println!(
        "EvoMind/Culture: opts={} depth={:.2} gram={} lex={} div={:.3} val={:.2} att={:.2} fear={:.2} hash={}",
        m.distinct_options_active,
        m.mean_option_depth,
        m.grammar_nodes_total,
        m.lexicon_bindings_total,
        m.mean_dialect_divergence,
        m.mean_valence,
        m.mean_attachment,
        m.mean_fear,
        format_hash_prefix(&m.state_hash_hex, 12),
    );
}
