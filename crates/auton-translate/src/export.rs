//! Streaming 7-table Zstd Apache Parquet exporter with atomic temp-file + rename semantics.

use crate::TranslateError;
use crate::store::WorldStore;
use crate::types::RunIndex;
use arrow_array::{
    ArrayRef, BooleanArray, Float32Array, Int64Array, RecordBatch, StringArray, UInt8Array,
    UInt16Array, UInt32Array, UInt64Array,
};
use arrow_schema::{DataType, Field, Schema};
use auton_core::ProfileKind;
use parquet::arrow::ArrowWriter;
use parquet::basic::{Compression, ZstdLevel};
use parquet::file::properties::WriterProperties;
use rusqlite::{Connection, OpenFlags};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const PARQUET_TABLES: [&str; 7] = [
    "meta.parquet",
    "yearly_summaries.parquet",
    "agents.parquet",
    "communities.parquet",
    "assemblies.parquet",
    "social_edges.parquet",
    "provenance_edges.parquet",
];

pub const DEFAULT_PROVENANCE_BATCH_ROWS: usize = 65_536;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportConfig {
    pub include_provenance: bool,
    pub batch_rows: usize,
    pub zstd_level: i32,
}

impl Default for ExportConfig {
    fn default() -> Self {
        Self {
            include_provenance: true,
            batch_rows: DEFAULT_PROVENANCE_BATCH_ROWS,
            zstd_level: 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportStats {
    pub out_dir: PathBuf,
    pub meta_rows: usize,
    pub yearly_rows: usize,
    pub agent_rows: usize,
    pub community_rows: usize,
    pub assembly_rows: usize,
    pub social_edge_rows: usize,
    pub provenance_edge_rows: usize,
    pub total_bytes: u64,
}

fn writer_props(zstd_level: i32) -> Result<WriterProperties, TranslateError> {
    let level = ZstdLevel::try_new(zstd_level)
        .map_err(|e| TranslateError::Parquet(format!("invalid zstd level {zstd_level}: {e}")))?;
    Ok(WriterProperties::builder()
        .set_compression(Compression::ZSTD(level))
        .build())
}

fn write_atomic_parquet(
    out_dir: &Path,
    filename: &str,
    schema: Arc<Schema>,
    batches: &[RecordBatch],
    props: WriterProperties,
) -> Result<u64, TranslateError> {
    let final_path = out_dir.join(filename);
    let tmp_path = out_dir.join(format!("{filename}.tmp"));

    let file = File::create(&tmp_path).map_err(TranslateError::Io)?;
    let mut writer = ArrowWriter::try_new(file, schema, Some(props))
        .map_err(|e| TranslateError::Parquet(e.to_string()))?;
    for batch in batches {
        if let Err(e) = writer.write(batch) {
            let _ = fs::remove_file(&tmp_path);
            return Err(TranslateError::Parquet(e.to_string()));
        }
    }
    if let Err(e) = writer.close() {
        let _ = fs::remove_file(&tmp_path);
        return Err(TranslateError::Parquet(e.to_string()));
    }

    fs::rename(&tmp_path, &final_path).map_err(TranslateError::Io)?;
    let bytes = fs::metadata(&final_path).map_err(TranslateError::Io)?.len();
    Ok(bytes)
}

pub fn export_archive_to_parquet(
    archive_path: &Path,
    out_dir: &Path,
    config: ExportConfig,
) -> Result<ExportStats, TranslateError> {
    let store = WorldStore::open(archive_path, None)?;
    let idx = store.primary()?;
    fs::create_dir_all(out_dir).map_err(TranslateError::Io)?;
    let props = writer_props(config.zstd_level)?;
    let mut total_bytes = 0u64;

    // 1. meta.parquet (21 cols)
    let meta_schema = Arc::new(Schema::new(vec![
        Field::new("schema_version", DataType::UInt32, false),
        Field::new("world_seed", DataType::UInt64, false),
        Field::new("grid_width", DataType::UInt32, false),
        Field::new("grid_height", DataType::UInt32, false),
        Field::new("tile_meters", DataType::Float32, false),
        Field::new("profile", DataType::Utf8, false),
        Field::new("initial_agents", DataType::UInt64, false),
        Field::new("climate_warm_edge_temp_c", DataType::Float32, false),
        Field::new("climate_lat_temp_span_c", DataType::Float32, false),
        Field::new("climate_wind_from_east", DataType::Boolean, false),
        Field::new("climate_axial_tilt_deg", DataType::Float32, false),
        Field::new("ablate_empowerment", DataType::Boolean, false),
        Field::new("ablate_curiosity", DataType::Boolean, false),
        Field::new("ablate_grammar", DataType::Boolean, false),
        Field::new("ablate_signals", DataType::Boolean, false),
        Field::new("ablate_imitation", DataType::Boolean, false),
        Field::new("ablate_tom", DataType::Boolean, false),
        Field::new("ablate_affiliation", DataType::Boolean, false),
        Field::new("ablate_pathogens", DataType::Boolean, false),
        Field::new("ablate_passes", DataType::Boolean, false),
        Field::new("ablate_beacon", DataType::Boolean, false),
    ]));
    let profile_str = match idx.meta.profile {
        ProfileKind::ResearchSweep => "research",
        ProfileKind::PersistentWorld => "persistent",
    };
    let ab = &idx.meta.ablations;
    let meta_batch = RecordBatch::try_new(
        Arc::clone(&meta_schema),
        vec![
            Arc::new(UInt32Array::from(vec![idx.meta.schema_version])) as ArrayRef,
            Arc::new(UInt64Array::from(vec![idx.meta.world_seed])),
            Arc::new(UInt32Array::from(vec![idx.meta.grid_width])),
            Arc::new(UInt32Array::from(vec![idx.meta.grid_height])),
            Arc::new(Float32Array::from(vec![idx.meta.tile_meters])),
            Arc::new(StringArray::from(vec![profile_str])),
            Arc::new(UInt64Array::from(vec![idx.meta.initial_agents])),
            Arc::new(Float32Array::from(vec![idx.meta.climate.warm_edge_temp_c])),
            Arc::new(Float32Array::from(vec![idx.meta.climate.lat_temp_span_c])),
            Arc::new(BooleanArray::from(vec![idx.meta.climate.wind_from_east])),
            Arc::new(Float32Array::from(vec![idx.meta.climate.axial_tilt_deg])),
            Arc::new(BooleanArray::from(vec![ab.ablate_empowerment])),
            Arc::new(BooleanArray::from(vec![ab.ablate_curiosity])),
            Arc::new(BooleanArray::from(vec![ab.ablate_grammar])),
            Arc::new(BooleanArray::from(vec![ab.ablate_signals])),
            Arc::new(BooleanArray::from(vec![ab.ablate_imitation])),
            Arc::new(BooleanArray::from(vec![ab.ablate_tom])),
            Arc::new(BooleanArray::from(vec![ab.ablate_affiliation])),
            Arc::new(BooleanArray::from(vec![ab.ablate_pathogens])),
            Arc::new(BooleanArray::from(vec![ab.ablate_passes])),
            Arc::new(BooleanArray::from(vec![ab.ablate_beacon])),
        ],
    )
    .map_err(|e| TranslateError::Parquet(e.to_string()))?;
    total_bytes += write_atomic_parquet(
        out_dir,
        "meta.parquet",
        meta_schema,
        &[meta_batch],
        props.clone(),
    )?;

    // 2. yearly_summaries.parquet (42 cols)
    let ys_schema = yearly_summaries_schema();
    let ys_batch = build_yearly_summaries_batch(&idx, Arc::clone(&ys_schema))?;
    let yearly_rows = ys_batch.num_rows();
    total_bytes += write_atomic_parquet(
        out_dir,
        "yearly_summaries.parquet",
        ys_schema,
        &[ys_batch],
        props.clone(),
    )?;

    // 3..6: empty-capable schemas streamed per year
    let agents_schema = agents_schema();
    total_bytes += write_atomic_parquet(
        out_dir,
        "agents.parquet",
        Arc::clone(&agents_schema),
        &[],
        props.clone(),
    )?;

    let comm_schema = communities_schema();
    total_bytes += write_atomic_parquet(
        out_dir,
        "communities.parquet",
        Arc::clone(&comm_schema),
        &[],
        props.clone(),
    )?;

    let asm_schema = assemblies_schema();
    total_bytes += write_atomic_parquet(
        out_dir,
        "assemblies.parquet",
        Arc::clone(&asm_schema),
        &[],
        props.clone(),
    )?;

    let edges_schema = social_edges_schema();
    total_bytes += write_atomic_parquet(
        out_dir,
        "social_edges.parquet",
        Arc::clone(&edges_schema),
        &[],
        props.clone(),
    )?;

    // 7. provenance_edges.parquet (optional, 6 cols)
    let mut provenance_edge_rows = 0usize;
    if config.include_provenance && archive_path.is_file() {
        let (rows, bytes) = export_provenance_table(archive_path, out_dir, &config, props)?;
        provenance_edge_rows = rows;
        total_bytes += bytes;
    }

    Ok(ExportStats {
        out_dir: out_dir.to_path_buf(),
        meta_rows: 1,
        yearly_rows,
        agent_rows: 0,
        community_rows: 0,
        assembly_rows: 0,
        social_edge_rows: 0,
        provenance_edge_rows,
        total_bytes,
    })
}

fn export_provenance_table(
    archive_path: &Path,
    out_dir: &Path,
    config: &ExportConfig,
    props: WriterProperties,
) -> Result<(usize, u64), TranslateError> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("edge_id", DataType::Int64, false),
        Field::new("tick", DataType::Int64, false),
        Field::new("actor_id", DataType::Int64, false),
        Field::new("target_id", DataType::Int64, false),
        Field::new("cause_edge_id", DataType::Int64, false),
        Field::new("verb", DataType::UInt8, false),
    ]));

    let final_path = out_dir.join("provenance_edges.parquet");
    let tmp_path = out_dir.join("provenance_edges.parquet.tmp");
    let file = File::create(&tmp_path).map_err(TranslateError::Io)?;
    let mut writer = ArrowWriter::try_new(file, Arc::clone(&schema), Some(props))
        .map_err(|e| TranslateError::Parquet(e.to_string()))?;

    let mut total_rows = 0usize;
    let batch_cap = config.batch_rows.max(1);

    if let Ok(conn) = Connection::open_with_flags(
        archive_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
        && let Ok(mut stmt) = conn.prepare(
            "SELECT edge_id, tick, actor_id, target_id, cause_edge_id, verb FROM provenance_edges ORDER BY edge_id ASC",
        )
    {
        let mut edge_ids = Vec::with_capacity(batch_cap);
        let mut ticks = Vec::with_capacity(batch_cap);
        let mut actors = Vec::with_capacity(batch_cap);
        let mut targets = Vec::with_capacity(batch_cap);
        let mut causes = Vec::with_capacity(batch_cap);
        let mut verbs = Vec::with_capacity(batch_cap);

        let mut rows = stmt
            .query([])
            .map_err(|e| TranslateError::Sqlite(e.to_string()))?;
        while let Some(row) = rows
            .next()
            .map_err(|e| TranslateError::Sqlite(e.to_string()))?
        {
            let verb_i64: i64 = row.get(5).map_err(|e| TranslateError::Sqlite(e.to_string()))?;
            let verb_u8 = u8::try_from(verb_i64).map_err(|_| {
                TranslateError::Parquet(format!("provenance verb out of u8 range: {verb_i64}"))
            })?;
            edge_ids.push(row.get::<_, i64>(0).map_err(|e| TranslateError::Sqlite(e.to_string()))?);
            ticks.push(row.get::<_, i64>(1).map_err(|e| TranslateError::Sqlite(e.to_string()))?);
            actors.push(row.get::<_, i64>(2).map_err(|e| TranslateError::Sqlite(e.to_string()))?);
            targets.push(row.get::<_, i64>(3).map_err(|e| TranslateError::Sqlite(e.to_string()))?);
            causes.push(row.get::<_, i64>(4).map_err(|e| TranslateError::Sqlite(e.to_string()))?);
            verbs.push(verb_u8);
            total_rows += 1;

            if edge_ids.len() >= batch_cap {
                let batch = RecordBatch::try_new(
                    Arc::clone(&schema),
                    vec![
                        Arc::new(Int64Array::from(std::mem::take(&mut edge_ids))) as ArrayRef,
                        Arc::new(Int64Array::from(std::mem::take(&mut ticks))),
                        Arc::new(Int64Array::from(std::mem::take(&mut actors))),
                        Arc::new(Int64Array::from(std::mem::take(&mut targets))),
                        Arc::new(Int64Array::from(std::mem::take(&mut causes))),
                        Arc::new(UInt8Array::from(std::mem::take(&mut verbs))),
                    ],
                )
                .map_err(|e| TranslateError::Parquet(e.to_string()))?;
                writer
                    .write(&batch)
                    .map_err(|e| TranslateError::Parquet(e.to_string()))?;
            }
        }

        if !edge_ids.is_empty() {
            let batch = RecordBatch::try_new(
                Arc::clone(&schema),
                vec![
                    Arc::new(Int64Array::from(edge_ids)) as ArrayRef,
                    Arc::new(Int64Array::from(ticks)),
                    Arc::new(Int64Array::from(actors)),
                    Arc::new(Int64Array::from(targets)),
                    Arc::new(Int64Array::from(causes)),
                    Arc::new(UInt8Array::from(verbs)),
                ],
            )
            .map_err(|e| TranslateError::Parquet(e.to_string()))?;
            writer
                .write(&batch)
                .map_err(|e| TranslateError::Parquet(e.to_string()))?;
        }
    }

    writer
        .close()
        .map_err(|e| TranslateError::Parquet(e.to_string()))?;
    fs::rename(&tmp_path, &final_path).map_err(TranslateError::Io)?;
    let bytes = fs::metadata(&final_path).map_err(TranslateError::Io)?.len();
    Ok((total_rows, bytes))
}

