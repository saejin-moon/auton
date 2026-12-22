//! Multi-seed counterfactual ablation matrix runner and Parquet summary writer.

use crate::args::{AblationFlags, AblationSelection, BatchArgs, GridSize, SeedList};
use crate::commands::build_profile_config;
use crate::error::CliError;
use crate::telemetry::format_hash_prefix;
use arrow_array::builder::{
    Float32Builder, Float64Builder, StringBuilder, UInt32Builder, UInt64Builder,
};
use arrow_array::RecordBatch;
use arrow_schema::{DataType, Field, Schema};
use auton_sim::{ExecutionBackend, SweepArchiveOpts, run_sweep_to_archive_opts};
use auton_translate::{ExportConfig, export_archive_to_parquet};
use parquet::arrow::ArrowWriter;
use parquet::basic::{Compression, ZstdLevel};
use parquet::file::properties::WriterProperties;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Row schema for `batch_summary.parquet` (25 columns, Zstd-compressed).
#[derive(Debug, Clone, PartialEq)]
pub struct BatchSummaryRow {
    pub scenario: String,
    pub seed: u64,
    pub size: u32,
    pub years: u32,
    pub runtime_secs: f64,
    pub start_population: u64,
    pub final_population: u64,
    pub min_population: u64,
    pub max_population: u64,
    pub total_births: u64,
    pub total_deaths: u64,
    pub total_migrations: u64,
    pub social_contacts: u64,
    pub signal_exchanges: u64,
    pub marks_scratched: u64,
    pub assemblies_created: u64,
    pub distinct_options_active: u64,
    pub mean_option_depth: f32,
    pub grammar_nodes_total: u64,
    pub lexicon_bindings_total: u64,
    pub mean_dialect_divergence: f32,
    pub mean_valence: f32,
    pub mean_attachment: f32,
    pub mean_fear: f32,
    pub state_hash_hex: String,
}

