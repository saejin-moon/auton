//! Zero-LLM, strictly de-biased 3-tier translator (`Narrative` | `FieldJournal` | `Raw`).
//! Every narrative sentence is synthesized deterministically from verified physical/cognitive
//! data with zero anthropocentric or Western institutional labels.

use crate::cluster::{ClusterTransition, CommunityCluster};
use crate::index::RunIndex;
use serde::{Deserialize, Serialize};
use unosim_ca::{
    BaseTileStrata, BondPhase, DynamicTileState, MatterComp, PhysicalGeometry, StructuralAssembly,
};
use unosim_core::TICKS_PER_YEAR;
use unosim_mind::{
    ColdAgentMind, ExprNode, HotAgentState, LocomotionMode, MotorPrim, PeerPattern, ReproMode,
    SignalChannel, TypedOption,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TranslationMode {
    #[default]
    Narrative,
    FieldJournal,
    Raw,
}

impl TranslationMode {
    pub fn parse(s: Option<&str>) -> Self {
        match s.unwrap_or("narrative") {
            "field" | "field_journal" => Self::FieldJournal,
            "raw" => Self::Raw,
            _ => Self::Narrative,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Narrative => "narrative",
            Self::FieldJournal => "field",
            Self::Raw => "raw",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranslatedBlock {
    pub narrative: String,
    pub field_journal: String,
    pub raw_evidence: String,
}

impl TranslatedBlock {
    pub fn for_mode(&self, mode: TranslationMode) -> &str {
        match mode {
            TranslationMode::Narrative => &self.narrative,
            TranslationMode::FieldJournal => &self.field_journal,
            TranslationMode::Raw => &self.raw_evidence,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChronicleEntry {
    pub year: u32,
    pub category: &'static str,
    pub location: Option<(u16, u16)>,
    pub localized: bool,
    pub entity_ref: Option<String>,
    pub text: TranslatedBlock,
}

/// Human-readable short handle decoding packed `AgentId` (`(generation << 32) | index`).
pub fn format_agent_handle(id: u64) -> String {
    let gen_num = (id >> 32) as u32;
    let slot = (id & 0xFFFF_FFFF) as u32;
    format!("G{gen_num}-{slot}")
}

/// Fold all 64 bits of a `Lexicon` symbol waveform into an 8-hex unique identifier (prevents low-16 collisions).
pub fn format_symbol_hex(bits: u64) -> String {
    let folded = ((bits >> 32) ^ bits) as u32;
    format!("{folded:08X}")
}

fn compass_dir(dx: f32, dy: f32) -> &'static str {
    let ax = dx.abs();
    let ay = dy.abs();
    if ax < 2.0 && ay < 2.0 {
        return "in place";
    }
    let ns = if dy < -2.0 {
        "north"
    } else if dy > 2.0 {
        "south"
    } else {
        ""
    };
    let ew = if dx > 2.0 {
        "east"
    } else if dx < -2.0 {
        "west"
    } else {
        ""
    };
    match (ns, ew) {
        ("north", "east") => "northeast",
        ("north", "west") => "northwest",
        ("south", "east") => "southeast",
        ("south", "west") => "southwest",
        ("north", "") => "north",
        ("south", "") => "south",
        ("", "east") => "east",
        ("", "west") => "west",
        _ => "nearby",
    }
}

fn thermo_plain(h: f32) -> &'static str {
    if h >= 0.65 {
        "warm-blooded"
    } else if h <= 0.32 {
        "cold-blooded"
    } else {
        "partially warm-blooded"
    }
}

fn size_plain(mass_kg: f32) -> &'static str {
    if mass_kg < 32.0 {
        "small"
    } else if mass_kg > 82.0 {
        "heavy"
    } else {
        "mid-sized"
    }
}

fn social_noun(aff: f32, plural: bool) -> &'static str {
    if plural {
        if aff >= 0.25 {
            "close-knit companions"
        } else if aff <= -0.20 {
            "wary loners"
        } else {
            "loosely tolerant neighbors"
        }
    } else if aff >= 0.25 {
        "contact-seeking"
    } else if aff <= -0.20 {
        "solitary, cautious"
    } else {
        "socially neutral"
    }
}

pub fn biome_name(id: u8) -> &'static str {
    match id {
        0 => "Pelagic Ocean",
        1 => "Wetland Basin",
        2 => "Mesic Grassland",
        3 => "Dense Canopy",
        4 => "Arid Barrens",
        5 => "Boreal Taiga",
        6 => "Montane Slope",
        7 => "Alpine Tundra",
        _ => "Unclassified Ecozone",
    }
}

pub fn stratum_name(id: u8) -> &'static str {
    use unosim_worldgen::StratumMineral as SM;
    match id {
        x if x == SM::SoilAlluvium as u8 => "Soil / Alluvium",
        x if x == SM::Clay as u8 => "Clay",
        x if x == SM::Flint as u8 => "Flint / Chert",
        x if x == SM::Limestone as u8 => "Limestone",
        x if x == SM::Salt as u8 => "Rock Salt (Halite)",
        x if x == SM::Coal as u8 => "Coal / Organic Carbon",
        x if x == SM::BogIron as u8 => "Bog Iron",
        x if x == SM::Malachite as u8 => "Malachite (Copper Ore)",
        x if x == SM::Cassiterite as u8 => "Cassiterite (Tin Ore)",
        x if x == SM::LeadSilver as u8 => "Lead-Silver Ore (Galena)",
        x if x == SM::PlacerCopperGold as u8 => "Placer Copper-Gold",
        x if x == SM::Bedrock as u8 => "Bedrock",
        x if x == SM::Bauxite as u8 => "Bauxite (Aluminum Ore)",
        x if x == SM::BitumenOil as u8 => "Bitumen / Oil Shale",
        x if x == SM::SulfurSulfide as u8 => "Sulfur Sulfide",
        x if x == SM::Magnetite as u8 => "Magnetite (Iron Ore)",
        x if x == SM::ZincSphalerite as u8 => "Zinc Sphalerite",
        x if x == SM::QuartzSilica as u8 => "Quartz / Silica",
        x if x == SM::NitrateEvaporite as u8 => "Nitrate Evaporite",
        x if x == SM::DolomiteMg as u8 => "Dolomite (Magnesium)",
        x if x == SM::PhosphoriteP as u8 => "Phosphorite (Phosphorus)",
        x if x == SM::IlmeniteTi as u8 => "Ilmenite (Titanium Ore)",
        x if x == SM::CobaltiteCo as u8 => "Cobaltite (Cobalt Ore)",
        x if x == SM::SpodumeneLi as u8 => "Spodumene (Lithium Ore)",
        _ => "Bedrock",
    }
}

pub fn repro_label(m: ReproMode) -> &'static str {
    match m {
        ReproMode::AsexualFission => "asexual-fission",
        ReproMode::Hermaphrodite => "hermaphroditic",
        ReproMode::MultiMatingType => "multi-mating-type",
        ReproMode::BinarySexual => "binary-sexual",
    }
}