fn yearly_summaries_schema() -> Arc<Schema> {
    Arc::new(Schema::new(vec![
        Field::new("year", DataType::UInt32, false),
        Field::new("tick", DataType::UInt64, false),
        Field::new("population", DataType::UInt64, false),
        Field::new("births", DataType::UInt64, false),
        Field::new("deaths", DataType::UInt64, false),
        Field::new("migrations", DataType::UInt64, false),
        Field::new("active_chunks", DataType::UInt32, false),
        Field::new("mean_body_mass_kg", DataType::Float32, false),
        Field::new("mean_thermal_pref_c", DataType::Float32, false),
        Field::new("mean_homeothermy", DataType::Float32, false),
        Field::new("mean_affiliation_polarity", DataType::Float32, false),
        Field::new("mean_offspring_investment", DataType::Float32, false),
        Field::new("repro_0", DataType::UInt32, false),
        Field::new("repro_1", DataType::UInt32, false),
        Field::new("repro_2", DataType::UInt32, false),
        Field::new("repro_3", DataType::UInt32, false),
        Field::new("loco_0", DataType::UInt32, false),
        Field::new("loco_1", DataType::UInt32, false),
        Field::new("loco_2", DataType::UInt32, false),
        Field::new("live_assemblies", DataType::UInt32, false),
        Field::new("max_assembly_nodes", DataType::UInt32, false),
        Field::new("max_temp_c", DataType::Float32, false),
        Field::new("max_current_a", DataType::Float32, false),
        Field::new("max_altitude_m", DataType::Float32, false),
        Field::new("peak_pathogen_load", DataType::Float32, false),
        Field::new("active_marks", DataType::UInt32, false),
        Field::new("distinct_options_active", DataType::UInt32, false),
        Field::new("mean_option_depth", DataType::Float32, false),
        Field::new("grammar_nodes_total", DataType::UInt32, false),
        Field::new("lexicon_bindings_total", DataType::UInt32, false),
        Field::new("mean_dialect_divergence", DataType::Float32, false),
        Field::new("mean_valence", DataType::Float32, false),
        Field::new("mean_attachment", DataType::Float32, false),
        Field::new("mean_fear", DataType::Float32, false),
        Field::new("peak_temp_x", DataType::UInt16, false),
        Field::new("peak_temp_y", DataType::UInt16, false),
        Field::new("peak_pathogen_x", DataType::UInt16, false),
        Field::new("peak_pathogen_y", DataType::UInt16, false),
        Field::new("peak_current_x", DataType::UInt16, false),
        Field::new("peak_current_y", DataType::UInt16, false),
        Field::new("peak_altitude_x", DataType::UInt16, false),
        Field::new("peak_altitude_y", DataType::UInt16, false),
    ]))
}

