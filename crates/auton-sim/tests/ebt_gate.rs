//! Blind Stage 1A EBT gate tests for `auton-sim`.
//!
//! Written strictly against `specs/auton-sim/SPEC.md` and `crates/auton-sim/src/lib.rs`
//! public contracts without reading legacy reference or sibling crate implementations.

use auton_core::{AgentMarker, GenId, ProfileConfig, Tick};
use auton_sim::{
    ARCHIVE_SCHEMA_VERSION, ASSEMBLY_REACH_M, ArchiveError, ArchiveLimits, ArchiveMeta,
    AsyncArchiveWriter, CALM_DECISION_STRIDE, CHUNKS_PER_SHARD, ChronicleDb,
    DEFAULT_IFRAME_INTERVAL, ENCOUNTER_INTERRUPT_DIST, ExecutionBackend, IframeState,
    MAX_CHUNK_ITEMS, MAX_DECISION_STRIDE, MAX_PENDING_SPILL, MAX_WORLD_ASSEMBLIES,
    MID_DECISION_STRIDE, MIN_DECISION_STRIDE, ProvenanceEdge, ProvenanceRing, SimError,
    StepProfile, SweepArchiveOpts, WorldArchive, WorldSim, YearlyPeakTelemetry, YearlySummary,
    decode_keyframe_zst, encode_keyframe_zst, encode_sharded_year, run_soundness_suite, run_sweep,
    run_sweep_to_archive_opts,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Unique per-test temporary directory with explicit cleanup and `Drop` safety net.
struct TempDirGuard {
    path: PathBuf,
    cleaned: bool,
}

impl TempDirGuard {
    fn new(label: &str) -> Self {
        let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("auton_sim_ebt_{label}_{pid}_{seq}"));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create unique temp dir for ebt test");
        Self {
            path,
            cleaned: false,
        }
    }

    fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    fn cleanup(mut self) {
        if !self.cleaned {
            self.cleaned = true;
            std::fs::remove_dir_all(&self.path).expect("remove temp dir after ebt test");
        }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        if !self.cleaned {
            self.cleaned = true;
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

fn small_valid_config(seed: u64, width: u32, height: u32) -> ProfileConfig {
    let mut cfg = ProfileConfig::research_default(seed, width);
    cfg.grid_height = height;
    cfg.disable_chronicle_db = true;
    cfg
}

fn sample_summary(year: u32, tick: u64, population: usize) -> YearlySummary {
    YearlySummary {
        year,
        tick,
        population,
        ..YearlySummary::default()
    }
}

fn sample_peaks() -> YearlyPeakTelemetry {
    YearlyPeakTelemetry {
        max_temp_c: 32.5,
        max_temp_x: 3,
        max_temp_y: 4,
        ..YearlyPeakTelemetry::default()
    }
}

// ---------------------------------------------------------------------------
// 1. Public contract constants
// ---------------------------------------------------------------------------

#[test]
fn contract_constants_match_spec() {
    assert_eq!(CHUNKS_PER_SHARD, 64);
    assert_eq!(DEFAULT_IFRAME_INTERVAL, 10);
    assert_eq!(ARCHIVE_SCHEMA_VERSION, 2);
    assert_eq!(MAX_CHUNK_ITEMS, 64);
    assert_eq!(MAX_WORLD_ASSEMBLIES, 2048);
    assert_eq!(ENCOUNTER_INTERRUPT_DIST, 8);
    assert_eq!(ASSEMBLY_REACH_M, 8.5);
    assert_eq!(MAX_PENDING_SPILL, 65_536);
    assert_eq!(MIN_DECISION_STRIDE, 6);
    assert_eq!(MID_DECISION_STRIDE, 12);
    assert_eq!(CALM_DECISION_STRIDE, 24);
    assert_eq!(MAX_DECISION_STRIDE, 72);
}

// ---------------------------------------------------------------------------
// 2. WorldSim construction, stepping, finiteness, and determinism
// ---------------------------------------------------------------------------

#[test]
fn world_sim_rejects_invalid_grid_dimensions() {
    let mut cfg = small_valid_config(42, 0, 64);
    match WorldSim::new(cfg.clone(), 4) {
        Err(SimError::InvalidGridDimensions { .. } | SimError::Config(_)) => {}
        Err(other) => panic!("unexpected error variant for zero width: {other:?}"),
        Ok(_) => panic!("expected error for zero grid width"),
    }

    cfg.grid_width = 64;
    cfg.grid_height = 0;
    match WorldSim::new(cfg, 4) {
        Err(SimError::InvalidGridDimensions { .. } | SimError::Config(_)) => {}
        Err(other) => panic!("unexpected error variant for zero height: {other:?}"),
        Ok(_) => panic!("expected error for zero grid height"),
    }
}

#[test]
fn world_sim_step_tick_finite_and_deterministic() {
    let cfg = small_valid_config(0xA10_51A, 64, 64);
    let mut sim_a = WorldSim::new(cfg.clone(), 16).expect("create sim_a");
    let mut sim_b = WorldSim::new(cfg, 16).expect("create sim_b");

    assert_eq!(sim_a.tick(), Tick::ZERO);
    assert_eq!(sim_a.population(), 16);
    assert_eq!(
        sim_a.canonical_hash().expect("hash sim_a t0"),
        sim_b.canonical_hash().expect("hash sim_b t0")
    );

    let mut due_a: Vec<GenId<AgentMarker>> = Vec::new();
    let mut due_b: Vec<GenId<AgentMarker>> = Vec::new();
    for step in 1..=64u64 {
        sim_a
            .step_tick(false, &mut due_a, None)
            .expect("step sim_a");
        sim_b
            .step_tick(false, &mut due_b, None)
            .expect("step sim_b");
        assert_eq!(sim_a.tick().get(), step);
        assert_eq!(sim_b.tick().get(), step);
    }

    sim_a.verify_all_finite().expect("sim_a must remain finite");
    sim_b.verify_all_finite().expect("sim_b must remain finite");

    assert_eq!(
        sim_a.canonical_hash().expect("hash sim_a"),
        sim_b.canonical_hash().expect("hash sim_b")
    );
    assert_eq!(
        sim_a
            .canonical_state_hash_excluding_config()
            .expect("no-cfg hash sim_a"),
        sim_b
            .canonical_state_hash_excluding_config()
            .expect("no-cfg hash sim_b")
    );

    let metrics = sim_a.collect_metrics().expect("collect metrics");
    assert_eq!(metrics.start_population, 16);
    assert_eq!(metrics.end_population, sim_a.population());
    assert!(!metrics.state_hash_hex.is_empty());
    assert!(!metrics.state_hash_no_cfg_hex.is_empty());

    let summary = sim_a.collect_yearly_summary(0).expect("yearly summary");
    assert_eq!(summary.year, 0);
    assert_eq!(summary.tick, 64);
    assert_eq!(summary.population, sim_a.population());
}

// ---------------------------------------------------------------------------
// 3. Sequential vs forced-Rayon bit-exact BLAKE3 hash equality
// ---------------------------------------------------------------------------

#[test]
fn sequential_vs_forced_rayon_hash_bit_exact() {
    let cfg = small_valid_config(0x5E0_2A70, 128, 128);
    let mut seq = WorldSim::new(cfg.clone(), 48).expect("create seq sim");
    let mut par = WorldSim::new(cfg, 48).expect("create par sim");

    let mut due_seq = Vec::new();
    let mut due_par = Vec::new();
    let mut prof = StepProfile::default();

    for _ in 0..120 {
        seq.step_tick_profiled(false, &mut due_seq, None, &mut prof)
            .expect("seq step_tick_profiled");
        par.step_tick_forced_rayon(&mut due_par, None)
            .expect("par step_tick_forced_rayon");
    }

    assert_eq!(prof.ticks, 120);
    seq.verify_all_finite().expect("seq finite");
    par.verify_all_finite().expect("par finite");

    assert_eq!(seq.population(), par.population());
    assert_eq!(
        seq.canonical_hash().expect("seq hash"),
        par.canonical_hash().expect("par hash"),
        "sequential and forced-Rayon stepping must produce bit-exact BLAKE3 hashes"
    );
    assert_eq!(
        seq.canonical_state_hash_excluding_config()
            .expect("seq no-cfg hash"),
        par.canonical_state_hash_excluding_config()
            .expect("par no-cfg hash")
    );
}

// ---------------------------------------------------------------------------
// 4. Adaptive encounter wakeup (t + 1 interrupt on proximity)
// ---------------------------------------------------------------------------

#[test]
fn adaptive_encounter_wakeup_stays_deterministic_and_active() {
    // Dense 32x32 single-chunk world guarantees agents start well within ENCOUNTER_INTERRUPT_DIST (8).
    let cfg = small_valid_config(0xE4C0_47E2, 32, 32);
    let mut sim_seq = WorldSim::new(cfg.clone(), 16).expect("create encounter sim_seq");
    let mut sim_par = WorldSim::new(cfg, 16).expect("create encounter sim_par");

    let mut due_seq = Vec::new();
    let mut due_par = Vec::new();
    let mut woke_on_consecutive_ticks = 0usize;

    for _ in 0..24 {
        sim_seq
            .step_tick(false, &mut due_seq, None)
            .expect("step sim_seq");
        sim_par
            .step_tick_forced_rayon(&mut due_par, None)
            .expect("step sim_par");
        if !due_seq.is_empty() {
            woke_on_consecutive_ticks += 1;
        }
    }

    assert!(
        woke_on_consecutive_ticks > 0,
        "clustered agents within ENCOUNTER_INTERRUPT_DIST={} should produce scheduled/interrupt wakeups",
        ENCOUNTER_INTERRUPT_DIST
    );
    assert_eq!(
        sim_seq.canonical_hash().expect("seq encounter hash"),
        sim_par.canonical_hash().expect("par encounter hash")
    );
    sim_seq.verify_all_finite().expect("encounter sim finite");
}

// ---------------------------------------------------------------------------
// 5. Keyframe Zstd framing codec roundtrip & ArchiveLimits rejection
// ---------------------------------------------------------------------------

#[test]
fn encode_decode_keyframe_zst_roundtrip_and_limits() {
    let cfg = small_valid_config(0xC0DE_C001, 64, 64);
    let sim = WorldSim::new(cfg, 12).expect("create sim for keyframe");
    let kf = sim.to_dynamic_keyframe().expect("export keyframe");

    let encoded = encode_keyframe_zst(&kf, 1).expect("encode keyframe zst");
    assert!(!encoded.is_empty());

    let decoded = decode_keyframe_zst(&encoded, ArchiveLimits::default()).expect("decode keyframe");
    assert_eq!(decoded.tick, kf.tick);
    assert_eq!(decoded.grid_width, kf.grid_width);
    assert_eq!(decoded.grid_height, kf.grid_height);
    assert_eq!(decoded.payload, kf.payload);

    // Oversized decompression limit must be rejected.
    let tiny_limit = ArchiveLimits {
        max_decompressed_bytes: 1,
    };
    match decode_keyframe_zst(&encoded, tiny_limit) {
        Err(ArchiveError::DecompressionLimitExceeded { limit_bytes: 1 }) => {}
        Err(other) => panic!("expected DecompressionLimitExceeded, got {other:?}"),
        Ok(_) => panic!("expected limit rejection"),
    }

    // Wrong magic header must be rejected.
    let mut bad_magic = encoded.clone();
    bad_magic[0] ^= 0xFF;
    match decode_keyframe_zst(&bad_magic, ArchiveLimits::default()) {
        Err(ArchiveError::InvalidMagic) => {}
        Err(other) => panic!("expected InvalidMagic, got {other:?}"),
        Ok(_) => panic!("expected invalid magic rejection"),
    }

    // Corrupt payload byte must fail checksum/codec verification.
    let mut corrupted = encoded.clone();
    let last = corrupted.len() - 1;
    corrupted[last] ^= 0x01;
    match decode_keyframe_zst(&corrupted, ArchiveLimits::default()) {
        Err(ArchiveError::ChecksumMismatch | ArchiveError::Codec(_) | ArchiveError::Io(_)) => {}
        Err(other) => panic!("expected corruption error, got {other:?}"),
        Ok(_) => panic!("expected corrupt payload rejection"),
    }

    // Trailing byte appended after valid stream must be rejected.
    let mut trailing = encoded;
    trailing.push(0xAA);
    match decode_keyframe_zst(&trailing, ArchiveLimits::default()) {
        Err(
            ArchiveError::TrailingBytes { .. }
            | ArchiveError::ChecksumMismatch
            | ArchiveError::Codec(_),
        ) => {}
        Err(other) => panic!("expected trailing byte rejection, got {other:?}"),
        Ok(_) => panic!("expected trailing byte rejection"),
    }
}

// ---------------------------------------------------------------------------
// 6. WorldArchive & AsyncArchiveWriter roundtrip, reopen, resume, errors
// ---------------------------------------------------------------------------

#[test]
fn world_archive_roundtrip_reopen_resume_and_errors() {
    let tmp = TempDirGuard::new("archive_rt");
    let db_path = tmp.join("world.sqlite");

    let cfg = small_valid_config(0xA4C4_17E1, 64, 64);
    let mut sim = WorldSim::new(cfg, 12).expect("create sim");
    let mut due = Vec::new();
    for _ in 0..16 {
        sim.step_tick(false, &mut due, None).expect("step sim");
    }
    let pre_hash = sim.canonical_hash().expect("pre-archive hash");
    let meta = ArchiveMeta::from_sim(&sim, 12);
    assert_eq!(meta.schema_version, ARCHIVE_SCHEMA_VERSION);

    let mut iframe = IframeState::new(DEFAULT_IFRAME_INTERVAL);
    let sharded = encode_sharded_year(&sim, 0, &mut iframe, 1).expect("encode sharded year 0");
    let kf = sim.to_dynamic_keyframe().expect("dynamic keyframe");
    let kf_blob = encode_keyframe_zst(&kf, 1).expect("encode checkpoint keyframe");
    let summary = sim.collect_yearly_summary(0).expect("summary year 0");
    let peaks = sample_peaks();
    let edges = vec![
        (
            1u64,
            ProvenanceEdge {
                tick: 1,
                actor_id: 1,
                verb: 14,
                target_id: 2,
                cause_edge_id: 0,
            },
        ),
        (
            2u64,
            ProvenanceEdge {
                tick: 16,
                actor_id: 2,
                verb: 1,
                target_id: 3,
                cause_edge_id: 1,
            },
        ),
    ];

    {
        let mut arch = WorldArchive::create(&db_path, &meta).expect("create archive");
        arch.write_sharded_year_with_edges(0, &summary, &peaks, &sharded, &edges)
            .expect("write sharded year");
        arch.write_checkpoint(sim.tick().get(), 0, &kf_blob)
            .expect("write checkpoint");
        arch.finalize().expect("finalize archive");
    }

    // finalize() must checkpoint WAL and remove -wal sidecar.
    assert!(
        !db_path.with_extension("sqlite-wal").exists(),
        "finalize() must leave no -wal sidecar"
    );

    // Reopen read-only and verify all stored records.
    {
        let ro = WorldArchive::open_readonly(&db_path).expect("open readonly");
        let read_meta = ro.read_meta().expect("read meta");
        assert_eq!(read_meta.schema_version, ARCHIVE_SCHEMA_VERSION);
        assert_eq!(read_meta.world_seed, meta.world_seed);
        assert_eq!(ro.read_years().expect("read years"), vec![0]);

        let summaries = ro.read_summaries().expect("read summaries");
        assert_eq!(summaries.get(&0).expect("year 0 summary").tick, summary.tick);
        let read_peaks = ro.read_peaks().expect("read peaks");
        assert_eq!(read_peaks.get(&0).expect("year 0 peaks").max_temp_c, peaks.max_temp_c);
        assert_eq!(ro.read_max_edge_id().expect("read max edge id"), 2);

        let hdr = ro.read_year_header(0).expect("read year header");
        assert_eq!(hdr.tick, sim.tick());
        let shard0 = ro.read_year_shard(0, 0).expect("read shard 0");
        assert_eq!(shard0.shard_id, 0);
        let kf_read = ro.read_year_keyframe(0).expect("read year keyframe");
        assert_eq!(kf_read.tick, sim.tick());

        let ckpt = ro.read_checkpoint().expect("read checkpoint");
        assert!(ckpt.is_some());
        assert_eq!(ckpt.unwrap().0, sim.tick().get());
    }

    // Reopen for resume and confirm bit-exact state hash recovery.
    {
        let res_arch = WorldArchive::open_for_resume(&db_path).expect("open for resume");
        let (mut resumed, _year, _tick, _mid_year) =
            res_arch.resume_latest_sim().expect("resume latest sim");
        assert_eq!(resumed.tick(), sim.tick());
        assert_eq!(
            resumed.canonical_hash().expect("resumed hash"),
            pre_hash,
            "resumed simulation state hash must match pre-archive state bit-exactly"
        );
        resumed
            .step_tick(false, &mut due, None)
            .expect("step resumed sim");
        sim.step_tick(false, &mut due, None)
            .expect("step original sim");
        assert_eq!(
            resumed.canonical_hash().expect("resumed hash +1"),
            sim.canonical_hash().expect("orig hash +1")
        );
    }

    // Corrupt schema_version directly in SQLite and verify typed UnsupportedSchemaVersion error.
    {
        let conn = rusqlite::Connection::open(&db_path).expect("open sqlite for schema tamper");
        conn.execute(
            "UPDATE world_meta SET value = '999' WHERE key = 'schema_version'",
            [],
        )
        .expect("tamper schema_version");
    }
    match WorldArchive::open_readonly(&db_path) {
        Err(ArchiveError::UnsupportedSchemaVersion {
            found: 999,
            expected: ARCHIVE_SCHEMA_VERSION,
        }) => {}
        Err(other) => panic!("expected UnsupportedSchemaVersion, got {other:?}"),
        Ok(_) => panic!("expected schema version rejection"),
    }

    tmp.cleanup();
}

#[test]
fn async_archive_writer_roundtrip() {
    let tmp = TempDirGuard::new("async_writer");
    let db_path = tmp.join("async_world.sqlite");

    let cfg = small_valid_config(0xA57C_0001, 64, 64);
    let sim = WorldSim::new(cfg, 8).expect("create sim");
    let meta = ArchiveMeta::from_sim(&sim, 8);
    let mut iframe = IframeState::default();
    let payload = encode_sharded_year(&sim, 0, &mut iframe, 1).expect("encode sharded year");
    let summary = sample_summary(0, 0, sim.population());
    let peaks = sample_peaks();

    let arch = WorldArchive::create(&db_path, &meta).expect("create archive");
    let writer = AsyncArchiveWriter::spawn(arch);
    writer
        .send_prov_batch(vec![(
            1,
            ProvenanceEdge {
                tick: 0,
                actor_id: 10,
                verb: 2,
                target_id: 20,
                cause_edge_id: 0,
            },
        )])
        .expect("send prov batch");
    writer
        .send_year(0, summary.clone(), peaks, payload, vec![])
        .expect("send year");
    writer
        .send_checkpoint(0, 0, vec![0u8; 4])
        .expect("send checkpoint");
    writer.finalize().expect("finalize async writer");

    let ro = WorldArchive::open_readonly(&db_path).expect("reopen readonly");
    assert_eq!(ro.read_years().expect("years"), vec![0]);
    assert_eq!(ro.read_max_edge_id().expect("max edge id"), 1);
    assert_eq!(
        ro.read_summaries().expect("summaries").get(&0).unwrap().population,
        summary.population
    );
    drop(ro);

    tmp.cleanup();
}

// ---------------------------------------------------------------------------
// 7. ProvenanceRing bounded RAM, ChronicleDb spill & reopen, spill_drops()
// ---------------------------------------------------------------------------

#[test]
fn provenance_ring_bounded_ram_spill_reopen_and_drops() {
    let tmp = TempDirGuard::new("prov_ring");
    let db_path = tmp.join("chronicle.sqlite");

    let total_edges = 250u64;
    let capacity = 32usize;

    {
        let db = ChronicleDb::open(&db_path).expect("open chronicle db");
        let mut ring = ProvenanceRing::new(capacity, Some(db));
        for i in 0..total_edges {
            let id = ring
                .record(Tick::new(i), i + 1, 3, i + 2, 0)
                .expect("record provenance edge");
            assert_eq!(id, i + 1);
            assert!(
                ring.ram_len() <= capacity,
                "ram_len {} exceeded capacity {}",
                ring.ram_len(),
                capacity
            );
        }
        assert_eq!(ring.spill_drops(), 0);
        ring.flush_all().expect("flush_all to chronicle db");
    }

    // Reopen ChronicleDb and verify all spilled + flushed edges persisted.
    let reopened = ChronicleDb::open(&db_path).expect("reopen chronicle db");
    assert_eq!(
        reopened.count_edges().expect("count edges"),
        total_edges,
        "all recorded edges must persist across ChronicleDb reopen"
    );
    drop(reopened);

    // Verify with_start_id and in-memory drain behavior without DB.
    let mut mem_ring = ProvenanceRing::with_start_id(16, None, 100);
    for i in 0..40u64 {
        let id = mem_ring
            .record(Tick::new(i), i, 1, i + 1, 0)
            .expect("record mem edge");
        assert_eq!(id, 100 + i);
        assert!(mem_ring.ram_len() <= 16);
    }
    let drained = mem_ring.drain_all();
    assert!(!drained.is_empty());
    assert_eq!(mem_ring.ram_len(), 0);

    tmp.cleanup();
}

// ---------------------------------------------------------------------------
// 8. run_sweep_to_archive_opts resume continuity
// ---------------------------------------------------------------------------

#[test]
fn run_sweep_to_archive_opts_resume_continuity() {
    let tmp = TempDirGuard::new("sweep_resume");
    let db_path = tmp.join("sweep_resume.sqlite");
    let cfg = small_valid_config(0x5AEE_9001, 32, 32);

    let baseline = run_sweep(cfg.clone(), 2, 4, false).expect("baseline 2-year sweep");

    let mut seen_first = Vec::new();
    let _first = run_sweep_to_archive_opts(
        cfg.clone(),
        1,
        4,
        false,
        &db_path,
        SweepArchiveOpts {
            checkpoint_every_ticks: 0,
            resume: false,
            iframe_interval: DEFAULT_IFRAME_INTERVAL,
            backend: ExecutionBackend::Cpu,
        },
        |year, _summary| seen_first.push(year),
    )
    .expect("first 1-year archive sweep");
    assert!(seen_first.contains(&0));
    assert!(seen_first.contains(&1));

    let mut seen_resumed = Vec::new();
    let resumed = run_sweep_to_archive_opts(
        cfg,
        2,
        4,
        false,
        &db_path,
        SweepArchiveOpts {
            checkpoint_every_ticks: 0,
            resume: true,
            iframe_interval: DEFAULT_IFRAME_INTERVAL,
            backend: ExecutionBackend::Cpu,
        },
        |year, _summary| seen_resumed.push(year),
    )
    .expect("resumed 2-year archive sweep");
    assert!(seen_resumed.contains(&2));
    assert_eq!(
        resumed.state_hash_hex, baseline.state_hash_hex,
        "resumed 1->2 year sweep must match continuous 2-year sweep bit-exactly"
    );

    let ro = WorldArchive::open_readonly(&db_path).expect("open archive readonly");
    assert_eq!(ro.read_years().expect("read archived years"), vec![0, 1, 2]);
    drop(ro);

    tmp.cleanup();
}

// ---------------------------------------------------------------------------
// 9. Full soundness suite (slow 90-day 10-ablation sweep; ignored by default)
// ---------------------------------------------------------------------------

#[test]
#[ignore = "slow full soundness suite (90-day 10-ablation sweep); run with --ignored"]
fn full_soundness_suite_passes() {
    let report = run_soundness_suite(128, 32).expect("run_soundness_suite");
    assert!(!report.checks.is_empty(), "soundness report must have checks");
    for check in &report.checks {
        assert!(
            check.passed,
            "soundness check '{}' failed: {}",
            check.name, check.detail
        );
    }
    assert!(report.all_passed);
}
