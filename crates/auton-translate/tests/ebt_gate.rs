//! Blind Executable Behavioral Tests (EBT) for `auton-translate`.
//!
//! Covers public contracts specified in `specs/auton-translate/SPEC.md` and
//! `crates/auton-translate/src/lib.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::sync::Arc;

use auton_core::{AblationConfig, ProfileKind};
use auton_translate::cluster::{
    ATLAS_PALETTE, CommunityCluster, CommunityLayer, cluster_color, cluster_year,
    track_communities_across_years,
};
use auton_translate::compare::{build_comparison, format_repro_command};
use auton_translate::export::{ExportConfig, PARQUET_TABLES};
use auton_translate::graphs::{
    MAX_NETWORK_NODES, TOM_EDGE_TOP_K_FEAR, TOM_EDGE_TOP_K_POS, build_agent_network,
    build_culture_network,
};
use auton_translate::raster::{
    AGENTS_BIN_RECORD_BYTES, MAX_AGENTS_BIN_RECORDS, MAX_OVERVIEW_DIM, MAX_XYZ_ZOOM, RasterLayer,
    XYZ_TILE_PX, encode_agents_bin, render_culture_raster, render_raster, render_xyz_tile,
};
use auton_translate::server::{ServerConfig, build_router};
use auton_translate::store::{StoreConfig, WorldStore};
use auton_translate::svg::{render_assembly_svg, render_glyph_svg};
use auton_translate::synopsis::CHAPTER_COUNT;
use auton_translate::translate::{
    TranslationMode, build_thermal_entry, format_agent_handle, format_symbol_hex,
    synthesize_chronicle, translate_community,
};
use auton_translate::types::{
    AgentYearRecord, AssemblyJointDto, AssemblyNodeDto, BondKind, ClimateSummary, HydratedYear,
    JointKindDto, LocoKind, ReproKind, RunIndex, RunMeta, SignalKind, YearPeak, YearSummary,
};
use auton_translate::TranslateError;

const BANNED_TRANSLATOR_TERMS: &[&str] = &[
    "kingdom",
    "empire",
    "tribe",
    "citizen",
    "law",
    "religion",
    "money",
    "gold standard",
    "marriage",
    "nuclear family",
    "empty-handed",
    "even-tempered",
    "feared rival",
    "built shelter",
    "settlement or craft",
];

fn assert_no_banned_terms(text: &str, context: &str) {
    let lower = text.to_ascii_lowercase();
    for term in BANNED_TRANSLATOR_TERMS {
        assert!(
            !lower.contains(term),
            "forbidden anthropocentric term {term:?} found in {context}: {text:?}"
        );
    }
}

