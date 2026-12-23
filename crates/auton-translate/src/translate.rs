//! de-biased zero-llm 3-tier prose translator and chronicle synthesis

use crate::cluster::CommunityCluster;
use crate::types::RunIndex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TranslationMode {
    #[default]
    Narrative,
    FieldJournal,
    Raw,
}

impl TranslationMode {
    pub fn parse(s: Option<&str>) -> Self {
        match s.map(|v| v.to_ascii_lowercase()).as_deref() {
            Some("field_journal") | Some("journal") | Some("field") => Self::FieldJournal,
            Some("raw") => Self::Raw,
            _ => Self::Narrative,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Narrative => "narrative",
            Self::FieldJournal => "field_journal",
            Self::Raw => "raw",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChronicleEntry {
    pub year: u32,
    pub category: &'static str,
    pub location: Option<(u16, u16)>,
    pub localized: bool,
    pub entity_ref: Option<String>,
    pub text: TranslatedBlock,
}

pub fn format_agent_handle(id: u64) -> String {
    let generation = (id >> 32) as u32;
    let slot = id as u32;
    format!("G{generation}-{slot}")
}

/// xor-folds upper and lower 32 bits into 8 uppercase hex chars
pub fn format_symbol_hex(bits: u64) -> String {
    let hi = (bits >> 32) as u32;
    let lo = bits as u32;
    format!("{:08X}", hi ^ lo)
}

pub fn biome_name(id: u8) -> &'static str {
    match id {
        0 => "PelagicOcean",
        1 => "WetlandBasin",
        2 => "MesicGrassland",
        3 => "DenseCanopy",
        4 => "AridBarrens",
        5 => "BorealTaiga",
        6 => "Montane",
        7 => "AlpineTundra",
        _ => "mixed terrain",
    }
}

pub fn stratum_name(id: u8) -> &'static str {
    match id {
        0 => "silt",
        1 => "sand",
        2 => "clay",
        3 => "limestone",
        4 => "basalt",
        5 => "granite",
        6 => "ore seam",
        7 => "peat",
        _ => "unclassified substrate",
    }
}

pub fn element_symbol(id: u8) -> &'static str {
    match id {
        1 => "H",
        3 => "Li",
        6 => "C",
        7 => "N",
        8 => "O",
        11 => "Na",
        12 => "Mg",
        13 => "Al",
        14 => "Si",
        15 => "P",
        16 => "S",
        17 => "Cl",
        19 => "K",
        20 => "Ca",
        22 => "Ti",
        26 => "Fe",
        27 => "Co",
        28 => "Ni",
        29 => "Cu",
        30 => "Zn",
        47 => "Ag",
        50 => "Sn",
        79 => "Au",
        82 => "Pb",
        _ => "X",
    }
}

pub fn sensor_field_name(field: u8) -> &'static str {
    match field {
        0 => "ambient_temp_c",
        1 => "humidity",
        2 => "elevation_m",
        3 => "flora_density",
        4 => "water_depth_m",
        5 => "scent_gradient",
        6 => "pathogen_load",
        7 => "em_field",
        8 => "neighbor_density",
        9 => "surface_mark_density",
        _ => "unmapped_channel",
    }
}

pub fn describe_external_mask(mask: u64) -> String {
    if mask == 0 {
        return "no external channels active".to_string();
    }
    let mut labels = Vec::new();
    for bit in 0..10u8 {
        if (mask & (1u64 << bit)) != 0 {
            labels.push(sensor_field_name(bit));
        }
    }
    if labels.is_empty() {
        format!("mask=0x{mask:016X}")
    } else {
        labels.join(", ")
    }
}

pub fn translate_community(
    cluster: &CommunityCluster,
    path: &[(u32, f32, f32, usize)],
) -> TranslatedBlock {
    let n = cluster.members.len();
    let layer_desc = cluster.layer.label();
    let drift_text = if let (Some(first), Some(last)) = (path.first(), path.last()) {
        if path.len() >= 2 {
            let dx = last.1 - first.1;
            let dy = last.2 - first.2;
            let dist = (dx * dx + dy * dy).sqrt();
            format!(
                "shifted {dist:.1} tiles between year {} and year {}",
                first.0, last.0
            )
        } else {
            format!(
                "observed at ({:.1}, {:.1}) in year {}",
                cluster.centroid.0, cluster.centroid.1, cluster.year
            )
        }
    } else {
        format!("centered at ({:.1}, {:.1})", cluster.centroid.0, cluster.centroid.1)
    };

    let narrative = format!(
        "Group {} is a {} of {} individuals, averaging {:.1} kg body mass and {:.2} homeothermy, {}.",
        cluster.id, layer_desc, n, cluster.mean_mass_kg, cluster.mean_homeothermy, drift_text
    );
    let field_journal = format!(
        "{} [{}] n={} core=({:.1},{:.1}) mass={:.1}kg homeo={:.2} aff={:.2}",
        cluster.id,
        cluster.layer.key(),
        n,
        cluster.core_point.0,
        cluster.core_point.1,
        cluster.mean_mass_kg,
        cluster.mean_homeothermy,
        cluster.mean_affiliation
    );
    let raw_evidence = format!(
        "id={} layer={} year={} members={} centroid=({:.2},{:.2}) repro={:?} parents={:?}",
        cluster.id,
        cluster.layer.key(),
        cluster.year,
        n,
        cluster.centroid.0,
        cluster.centroid.1,
        cluster.repro_counts,
        cluster.parent_ids
    );

    TranslatedBlock {
        narrative,
        field_journal,
        raw_evidence,
    }
}