pub fn loco_label(m: LocomotionMode) -> &'static str {
    match m {
        LocomotionMode::Terrestrial => "terrestrial",
        LocomotionMode::Amphibious => "amphibious",
        LocomotionMode::Climbing => "climbing",
    }
}

pub fn channel_label(c: SignalChannel) -> &'static str {
    match c {
        SignalChannel::Acoustic => "acoustic",
        SignalChannel::Chemical => "chemical",
        SignalChannel::VisualDisplay => "visual-display",
        SignalChannel::Tactile => "tactile",
        SignalChannel::ElectroMagnetic => "electromagnetic",
    }
}

pub fn motor_name(p: MotorPrim) -> &'static str {
    match p {
        MotorPrim::Move => "Move",
        MotorPrim::Grasp => "Grasp",
        MotorPrim::Release => "Release",
        MotorPrim::ApplyForce => "ApplyForce",
        MotorPrim::ScratchMark => "ScratchMark",
        MotorPrim::Bind => "Bind",
        MotorPrim::Unbind => "Unbind",
        MotorPrim::Mount => "Mount",
        MotorPrim::Dismount => "Dismount",
        MotorPrim::Ingest => "Ingest",
        MotorPrim::EmitSignal => "EmitSignal",
        MotorPrim::EmitScent => "EmitScent",
        MotorPrim::SocialContact => "SocialContact",
        MotorPrim::ProvisionDependent => "ProvisionDependent",
        MotorPrim::Mate => "Mate",
        MotorPrim::Rest => "Rest",
    }
}

pub fn sensor_field_name(f: u8) -> &'static str {
    match f % 8 {
        0 => "internal energy",
        1 => "hydration",
        2 => "local flora",
        3 => "nearby peers",
        4 => "held matter class",
        5 => "local temperature",
        6 => "nearby assembly/fauna/EM",
        _ => "nearby marks/scent",
    }
}

pub fn element_symbol(id: u8) -> &'static str {
    const SYMS: [&str; 24] = [
        "H", "C", "N", "O", "Na", "Mg", "Al", "Si", "P", "S", "Cl", "K",
        "Ca", "Ti", "Fe", "Co", "Ni", "Cu", "Zn", "Sn", "Pb", "Ag", "Au", "Li",
    ];
    SYMS.get(id as usize).copied().unwrap_or("?")
}

pub fn describe_matter(comp: &MatterComp, temp_k: f32) -> String {
    let p = comp.derive_props(temp_k);
    let mut elems: Vec<(&str, f32)> = Vec::new();
    for s in 0..comp.grams.len() {
        if comp.grams[s] > 0.5 && (comp.ids[s] as usize) < 24 {
            elems.push((element_symbol(comp.ids[s]), comp.grams[s]));
        }
    }
    elems.sort_by(|a, b| b.1.total_cmp(&a.1));
    let formula = if elems.is_empty() {
        "empty".to_string()
    } else {
        elems
            .iter()
            .take(3)
            .map(|(sym, g)| format!("{sym}:{g:.0}g"))
            .collect::<Vec<_>>()
            .join("+")
    };
    let phase = match comp.bond {
        BondPhase::Metallic => "metallic",
        BondPhase::CovalentNetwork => "mineral/siliceous",
        BondPhase::IonicBrine => "aqueous brine",
        BondPhase::MolecularOrg => "organic",
        BondPhase::Gas => "gas",
    };
    format!("{:.2} kg {} ({}) at {:.0}°C", p.mass_kg, phase, formula, temp_k - 273.15)
}

pub fn describe_external_mask(mask: u64) -> String {
    if mask == 0 {
        return "any scene".to_string();
    }
    let mut cues = Vec::new();
    if (mask & 0x3) != 0 {
        cues.push("flora present");
    }
    if ((mask >> 2) & 0x3) != 0 {
        cues.push("water present");
    }
    if ((mask >> 4) & 0x7) != 0 {
        cues.push("holding matter");
    }
    if ((mask >> 7) & 0x3) != 0 {
        cues.push("elevated heat");
    }
    if ((mask >> 9) & 1) != 0 {
        cues.push("surface mark");
    }
    if ((mask >> 10) & 1) != 0 {
        cues.push("nearby assembly");
    }
    if ((mask >> 11) & 1) != 0 {
        cues.push("nearby fauna");
    }
    if cues.is_empty() {
        format!("mask 0x{:04X}", mask & 0xFFFF)
    } else {
        cues.join(", ")
    }
}

