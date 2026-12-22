use auton_core::{AblationConfig, ProfileKind};
use auton_translate::{
    AGENTS_BIN_RECORD_BYTES, ATLAS_PALETTE, AgentYearRecord, ClimateSummary, HydratedYear,
    LocoKind, MAX_AGENTS_BIN_RECORDS, MAX_XYZ_ZOOM, RasterLayer, ReproKind, RunMeta, SignalKind,
    TranslateError, XYZ_TILE_PX, cluster_color, encode_agents_bin, format_repro_command,
    render_glyph_svg, render_xyz_tile,
};
use proptest::prelude::*;
use std::collections::BTreeMap;

fn arb_raster_layer() -> impl Strategy<Value = RasterLayer> {
    prop_oneof![
        Just(RasterLayer::Terrain),
        Just(RasterLayer::Biomes),
        Just(RasterLayer::Flora),
        Just(RasterLayer::Temperature),
        Just(RasterLayer::Structures),
        Just(RasterLayer::Scent),
        Just(RasterLayer::Pathogens),
        Just(RasterLayer::Compaction),
        Just(RasterLayer::Marks),
        Just(RasterLayer::EmPulses),
        Just(RasterLayer::Culture),
    ]
}

fn arb_repro_kind() -> impl Strategy<Value = ReproKind> {
    prop_oneof![
        Just(ReproKind::AsexualFission),
        Just(ReproKind::Hermaphrodite),
        Just(ReproKind::MultiMatingType),
        Just(ReproKind::BinarySexual),
    ]
}

fn arb_loco_kind() -> impl Strategy<Value = LocoKind> {
    prop_oneof![
        Just(LocoKind::Terrestrial),
        Just(LocoKind::Amphibious),
        Just(LocoKind::Climbing),
    ]
}

fn arb_signal_kind() -> impl Strategy<Value = SignalKind> {
    prop_oneof![
        Just(SignalKind::Acoustic),
        Just(SignalKind::Chemical),
        Just(SignalKind::VisualDisplay),
        Just(SignalKind::Tactile),
        Just(SignalKind::ElectroMagnetic),
    ]
}

fn arb_profile_kind() -> impl Strategy<Value = ProfileKind> {
    prop_oneof![
        Just(ProfileKind::ResearchSweep),
        Just(ProfileKind::PersistentWorld),
    ]
}

fn arb_agent(width: u16, height: u16) -> impl Strategy<Value = AgentYearRecord> {
    (
        any::<u64>(),
        0..width.max(1),
        0..height.max(1),
        -50.0f32..500.0f32,
        any::<u32>(),
        0.1f32..200.0f32,
        0.0f32..1.0f32,
        arb_repro_kind(),
        arb_loco_kind(),
        arb_signal_kind(),
        prop::collection::vec("C-[SDP][0-9]{2}", 0..3),
    )
        .prop_map(
            |(
                id,
                x,
                y,
                z,
                age_ticks,
                body_mass_kg,
                homeothermy,
                repro_mode,
                loco_mode,
                signal_channel,
                community_ids,
            )| AgentYearRecord {
                id,
                x,
                y,
                z,
                age_ticks,
                genome: [0u8; 64],
                body_mass_kg,
                thermal_pref_c: 20.0,
                homeothermy,
                affiliation_polarity: 0.0,
                offspring_investment: 0.5,
                repro_mode,
                loco_mode,
                signal_channel,
                dialect_vec: [0.0; 8],
                co_parent_id: None,
                parent_a: None,
                parent_b: None,
                mounted_assembly: None,
                energy_frac: 1.0,
                hydration: 1.0,
                tissue_integrity: 1.0,
                community_ids,
            },
        )
}

fn make_agent(id: u64, x: u16, y: u16) -> AgentYearRecord {
    AgentYearRecord {
        id,
        x,
        y,
        z: 0.0,
        age_ticks: 0,
        genome: [0u8; 64],
        body_mass_kg: 1.0,
        thermal_pref_c: 20.0,
        homeothermy: 0.5,
        affiliation_polarity: 0.0,
        offspring_investment: 0.5,
        repro_mode: ReproKind::AsexualFission,
        loco_mode: LocoKind::Terrestrial,
        signal_channel: SignalKind::Acoustic,
        dialect_vec: [0.0; 8],
        co_parent_id: None,
        parent_a: None,
        parent_b: None,
        mounted_assembly: None,
        energy_frac: 1.0,
        hydration: 1.0,
        tissue_integrity: 1.0,
        community_ids: Vec::new(),
    }
}

