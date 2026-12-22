//! Counterfactual lab diffing (`--compare`) and CLI repro command formatting.

use crate::types::{RunIndex, RunMeta};
use auton_core::ProfileKind;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AblationDiff {
    pub field: String,
    pub primary: bool,
    pub compare: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompareYearPoint {
    pub year: u32,
    pub primary_pop: usize,
    pub compare_pop: usize,
    pub primary_births: u64,
    pub compare_births: u64,
    pub primary_assemblies: usize,
    pub compare_assemblies: usize,
    pub primary_options: usize,
    pub compare_options: usize,
    pub primary_grammar: usize,
    pub compare_grammar: usize,
    pub primary_max_t: f32,
    pub compare_max_t: f32,
    pub primary_dialect_div: f32,
    pub compare_dialect_div: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComparePayload {
    pub primary_meta: RunMeta,
    pub compare_meta: RunMeta,
    pub ablation_diffs: Vec<AblationDiff>,
    pub aligned_years: Vec<u32>,
    pub series: Vec<CompareYearPoint>,
    pub repro_cmd_primary: String,
    pub repro_cmd_compare: String,
}

pub fn format_repro_command(meta: &RunMeta, years: u32, out_name: &str) -> String {
    let mut parts = vec![
        "auton-cli".to_string(),
        "run".to_string(),
        "--seed".to_string(),
        meta.world_seed.to_string(),
        "--years".to_string(),
        years.to_string(),
        "--out".to_string(),
        out_name.to_string(),
    ];

    if meta.profile == ProfileKind::PersistentWorld {
        parts.push("--profile".to_string());
        parts.push("persistent".to_string());
    }

    let ab = &meta.ablations;
    let flags = [
        (ab.ablate_empowerment, "--ablate-empowerment"),
        (ab.ablate_curiosity, "--ablate-curiosity"),
        (ab.ablate_grammar, "--ablate-grammar"),
        (ab.ablate_signals, "--ablate-signals"),
        (ab.ablate_imitation, "--ablate-imitation"),
        (ab.ablate_tom, "--ablate-tom"),
        (ab.ablate_affiliation, "--ablate-affiliation"),
        (ab.ablate_pathogens, "--ablate-pathogens"),
        (ab.ablate_passes, "--ablate-passes"),
        (ab.ablate_beacon, "--ablate-beacon"),
    ];
    for (enabled, flag) in flags {
        if enabled {
            parts.push(flag.to_string());
        }
    }

    parts.join(" ")
}

pub fn build_comparison(primary: &RunIndex, compare: &RunIndex) -> ComparePayload {
    let pa = &primary.meta.ablations;
    let ca = &compare.meta.ablations;
    let pairs = [
        ("ablate_empowerment", pa.ablate_empowerment, ca.ablate_empowerment),
        ("ablate_curiosity", pa.ablate_curiosity, ca.ablate_curiosity),
        ("ablate_grammar", pa.ablate_grammar, ca.ablate_grammar),
        ("ablate_signals", pa.ablate_signals, ca.ablate_signals),
        ("ablate_imitation", pa.ablate_imitation, ca.ablate_imitation),
        ("ablate_tom", pa.ablate_tom, ca.ablate_tom),
        ("ablate_affiliation", pa.ablate_affiliation, ca.ablate_affiliation),
        ("ablate_pathogens", pa.ablate_pathogens, ca.ablate_pathogens),
        ("ablate_passes", pa.ablate_passes, ca.ablate_passes),
        ("ablate_beacon", pa.ablate_beacon, ca.ablate_beacon),
    ];

    let ablation_diffs: Vec<AblationDiff> = pairs
        .into_iter()
        .filter(|(_, p, c)| p != c)
        .map(|(field, p, c)| AblationDiff {
            field: field.to_string(),
            primary: p,
            compare: c,
        })
        .collect();

    let p_years: BTreeSet<u32> = primary.years.iter().copied().collect();
    let c_years: BTreeSet<u32> = compare.years.iter().copied().collect();
    let aligned_years: Vec<u32> = p_years.intersection(&c_years).copied().collect();

    let series: Vec<CompareYearPoint> = aligned_years
        .iter()
        .filter_map(|&yr| {
            let ps = primary.summaries.get(&yr)?;
            let cs = compare.summaries.get(&yr)?;
            Some(CompareYearPoint {
                year: yr,
                primary_pop: ps.population,
                compare_pop: cs.population,
                primary_births: ps.total_births,
                compare_births: cs.total_births,
                primary_assemblies: ps.live_assemblies,
                compare_assemblies: cs.live_assemblies,
                primary_options: ps.distinct_options_active,
                compare_options: cs.distinct_options_active,
                primary_grammar: ps.grammar_nodes_total,
                compare_grammar: cs.grammar_nodes_total,
                primary_max_t: ps.max_temp_c,
                compare_max_t: cs.max_temp_c,
                primary_dialect_div: ps.mean_dialect_divergence,
                compare_dialect_div: cs.mean_dialect_divergence,
            })
        })
        .collect();

    let p_yrs = primary.latest_year().unwrap_or(0);
    let c_yrs = compare.latest_year().unwrap_or(0);

    ComparePayload {
        primary_meta: primary.meta.clone(),
        compare_meta: compare.meta.clone(),
        ablation_diffs,
        aligned_years,
        series,
        repro_cmd_primary: format_repro_command(&primary.meta, p_yrs, "primary.sqlite"),
        repro_cmd_compare: format_repro_command(&compare.meta, c_yrs, "compare.sqlite"),
    }
}