pub fn translate_option(opt: &TypedOption) -> String {
    let len = (opt.step_len as usize).clamp(1, 8);
    let seq: Vec<&str> = opt.steps[..len].iter().map(|s| motor_name(s.prim)).collect();
    format!(
        "{} ({} step{}, used {}×, avg reward {:+.2}) when [{}]",
        seq.join(" → "),
        len,
        if len == 1 { "" } else { "s" },
        opt.uses,
        opt.mean_reward,
        describe_external_mask(opt.init_mask),
    )
}

pub fn translate_grammar_expr(pool: &[ExprNode], idx: u16, depth: u8) -> String {
    if depth >= 6 || idx == 0 || (idx as usize) >= pool.len() {
        return "…".to_string();
    }
    match pool[idx as usize] {
        ExprNode::Empty => "empty".to_string(),
        ExprNode::SensorPred {
            field,
            threshold_bin,
            greater_than,
        } => format!(
            "{} {} bin {}",
            sensor_field_name(field),
            if greater_than { ">" } else { "<=" },
            threshold_bin
        ),
        ExprNode::MotorAtom { prim, param } => {
            format!("{}({})", motor_name(MotorPrim::from_u8(prim)), param)
        }
        ExprNode::Seq { lhs, rhs } => format!(
            "{} then {}",
            translate_grammar_expr(pool, lhs, depth + 1),
            translate_grammar_expr(pool, rhs, depth + 1)
        ),
        ExprNode::Cause { cause, effect } => format!(
            "when [{}] → [{}]",
            translate_grammar_expr(pool, cause, depth + 1),
            translate_grammar_expr(pool, effect, depth + 1)
        ),
        ExprNode::Cond {
            cond,
            then_br,
            else_br,
        } => format!(
            "if [{}] then [{}] else [{}]",
            translate_grammar_expr(pool, cond, depth + 1),
            translate_grammar_expr(pool, then_br, depth + 1),
            translate_grammar_expr(pool, else_br, depth + 1)
        ),
        ExprNode::Neg { inner } => format!("not [{}]", translate_grammar_expr(pool, inner, depth + 1)),
        ExprNode::Loop {
            cond,
            body,
            max_iters,
        } => format!(
            "repeat <= {}× while [{}]: [{}]",
            max_iters,
            translate_grammar_expr(pool, cond, depth + 1),
            translate_grammar_expr(pool, body, depth + 1)
        ),
        ExprNode::ExpectOther {
            pattern,
            cond,
            action,
        } => {
            let pat = match pattern {
                PeerPattern::AnyNearby => "any nearby peer".to_string(),
                PeerPattern::Individual(aid) => format!("organism #{}", aid.as_u64()),
                PeerPattern::SurfaceMask { value, .. } => format!("peers with surface 0x{:04X}", value & 0xFFFF),
                PeerPattern::ScentMask { value, .. } => format!("peers with scent 0x{:04X}", value & 0xFFFF),
                PeerPattern::MarkMotif(m) => format!("peers near mark 0x{:04X}", m & 0xFFFF),
            };
            format!(
                "when [{}], expects {} to [{}]",
                translate_grammar_expr(pool, cond, depth + 1),
                pat,
                translate_grammar_expr(pool, action, depth + 1)
            )
        }
    }
}