fn empty_hydrated_year(width: u16, height: u16) -> HydratedYear {
    HydratedYear {
        year: 0,
        width,
        height,
        agents: Vec::new(),
        assemblies: Vec::new(),
        tom_edges: Vec::new(),
        lex_sets: BTreeMap::new(),
        communities: Vec::new(),
    }
}

fn arb_ablations() -> impl Strategy<Value = AblationConfig> {
    (
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(
            |(
                ablate_empowerment,
                ablate_curiosity,
                ablate_grammar,
                ablate_signals,
                ablate_imitation,
                ablate_tom,
                ablate_affiliation,
                ablate_pathogens,
                ablate_passes,
                ablate_beacon,
            )| AblationConfig {
                ablate_empowerment,
                ablate_curiosity,
                ablate_grammar,
                ablate_signals,
                ablate_imitation,
                ablate_tom,
                ablate_affiliation,
                ablate_pathogens,
                ablate_passes,
                ablate_beacon,
            },
        )
}

fn arb_run_meta() -> impl Strategy<Value = RunMeta> {
    (
        any::<u64>(),
        16u32..=1024,
        16u32..=1024,
        arb_profile_kind(),
        1u64..=10_000,
        arb_ablations(),
    )
        .prop_map(
            |(world_seed, grid_width, grid_height, profile, initial_agents, ablations)| RunMeta {
                schema_version: 2,
                world_seed,
                grid_width,
                grid_height,
                tile_meters: 4.0,
                profile,
                initial_agents,
                climate: ClimateSummary {
                    warm_edge_temp_c: 30.0,
                    lat_temp_span_c: 40.0,
                    wind_from_east: false,
                    axial_tilt_deg: 23.5,
                },
                ablations,
            },
        )
}

fn arb_bbox(width: u16, height: u16) -> impl Strategy<Value = Option<(f32, f32, f32, f32)>> {
    prop_oneof![
        Just(None),
        (
            0u16..width.max(1),
            0u16..height.max(1),
            0u16..width.max(1),
            0u16..height.max(1),
        )
            .prop_map(|(a, b, c, d)| {
                let (x0, x1) = (a.min(c) as f32, a.max(c) as f32);
                let (y0, y1) = (b.min(d) as f32, b.max(d) as f32);
                Some((x0, y0, x1, y1))
            }),
    ]
}

proptest! {
    // -----------------------------------------------------------------------
    // 1. cluster_color: deterministic & valid RGB / hex from ATLAS_PALETTE
    // -----------------------------------------------------------------------
    #[test]
    fn prop_cluster_color_deterministic_and_valid_hex(
        id in prop_oneof![
            "C-[SDP][0-9]{1,4}",
            "\\PC{0,32}",
        ]
    ) {
        let first = cluster_color(&id);
        let second = cluster_color(&id);
        prop_assert_eq!(first, second, "cluster_color must be deterministic");

        let (rgb, hex) = first;
        prop_assert!(
            ATLAS_PALETTE.contains(&(rgb, hex)),
            "cluster_color must return an entry from ATLAS_PALETTE, got ({:?}, {:?})",
            rgb,
            hex
        );
        prop_assert_eq!(hex.len(), 7, "hex color must be #rrggbb");
        prop_assert!(hex.starts_with('#'), "hex color must start with '#'");
        prop_assert!(
            hex[1..].bytes().all(|b| b.is_ascii_hexdigit()),
            "hex color digits must be ASCII hex: {:?}",
            hex
        );

        let r = u8::from_str_radix(&hex[1..3], 16).unwrap();
        let g = u8::from_str_radix(&hex[3..5], 16).unwrap();
        let b = u8::from_str_radix(&hex[5..7], 16).unwrap();
        prop_assert_eq!(rgb, [r, g, b], "RGB tuple must match parsed hex string");
    }

    // -----------------------------------------------------------------------
    // 2. encode_agents_bin: exact multiple of 24 bytes & bounded records
    // -----------------------------------------------------------------------
    #[test]
    fn prop_encode_agents_bin_layout_and_bounds(
        agents in prop::collection::vec(arb_agent(256, 256), 0..120),
        bbox in arb_bbox(256, 256),
        max_records in prop_oneof![
            0usize..=150,
            Just(MAX_AGENTS_BIN_RECORDS),
            MAX_AGENTS_BIN_RECORDS..=(MAX_AGENTS_BIN_RECORDS + 512),
        ]
    ) {
        let encoded = encode_agents_bin(&agents, bbox, max_records);
        let encoded_repeat = encode_agents_bin(&agents, bbox, max_records);
        prop_assert_eq!(&encoded, &encoded_repeat, "encode_agents_bin must be deterministic");

        prop_assert_eq!(
            AGENTS_BIN_RECORD_BYTES, 24,
            "AGENTS_BIN_RECORD_BYTES contract is 24"
        );
        prop_assert_eq!(
            encoded.len() % AGENTS_BIN_RECORD_BYTES,
            0,
            "output byte length {} must be a multiple of {}",
            encoded.len(),
            AGENTS_BIN_RECORD_BYTES
        );

        let record_count = encoded.len() / AGENTS_BIN_RECORD_BYTES;
        let effective_cap = max_records.min(MAX_AGENTS_BIN_RECORDS);
        prop_assert!(
            record_count <= effective_cap,
            "record_count {} exceeds cap {}",
            record_count,
            effective_cap
        );
        prop_assert!(
            record_count <= agents.len(),
            "record_count {} exceeds input agent count {}",
            record_count,
            agents.len()
        );

        if bbox.is_none() && agents.len() <= effective_cap {
            prop_assert_eq!(
                record_count,
                agents.len(),
                "unfiltered encode below cap must emit all agents"
            );
        }

        for chunk in encoded.chunks_exact(AGENTS_BIN_RECORD_BYTES) {
            let loco_mode = chunk[20];
            let color_idx = chunk[21];
            let reserved = u16::from_le_bytes([chunk[22], chunk[23]]);
            prop_assert!(loco_mode <= 2, "invalid loco_mode byte: {}", loco_mode);
            prop_assert!(
                color_idx < 12 || color_idx == 255,
                "color_idx must be 0..12 or 255 solitary, got {}",
                color_idx
            );
            prop_assert_eq!(reserved, 0, "reserved bytes [22..24] must be zero");
        }
    }

    // -----------------------------------------------------------------------
    // 3. render_xyz_tile: rejects z > MAX_XYZ_ZOOM or tx/ty >= 2^z
    // -----------------------------------------------------------------------
    #[test]
    fn prop_render_xyz_tile_rejects_bad_zoom(
        layer in arb_raster_layer(),
        z in (MAX_XYZ_ZOOM + 1)..=u8::MAX,
        tx in any::<u32>(),
        ty in any::<u32>(),
    ) {
        let hydrated = empty_hydrated_year(64, 64);
        let res = render_xyz_tile(&hydrated, layer, z, tx, ty);
        prop_assert!(
            matches!(res, Err(TranslateError::TileOutOfBounds { z: ez, tx: etx, ty: ety })
                if ez == z && etx == tx && ety == ty),
            "expected Err(TileOutOfBounds {{ z: {}, tx: {}, ty: {} }}), got {:?}",
            z,
            tx,
            ty,
            res
        );
    }

    #[test]
    fn prop_render_xyz_tile_rejects_oob_coords(
        layer in arb_raster_layer(),
        z in 0u8..=MAX_XYZ_ZOOM,
        oob_x in any::<bool>(),
        extra_x in 0u32..=10_000,
        extra_y in 0u32..=10_000,
    ) {
        let dim = 1u32 << z;
        let (tx, ty) = if oob_x {
            (dim.saturating_add(extra_x), extra_y % dim)
        } else {
            (extra_x % dim, dim.saturating_add(extra_y))
        };

        let hydrated = empty_hydrated_year(64, 64);
        let res = render_xyz_tile(&hydrated, layer, z, tx, ty);
        prop_assert!(
            matches!(res, Err(TranslateError::TileOutOfBounds { z: ez, tx: etx, ty: ety })
                if ez == z && etx == tx && ety == ty),
            "expected Err(TileOutOfBounds {{ z: {}, tx: {}, ty: {} }}), got {:?}",
            z,
            tx,
            ty,
            res
        );
    }

    #[test]
    fn prop_render_xyz_tile_valid_dimensions(
        layer in arb_raster_layer(),
        z in 0u8..=MAX_XYZ_ZOOM,
        raw_tx in any::<u32>(),
        raw_ty in any::<u32>(),
    ) {
        let dim = 1u32 << z;
        let tx = raw_tx % dim;
        let ty = raw_ty % dim;
        let hydrated = empty_hydrated_year(64, 64);
        let res = render_xyz_tile(&hydrated, layer, z, tx, ty);
        prop_assert!(res.is_ok(), "valid tile ({}, {}, {}) failed: {:?}", z, tx, ty, res);
        let tile = res.unwrap();
        prop_assert_eq!(tile.width, XYZ_TILE_PX);
        prop_assert_eq!(tile.height, XYZ_TILE_PX);
        prop_assert_eq!(tile.rgba.len(), (XYZ_TILE_PX * XYZ_TILE_PX * 4) as usize);
    }

    // -----------------------------------------------------------------------
    // 4. format_repro_command: always includes seed & ablation flags
    // -----------------------------------------------------------------------
    #[test]
    fn prop_format_repro_command_includes_seed_and_ablations(
        meta in arb_run_meta(),
        years in 1u32..=500,
        out_name in "[a-zA-Z0-9_-]{1,20}",
    ) {
        let cmd = format_repro_command(&meta, years, &out_name);
        let cmd_repeat = format_repro_command(&meta, years, &out_name);
        prop_assert_eq!(&cmd, &cmd_repeat, "format_repro_command must be deterministic");

        let seed_str = meta.world_seed.to_string();
        prop_assert!(
            cmd.contains(&seed_str),
            "repro command must include seed {}: {:?}",
            seed_str,
            cmd
        );

        if meta.profile == ProfileKind::PersistentWorld {
            prop_assert!(
                cmd.contains("--profile persistent"),
                "PersistentWorld repro command must include --profile persistent: {:?}",
                cmd
            );
        }

        let flags = [
            (meta.ablations.ablate_empowerment, "empowerment"),
            (meta.ablations.ablate_curiosity, "curiosity"),
            (meta.ablations.ablate_grammar, "grammar"),
            (meta.ablations.ablate_signals, "signals"),
            (meta.ablations.ablate_imitation, "imitation"),
            (meta.ablations.ablate_tom, "tom"),
            (meta.ablations.ablate_affiliation, "affiliation"),
            (meta.ablations.ablate_pathogens, "pathogens"),
            (meta.ablations.ablate_passes, "passes"),
            (meta.ablations.ablate_beacon, "beacon"),
        ];

        for (enabled, name) in flags {
            let hyphen = format!("--ablate-{name}");
            let underscore = format!("--ablate_{name}");
            let present = cmd.contains(&hyphen) || cmd.contains(&underscore);
            prop_assert_eq!(
                present,
                enabled,
                "ablation flag {} expected present={} in cmd: {:?}",
                name,
                enabled,
                cmd
            );
        }
    }

    // -----------------------------------------------------------------------
    // 5. render_glyph_svg: deterministic, clamped 16..=96, well-formed <svg>
    // -----------------------------------------------------------------------
    #[test]
    fn prop_render_glyph_svg_deterministic_and_well_formed(
        bits in any::<u64>(),
        size_px in any::<u32>(),
    ) {
        let svg1 = render_glyph_svg(bits, size_px);
        let svg2 = render_glyph_svg(bits, size_px);
        prop_assert_eq!(&svg1, &svg2, "render_glyph_svg must be deterministic");

        let trimmed = svg1.trim();
        prop_assert!(
            trimmed.starts_with("<svg"),
            "glyph SVG must start with '<svg': {:?}",
            trimmed
        );
        prop_assert!(
            trimmed.ends_with("</svg>"),
            "glyph SVG must end with '</svg>': {:?}",
            trimmed
        );
        prop_assert!(
            trimmed.contains('>'),
            "glyph SVG opening tag must be closed: {:?}",
            trimmed
        );

        let expected_size = size_px.clamp(16, 96);
        let width_attr = format!("width=\"{expected_size}\"");
        let height_attr = format!("height=\"{expected_size}\"");
        prop_assert!(
            trimmed.contains(&width_attr),
            "glyph SVG must clamp width to {}: {:?}",
            expected_size,
            trimmed
        );
        prop_assert!(
            trimmed.contains(&height_attr),
            "glyph SVG must clamp height to {}: {:?}",
            expected_size,
            trimmed
        );
    }
}

#[test]
fn encode_agents_bin_hard_caps_at_max_records() {
    let total = MAX_AGENTS_BIN_RECORDS + 128;
    let agents: Vec<AgentYearRecord> = (0..total as u64)
        .map(|i| make_agent(i, (i % 256) as u16, ((i / 256) % 256) as u16))
        .collect();

    let encoded = encode_agents_bin(&agents, None, total);
    assert_eq!(encoded.len() % AGENTS_BIN_RECORD_BYTES, 0);
    assert_eq!(
        encoded.len() / AGENTS_BIN_RECORD_BYTES,
        MAX_AGENTS_BIN_RECORDS
    );
}