pub fn build_thermal_entry(year: u32, temp_c: f32, loc: Option<(u16, u16)>) -> ChronicleEntry {
    let localized = loc.is_some();
    let (narrative, field_journal, raw_evidence) = match loc {
        Some((x, y)) => (
            format!("Peak surface temperature reached {temp_c:.1} C at tile ({x}, {y}) in year {year}."),
            format!("Y{year} thermal peak {temp_c:.1}C at ({x},{y}) [localized]"),
            format!("year={year} category=thermal max_temp_c={temp_c:.2} localized=true x={x} y={y}"),
        ),
        None => (
            format!("World-wide peak temperature reached {temp_c:.1} C in year {year} (unlocalized summary)."),
            format!("Y{year} thermal peak {temp_c:.1}C [unlocalized]"),
            format!("year={year} category=thermal max_temp_c={temp_c:.2} localized=false"),
        ),
    };

    ChronicleEntry {
        year,
        category: "Thermal/Material",
        location: loc,
        localized,
        entity_ref: None,
        text: TranslatedBlock {
            narrative,
            field_journal,
            raw_evidence,
        },
    }
}

pub fn synthesize_chronicle(index: &RunIndex) -> Vec<ChronicleEntry> {
    let mut entries = Vec::new();
    let mut prev_pop: Option<usize> = None;

    for &yr in &index.years {
        let Some(sum) = index.summaries.get(&yr) else {
            continue;
        };
        let peak = index.peaks.get(&yr);

        // demographic note
        let pop_note = match prev_pop {
            Some(pp) => {
                let delta = sum.population as isize - pp as isize;
                format!(
                    "Population stood at {} ({delta:+} from prior year) with {} births and {} deaths.",
                    sum.population, sum.total_births, sum.total_deaths
                )
            }
            None => format!(
                "Baseline census recorded {} individuals, {} births, and {} deaths.",
                sum.population, sum.total_births, sum.total_deaths
            ),
        };
        entries.push(ChronicleEntry {
            year: yr,
            category: "Demographic",
            location: None,
            localized: false,
            entity_ref: None,
            text: TranslatedBlock {
                narrative: pop_note,
                field_journal: format!("Y{yr} pop={} b={} d={}", sum.population, sum.total_births, sum.total_deaths),
                raw_evidence: format!("year={yr} pop={} births={} deaths={} migrations={}", sum.population, sum.total_births, sum.total_deaths, sum.total_migrations),
            },
        });
        prev_pop = Some(sum.population);

        // thermal peak
        if sum.max_temp_c >= 100.0 || peak.is_some_and(|p| p.max_temp_c >= 100.0) {
            let (temp_c, loc) = match peak {
                Some(p) if index.has_localized_peaks => (p.max_temp_c, Some((p.max_temp_x, p.max_temp_y))),
                Some(p) => (p.max_temp_c, None),
                None => (sum.max_temp_c, None),
            };
            entries.push(build_thermal_entry(yr, temp_c, loc));
        }

        // ecological / epidemic
        if sum.peak_pathogen_load > 0.2 {
            let loc = peak
                .filter(|_| index.has_localized_peaks)
                .map(|p| (p.peak_pathogen_x, p.peak_pathogen_y));
            let localized = loc.is_some();
            entries.push(ChronicleEntry {
                year: yr,
                category: "Ecological/Epidemic",
                location: loc,
                localized,
                entity_ref: None,
                text: TranslatedBlock {
                    narrative: format!(
                        "Elevated pathogen load peaked at {:.2} in year {yr}.",
                        sum.peak_pathogen_load
                    ),
                    field_journal: format!("Y{yr} pathogen={:.2} localized={localized}", sum.peak_pathogen_load),
                    raw_evidence: format!("year={yr} peak_pathogen_load={:.4} loc={loc:?}", sum.peak_pathogen_load),
                },
            });
        }
    }

    entries
}