fn write_batch_summary_parquet(path: &Path, rows: &[BatchSummaryRow]) -> Result<(), CliError> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("scenario", DataType::Utf8, false),
        Field::new("seed", DataType::UInt64, false),
        Field::new("size", DataType::UInt32, false),
        Field::new("years", DataType::UInt32, false),
        Field::new("runtime_secs", DataType::Float64, false),
        Field::new("start_population", DataType::UInt64, false),
        Field::new("final_population", DataType::UInt64, false),
        Field::new("min_population", DataType::UInt64, false),
        Field::new("max_population", DataType::UInt64, false),
        Field::new("total_births", DataType::UInt64, false),
        Field::new("total_deaths", DataType::UInt64, false),
        Field::new("total_migrations", DataType::UInt64, false),
        Field::new("social_contacts", DataType::UInt64, false),
        Field::new("signal_exchanges", DataType::UInt64, false),
        Field::new("marks_scratched", DataType::UInt64, false),
        Field::new("assemblies_created", DataType::UInt64, false),
        Field::new("distinct_options_active", DataType::UInt64, false),
        Field::new("mean_option_depth", DataType::Float32, false),
        Field::new("grammar_nodes_total", DataType::UInt64, false),
        Field::new("lexicon_bindings_total", DataType::UInt64, false),
        Field::new("mean_dialect_divergence", DataType::Float32, false),
        Field::new("mean_valence", DataType::Float32, false),
        Field::new("mean_attachment", DataType::Float32, false),
        Field::new("mean_fear", DataType::Float32, false),
        Field::new("state_hash_hex", DataType::Utf8, false),
    ]));

    let mut scenario_b = StringBuilder::new();
    let mut seed_b = UInt64Builder::new();
    let mut size_b = UInt32Builder::new();
    let mut years_b = UInt32Builder::new();
    let mut runtime_b = Float64Builder::new();
    let mut start_pop_b = UInt64Builder::new();
    let mut final_pop_b = UInt64Builder::new();
    let mut min_pop_b = UInt64Builder::new();
    let mut max_pop_b = UInt64Builder::new();
    let mut births_b = UInt64Builder::new();
    let mut deaths_b = UInt64Builder::new();
    let mut migrations_b = UInt64Builder::new();
    let mut social_b = UInt64Builder::new();
    let mut signals_b = UInt64Builder::new();
    let mut marks_b = UInt64Builder::new();
    let mut asm_b = UInt64Builder::new();
    let mut opts_b = UInt64Builder::new();
    let mut depth_b = Float32Builder::new();
    let mut gram_b = UInt64Builder::new();
    let mut lex_b = UInt64Builder::new();
    let mut div_b = Float32Builder::new();
    let mut val_b = Float32Builder::new();
    let mut att_b = Float32Builder::new();
    let mut fear_b = Float32Builder::new();
    let mut hash_b = StringBuilder::new();

    for r in rows {
        scenario_b.append_value(&r.scenario);
        seed_b.append_value(r.seed);
        size_b.append_value(r.size);
        years_b.append_value(r.years);
        runtime_b.append_value(r.runtime_secs);
        start_pop_b.append_value(r.start_population);
        final_pop_b.append_value(r.final_population);
        min_pop_b.append_value(r.min_population);
        max_pop_b.append_value(r.max_population);
        births_b.append_value(r.total_births);
        deaths_b.append_value(r.total_deaths);
        migrations_b.append_value(r.total_migrations);
        social_b.append_value(r.social_contacts);
        signals_b.append_value(r.signal_exchanges);
        marks_b.append_value(r.marks_scratched);
        asm_b.append_value(r.assemblies_created);
        opts_b.append_value(r.distinct_options_active);
        depth_b.append_value(r.mean_option_depth);
        gram_b.append_value(r.grammar_nodes_total);
        lex_b.append_value(r.lexicon_bindings_total);
        div_b.append_value(r.mean_dialect_divergence);
        val_b.append_value(r.mean_valence);
        att_b.append_value(r.mean_attachment);
        fear_b.append_value(r.mean_fear);
        hash_b.append_value(&r.state_hash_hex);
    }

    let batch = RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(scenario_b.finish()),
            Arc::new(seed_b.finish()),
            Arc::new(size_b.finish()),
            Arc::new(years_b.finish()),
            Arc::new(runtime_b.finish()),
            Arc::new(start_pop_b.finish()),
            Arc::new(final_pop_b.finish()),
            Arc::new(min_pop_b.finish()),
            Arc::new(max_pop_b.finish()),
            Arc::new(births_b.finish()),
            Arc::new(deaths_b.finish()),
            Arc::new(migrations_b.finish()),
            Arc::new(social_b.finish()),
            Arc::new(signals_b.finish()),
            Arc::new(marks_b.finish()),
            Arc::new(asm_b.finish()),
            Arc::new(opts_b.finish()),
            Arc::new(depth_b.finish()),
            Arc::new(gram_b.finish()),
            Arc::new(lex_b.finish()),
            Arc::new(div_b.finish()),
            Arc::new(val_b.finish()),
            Arc::new(att_b.finish()),
            Arc::new(fear_b.finish()),
            Arc::new(hash_b.finish()),
        ],
    )
    .map_err(|e| CliError::Export(format!("failed to build batch summary RecordBatch: {e}")))?;

    let zstd_level = ZstdLevel::try_new(3)
        .map_err(|e| CliError::Export(format!("invalid zstd level: {e}")))?;
    let props = WriterProperties::builder()
        .set_compression(Compression::ZSTD(zstd_level))
        .build();

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = path.with_extension(format!("parquet.tmp.{}.{nanos}", std::process::id()));

    let write_res: Result<(), CliError> = (|| {
        let mut file = File::create(&tmp_path).map_err(|e| CliError::Export(format!(
            "failed to create temp file {}: {e}",
            tmp_path.display()
        )))?;
        let mut writer = ArrowWriter::try_new(&mut file, schema, Some(props))
            .map_err(|e| CliError::Export(format!("failed to create parquet writer: {e}")))?;
        writer
            .write(&batch)
            .map_err(|e| CliError::Export(format!("failed to write batch summary: {e}")))?;
        writer
            .close()
            .map_err(|e| CliError::Export(format!("failed to finish parquet writer: {e}")))?;
        file.flush()
            .map_err(|e| CliError::Export(format!("failed to flush temp file: {e}")))?;
        file.sync_all()
            .map_err(|e| CliError::Export(format!("failed to sync temp file: {e}")))?;
        drop(file);
        fs::rename(&tmp_path, path).map_err(|e| CliError::Export(format!(
            "failed to rename {} -> {}: {e}",
            tmp_path.display(),
            path.display()
        )))?;
        Ok(())
    })();

    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_res
}

