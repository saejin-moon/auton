//! V5 Per-Mechanic Soundness & Structural Invariant Suite (`Motto 4` & `Motto 5`):
//! Verifies:
//! - True 1-thread vs. Forced-Rayon 4-color + GlobalSync vs. Zstd-reload+continuation determinism
//! - Strict NaN/Inf finiteness across all organisms, active CA tiles, and assemblies
//! - Non-tautological causal divergence (hashing state EXCLUDING `config.ablations`) and
//!   mechanistic deltas for ALL 10 V5 `AblationConfig` flags
//! - Bounded generational slot recycling
//! Zero rigged historical or social parity quotas.

use crate::world::{WorldMetrics, WorldSim};
use unosim_core::{ProfileConfig, TICKS_PER_DAY, load_snapshot, save_snapshot};

#[derive(Debug, Clone)]
pub struct SoundnessCheck {
    pub name: &'static str,
    pub passed: bool,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct SoundnessReport {
    pub checks: Vec<SoundnessCheck>,
    pub all_passed: bool,
}

fn run_days(cfg: ProfileConfig, days: u64, agents: usize) -> (WorldMetrics, Result<(), String>) {
    let (mut sim, _) = WorldSim::new(cfg, agents);
    let mut due = Vec::with_capacity(agents);
    let total = days * TICKS_PER_DAY;
    for _ in 0..total {
        sim.step_tick(true, &mut due, None);
    }
    let finite = sim.verify_all_finite();
    (sim.collect_metrics(), finite)
}

/// Execute the full V5 per-mechanic soundness suite over live `WorldSim` instances.
pub fn run_soundness_suite(size: u32, agents: usize) -> SoundnessReport {
    let mut checks = Vec::new();

    // 1. Bit-for-bit 1-thread vs FORCED Rayon 4-color + GlobalSync vs Zstd reload + continuation
    let cfg = ProfileConfig::research_default(42, size);
    let (mut sim_seq, _) = WorldSim::new(cfg.clone(), agents);
    let (mut sim_par, _) = WorldSim::new(cfg, agents);
    let mut due_a = Vec::new();
    let mut due_b = Vec::new();
    for _ in 0..480 {
        sim_seq.step_tick(false, &mut due_a, None);
        sim_par.step_tick_forced_rayon(&mut due_b, None);
    }
    let h_seq = sim_seq.canonical_hash();
    let h_par = sim_par.canonical_hash();

    let tmp = std::env::temp_dir().join(format!("unosim_v5_soundness_{}.zst", std::process::id()));
    let mut snap_cont_ok = false;
    if save_snapshot(&tmp, &sim_par, 3).is_ok() {
        if let Ok(mut reloaded) = load_snapshot::<WorldSim>(&tmp) {
            let mut due_r = Vec::new();
            for _ in 0..200 {
                sim_par.step_tick_forced_rayon(&mut due_b, None);
                reloaded.step_tick_forced_rayon(&mut due_r, None);
            }
            snap_cont_ok = sim_par.canonical_hash() == reloaded.canonical_hash();
        }
    }
    let _ = std::fs::remove_file(&tmp);

    let det_ok = h_seq == h_par && snap_cont_ok;
    checks.push(SoundnessCheck {
        name: "determinism_1thread_forced_rayon_zstd",
        passed: det_ok,
        detail: format!(
            "seq={}.. forced_par={}.. zstd_cont_200t={}",
            &h_seq.to_hex()[..12],
            &h_par.to_hex()[..12],
            snap_cont_ok
        ),
    });

    // 2. Strict finiteness across all agents, active CA tiles, and assemblies
    let finite_res = sim_par.verify_all_finite();
    checks.push(SoundnessCheck {
        name: "finite_state_no_nan_or_inf",
        passed: finite_res.is_ok(),
        detail: finite_res.err().unwrap_or_else(|| "all floats strictly finite".to_string()),
    });

    // 3. Non-tautological A/B causal checks for ALL 10 V5 ablation flags (90 sim-days = 12,960 ticks)
    let days = 90u64;
    let base_cfg = ProfileConfig::research_default(42, size);
    let (base, base_fin) = run_days(base_cfg.clone(), days, agents);

    macro_rules! run_abl {
        ($field:ident) => {{
            let mut c = base_cfg.clone();
            c.ablations.$field = true;
            run_days(c, days, agents)
        }};
    }

    let (no_path, fin_path) = run_abl!(ablate_pathogens);
    let (no_sig, fin_sig) = run_abl!(ablate_signals);
    let (no_gram, fin_gram) = run_abl!(ablate_grammar);
    let (sealed, fin_sealed) = run_abl!(ablate_passes);
    let (no_emp, fin_emp) = run_abl!(ablate_empowerment);
    let (no_cur, fin_cur) = run_abl!(ablate_curiosity);
    let (no_imit, fin_imit) = run_abl!(ablate_imitation);
    let (no_tom, fin_tom) = run_abl!(ablate_tom);
    let (no_aff, fin_aff) = run_abl!(ablate_affiliation);
    let (no_beacon, fin_beacon) = run_abl!(ablate_beacon);

    let all_abl_finite = base_fin.is_ok()
        && fin_path.is_ok()
        && fin_sig.is_ok()
        && fin_gram.is_ok()
        && fin_sealed.is_ok()
        && fin_emp.is_ok()
        && fin_cur.is_ok()
        && fin_imit.is_ok()
        && fin_tom.is_ok()
        && fin_aff.is_ok()
        && fin_beacon.is_ok();

    checks.push(SoundnessCheck {
        name: "ablate_pathogens_causality",
        passed: all_abl_finite
            && base.peak_pathogen_load > 0.0
            && no_path.peak_pathogen_load == 0.0
            && base.state_hash_no_cfg_hex != no_path.state_hash_no_cfg_hex,
        detail: format!(
            "all_abl_finite={} base_peak={:.4} ablated={:.4} state_diff={}",
            all_abl_finite,
            base.peak_pathogen_load,
            no_path.peak_pathogen_load,
            base.state_hash_no_cfg_hex != no_path.state_hash_no_cfg_hex
        ),
    });

    checks.push(SoundnessCheck {
        name: "ablate_signals_non_telepathy",
        passed: base.signal_exchanges > 0
            && no_sig.signal_exchanges == 0
            && base.state_hash_no_cfg_hex != no_sig.state_hash_no_cfg_hex,
        detail: format!("base_signals={} ablated={}", base.signal_exchanges, no_sig.signal_exchanges),
    });

    checks.push(SoundnessCheck {
        name: "ablate_grammar_causality",
        passed: base.grammar_nodes_total > 0
            && no_gram.grammar_nodes_total == 0
            && base.state_hash_no_cfg_hex != no_gram.state_hash_no_cfg_hex,
        detail: format!("base_grammar={} ablated={}", base.grammar_nodes_total, no_gram.grammar_nodes_total),
    });

    checks.push(SoundnessCheck {
        name: "ablate_passes_geography_divergence",
        passed: base.state_hash_no_cfg_hex != sealed.state_hash_no_cfg_hex
            && base.total_migrations != sealed.total_migrations,
        detail: format!(
            "open_mig={} sealed_mig={} open_dial={:.2} sealed_dial={:.2}",
            base.total_migrations, sealed.total_migrations, base.mean_dialect_divergence, sealed.mean_dialect_divergence
        ),
    });

    let emp_metric_diff = base.force_impulses != no_emp.force_impulses
        || base.distinct_options_active != no_emp.distinct_options_active
        || base.total_migrations != no_emp.total_migrations;
    checks.push(SoundnessCheck {
        name: "ablate_empowerment_causality",
        passed: fin_emp.is_ok()
            && emp_metric_diff
            && base.state_hash_no_cfg_hex != no_emp.state_hash_no_cfg_hex,
        detail: format!(
            "base_force={} ablated_force={} base_opts={} ablated_opts={} state_diff={}",
            base.force_impulses,
            no_emp.force_impulses,
            base.distinct_options_active,
            no_emp.distinct_options_active,
            base.state_hash_no_cfg_hex != no_emp.state_hash_no_cfg_hex
        ),
    });

    let cur_metric_diff = base.distinct_options_active != no_cur.distinct_options_active
        || base.force_impulses != no_cur.force_impulses
        || base.total_migrations != no_cur.total_migrations;
    checks.push(SoundnessCheck {
        name: "ablate_curiosity_causality",
        passed: fin_cur.is_ok()
            && cur_metric_diff
            && base.state_hash_no_cfg_hex != no_cur.state_hash_no_cfg_hex,
        detail: format!(
            "base_opts={} ablated_opts={} base_mig={} ablated_mig={} state_diff={}",
            base.distinct_options_active,
            no_cur.distinct_options_active,
            base.total_migrations,
            no_cur.total_migrations,
            base.state_hash_no_cfg_hex != no_cur.state_hash_no_cfg_hex
        ),
    });

    checks.push(SoundnessCheck {
        name: "ablate_imitation_causality",
        passed: fin_imit.is_ok()
            && base.state_hash_no_cfg_hex != no_imit.state_hash_no_cfg_hex
            && base.distinct_options_active != no_imit.distinct_options_active,
        detail: format!(
            "base_opts={} ablated_opts={}",
            base.distinct_options_active, no_imit.distinct_options_active
        ),
    });

    let base_has_tom = base.mean_valence.abs() > 1e-4
        || base.mean_attachment > 1e-4
        || base.mean_fear > 1e-4;
    checks.push(SoundnessCheck {
        name: "ablate_tom_causality",
        passed: fin_tom.is_ok()
            && base_has_tom
            && base.state_hash_no_cfg_hex != no_tom.state_hash_no_cfg_hex
            && no_tom.mean_valence == 0.0
            && no_tom.mean_attachment == 0.0
            && no_tom.mean_fear == 0.0,
        detail: format!(
            "base_tom(v={:.2},a={:.2},f={:.2}) ablated(v={:.2},a={:.2},f={:.2})",
            base.mean_valence, base.mean_attachment, base.mean_fear,
            no_tom.mean_valence, no_tom.mean_attachment, no_tom.mean_fear
        ),
    });

    checks.push(SoundnessCheck {
        name: "ablate_affiliation_causality",
        passed: base.social_contacts > 0
            && no_aff.social_contacts == 0
            && base.state_hash_no_cfg_hex != no_aff.state_hash_no_cfg_hex,
        detail: format!("base_contacts={} ablated={}", base.social_contacts, no_aff.social_contacts),
    });

    checks.push(SoundnessCheck {
        name: "ablate_beacon_causality",
        passed: base.em_pulses_emitted > no_beacon.em_pulses_emitted
            && base.state_hash_no_cfg_hex != no_beacon.state_hash_no_cfg_hex,
        detail: format!(
            "base_em={} ablated_em={}",
            base.em_pulses_emitted, no_beacon.em_pulses_emitted
        ),
    });

    let slot_bound_ok = base.agent_slot_pool_len <= base.max_population + 64;
    checks.push(SoundnessCheck {
        name: "bounded_generational_slot_recycling",
        passed: slot_bound_ok,
        detail: format!(
            "slot_pool_len={} max_pop={} births={} deaths={}",
            base.agent_slot_pool_len, base.max_population, base.total_births, base.total_deaths
        ),
    });

    let all_passed = checks.iter().all(|c| c.passed);
    SoundnessReport { checks, all_passed }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v5_world_soundness_determinism_recycling_and_all_10_ablations_pass() {
        let rep = run_soundness_suite(128, 120);
        for c in &rep.checks {
            assert!(c.passed, "soundness check '{}' failed: {}", c.name, c.detail);
        }
        assert!(rep.all_passed);
    }
}
