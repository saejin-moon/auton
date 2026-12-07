//! Counterfactual Lab comparator (`--compare`): ablation diffs, aligned yearly curves,
//! and copyable local CLI reproduction commands.

use crate::index::RunIndex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use unosim_core::AblationConfig;
use unosim_sim::{ArchiveMeta, YearlySummary};

#[derive(Debug, Clone, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComparePayload {
    pub primary_meta: ArchiveMeta,
    pub compare_meta: ArchiveMeta,
    pub ablation_diffs: Vec<(String, bool, bool)>,
    pub aligned_years: Vec<u32>,
    pub series: Vec<CompareYearPoint>,
    pub repro_cmd_primary: String,
    pub repro_cmd_compare: String,
}

fn ablation_flags(ab: &AblationConfig) -> [(&'static str, &'static str, bool); 10] {
    [
        ("ablate_empowerment", "--ablate-empowerment", ab.ablate_empowerment),
        ("ablate_curiosity", "--ablate-curiosity", ab.ablate_curiosity),
        ("ablate_grammar", "--ablate-grammar", ab.ablate_grammar),
        ("ablate_signals", "--ablate-signals", ab.ablate_signals),
        ("ablate_imitation", "--ablate-imitation", ab.ablate_imitation),
        ("ablate_tom", "--ablate-tom", ab.ablate_tom),
        ("ablate_affiliation", "--ablate-affiliation", ab.ablate_affiliation),
        ("ablate_pathogens", "--ablate-pathogens", ab.ablate_pathogens),
        ("ablate_passes", "--ablate-passes", ab.ablate_passes),
        ("ablate_beacon", "--ablate-beacon", ab.ablate_beacon),
    ]
}

pub fn format_repro_command(meta: &ArchiveMeta, years: u32, out_name: &str) -> String {
    let mut parts = vec!["unosim-cli".to_string()];
    for (_, flag, enabled) in ablation_flags(&meta.ablations) {
        if enabled {
            parts.push(flag.to_string());
        }
    }
    let profile_arg = if meta.profile == unosim_core::ProfileKind::PersistentWorld {
        " --profile persistent"
    } else {
        ""
    };
    parts.push(format!(
        "sweep{} --size {} --agents {} --years {} --seed {} --yearly --archive {}",
        profile_arg, meta.grid_width, meta.initial_agents, years, meta.world_seed, out_name
    ));
    parts.join(" ")
}

pub fn build_comparison(primary: &RunIndex, compare: &RunIndex) -> ComparePayload {
    let p_flags = ablation_flags(&primary.meta.ablations);
    let c_flags = ablation_flags(&compare.meta.ablations);
    let mut ablation_diffs = Vec::new();
    for i in 0..10 {
        if p_flags[i].2 != c_flags[i].2 {
            ablation_diffs.push((p_flags[i].0.to_string(), p_flags[i].2, c_flags[i].2));
        }
    }

    let p_set: BTreeSet<u32> = primary.years.iter().copied().collect();
    let c_set: BTreeSet<u32> = compare.years.iter().copied().collect();
    let aligned_years: Vec<u32> = p_set.intersection(&c_set).copied().collect();

    let empty = YearlySummary::default();
    let mut series = Vec::with_capacity(aligned_years.len());
    for &yr in &aligned_years {
        let ps = primary.summaries.get(&yr).unwrap_or(&empty);
        let cs = compare.summaries.get(&yr).unwrap_or(&empty);
        series.push(CompareYearPoint {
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
        });
    }

    let p_yrs = primary.latest_year().max(1);
    let c_yrs = compare.latest_year().max(1);
    ComparePayload {
        repro_cmd_primary: format_repro_command(&primary.meta, p_yrs, "primary.sqlite"),
        repro_cmd_compare: format_repro_command(&compare.meta, c_yrs, "compare.sqlite"),
        primary_meta: primary.meta.clone(),
        compare_meta: compare.meta.clone(),
        ablation_diffs,
        aligned_years,
        series,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use unosim_core::ProfileConfig;
    use unosim_sim::{ArchiveMeta, WorldSim, YearlySummary};

    fn dummy_index(seed: u64, years: Vec<u32>, ablate_imitation: bool) -> crate::index::RunIndex {
        let mut cfg = ProfileConfig::research_default(seed, 64);
        cfg.ablations.ablate_imitation = ablate_imitation;
        let (sim, _) = WorldSim::new(cfg, 4);
        let meta = ArchiveMeta::from_sim(&sim, 4);
        let mut summaries = BTreeMap::new();
        for &y in &years {
            summaries.insert(
                y,
                YearlySummary {
                    year: y,
                    population: 4,
                    ..Default::default()
                },
            );
        }
        crate::index::RunIndex {
            meta,
            years,
            has_exact_lineage: false,
            has_localized_peaks: false,
            base_grid: Arc::new(Vec::new()),
            summaries,
            peaks: BTreeMap::new(),
            birth_parents: BTreeMap::new(),
            year_agents: BTreeMap::new(),
            year_assemblies: BTreeMap::new(),
            agent_paths: BTreeMap::new(),
            year_tom_edges: BTreeMap::new(),
            year_lexicon_sets: BTreeMap::new(),
            communities: BTreeMap::new(),
            community_paths: BTreeMap::new(),
            community_transitions: Vec::new(),
        }
    }

    #[test]
    fn compare_handles_mismatched_year_spans_and_reports_ablation_diffs() {
        let primary_idx = dummy_index(42, vec![0, 1, 2], false);
        let compare_idx = dummy_index(42, vec![0, 1], true);
        let cmp = build_comparison(&primary_idx, &compare_idx);
        assert_eq!(cmp.aligned_years, vec![0, 1]);
        assert!(cmp
            .ablation_diffs
            .iter()
            .any(|(k, a, b)| k == "ablate_imitation" && !a && *b));
        let mut p_meta = primary_idx.meta.clone();
        p_meta.profile = unosim_core::ProfileKind::PersistentWorld;
        let cmd = format_repro_command(&p_meta, 3, "p.sqlite");
        assert!(cmd.contains("--profile persistent"), "persistent profile flag must appear in repro CLI: {cmd}");
    }
}