fn make_agent(
    id: u64,
    x: u16,
    y: u16,
    dialect_vec: [f32; 8],
    genome_fill: u8,
) -> AgentYearRecord {
    AgentYearRecord {
        id,
        x,
        y,
        z: 10.0,
        age_ticks: 100_000,
        genome: [genome_fill; 64],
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

fn make_meta(seed: u64, profile: ProfileKind, ablations: AblationConfig) -> RunMeta {
    RunMeta {
        schema_version: 2,
        world_seed: seed,
        grid_width: 128,
        grid_height: 128,
        tile_meters: 4.0,
        profile,
        initial_agents: 200,
        climate: ClimateSummary {
            warm_edge_temp_c: 28.0,
            lat_temp_span_c: 20.0,
            wind_from_east: false,
            axial_tilt_deg: 23.5,
        },
        ablations,
    }
}

fn make_summary(year: u32, population: usize, births: u64, max_temp_c: f32) -> YearSummary {
    YearSummary {
        year,
        tick: u64::from(year) * 52_560,
        population,
        total_births: births,
        total_deaths: births / 2,
        total_migrations: 3,
        active_chunks: 4,
        mean_body_mass_kg: 55.0,
        mean_thermal_pref_c: 21.0,
        mean_homeothermy: 0.75,
        mean_affiliation_polarity: 0.4,
        mean_offspring_investment: 0.6,
        repro_counts: [0, 0, 0, population as u32],
        loco_counts: [population as u32, 0, 0],
        live_assemblies: 2,
        max_assembly_nodes: 5,
        max_temp_c,
        max_current_a: 0.5,
        max_altitude_m: 120.0,
        peak_pathogen_load: 0.1,
        active_marks: 10,
        distinct_options_active: 4,
        mean_option_depth: 1.5,
        grammar_nodes_total: 12,
        lexicon_bindings_total: 8,
        mean_dialect_divergence: 0.25,
        mean_valence: 0.3,
        mean_attachment: 0.2,
        mean_fear: 0.05,
    }
}

fn make_hydrated_year(year: u32, width: u16, height: u16, agents: Vec<AgentYearRecord>) -> HydratedYear {
    HydratedYear {
        year,
        width,
        height,
        agents,
        assemblies: Vec::new(),
        tom_edges: Vec::new(),
        lex_sets: BTreeMap::new(),
        communities: Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// 1. Constants & Config Defaults
// ---------------------------------------------------------------------------

#[test]
fn constants_match_locked_spec() {
    assert_eq!(XYZ_TILE_PX, 256);
    assert_eq!(MAX_OVERVIEW_DIM, 512);
    assert_eq!(MAX_XYZ_ZOOM, 8);
    assert_eq!(AGENTS_BIN_RECORD_BYTES, 24);
    assert_eq!(MAX_AGENTS_BIN_RECORDS, 64_000);
    assert_eq!(CHAPTER_COUNT, 6);
    assert_eq!(MAX_NETWORK_NODES, 8_000);
    assert_eq!(TOM_EDGE_TOP_K_POS, 6);
    assert_eq!(TOM_EDGE_TOP_K_FEAR, 3);
    assert_eq!(
        PARQUET_TABLES,
        [
            "meta.parquet",
            "yearly_summaries.parquet",
            "agents.parquet",
            "communities.parquet",
            "assemblies.parquet",
            "social_edges.parquet",
            "provenance_edges.parquet",
        ]
    );
}

#[test]
fn store_and_export_config_defaults() {
    let sc = StoreConfig::default();
    assert_eq!(sc.primary_lru_cap, 3);
    assert_eq!(sc.compare_lru_cap, 2);
    assert_eq!(sc.tile_cache_cap, 128);
    assert_eq!(sc.max_tile_zoom, 8);

    let ec = ExportConfig::default();
    assert!(ec.include_provenance);
    assert_eq!(ec.batch_rows, 65_536);
    assert_eq!(ec.zstd_level, 3);
}

// ---------------------------------------------------------------------------
// 2. Cluster
// ---------------------------------------------------------------------------

#[test]
fn cluster_color_is_deterministic_and_in_atlas_palette() {
    let c1 = cluster_color("C-S01");
    let c2 = cluster_color("C-S01");
    assert_eq!(c1, c2);
    assert!(ATLAS_PALETTE.contains(&c1));

    let c3 = cluster_color("C-D04");
    assert!(ATLAS_PALETTE.contains(&c3));
}

#[test]
fn cluster_year_empty_returns_empty() {
    let result = cluster_year(1, &[], &[], &BTreeMap::new());
    assert!(result.is_empty());
}

#[test]
fn cluster_year_is_deterministic_and_separates_social_cliques() {
    let mut agents = Vec::new();
    let mut tom_edges = Vec::new();

    // Two dense cliques of 15 agents each (IDs 1..=15 and 101..=115)
    for i in 1u64..=15 {
        agents.push(make_agent(i, 20 + (i as u16 % 4), 20 + (i as u16 / 4), [0.1; 8], 10));
        for j in (i + 1)..=15 {
            tom_edges.push((i, j, 0.6));
            tom_edges.push((j, i, 0.6));
        }
    }
    for i in 101u64..=115 {
        let off = (i - 101) as u16;
        agents.push(make_agent(i, 20 + (off % 4), 20 + (off / 4), [0.1; 8], 20));
        for j in (i + 1)..=115 {
            tom_edges.push((i, j, 0.6));
            tom_edges.push((j, i, 0.6));
        }
    }
    // Two weak bridge edges between the cliques
    tom_edges.push((1, 101, 0.08));
    tom_edges.push((2, 102, 0.08));

    let first = cluster_year(1, &agents, &tom_edges, &BTreeMap::new());
    let second = cluster_year(1, &agents, &tom_edges, &BTreeMap::new());
    assert_eq!(first, second, "cluster_year must be bit-exact deterministic");

    let social: Vec<_> = first
        .iter()
        .filter(|c| c.layer == CommunityLayer::Social)
        .collect();
    assert_eq!(social.len(), 2, "two weakly bridged cliques must resolve to 2 Social clusters");
}

#[test]
fn cluster_year_dbscan_prevents_bridge_chaining() {
    let mut agents = Vec::new();
    // Settlement A: 15 agents around (10, 10)
    for i in 0u16..15 {
        agents.push(make_agent(1 + u64::from(i), 10 + (i % 4), 10 + (i / 4), [0.2; 8], 1));
    }
    // Sparse bridge wanderers spaced 10 tiles apart
    for i in 0u16..5 {
        agents.push(make_agent(50 + u64::from(i), 20 + i * 10, 10, [0.2; 8], 2));
    }
    // Settlement B: 15 agents around (70, 10)
    for i in 0u16..15 {
        agents.push(make_agent(100 + u64::from(i), 70 + (i % 4), 10 + (i / 4), [0.2; 8], 3));
    }

    let clusters = cluster_year(2, &agents, &[], &BTreeMap::new());
    let spatial: Vec<_> = clusters
        .iter()
        .filter(|c| c.layer == CommunityLayer::Spatial)
        .collect();
    assert_eq!(spatial.len(), 2, "sparse wanderers must not chain two settlements");
}

#[test]
fn track_communities_across_years_preserves_persistent_ids() {
    let mut agents_by_year = BTreeMap::new();
    let mut by_year = BTreeMap::new();

    for yr in 1u32..=3 {
        let mut agents = Vec::new();
        let mut tom_edges = Vec::new();
        for i in 1u64..=10 {
            agents.push(make_agent(i, 15 + (i as u16 % 3), 15 + (i as u16 / 3), [0.1; 8], 5));
            for j in (i + 1)..=10 {
                tom_edges.push((i, j, 0.7));
                tom_edges.push((j, i, 0.7));
            }
        }
        let c = cluster_year(yr, &agents, &tom_edges, &BTreeMap::new());
        by_year.insert(yr, c);
        agents_by_year.insert(yr, agents);
    }

    let (trajectories, _transitions) = track_communities_across_years(&mut by_year, &agents_by_year);
    assert!(!trajectories.is_empty(), "tracked communities should emit trajectories");

    let y1_social: Vec<_> = by_year[&1]
        .iter()
        .filter(|c| c.layer == CommunityLayer::Social)
        .map(|c| c.id.clone())
        .collect();
    let y3_social: Vec<_> = by_year[&3]
        .iter()
        .filter(|c| c.layer == CommunityLayer::Social)
        .map(|c| c.id.clone())
        .collect();
    assert_eq!(y1_social, y3_social, "identical cliques across years should keep persistent IDs");
    assert!(y1_social[0].starts_with("C-S"));
}

// ---------------------------------------------------------------------------
// 3. Raster & Binary Agents Stream
// ---------------------------------------------------------------------------

#[test]
fn render_raster_caps_overview_at_512_and_scales_properly() {
    let large = make_hydrated_year(1, 1024, 1024, Vec::new());
    let out = render_raster(&large, RasterLayer::Terrain);
    assert_eq!(out.scale, 2);
    assert_eq!(out.width, MAX_OVERVIEW_DIM);
    assert_eq!(out.height, MAX_OVERVIEW_DIM);
    assert_eq!(out.rgba.len(), (out.width * out.height * 4) as usize);

    let small = make_hydrated_year(1, 64, 48, Vec::new());
    let out_small = render_raster(&small, RasterLayer::Biomes);
    assert_eq!(out_small.scale, 1);
    assert_eq!(out_small.width, 64);
    assert_eq!(out_small.height, 48);
    assert_eq!(out_small.rgba.len(), (64 * 48 * 4) as usize);
}

#[test]
fn render_culture_raster_returns_valid_rgba_buffer() {
    let yr = make_hydrated_year(1, 64, 64, vec![make_agent(1, 10, 10, [0.1; 8], 1)]);
    let out = render_culture_raster(&yr);
    assert!(out.width <= MAX_OVERVIEW_DIM && out.height <= MAX_OVERVIEW_DIM);
    assert_eq!(out.rgba.len(), (out.width * out.height * 4) as usize);
}

#[test]
fn render_xyz_tile_valid_and_out_of_bounds_rejection() {
    let yr = make_hydrated_year(1, 256, 256, Vec::new());
    let ok = render_xyz_tile(&yr, RasterLayer::Terrain, 0, 0, 0)
        .expect("z=0, tx=0, ty=0 must succeed");
    assert_eq!(ok.width, XYZ_TILE_PX);
    assert_eq!(ok.height, XYZ_TILE_PX);
    assert_eq!(ok.rgba.len(), (XYZ_TILE_PX * XYZ_TILE_PX * 4) as usize);

    // Zoom above MAX_XYZ_ZOOM must return Err(TranslateError)
    let bad_zoom = render_xyz_tile(&yr, RasterLayer::Terrain, MAX_XYZ_ZOOM + 1, 0, 0);
    assert!(matches!(bad_zoom, Err(TranslateError::TileOutOfBounds { .. })));

    // tx / ty out of range for zoom level 2 (valid: 0..4)
    let bad_tx = render_xyz_tile(&yr, RasterLayer::Terrain, 2, 4, 0);
    assert!(matches!(bad_tx, Err(TranslateError::TileOutOfBounds { .. })));
    let bad_ty = render_xyz_tile(&yr, RasterLayer::Terrain, 2, 0, 4);
    assert!(matches!(bad_ty, Err(TranslateError::TileOutOfBounds { .. })));
}

#[test]
fn encode_agents_bin_uses_24_byte_stride_and_respects_bbox_and_cap() {
    let mut a1 = make_agent(42, 10, 20, [0.0; 8], 1);
    a1.homeothermy = 0.85;
    a1.body_mass_kg = 62.5;
    a1.loco_mode = LocoKind::Amphibious;

    let a2 = make_agent(99, 200, 200, [0.0; 8], 2);

    let bytes = encode_agents_bin(&[a1.clone(), a2], Some((0.0, 0.0, 50.0, 50.0)), MAX_AGENTS_BIN_RECORDS);
    assert_eq!(bytes.len(), AGENTS_BIN_RECORD_BYTES, "bbox must keep exactly 1 agent");

    let decoded_id = u64::from_le_bytes(bytes[0..8].try_into().unwrap());
    let decoded_x = u16::from_le_bytes(bytes[8..10].try_into().unwrap());
    let decoded_y = u16::from_le_bytes(bytes[10..12].try_into().unwrap());
    let decoded_homeo = f32::from_le_bytes(bytes[12..16].try_into().unwrap());
    let decoded_mass = f32::from_le_bytes(bytes[16..20].try_into().unwrap());
    let decoded_loco = bytes[20];
    let decoded_reserved = u16::from_le_bytes(bytes[22..24].try_into().unwrap());

    assert_eq!(decoded_id, 42);
    assert_eq!(decoded_x, 10);
    assert_eq!(decoded_y, 20);
    assert!((decoded_homeo - 0.85).abs() < 1e-6);
    assert!((decoded_mass - 62.5).abs() < 1e-6);
    assert_eq!(decoded_loco, LocoKind::Amphibious as u8);
    assert_eq!(decoded_reserved, 0);

    // Cap enforcement
    let many: Vec<_> = (0..100).map(|i| make_agent(i, 5, 5, [0.0; 8], 0)).collect();
    let capped = encode_agents_bin(&many, None, 17);
    assert_eq!(capped.len(), 17 * AGENTS_BIN_RECORD_BYTES);
}

// ---------------------------------------------------------------------------
// 4. Procedural SVGs
// ---------------------------------------------------------------------------

#[test]
fn render_assembly_svg_emits_valid_svg() {
    let nodes = vec![
        AssemblyNodeDto {
            dominant_element_id: 26,
            bond: BondKind::Metallic,
            mass_kg: 12.0,
            volume_m3: 0.05,
            eccentricity: 0.4,
            edge_radius_m: 0.01,
            hollowness: 0.7,
            porosity: 0.1,
            temp_k: 1100.0,
            fluid_grams: 250.0,
            fluid_bond: BondKind::IonicBrine,
        },
        AssemblyNodeDto {
            dominant_element_id: 6,
            bond: BondKind::CovalentNetwork,
            mass_kg: 4.0,
            volume_m3: 0.02,
            eccentricity: 0.2,
            edge_radius_m: 0.02,
            hollowness: 0.0,
            porosity: 0.0,
            temp_k: 300.0,
            fluid_grams: 0.0,
            fluid_bond: BondKind::Gas,
        },
    ];
    let joints = vec![AssemblyJointDto {
        a: 0,
        b: 1,
        kind: JointKindDto::AxleHinge,
        snapped: false,
    }];

    let svg = render_assembly_svg(&nodes, &joints);
    assert!(svg.trim_start().starts_with("<svg"), "must start with <svg");
    assert!(svg.trim_end().ends_with("</svg>"), "must end with </svg>");

    let empty = render_assembly_svg(&[], &[]);
    assert!(empty.trim_start().starts_with("<svg"));
    assert!(empty.trim_end().ends_with("</svg>"));
}

#[test]
fn render_glyph_svg_is_deterministic_and_clamped() {
    let g1 = render_glyph_svg(0xDEAD_BEEF_CAFE_BABE, 32);
    let g2 = render_glyph_svg(0xDEAD_BEEF_CAFE_BABE, 32);
    assert_eq!(g1, g2);
    assert!(g1.trim_start().starts_with("<svg"));
    assert!(g1.trim_end().ends_with("</svg>"));

    let tiny = render_glyph_svg(0x1234, 4);
    assert!(tiny.contains("16"), "size_px below 16 should clamp to 16: {tiny}");
    let huge = render_glyph_svg(0x1234, 500);
    assert!(huge.contains("96"), "size_px above 96 should clamp to 96: {huge}");
}

// ---------------------------------------------------------------------------
// 5. Translate & De-Biased Prose
// ---------------------------------------------------------------------------

#[test]
fn format_agent_handle_and_symbol_hex() {
    let id = (7u64 << 32) | 42u64;
    assert_eq!(format_agent_handle(id), "G7-42");

    let h1 = format_symbol_hex(0x0001_0000_0000_0001);
    let h2 = format_symbol_hex(0x0002_0000_0000_0001);
    assert_eq!(h1.len(), 8);
    assert_eq!(h1, h1.to_ascii_uppercase());
    assert_ne!(h1, h2, "XOR fold must distinguish upper 32-bit differences");
}

#[test]
fn translation_outputs_are_debiased() {
    let cluster = CommunityCluster {
        id: "C-S01".to_string(),
        layer: CommunityLayer::Social,
        year: 3,
        members: vec![1, 2, 3, 4],
        centroid: (20.0, 30.0),
        core_point: (20.0, 30.0),
        hull: vec![(18.0, 28.0), (22.0, 28.0), (22.0, 32.0), (18.0, 32.0)],
        mean_mass_kg: 52.0,
        mean_homeothermy: 0.72,
        mean_affiliation: 0.65,
        repro_counts: [0, 0, 0, 4],
        parent_ids: Vec::new(),
    };
    let path = vec![(2, 18.0, 28.0, 3), (3, 20.0, 30.0, 4)];
    let block = translate_community(&cluster, &path);

    for mode in [TranslationMode::Narrative, TranslationMode::FieldJournal, TranslationMode::Raw] {
        assert_no_banned_terms(block.for_mode(mode), mode.key());
    }

    let loc_entry = build_thermal_entry(3, 520.0, Some((15, 25)));
    assert!(loc_entry.localized);
    assert_eq!(loc_entry.location, Some((15, 25)));
    assert_no_banned_terms(&loc_entry.text.narrative, "thermal_localized");

    let unloc_entry = build_thermal_entry(3, 520.0, None);
    assert!(!unloc_entry.localized);
    assert_eq!(unloc_entry.location, None);
    assert_no_banned_terms(&unloc_entry.text.narrative, "thermal_unlocalized");

    let mut summaries = BTreeMap::new();
    summaries.insert(1, make_summary(1, 50, 10, 45.0));
    summaries.insert(2, make_summary(2, 75, 20, 620.0));
    let mut peaks = BTreeMap::new();
    peaks.insert(
        2,
        YearPeak {
            max_temp_c: 620.0,
            max_temp_x: 11,
            max_temp_y: 22,
            ..YearPeak::default()
        },
    );
    let idx = RunIndex {
        meta: make_meta(1, ProfileKind::ResearchSweep, AblationConfig::default()),
        years: vec![1, 2],
        has_exact_lineage: true,
        has_localized_peaks: true,
        summaries,
        peaks,
        birth_parents: BTreeMap::new(),
        community_transitions: Vec::new(),
    };
    let chronicle = synthesize_chronicle(&idx);
    assert!(!chronicle.is_empty());
    for entry in &chronicle {
        assert_no_banned_terms(&entry.text.narrative, entry.category);
        assert_no_banned_terms(&entry.text.field_journal, entry.category);
    }
}

#[test]
fn world_store_missing_archive_returns_err() {
    let res = WorldStore::open(Path::new("/nonexistent/auton_ebt_missing.sqlite"), None);
    assert!(matches!(res, Err(TranslateError::ArchiveNotFound(_))));
}

// ---------------------------------------------------------------------------
// 6. Graphs & Compare
// ---------------------------------------------------------------------------

#[test]
fn build_agent_network_does_not_truncate_at_legacy_400() {
    let agents: Vec<_> = (1u64..=650)
        .map(|i| make_agent(i, (i % 100) as u16, (i / 100) as u16, [0.1; 8], (i % 3) as u8))
        .collect();
    let yr = make_hydrated_year(1, 128, 128, agents);
    let idx = RunIndex {
        meta: make_meta(7, ProfileKind::ResearchSweep, AblationConfig::default()),
        years: vec![1],
        has_exact_lineage: true,
        has_localized_peaks: false,
        summaries: BTreeMap::from([(1, make_summary(1, 650, 50, 35.0))]),
        peaks: BTreeMap::new(),
        birth_parents: BTreeMap::new(),
        community_transitions: Vec::new(),
    };

    let net = build_agent_network(&idx, &yr, 1);
    assert!(!net.truncated);
    assert_eq!(net.total_agents, 650);
    assert_eq!(net.nodes.len(), 650);
    assert_eq!(net.lineage_mode, "exact_provenance");

    let mut idx_sim = idx;
    idx_sim.has_exact_lineage = false;
    let net_sim = build_agent_network(&idx_sim, &yr, 1);
    assert_eq!(net_sim.lineage_mode, "genetic_similarity");
}

#[test]
fn build_culture_network_returns_valid_payload() {
    let mut lex_sets = BTreeMap::new();
    lex_sets.insert(1, BTreeSet::from([0xAABB_CCDD_EEFF_0011u64]));
    lex_sets.insert(2, BTreeSet::from([0xAABB_CCDD_EEFF_0011u64]));

    let mut yr = make_hydrated_year(
        1,
        64,
        64,
        vec![
            make_agent(1, 10, 10, [0.1; 8], 1),
            make_agent(2, 11, 10, [0.1; 8], 1),
        ],
    );
    yr.lex_sets = lex_sets;

    let net = build_culture_network(&yr, 1);
    assert_eq!(net.year, 1);
    for item in &net.glossary {
        assert_eq!(item.symbol_bits_hex.len(), 16);
        assert!(item.glyph_svg.trim_start().starts_with("<svg"));
    }
}

#[test]
fn format_repro_command_and_build_comparison() {
    let mut ab_a = AblationConfig::default();
    let mut ab_b = AblationConfig::default();
    ab_b.ablate_tom = !ab_a.ablate_tom;
    ab_a.ablate_grammar = false;
    ab_b.ablate_grammar = true;

    let meta_p = make_meta(123, ProfileKind::PersistentWorld, ab_a);
    let meta_c = make_meta(123, ProfileKind::ResearchSweep, ab_b);

    let cmd_p = format_repro_command(&meta_p, 10, "out_a");
    let cmd_c = format_repro_command(&meta_c, 10, "out_b");
    assert!(cmd_p.contains("--profile persistent"), "persistent profile flag missing: {cmd_p}");
    assert!(cmd_p.contains("123"));
    assert!(cmd_c.contains("out_b"));

    let primary = RunIndex {
        meta: meta_p,
        years: vec![1, 2, 3],
        has_exact_lineage: true,
        has_localized_peaks: false,
        summaries: BTreeMap::from([
            (1, make_summary(1, 100, 10, 30.0)),
            (2, make_summary(2, 120, 20, 32.0)),
            (3, make_summary(3, 140, 30, 34.0)),
        ]),
        peaks: BTreeMap::new(),
        birth_parents: BTreeMap::new(),
        community_transitions: Vec::new(),
    };
    let compare = RunIndex {
        meta: meta_c,
        years: vec![2, 3, 4],
        has_exact_lineage: true,
        has_localized_peaks: false,
        summaries: BTreeMap::from([
            (2, make_summary(2, 90, 15, 29.0)),
            (3, make_summary(3, 85, 18, 28.0)),
            (4, make_summary(4, 80, 20, 27.0)),
        ]),
        peaks: BTreeMap::new(),
        birth_parents: BTreeMap::new(),
        community_transitions: Vec::new(),
    };

    let diff = build_comparison(&primary, &compare);
    assert_eq!(diff.aligned_years, vec![2, 3]);
    assert_eq!(diff.series.len(), 2);
    assert_eq!(diff.ablation_diffs.len(), 2);
    assert!(diff.repro_cmd_primary.contains("--profile persistent"));
}

// ---------------------------------------------------------------------------
// 7. Server Defaults & Router Contract
// ---------------------------------------------------------------------------

#[test]
fn server_config_defaults_to_loopback() {
    let cfg = ServerConfig::default();
    assert_eq!(cfg.bind, IpAddr::V4(Ipv4Addr::LOCALHOST));
    assert_eq!(cfg.port, 8080);
    assert!(!cfg.allow_non_loopback);
    assert_eq!(cfg.max_agents_bin, MAX_AGENTS_BIN_RECORDS);
    assert_eq!(cfg.max_xyz_zoom, MAX_XYZ_ZOOM);

    // Compile-time check of build_router contract signature.
    let _: fn(Arc<WorldStore>) -> axum::Router = build_router;
}