pub fn translate_agent(
    year: u32,
    hot: &HotAgentState,
    cold: &ColdAgentMind,
    held: Option<&(MatterComp, PhysicalGeometry, f32)>,
    path: &[(u32, u16, u16)],
    communities: &[String],
) -> TranslatedBlock {
    let g = &cold.genome;
    let handle = format_agent_handle(hot.id.as_u64());
    let age_y = (hot.age_ticks as f32) / (TICKS_PER_YEAR as f32);
    let thermo = if g.thermoregulation_homeothermy() >= 0.60 {
        "endotherm"
    } else if g.thermoregulation_homeothermy() <= 0.35 {
        "ectotherm"
    } else {
        "mesotherm"
    };
    let carried = held
        .map(|(c, _, tk)| format!("carrying {}", describe_matter(c, *tk)))
        .unwrap_or_else(|| "carrying nothing".to_string());
    let comm_str = if communities.is_empty() {
        "roaming on its own".to_string()
    } else {
        format!("part of {}", communities.join(", "))
    };
    let top_opt = cold
        .options
        .iter()
        .filter(|o| o.occupied)
        .max_by_key(|o| (o.distinct_prim_count(), o.uses))
        .map(translate_option)
        .unwrap_or_else(|| "still improvising basic survival moves".to_string());
    let warm_bonds = cold
        .tom_models
        .iter()
        .filter(|m| m.occupied && (m.valence_ema > 0.05 || m.attachment > 0.1))
        .count();
    let fear_bonds = cold
        .tom_models
        .iter()
        .filter(|m| m.occupied && m.fear > 0.15)
        .count();
    let lex_n = cold.lexicon.iter().filter(|l| l.occupied).count();
    let cap_kcal = g.energy_capacity_kcal().max(1.0);
    let vitality = if hot.tissue_integrity < 0.45 || hot.energy_kcal < cap_kcal * 0.25 {
        "weakened and hungry"
    } else if hot.pathogen_load > 0.15 {
        "fighting off an infection"
    } else if hot.energy_kcal > cap_kcal * 0.70 && hot.tissue_integrity > 0.80 {
        "well-fed and thriving"
    } else {
        "holding steady"
    };
    let travel_clause = if path.len() >= 2 {
        let first = path.first().unwrap();
        let last = path.last().unwrap();
        let dx = last.1 as f32 - first.1 as f32;
        let dy = last.2 as f32 - first.2 as f32;
        let dist = unosim_core::math::sqrtf(dx * dx + dy * dy);
        if dist >= 3.0 {
            format!(
                " Over {} tracked years it ranged {:.0} tiles {}.",
                path.len(),
                dist,
                compass_dir(dx, dy)
            )
        } else {
            format!(" It has stayed near the same ground for {} years.", path.len())
        }
    } else {
        String::new()
    };

    let narrative = format!(
        "In Year {}, {} is a {:.1}-year-old {}, {} {} forager (~{:.0} kg, {}), {} at ({}, {}) — {}. It is {}, remembers {} trusted peer{} and {} feared peer{}, knows {} learned signal{}, and favors [{}].{}",
        year,
        handle,
        age_y,
        size_plain(g.body_mass_kg()),
        thermo_plain(g.thermoregulation_homeothermy()),
        loco_label(g.locomotion_mode()),
        g.body_mass_kg(),
        social_noun(g.affiliation_polarity(), false),
        vitality,
        hot.x,
        hot.y,
        carried,
        comm_str,
        warm_bonds,
        if warm_bonds == 1 { "" } else { "s" },
        fear_bonds,
        if fear_bonds == 1 { "" } else { "s" },
        lex_n,
        if lex_n == 1 { "" } else { "s" },
        top_opt,
        travel_clause,
    );
    let field_journal = format!(
        "{} (#{}) · {:.1} kg {} ({}, {}, pref {:.1}°C, endo {:.2}, aff {:+.2}, {} signaling) · age {:.1}y · pos ({},{}) · {} · {} · path pts: {}",
        handle,
        hot.id.as_u64(),
        g.body_mass_kg(),
        thermo,
        repro_label(g.repro_mode()),
        loco_label(g.locomotion_mode()),
        g.thermal_pref_c(),
        g.thermoregulation_homeothermy(),
        g.affiliation_polarity(),
        channel_label(g.preferred_signal_channel()),
        age_y,
        hot.x,
        hot.y,
        carried,
        comm_str,
        path.len(),
    );
    let raw_evidence = format!(
        "AgentId={} pos=({},{},{:.1}m) energy={:.0}/{:.0}kcal hyd={:.2} core_T={:.1}C integrity={:.2} pain={:.2} pathogen={:.2} immune={:.2} dialect=[{:.2},{:.2},{:.2},{:.2}]",
        hot.id.as_u64(),
        hot.x,
        hot.y,
        hot.z,
        hot.energy_kcal,
        g.energy_capacity_kcal(),
        hot.hydration,
        hot.core_temp_c,
        hot.tissue_integrity,
        hot.pain,
        hot.pathogen_load,
        hot.immune_response,
        cold.dialect_vec[0],
        cold.dialect_vec[1],
        cold.dialect_vec[2],
        cold.dialect_vec[3],
    );
    TranslatedBlock {
        narrative,
        field_journal,
        raw_evidence,
    }
}

pub fn translate_tile(
    x: u16,
    y: u16,
    base: &BaseTileStrata,
    dyn_tile: Option<&DynamicTileState>,
    mark_count: usize,
    item_count: usize,
) -> TranslatedBlock {
    let eff_elev = base.elevation_m + dyn_tile.map(|d| d.elevation_delta_m).unwrap_or(0.0);
    let temp = dyn_tile
        .map(|d| d.temperature_c)
        .unwrap_or(base.temperature_mean_c);
    let water = dyn_tile
        .map(|d| d.water_depth_m)
        .unwrap_or(if base.river_discharge > 25.0 { 0.4 } else { 0.0 });
    let flora = dyn_tile.map(|d| d.flora_kcal).unwrap_or_else(|| {
        if base.elevation_m > 0.0 && base.elevation_m < 195.0 {
            (base.soil_npk * base.surface_moisture * 4800.0).clamp(0.0, 5500.0)
        } else {
            0.0
        }
    });
    let wall = dyn_tile.map(|d| d.solid_wall_height).unwrap_or(0.0);
    let roof = dyn_tile.map(|d| d.roof_occlusion).unwrap_or(0.0);
    let path = dyn_tile.map(|d| d.pathogen_load).unwrap_or(0.0);
    let scent = dyn_tile.map(|d| d.scent_intensity).unwrap_or(0.0);
    let top_strata = stratum_name(base.strata_layers[0]);

    let flora_desc = if eff_elev <= 0.0 {
        "open ocean water"
    } else if flora > 1200.0 {
        "thick edible growth"
    } else if flora > 400.0 {
        "patchy forage"
    } else if flora > 60.0 {
        "sparse scrub"
    } else {
        "bare ground"
    };
    let mut signs = Vec::new();
    if wall > 0.25 || roof > 0.15 {
        signs.push(format!("constructed cover ({:.1} m walls, {:.0}% roof)", wall, roof * 100.0));
    }
    if mark_count > 0 {
        signs.push(format!("{} scratched mark{}", mark_count, if mark_count == 1 { "" } else { "s" }));
    }
    if item_count > 0 {
        signs.push(format!("{} loose item{}", item_count, if item_count == 1 { "" } else { "s" }));
    }
    if path > 0.12 {
        signs.push("lingering disease traces".to_string());
    }
    let sign_clause = if signs.is_empty() {
        "No obvious traces of construction or manipulation lie on the surface.".to_string()
    } else {
        format!("On the ground: {}.", signs.join(", "))
    };
    let narrative = format!(
        "At ({}, {}), {} sits at {:.0} m elevation over {} ({:.1}°C, {}). {}",
        x,
        y,
        biome_name(base.biome_id),
        eff_elev,
        top_strata,
        temp,
        flora_desc,
        sign_clause,
    );
    let field_journal = format!(
        "({},{}) · {} · elev {:.1}m · T {:.1}C · H2O {:.2}m · flora {:.0}kcal · wall {:.1}m · roof {:.0}% · pathogen {:.3} · scent {:.2} · top stratum: {}",
        x,
        y,
        biome_name(base.biome_id),
        eff_elev,
        temp,
        water,
        flora,
        wall,
        roof * 100.0,
        path,
        scent,
        top_strata,
    );
    let strata_list: Vec<&str> = base.strata_layers.iter().map(|&s| stratum_name(s)).collect();
    let raw_evidence = format!(
        "base_elev={:.2}m delta={:.2}m Q={:.1} precip={:.2} moist={:.2} npk={:.2} basin={} strata=[{}]",
        base.elevation_m,
        dyn_tile.map(|d| d.elevation_delta_m).unwrap_or(0.0),
        base.river_discharge,
        base.precipitation,
        base.surface_moisture,
        base.soil_npk,
        base.basin_id,
        strata_list.join(", "),
    );
    TranslatedBlock {
        narrative,
        field_journal,
        raw_evidence,
    }
}