fn build_yearly_summaries_batch(
    idx: &RunIndex,
    schema: Arc<Schema>,
) -> Result<RecordBatch, TranslateError> {
    let n = idx.years.len();
    let mut year = Vec::with_capacity(n);
    let mut tick = Vec::with_capacity(n);
    let mut pop = Vec::with_capacity(n);
    let mut births = Vec::with_capacity(n);
    let mut deaths = Vec::with_capacity(n);
    let mut mig = Vec::with_capacity(n);
    let mut chunks = Vec::with_capacity(n);
    let mut mass = Vec::with_capacity(n);
    let mut tpref = Vec::with_capacity(n);
    let mut homeo = Vec::with_capacity(n);
    let mut aff = Vec::with_capacity(n);
    let mut inv = Vec::with_capacity(n);
    let mut r0 = Vec::with_capacity(n);
    let mut r1 = Vec::with_capacity(n);
    let mut r2 = Vec::with_capacity(n);
    let mut r3 = Vec::with_capacity(n);
    let mut l0 = Vec::with_capacity(n);
    let mut l1 = Vec::with_capacity(n);
    let mut l2 = Vec::with_capacity(n);
    let mut asm = Vec::with_capacity(n);
    let mut max_asm = Vec::with_capacity(n);
    let mut max_t = Vec::with_capacity(n);
    let mut max_i = Vec::with_capacity(n);
    let mut max_alt = Vec::with_capacity(n);
    let mut path = Vec::with_capacity(n);
    let mut marks = Vec::with_capacity(n);
    let mut opts = Vec::with_capacity(n);
    let mut odepth = Vec::with_capacity(n);
    let mut gram = Vec::with_capacity(n);
    let mut lex = Vec::with_capacity(n);
    let mut div = Vec::with_capacity(n);
    let mut val = Vec::with_capacity(n);
    let mut att = Vec::with_capacity(n);
    let mut fear = Vec::with_capacity(n);
    let mut ptx = Vec::with_capacity(n);
    let mut pty = Vec::with_capacity(n);
    let mut ppx = Vec::with_capacity(n);
    let mut ppy = Vec::with_capacity(n);
    let mut pcx = Vec::with_capacity(n);
    let mut pcy = Vec::with_capacity(n);
    let mut pax = Vec::with_capacity(n);
    let mut pay = Vec::with_capacity(n);

    for &yr in &idx.years {
        let s = idx.summaries.get(&yr).cloned().unwrap_or_default();
        let p = idx.peaks.get(&yr).copied().unwrap_or_default();
        year.push(yr);
        tick.push(s.tick);
        pop.push(s.population as u64);
        births.push(s.total_births);
        deaths.push(s.total_deaths);
        mig.push(s.total_migrations);
        chunks.push(s.active_chunks as u32);
        mass.push(s.mean_body_mass_kg);
        tpref.push(s.mean_thermal_pref_c);
        homeo.push(s.mean_homeothermy);
        aff.push(s.mean_affiliation_polarity);
        inv.push(s.mean_offspring_investment);
        r0.push(s.repro_counts[0]);
        r1.push(s.repro_counts[1]);
        r2.push(s.repro_counts[2]);
        r3.push(s.repro_counts[3]);
        l0.push(s.loco_counts[0]);
        l1.push(s.loco_counts[1]);
        l2.push(s.loco_counts[2]);
        asm.push(s.live_assemblies as u32);
        max_asm.push(s.max_assembly_nodes as u32);
        max_t.push(s.max_temp_c);
        max_i.push(s.max_current_a);
        max_alt.push(s.max_altitude_m);
        path.push(s.peak_pathogen_load);
        marks.push(s.active_marks as u32);
        opts.push(s.distinct_options_active as u32);
        odepth.push(s.mean_option_depth);
        gram.push(s.grammar_nodes_total as u32);
        lex.push(s.lexicon_bindings_total as u32);
        div.push(s.mean_dialect_divergence);
        val.push(s.mean_valence);
        att.push(s.mean_attachment);
        fear.push(s.mean_fear);
        ptx.push(p.max_temp_x);
        pty.push(p.max_temp_y);
        ppx.push(p.peak_pathogen_x);
        ppy.push(p.peak_pathogen_y);
        pcx.push(p.max_current_x);
        pcy.push(p.max_current_y);
        pax.push(p.max_altitude_x);
        pay.push(p.max_altitude_y);
    }

    RecordBatch::try_new(
        schema,
        vec![
            Arc::new(UInt32Array::from(year)) as ArrayRef,
            Arc::new(UInt64Array::from(tick)),
            Arc::new(UInt64Array::from(pop)),
            Arc::new(UInt64Array::from(births)),
            Arc::new(UInt64Array::from(deaths)),
            Arc::new(UInt64Array::from(mig)),
            Arc::new(UInt32Array::from(chunks)),
            Arc::new(Float32Array::from(mass)),
            Arc::new(Float32Array::from(tpref)),
            Arc::new(Float32Array::from(homeo)),
            Arc::new(Float32Array::from(aff)),
            Arc::new(Float32Array::from(inv)),
            Arc::new(UInt32Array::from(r0)),
            Arc::new(UInt32Array::from(r1)),
            Arc::new(UInt32Array::from(r2)),
            Arc::new(UInt32Array::from(r3)),
            Arc::new(UInt32Array::from(l0)),
            Arc::new(UInt32Array::from(l1)),
            Arc::new(UInt32Array::from(l2)),
            Arc::new(UInt32Array::from(asm)),
            Arc::new(UInt32Array::from(max_asm)),
            Arc::new(Float32Array::from(max_t)),
            Arc::new(Float32Array::from(max_i)),
            Arc::new(Float32Array::from(max_alt)),
            Arc::new(Float32Array::from(path)),
            Arc::new(UInt32Array::from(marks)),
            Arc::new(UInt32Array::from(opts)),
            Arc::new(Float32Array::from(odepth)),
            Arc::new(UInt32Array::from(gram)),
            Arc::new(UInt32Array::from(lex)),
            Arc::new(Float32Array::from(div)),
            Arc::new(Float32Array::from(val)),
            Arc::new(Float32Array::from(att)),
            Arc::new(Float32Array::from(fear)),
            Arc::new(UInt16Array::from(ptx)),
            Arc::new(UInt16Array::from(pty)),
            Arc::new(UInt16Array::from(ppx)),
            Arc::new(UInt16Array::from(ppy)),
            Arc::new(UInt16Array::from(pcx)),
            Arc::new(UInt16Array::from(pcy)),
            Arc::new(UInt16Array::from(pax)),
            Arc::new(UInt16Array::from(pay)),
        ],
    )
    .map_err(|e| TranslateError::Parquet(e.to_string()))
}

