//! Stage 3B Blind Test-Hardener gate for `auton-translate`.
//!
//! Targets surviving mutants M01, M02, M03, M04, M07, M10, M12, and M13
//! strictly through the public facade contract.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use auton_core::{AblationConfig, ProfileKind};
use auton_sim::{ArchiveClimateMeta, ArchiveMeta, WorldArchive, ARCHIVE_SCHEMA_VERSION};
use auton_translate::cluster::{ATLAS_PALETTE, CommunityLayer, cluster_color, cluster_year};
use auton_translate::raster::{AGENTS_BIN_RECORD_BYTES, encode_agents_bin};
use auton_translate::server::{ServerConfig, serve};
use auton_translate::store::WorldStore;
use auton_translate::svg::render_assembly_svg;
use auton_translate::translate::format_symbol_hex;
use auton_translate::types::{
    AgentYearRecord, AssemblyNodeDto, BondKind, LocoKind, ReproKind, SignalKind,
};
use auton_translate::TranslateError;

fn make_agent(id: u64, x: u16, y: u16, dialect_vec: [f32; 8]) -> AgentYearRecord {
    AgentYearRecord {
        id,
        x,
        y,
        z: 10.0,
        age_ticks: 100_000,
        genome: [42u8; 64],
        body_mass_kg: 55.0,
        thermal_pref_c: 21.0,
        homeothermy: 0.75,
        affiliation_polarity: 0.5,
        offspring_investment: 0.6,
        repro_mode: ReproKind::BinarySexual,
        loco_mode: LocoKind::Terrestrial,
        signal_channel: SignalKind::Acoustic,
        dialect_vec,
        co_parent_id: None,
        parent_a: None,
        parent_b: None,
        mounted_assembly: None,
        energy_frac: 0.8,
        hydration: 0.9,
        tissue_integrity: 0.95,
        community_ids: Vec::new(),
    }
}

fn fnv1a_palette(id: &str, prime: u64) -> ([u8; 3], &'static str) {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in id.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(prime);
    }
    ATLAS_PALETTE[(hash as usize) % ATLAS_PALETTE.len()]
}

// ---------------------------------------------------------------------------
// M01 & M02: cluster_color exact FNV-1a prime & palette modulo spread
// ---------------------------------------------------------------------------

#[test]
fn m01_cluster_color_matches_exact_fnv1a_prime_mapping() {
    let ids = [
        "C-S01", "C-S02", "C-S03", "C-S04", "C-S05", "C-S06", "C-S07", "C-S08", "C-D01", "C-D02",
        "C-D03", "C-D04", "C-P01", "C-P02", "C-P03", "C-P04",
    ];
    let mut differs_from_mutant_prime = 0usize;
    for id in ids {
        let expected = fnv1a_palette(id, 0x0100_0000_01b3);
        let mutated = fnv1a_palette(id, 0x0100_0000_01b5);
        if expected != mutated {
            differs_from_mutant_prime += 1;
        }
        assert_eq!(
            cluster_color(id),
            expected,
            "cluster_color({id:?}) must match standard 64-bit FNV-1a palette hash"
        );
    }
    assert!(
        differs_from_mutant_prime > 0,
        "test fixture IDs must distinguish FNV-1a prime 0x1b3 from 0x1b5"
    );
}

#[test]
fn m02_cluster_color_maps_distinct_ids_to_multiple_palette_colors() {
    let mut seen_hex = BTreeSet::new();
    for i in 1..=36 {
        let (_, hex) = cluster_color(&format!("C-S{i:02}"));
        seen_hex.insert(hex);
    }
    assert!(
        seen_hex.len() > 1,
        "distinct cluster IDs must span more than 1 palette color, got {:?}",
        seen_hex
    );
}

// ---------------------------------------------------------------------------
// M03: Social edge valence boundary at 0.05 (exclusive)
// ---------------------------------------------------------------------------