pub fn translate_community(c: &CommunityCluster, path: &[(u32, f32, f32, usize)]) -> TranslatedBlock {
    let active_years = path.len();
    let bond_desc = match c.layer {
        crate::cluster::CommunityLayer::Social => "bound together by mutual trust and repeated contact",
        crate::cluster::CommunityLayer::Dialect => "linked by a shared regional signaling dialect",
        crate::cluster::CommunityLayer::Spatial => "sharing the same home range",
    };
    let movement_story = if path.len() >= 2 {
        let first = path.first().unwrap();
        let last = path.last().unwrap();
        let dx = last.1 - first.1;
        let dy = last.2 - first.2;
        let dist = unosim_core::math::sqrtf(dx * dx + dy * dy);
        let size_change = if last.3 > first.3 {
            format!("growing from {} to {}", first.3, last.3)
        } else if last.3 < first.3 {
            format!("dwindling from {} to {}", first.3, last.3)
        } else {
            format!("holding steady at {} members", last.3)
        };
        if dist >= 4.0 {
            format!(
                "Over {} tracked years they have drifted {:.0} tiles {}, {}.",
                active_years,
                dist,
                compass_dir(dx, dy),
                size_change
            )
        } else {
            format!(
                "They have remained anchored near the same range for {} years, {}.",
                active_years, size_change
            )
        }
    } else {
        "This grouping first appeared in the current snapshot year.".to_string()
    };
    let narrative = format!(
        "{} is a gathering of {} {}, {} {} (~{:.0} kg), {} around ({:.0}, {:.0}) in Year {}. {}",
        c.id,
        c.members.len(),
        size_plain(c.mean_mass_kg),
        thermo_plain(c.mean_homeothermy),
        social_noun(c.mean_affiliation, true),
        c.mean_mass_kg,
        bond_desc,
        c.centroid.0,
        c.centroid.1,
        c.year,
        movement_story,
    );
    let field_journal = format!(
        "{} ({}) · {} members · centroid ({:.1},{:.1}) · mass {:.1}kg · endo {:.2} · aff {:+.2} · repro A:{}/H:{}/M:{}/B:{}",
        c.id,
        c.layer.key(),
        c.members.len(),
        c.centroid.0,
        c.centroid.1,
        c.mean_mass_kg,
        c.mean_homeothermy,
        c.mean_affiliation,
        c.repro_counts[0],
        c.repro_counts[1],
        c.repro_counts[2],
        c.repro_counts[3],
    );
    let raw_evidence = format!(
        "id={} layer={:?} year={} members={:?} parents={:?} path_len={}",
        c.id,
        c.layer,
        c.year,
        c.members,
        c.parent_ids,
        path.len(),
    );
    TranslatedBlock {
        narrative,
        field_journal,
        raw_evidence,
    }
}

pub fn translate_assembly(asm: &StructuralAssembly) -> TranslatedBlock {
    let max_t = asm
        .nodes
        .iter()
        .map(|n| n.temp_k - 273.15)
        .fold(f32::NEG_INFINITY, f32::max);
    let max_t = if max_t.is_finite() { max_t } else { 20.0 };
    let hollow_n = asm.nodes.iter().filter(|n| n.geom.hollowness > 0.35).count();
    let fluid_n = asm
        .nodes
        .iter()
        .filter(|n| n.cavity_fluid.total_grams() > 1.0)
        .count();
    let mut traits = Vec::new();
    if hollow_n > 0 {
        traits.push(if fluid_n > 0 {
            format!("{} hollow vessel{} holding stored fluid", hollow_n, if hollow_n == 1 { "" } else { "s" })
        } else {
            format!("{} empty hollow cavity node{}", hollow_n, if hollow_n == 1 { "" } else { "s" })
        });
    }
    if max_t > 75.0 {
        traits.push(format!("glowing hot at {:.0}°C", max_t));
    }
    if asm.cache.has_axle {
        traits.push("a rotating axle".to_string());
    }
    if asm.cache.open_circuit_emf_v > 0.05 {
        traits.push(format!("{:.2} V electrical potential", asm.cache.open_circuit_emf_v));
    }
    let extra = if traits.is_empty() {
        "a simple bound physical cluster".to_string()
    } else {
        format!("featuring {}", traits.join(", "))
    };
    let narrative = format!(
        "Assembly #{} binds {} piece{} of shaped matter ({:.2} kg total) — {}.",
        asm.id.as_u64(),
        asm.nodes.len(),
        if asm.nodes.len() == 1 { "" } else { "s" },
        asm.cache.total_mass_kg,
        extra,
    );
    let field_journal = format!(
        "Assembly #{} · {} nodes / {} joints · {:.2} kg · maxT {:.1}C · EMF {:.2}V · I {:.2}A · omega {:.2} rad/s · wing {:.2}m²",
        asm.id.as_u64(),
        asm.nodes.len(),
        asm.joints.len(),
        asm.cache.total_mass_kg,
        max_t,
        asm.cache.open_circuit_emf_v,
        asm.circuit_current_a,
        asm.angular_vel_rad_s,
        asm.cache.effective_wing_area_m2,
    );
    let nodes_desc: Vec<String> = asm
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| format!("n{}:{}", i, describe_matter(&n.comp, n.temp_k)))
        .collect();
    let raw_evidence = format!(
        "id={} pos=({:.1},{:.1},{:.1}) v=({:.2},{:.2},{:.2}) loop={} axle={} nodes=[{}]",
        asm.id.as_u64(),
        asm.x_m,
        asm.y_m,
        asm.z_m,
        asm.vx_m_s,
        asm.vy_m_s,
        asm.vz_m_s,
        asm.cache.has_conductive_loop,
        asm.cache.has_axle,
        nodes_desc.join("; "),
    );
    TranslatedBlock {
        narrative,
        field_journal,
        raw_evidence,
    }
}