pub(crate) fn run_batch(
    args: BatchArgs,
    ablations: AblationFlags,
    no_chronicle_db: bool,
) -> Result<(), CliError> {
    let size = GridSize::try_new(args.size)?;
    let seeds = SeedList::parse(&args.seeds)?;
    let scenarios = AblationSelection::parse(&args.ablations)?;
    fs::create_dir_all(&args.out_dir).map_err(|e| CliError::Io {
        context: format!("create batch output directory {}", args.out_dir.display()),
        message: e.to_string(),
    })?;

    let total = scenarios.0.len() * seeds.0.len();
    println!(
        "Batch matrix: {} scenario(s) x {} seed(s) = {total} run(s) | size={}x{} years={} agents={}",
        scenarios.0.len(),
        seeds.0.len(),
        size.get(),
        size.get(),
        args.years,
        args.agents,
    );

    let mut rows = Vec::with_capacity(total);
    let mut idx = 0usize;
    for &scenario in &scenarios.0 {
        for &seed in &seeds.0 {
            idx += 1;
            let scenario_name = scenario.as_str();
            let archive_path = args
                .out_dir
                .join(format!("{scenario_name}_seed{seed}.sqlite"));
            let cfg = build_profile_config(
                args.profile,
                seed,
                size,
                no_chronicle_db,
                ablations.with_scenario(scenario),
            );
            let run_start = Instant::now();
            let metrics = run_sweep_to_archive_opts(
                cfg,
                args.years,
                args.agents as usize,
                true,
                &archive_path,
                SweepArchiveOpts {
                    checkpoint_every_ticks: 0,
                    resume: false,
                    iframe_interval: auton_sim::DEFAULT_IFRAME_INTERVAL,
                    backend: ExecutionBackend::Cpu,
                },
                |_, _| {},
            )
            .map_err(|e| CliError::Archive(e.to_string()))?;
            let runtime_secs = run_start.elapsed().as_secs_f64();

            if args.parquet {
                let pq_dir = args
                    .out_dir
                    .join(format!("{scenario_name}_seed{seed}_parquet"));
                export_archive_to_parquet(
                    &archive_path,
                    &pq_dir,
                    ExportConfig {
                        include_provenance: args.include_provenance,
                        ..ExportConfig::default()
                    },
                )
                .map_err(|e| CliError::Export(e.to_string()))?;
            }

            println!(
                "[{idx}/{total}] {scenario_name} seed={seed} in {runtime_secs:.2}s | pop={} -> {} hash={}",
                metrics.start_population,
                metrics.end_population,
                format_hash_prefix(&metrics.state_hash_hex, 12),
            );

            rows.push(BatchSummaryRow {
                scenario: scenario_name.to_string(),
                seed,
                size: size.get(),
                years: args.years,
                runtime_secs,
                start_population: metrics.start_population as u64,
                final_population: metrics.end_population as u64,
                min_population: metrics.min_population as u64,
                max_population: metrics.max_population as u64,
                total_births: metrics.total_births,
                total_deaths: metrics.total_deaths,
                total_migrations: metrics.total_migrations,
                social_contacts: metrics.social_contacts,
                signal_exchanges: metrics.signal_exchanges,
                marks_scratched: metrics.marks_scratched,
                assemblies_created: metrics.assemblies_created,
                distinct_options_active: metrics.distinct_options_active as u64,
                mean_option_depth: metrics.mean_option_depth,
                grammar_nodes_total: metrics.grammar_nodes_total as u64,
                lexicon_bindings_total: metrics.lexicon_bindings_total as u64,
                mean_dialect_divergence: metrics.mean_dialect_divergence,
                mean_valence: metrics.mean_valence,
                mean_attachment: metrics.mean_attachment,
                mean_fear: metrics.mean_fear,
                state_hash_hex: metrics.state_hash_hex,
            });
        }
    }

    let summary_path = args.out_dir.join("batch_summary.parquet");
    write_batch_summary_parquet(&summary_path, &rows)?;
    println!(
        "Wrote {} ({} row(s))",
        summary_path.display(),
        rows.len()
    );
    Ok(())
}