#[test]
fn m03_social_edges_at_or_below_0_05_valence_do_not_form_clusters() {
    // Place agents far apart and with distinct dialects so no spatial/dialect noise interferes.
    let agents = vec![
        make_agent(1, 10, 10, [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
        make_agent(2, 200, 10, [0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
        make_agent(3, 10, 200, [0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
        make_agent(4, 200, 200, [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0]),
    ];
    let lex: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();

    // Exact boundary 0.05 and strictly inside (0.0, 0.05] must both be ignored.
    let weak_edges = vec![
        (1, 2, 0.05_f32),
        (2, 1, 0.05_f32),
        (3, 4, 0.03_f32),
        (4, 3, 0.03_f32),
    ];
    let clusters_weak = cluster_year(1, &agents, &weak_edges, &lex);
    let social_weak: Vec<_> = clusters_weak
        .iter()
        .filter(|c| c.layer == CommunityLayer::Social)
        .collect();
    assert!(
        social_weak.is_empty(),
        "edges with valence in (0.0, 0.05] must not produce Social clusters, got {:?}",
        social_weak
    );

    // Just above threshold (0.06) must form a Social cluster.
    let valid_edges = vec![(1, 2, 0.06_f32), (2, 1, 0.06_f32)];
    let clusters_valid = cluster_year(1, &agents, &valid_edges, &lex);
    let social_valid: Vec<_> = clusters_valid
        .iter()
        .filter(|c| c.layer == CommunityLayer::Social)
        .collect();
    assert_eq!(
        social_valid.len(),
        1,
        "edges with valence 0.06 (> 0.05) must form a Social cluster"
    );
    assert_eq!(social_valid[0].members, vec![1, 2]);
}

// ---------------------------------------------------------------------------
// M04: Spatial DBSCAN core point threshold is inclusive (>= min_pts)
// ---------------------------------------------------------------------------

#[test]
fn m04_spatial_dbscan_core_point_includes_exact_min_pts_sparse() {
    // n < 25 => eps = 16.0, min_pts = 2.
    // Two agents within eps=16.0 have neighborhood size exactly 2 (including self).
    let agents = vec![
        make_agent(1, 20, 20, [0.0; 8]),
        make_agent(2, 25, 20, [0.0; 8]),
    ];
    let clusters = cluster_year(1, &agents, &[], &BTreeMap::new());
    let spatial: Vec<_> = clusters
        .iter()
        .filter(|c| c.layer == CommunityLayer::Spatial)
        .collect();
    assert_eq!(
        spatial.len(),
        1,
        "with n < 25 and min_pts == 2, a pair within eps must form a Spatial cluster"
    );
    assert_eq!(spatial[0].members, vec![1, 2]);
}

#[test]
fn m04_spatial_dbscan_core_point_includes_exact_min_pts_dense() {
    // n >= 25 => eps = 11.0, min_pts = 4.
    // Put 4 agents tightly packed (neighborhood size == exactly 4) plus 24 isolated agents
    // spaced far apart (> 100 tiles) so no other spatial cluster exists.
    let mut agents = vec![
        make_agent(1, 50, 50, [0.0; 8]),
        make_agent(2, 54, 50, [0.0; 8]),
        make_agent(3, 50, 54, [0.0; 8]),
        make_agent(4, 54, 54, [0.0; 8]),
    ];
    for i in 0..24u16 {
        let col = i % 6;
        let row = i / 6;
        let x = 200 + col * 120;
        let y = 200 + row * 120;
        agents.push(make_agent(100 + u64::from(i), x, y, [0.0; 8]));
    }
    assert!(agents.len() >= 25);

    let clusters = cluster_year(1, &agents, &[], &BTreeMap::new());
    let spatial: Vec<_> = clusters
        .iter()
        .filter(|c| c.layer == CommunityLayer::Spatial)
        .collect();
    assert_eq!(
        spatial.len(),
        1,
        "with n >= 25 and min_pts == 4, a group with exactly 4 neighbors must form a Spatial cluster"
    );
    assert_eq!(spatial[0].members, vec![1, 2, 3, 4]);
}

// ---------------------------------------------------------------------------
// M07: encode_agents_bin bbox filter is inclusive on all four edges/corners
// ---------------------------------------------------------------------------

#[test]
fn m07_encode_agents_bin_bbox_filter_is_inclusive() {
    let bbox = (10.0_f32, 20.0_f32, 30.0_f32, 40.0_f32);
    let agents = vec![
        // On all four corners (must be INCLUDED)
        make_agent(1, 10, 20, [0.0; 8]),
        make_agent(2, 30, 20, [0.0; 8]),
        make_agent(3, 10, 40, [0.0; 8]),
        make_agent(4, 30, 40, [0.0; 8]),
        // Strictly inside (must be INCLUDED)
        make_agent(5, 20, 30, [0.0; 8]),
        // Strictly outside on each edge (must be EXCLUDED)
        make_agent(6, 9, 30, [0.0; 8]),
        make_agent(7, 31, 30, [0.0; 8]),
        make_agent(8, 20, 19, [0.0; 8]),
        make_agent(9, 20, 41, [0.0; 8]),
    ];

    let bytes = encode_agents_bin(&agents, Some(bbox), 64_000);
    assert_eq!(
        bytes.len(),
        5 * AGENTS_BIN_RECORD_BYTES,
        "expected 5 records (4 inclusive bbox corners + 1 interior)"
    );

    let mut ids = BTreeSet::new();
    for chunk in bytes.chunks_exact(AGENTS_BIN_RECORD_BYTES) {
        let id = u64::from_le_bytes(chunk[0..8].try_into().unwrap());
        ids.insert(id);
    }
    let expected: BTreeSet<u64> = [1, 2, 3, 4, 5].into_iter().collect();
    assert_eq!(ids, expected);
}

// ---------------------------------------------------------------------------
// M10: render_assembly_svg heat glow threshold at > 450.0 K (not > 650.0 K)
// ---------------------------------------------------------------------------

fn make_node(temp_k: f32) -> AssemblyNodeDto {
    AssemblyNodeDto {
        dominant_element_id: 26,
        bond: BondKind::Metallic,
        mass_kg: 12.0,
        volume_m3: 0.05,
        eccentricity: 0.4,
        edge_radius_m: 0.02,
        hollowness: 0.1,
        porosity: 0.05,
        temp_k,
        fluid_grams: 0.0,
        fluid_bond: BondKind::Gas,
    }
}

#[test]
fn m10_render_assembly_svg_heat_glow_threshold_450k() {
    let svg_at_450 = render_assembly_svg(&[make_node(450.0)], &[]);
    assert!(
        !svg_at_450.contains("data-heat-glow=\"true\""),
        "node at exactly 450.0 K must not set data-heat-glow=\"true\""
    );

    let svg_at_500 = render_assembly_svg(&[make_node(500.0)], &[]);
    assert!(
        svg_at_500.contains("data-heat-glow=\"true\""),
        "node at 500.0 K (> 450.0 K) must set data-heat-glow=\"true\""
    );

    let svg_at_650 = render_assembly_svg(&[make_node(650.0)], &[]);
    assert!(
        svg_at_650.contains("data-heat-glow=\"true\""),
        "node at 650.0 K (> 450.0 K) must set data-heat-glow=\"true\""
    );
}

// ---------------------------------------------------------------------------
// M12: format_symbol_hex uses XOR-fold (hi ^ lo), not OR-fold (hi | lo)
// ---------------------------------------------------------------------------

#[test]
fn m12_format_symbol_hex_xor_folds_high_and_low_u32() {
    assert_eq!(format_symbol_hex(0xFFFF_0000_FFFF_0000), "00000000");
    assert_eq!(format_symbol_hex(0xFFFF_FFFF_FFFF_FFFF), "00000000");
    assert_eq!(format_symbol_hex(0x1234_5678_8765_4321), "95511559");
}

// ---------------------------------------------------------------------------
// M13: server::serve rejects non-loopback bind when allow_non_loopback is false
// ---------------------------------------------------------------------------

fn create_temp_archive_path(label: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "auton_translate_hardened_{label}_{}_{nanos}.sqlite",
        std::process::id()
    ))
}

#[test]
fn m13_server_serve_rejects_non_loopback_without_opt_in() {
    let path = create_temp_archive_path("m13");
    let meta = ArchiveMeta {
        schema_version: ARCHIVE_SCHEMA_VERSION,
        world_seed: 7,
        grid_width: 64,
        grid_height: 64,
        tile_meters: 4.0,
        profile: ProfileKind::PersistentWorld,
        initial_agents: 0,
        climate: ArchiveClimateMeta {
            warm_edge_temp_c: 28.0,
            lat_temp_span_c: 20.0,
            wind_from_east: false,
            axial_tilt_deg: 23.5,
        },
        ablations: AblationConfig::default(),
    };
    {
        let _archive = WorldArchive::create(&path, &meta).expect("create temp WorldArchive");
        let conn = rusqlite::Connection::open(&path).expect("open temp archive via rusqlite");
        conn.execute(
            "INSERT INTO yearly_summaries (
                year, tick, population, total_births, total_deaths, total_migrations,
                active_chunks, mean_body_mass_kg, mean_thermal_pref_c, mean_homeothermy,
                mean_affiliation_polarity, mean_offspring_investment,
                repro_0, repro_1, repro_2, repro_3,
                loco_0, loco_1, loco_2,
                live_assemblies, max_assembly_nodes, max_temp_c, max_current_a,
                max_altitude_m, peak_pathogen_load, active_marks,
                distinct_options_active, mean_option_depth, grammar_nodes_total,
                lexicon_bindings_total, mean_dialect_divergence,
                mean_valence, mean_attachment, mean_fear
            ) VALUES (
                0, 0, 0, 0, 0, 0,
                0, 0.0, 20.0, 0.0,
                0.0, 0.0,
                0, 0, 0, 0,
                0, 0, 0,
                0, 0, 20.0, 0.0,
                0.0, 0.0, 0,
                0, 0.0, 0,
                0, 0.0,
                0.0, 0.0, 0.0
            )",
            [],
        )
        .expect("insert minimal yearly_summaries row");
        conn.execute(
            "INSERT INTO snapshots (year, keyframe_blob) VALUES (0, X'')",
            [],
        )
        .expect("insert minimal snapshots row");
        conn.execute(
            "INSERT INTO snapshot_headers (year, header_blob) VALUES (0, X'')",
            [],
        )
        .expect("insert minimal snapshot_headers row");
    }

    let store = Arc::new(WorldStore::open(&path, None).expect("open WorldStore"));
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build tokio runtime");

    for bind in [
        IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10)),
        IpAddr::V6(Ipv6Addr::UNSPECIFIED),
    ] {
        let cfg = ServerConfig {
            bind,
            port: 0,
            allow_non_loopback: false,
            ..ServerConfig::default()
        };
        let res = rt.block_on(serve(Arc::clone(&store), cfg));
        assert!(
            matches!(res, Err(TranslateError::Server(_))),
            "serve() must reject non-loopback bind {bind} when allow_non_loopback is false, got {res:?}"
        );
    }

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(path.with_extension("sqlite-shm"));
}