pub fn build_thermal_entry(year: u32, temp_c: f32, loc: Option<(u16, u16)>) -> ChronicleEntry {
    match loc {
        Some((x, y)) => ChronicleEntry {
            year,
            category: "Thermal/Material",
            location: Some((x, y)),
            localized: true,
            entity_ref: None,
            text: TranslatedBlock {
                narrative: format!(
                    "In Year {}, localized heating near tile ({}, {}) reached {:.1}°C.",
                    year, x, y, temp_c
                ),
                field_journal: format!("Y{:03} · Localized thermal peak {:.1}°C at ({}, {})", year, temp_c, x, y),
                raw_evidence: format!("year={} localized=true max_temp_c={:.2} pos=({},{})", year, temp_c, x, y),
            },
        },
        None => ChronicleEntry {
            year,
            category: "Thermal/Material",
            location: None,
            localized: false,
            entity_ref: None,
            text: TranslatedBlock {
                narrative: format!(
                    "In Year {}, a new world-wide thermal record of {:.1}°C was observed (unlocalized intra-year peak).",
                    year, temp_c
                ),
                field_journal: format!("Y{:03} · World-wide thermal record {:.1}°C (unlocalized)", year, temp_c),
                raw_evidence: format!("year={} localized=false max_temp_c={:.2}", year, temp_c),
            },
        },
    }
}