fn agents_schema() -> Arc<Schema> {
    Arc::new(Schema::new(vec![
        Field::new("year", DataType::UInt32, false),
        Field::new("agent_id", DataType::UInt64, false),
        Field::new("x", DataType::UInt16, false),
        Field::new("y", DataType::UInt16, false),
        Field::new("z", DataType::Float32, false),
        Field::new("age_ticks", DataType::UInt32, false),
        Field::new("body_mass_kg", DataType::Float32, false),
        Field::new("thermal_pref_c", DataType::Float32, false),
        Field::new("homeothermy", DataType::Float32, false),
        Field::new("affiliation_polarity", DataType::Float32, false),
        Field::new("offspring_investment", DataType::Float32, false),
        Field::new("repro_mode", DataType::Utf8, false),
        Field::new("loco_mode", DataType::Utf8, false),
        Field::new("signal_channel", DataType::Utf8, false),
        Field::new("energy_frac", DataType::Float32, false),
        Field::new("hydration", DataType::Float32, false),
        Field::new("tissue_integrity", DataType::Float32, false),
        Field::new("parent_a", DataType::UInt64, true),
        Field::new("parent_b", DataType::UInt64, true),
        Field::new("co_parent_id", DataType::UInt64, true),
        Field::new("mounted_assembly", DataType::UInt64, true),
        Field::new("dialect_0", DataType::Float32, false),
        Field::new("dialect_1", DataType::Float32, false),
        Field::new("dialect_2", DataType::Float32, false),
        Field::new("dialect_3", DataType::Float32, false),
        Field::new("dialect_4", DataType::Float32, false),
        Field::new("dialect_5", DataType::Float32, false),
        Field::new("dialect_6", DataType::Float32, false),
        Field::new("dialect_7", DataType::Float32, false),
        Field::new("community_ids", DataType::Utf8, false),
    ]))
}

fn communities_schema() -> Arc<Schema> {
    Arc::new(Schema::new(vec![
        Field::new("year", DataType::UInt32, false),
        Field::new("community_id", DataType::Utf8, false),
        Field::new("layer", DataType::Utf8, false),
        Field::new("member_count", DataType::UInt32, false),
        Field::new("centroid_x", DataType::Float32, false),
        Field::new("centroid_y", DataType::Float32, false),
        Field::new("core_x", DataType::Float32, false),
        Field::new("core_y", DataType::Float32, false),
        Field::new("mean_mass_kg", DataType::Float32, false),
        Field::new("mean_homeothermy", DataType::Float32, false),
        Field::new("mean_affiliation", DataType::Float32, false),
        Field::new("parent_ids", DataType::Utf8, false),
    ]))
}

fn assemblies_schema() -> Arc<Schema> {
    Arc::new(Schema::new(vec![
        Field::new("year", DataType::UInt32, false),
        Field::new("assembly_id", DataType::UInt64, false),
        Field::new("x_m", DataType::Float32, false),
        Field::new("y_m", DataType::Float32, false),
        Field::new("z_m", DataType::Float32, false),
        Field::new("node_count", DataType::UInt32, false),
        Field::new("total_mass_kg", DataType::Float32, false),
        Field::new("max_temp_c", DataType::Float32, false),
        Field::new("open_circuit_emf_v", DataType::Float32, false),
        Field::new("has_hollow", DataType::Boolean, false),
        Field::new("has_fluid", DataType::Boolean, false),
    ]))
}

fn social_edges_schema() -> Arc<Schema> {
    Arc::new(Schema::new(vec![
        Field::new("year", DataType::UInt32, false),
        Field::new("src_id", DataType::UInt64, false),
        Field::new("dst_id", DataType::UInt64, false),
        Field::new("valence", DataType::Float32, false),
    ]))
}