/// Synthesize deterministic cross-year chronicle entries from `RunIndex` deltas, `yearly_peaks`,
/// and community `Split`/`Merge` transitions.
pub fn synthesize_chronicle(index: &RunIndex) -> Vec<ChronicleEntry> {
    let mut entries = Vec::new();
    let mut prev_s: Option<&unosim_sim::YearlySummary> = None;

    for &yr in &index.years {
        let Some(cur) = index.summaries.get(&yr) else {
            continue;
        };
        if yr == 0 {
            entries.push(ChronicleEntry {
                year: 0,
                category: "Demographic",
                location: None,
                localized: false,
                entity_ref: None,
                text: TranslatedBlock {
                    narrative: format!(
                        "Year 0 baseline: {} founder organisms dispersed across a {}×{} world (mean mass {:.1} kg, homeothermy {:.2}, dialect divergence {:.2}).",
                        cur.population,
                        index.meta.grid_width,
                        index.meta.grid_height,
                        cur.mean_body_mass_kg,
                        cur.mean_homeothermy,
                        cur.mean_dialect_divergence,
                    ),
                    field_journal: format!(
                        "Y000 · pop={} · {}x{} · mass={:.1}kg · endo={:.2} · repro={}/{}/{}/{}",
                        cur.population,
                        index.meta.grid_width,
                        index.meta.grid_height,
                        cur.mean_body_mass_kg,
                        cur.mean_homeothermy,
                        cur.repro_counts[0],
                        cur.repro_counts[1],
                        cur.repro_counts[2],
                        cur.repro_counts[3],
                    ),
                    raw_evidence: format!("seed={} size={}x{} start_pop={}", index.meta.world_seed, index.meta.grid_width, index.meta.grid_height, cur.population),
                },
            });
            prev_s = Some(cur);
            continue;
        }

        if let Some(prev) = prev_s {
            let db = cur.total_births.saturating_sub(prev.total_births);
            let dd = cur.total_deaths.saturating_sub(prev.total_deaths);
            // Demographic milestone (extinction, rebound, or >25% swing)
            if cur.population == 0 && prev.population > 0 {
                entries.push(ChronicleEntry {
                    year: yr,
                    category: "Demographic",
                    location: None,
                    localized: false,
                    entity_ref: None,
                    text: TranslatedBlock {
                        narrative: format!(
                            "In Year {}, the last surviving lineage ended (population {} → 0; {} live physical assemblies remain standing on the landscape).",
                            yr, prev.population, cur.live_assemblies
                        ),
                        field_journal: format!("Y{:03} · Extinction ({} → 0) · lingering assemblies={}", yr, prev.population, cur.live_assemblies),
                        raw_evidence: format!("year={} prev_pop={} cur_pop=0 births_yr={} deaths_yr={}", yr, prev.population, db, dd),
                    },
                });
            } else if prev.population > 0 {
                let ratio = (cur.population as f32) / (prev.population as f32);
                if ratio >= 1.25 || ratio <= 0.72 || yr == 1 {
                    let trend = if cur.population >= prev.population { "expanded" } else { "contracted" };
                    entries.push(ChronicleEntry {
                        year: yr,
                        category: "Demographic",
                        location: None,
                        localized: false,
                        entity_ref: None,
                        text: TranslatedBlock {
                            narrative: format!(
                                "In Year {}, population {} from {} to {} ({} births, {} deaths, {} cross-chunk migrations).",
                                yr,
                                trend,
                                prev.population,
                                cur.population,
                                db,
                                dd,
                                cur.total_migrations.saturating_sub(prev.total_migrations),
                            ),
                            field_journal: format!("Y{:03} · pop {} → {} (b=+{} d=+{})", yr, prev.population, cur.population, db, dd),
                            raw_evidence: format!("year={} prev_pop={} cur_pop={} births_yr={} deaths_yr={}", yr, prev.population, cur.population, db, dd),
                        },
                    });
                }
            }

            // Thermal events: prefer localized `yearly_peaks` if present, else world-wide record delta
            if let Some(pk) = index.peaks.get(&yr) {
                if pk.max_temp_c >= 120.0 {
                    entries.push(build_thermal_entry(yr, pk.max_temp_c, Some((pk.max_temp_x, pk.max_temp_y))));
                }
                if pk.peak_pathogen >= 0.12 {
                    entries.push(ChronicleEntry {
                        year: yr,
                        category: "Ecological/Epidemic",
                        location: Some((pk.peak_pathogen_x, pk.peak_pathogen_y)),
                        localized: true,
                        entity_ref: None,
                        text: TranslatedBlock {
                            narrative: format!(
                                "In Year {}, localized pathogen concentration near ({}, {}) peaked at {:.3}.",
                                yr, pk.peak_pathogen_x, pk.peak_pathogen_y, pk.peak_pathogen
                            ),
                            field_journal: format!("Y{:03} · Localized pathogen peak {:.3} at ({},{})", yr, pk.peak_pathogen, pk.peak_pathogen_x, pk.peak_pathogen_y),
                            raw_evidence: format!("year={} localized=true peak_pathogen={:.4} pos=({},{})", yr, pk.peak_pathogen, pk.peak_pathogen_x, pk.peak_pathogen_y),
                        },
                    });
                }
            } else {
                if cur.max_temp_c > prev.max_temp_c + 15.0 && cur.max_temp_c >= 100.0 {
                    entries.push(build_thermal_entry(yr, cur.max_temp_c, None));
                }
                if cur.peak_pathogen_load > prev.peak_pathogen_load + 0.05 {
                    entries.push(ChronicleEntry {
                        year: yr,
                        category: "Ecological/Epidemic",
                        location: None,
                        localized: false,
                        entity_ref: None,
                        text: TranslatedBlock {
                            narrative: format!(
                                "In Year {}, a new world-wide pathogen load record of {:.3} was observed (unlocalized intra-year peak).",
                                yr, cur.peak_pathogen_load
                            ),
                            field_journal: format!("Y{:03} · World-wide pathogen record {:.3} (unlocalized)", yr, cur.peak_pathogen_load),
                            raw_evidence: format!("year={} localized=false peak_pathogen_load={:.4}", yr, cur.peak_pathogen_load),
                        },
                    });
                }
            }

            // Evolutionary shift
            if cur.population > 0 && prev.population > 0 {
                let d_endo = cur.mean_homeothermy - prev.mean_homeothermy;
                let d_aff = cur.mean_affiliation_polarity - prev.mean_affiliation_polarity;
                if d_endo.abs() >= 0.08 || d_aff.abs() >= 0.12 {
                    entries.push(ChronicleEntry {
                        year: yr,
                        category: "Evolution",
                        location: None,
                        localized: false,
                        entity_ref: None,
                        text: TranslatedBlock {
                            narrative: format!(
                                "In Year {}, surviving lineages shifted physiologically: mean homeothermy moved {:.2} → {:.2} and affiliation polarity moved {:+.2} → {:+.2}.",
                                yr, prev.mean_homeothermy, cur.mean_homeothermy, prev.mean_affiliation_polarity, cur.mean_affiliation_polarity
                            ),
                            field_journal: format!(
                                "Y{:03} · Trait drift: endo {:.2}→{:.2}, aff {:+.2}→{:+.2}, mass {:.1}kg",
                                yr, prev.mean_homeothermy, cur.mean_homeothermy, prev.mean_affiliation_polarity, cur.mean_affiliation_polarity, cur.mean_body_mass_kg
                            ),
                            raw_evidence: format!(
                                "year={} d_endo={:+.3} d_aff={:+.3} repro={:?}",
                                yr, d_endo, d_aff, cur.repro_counts
                            ),
                        },
                    });
                }
            }
        }
        prev_s = Some(cur);
    }

    for tr in &index.community_transitions {
        match tr {
            ClusterTransition::Split {
                year,
                layer,
                parent_id,
                child_ids,
            } => entries.push(ChronicleEntry {
                year: *year,
                category: "Communal",
                location: None,
                localized: false,
                entity_ref: Some(parent_id.clone()),
                text: TranslatedBlock {
                    narrative: format!(
                        "In Year {}, {} {} diverged into {} distinct groups ({}).",
                        year,
                        layer.label(),
                        parent_id,
                        child_ids.len(),
                        child_ids.join(", ")
                    ),
                    field_journal: format!("Y{:03} · Split: {} → [{}]", year, parent_id, child_ids.join(", ")),
                    raw_evidence: format!("year={} layer={:?} split={} children={:?}", year, layer, parent_id, child_ids),
                },
            }),
            ClusterTransition::Merge {
                year,
                layer,
                parent_ids,
                child_id,
            } => entries.push(ChronicleEntry {
                year: *year,
                category: "Communal",
                location: None,
                localized: false,
                entity_ref: Some(child_id.clone()),
                text: TranslatedBlock {
                    narrative: format!(
                        "In Year {}, {}s {} converged into {}.",
                        year,
                        layer.label(),
                        parent_ids.join(" & "),
                        child_id
                    ),
                    field_journal: format!("Y{:03} · Merge: [{}] → {}", year, parent_ids.join(", "), child_id),
                    raw_evidence: format!("year={} layer={:?} parents={:?} merged={}", year, layer, parent_ids, child_id),
                },
            }),
        }
    }

    entries.sort_by(|a, b| a.year.cmp(&b.year).then_with(|| a.category.cmp(b.category)));
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use unosim_mind::{ExprNode, MotorPrim, TypedOption};

    #[test]
    fn translations_enforce_debiased_neutral_copy_and_grammar_depth_guard() {
        let banned = [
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
        let mut pool = [ExprNode::Empty; 256];
        pool[1] = ExprNode::Cause { cause: 1, effect: 1 };
        let expr_str = translate_grammar_expr(&pool, 1, 0);
        assert!(!expr_str.is_empty());
        let opt = TypedOption::single(MotorPrim::Bind, 2, 0x05);
        let opt_str = translate_option(&opt);
        assert!(opt_str.contains("Bind"));

        let base = BaseTileStrata {
            elevation_m: 35.0,
            biome_id: 2,
            temperature_mean_c: 18.0,
            soil_npk: 0.7,
            surface_moisture: 0.6,
            ..Default::default()
        };
        let dt = DynamicTileState {
            solid_wall_height: 1.8,
            roof_occlusion: 0.6,
            ..Default::default()
        };
        let tile_plain = translate_tile(10, 12, &base, None, 0, 0);
        let tile_built = translate_tile(10, 12, &base, Some(&dt), 2, 1);

        let mut hot = HotAgentState::default();
        hot.id = unosim_core::AgentId::new(7, 2);
        let cold = ColdAgentMind::default();
        let ag = translate_agent(3, &hot, &cold, None, &[(1, 10, 10), (3, 18, 14)], &[]);

        let comm = CommunityCluster {
            id: "C-S1".to_string(),
            year: 3,
            layer: crate::cluster::CommunityLayer::Social,
            members: vec![hot.id.as_u64()],
            centroid: (14.0, 12.0),
            core_point: (14.0, 12.0),
            hull: vec![(10.0, 10.0), (18.0, 10.0), (14.0, 16.0)],
            mean_mass_kg: 45.0,
            mean_homeothermy: 0.5,
            mean_affiliation: 0.0,
            repro_counts: [1, 0, 0, 0],
            parent_ids: Vec::new(),
        };
        let comm_blk = translate_community(&comm, &[(1, 14.0, 12.0, 1), (3, 14.5, 12.2, 2)]);

        let mut asm = StructuralAssembly::new(unosim_core::AssemblyId::new(1, 1), 40.0, 48.0, 35.0);
        asm.add_node(unosim_ca::AssemblyNode::default());
        let asm_blk = translate_assembly(&asm);

        let all_samples = [
            expr_str,
            opt_str,
            tile_plain.narrative,
            tile_plain.field_journal,
            tile_built.narrative,
            ag.narrative,
            ag.field_journal,
            comm_blk.narrative,
            comm_blk.field_journal,
            asm_blk.narrative,
        ];
        for sample in &all_samples {
            let lower = sample.to_lowercase();
            for word in banned {
                assert!(
                    !lower.contains(word),
                    "banned/anthropocentric term `{word}` leaked into translated copy: {sample}"
                );
            }
        }
    }

    #[test]
    fn chronicle_distinguishes_localized_peaks_from_unlocalized_legacy_records() {
        let localized = build_thermal_entry(4, 1257.7, Some((712, 204)));
        assert!(localized.localized);
        assert_eq!(localized.location, Some((712, 204)));
        assert!(localized.text.narrative.contains("(712, 204)"));

        let unlocalized = build_thermal_entry(4, 1257.7, None);
        assert!(!unlocalized.localized);
        assert_eq!(unlocalized.location, None);
        assert!(unlocalized.text.narrative.to_lowercase().contains("world-wide"));
    }

    #[test]
    fn stratum_names_match_worldgen_stratum_mineral_discriminants() {
        use unosim_worldgen::StratumMineral as SM;
        assert!(stratum_name(SM::SoilAlluvium as u8).to_lowercase().contains("soil"));
        assert!(stratum_name(SM::Clay as u8).to_lowercase().contains("clay"));
        assert!(stratum_name(SM::Flint as u8).to_lowercase().contains("flint"));
        assert!(stratum_name(SM::Limestone as u8).to_lowercase().contains("limestone"));
        assert!(stratum_name(SM::Salt as u8).to_lowercase().contains("salt"));
        assert!(stratum_name(SM::Coal as u8).to_lowercase().contains("coal"));
        assert!(stratum_name(SM::BogIron as u8).to_lowercase().contains("iron"));
        assert!(stratum_name(SM::Malachite as u8).to_lowercase().contains("malachite"));
        assert!(stratum_name(SM::Cassiterite as u8).to_lowercase().contains("cassiterite"));
        assert!(stratum_name(SM::Bedrock as u8).to_lowercase().contains("bedrock"));
        assert!(stratum_name(SM::SulfurSulfide as u8).to_lowercase().contains("sulfur"));
        assert!(stratum_name(SM::CobaltiteCo as u8).to_lowercase().contains("cobalt"));
        assert!(stratum_name(SM::SpodumeneLi as u8).to_lowercase().contains("lithium"));
    }
}
