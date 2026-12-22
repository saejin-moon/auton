//! Per-mechanic soundness verification suite (zero global temp-file races).

use crate::archive::{decode_keyframe_zst_inner, encode_keyframe_zst_inner};
use crate::world::WorldSimInner;
use crate::{ArchiveLimits, ExecutionBackend, SimError, SoundnessCheck, SoundnessReport};
use auton_core::{AblationConfig, AgentMarker, GenId, ProfileConfig};
use std::sync::atomic::{AtomicU64, Ordering};

static SOUNDNESS_SEQ: AtomicU64 = AtomicU64::new(0);

fn run_for_ticks(
    cfg: ProfileConfig,
    agents: usize,
    ticks: u64,
    parallel: bool,
) -> Result<WorldSimInner, SimError> {
    let mut sim = WorldSimInner::new(cfg, agents)?;
    let mut due: Vec<GenId<AgentMarker>> = Vec::new();
    for _ in 0..ticks {
        sim.step_tick_internal(parallel, false, ExecutionBackend::Cpu, &mut due, None, None)?;
    }
    Ok(sim)
}

pub fn run_soundness_suite_inner(size: u32, agents: usize) -> Result<SoundnessReport, SimError> {
    let mut checks: Vec<SoundnessCheck> = Vec::new();

    // 1. Determinism: 1-thread vs forced-Rayon vs Zstd snapshot reload (480 + 200 ticks)
    let det_cfg = ProfileConfig::research_default(0x500D_0001, size);
    let mut seq = WorldSimInner::new(det_cfg.clone(), agents)?;
    let mut par = WorldSimInner::new(det_cfg, agents)?;
    let mut due_s = Vec::new();
    let mut due_p = Vec::new();
    for _ in 0..480 {
        seq.step_tick_internal(false, false, ExecutionBackend::Cpu, &mut due_s, None, None)?;
        par.step_tick_internal(true, true, ExecutionBackend::Cpu, &mut due_p, None, None)?;
    }
    let h_seq = seq.canonical_hash()?;
    let h_par = par.canonical_hash()?;

    let kf = seq.to_dynamic_keyframe()?;
    let seq_id = SOUNDNESS_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = std::env::temp_dir().join(format!(
        "auton_soundness_{}_{}.zst",
        std::process::id(),
        seq_id
    ));
    let encoded = encode_keyframe_zst_inner(&kf, 1).map_err(SimError::Archive)?;
    std::fs::write(&tmp_path, &encoded).map_err(SimError::Io)?;
    let read_bytes = std::fs::read(&tmp_path).map_err(SimError::Io);
    let _ = std::fs::remove_file(&tmp_path);
    let read_bytes = read_bytes?;
    let decoded_kf =
        decode_keyframe_zst_inner(&read_bytes, ArchiveLimits::default()).map_err(SimError::Archive)?;
    let mut reloaded = WorldSimInner::from_dynamic_keyframe(&decoded_kf)?;
    for _ in 0..200 {
        seq.step_tick_internal(true, true, ExecutionBackend::Cpu, &mut due_s, None, None)?;
        reloaded.step_tick_internal(true, true, ExecutionBackend::Cpu, &mut due_p, None, None)?;
    }
    let h_seq2 = seq.canonical_hash()?;
    let h_rel2 = reloaded.canonical_hash()?;
    let det_ok = h_seq == h_par && h_seq2 == h_rel2;
    checks.push(SoundnessCheck {
        name: "determinism_seq_rayon_reload",
        passed: det_ok,
        detail: if det_ok {
            format!("matched 480+200 ticks: {}", h_seq2.to_hex())
        } else {
            format!("seq={h_seq} par={h_par} seq2={h_seq2} rel2={h_rel2}")
        },
    });

    // 2. Strict finiteness
    let finite_res = seq.verify_all_finite();
    checks.push(SoundnessCheck {
        name: "strict_finiteness",
        passed: finite_res.is_ok(),
        detail: match finite_res {
            Ok(()) => "all agents, active CA planes, and assemblies strictly finite".to_string(),
            Err(e) => format!("non-finite state: {e}"),
        },
    });

    // 3. Bounded generational slot reuse
    let m_seq = seq.collect_metrics()?;
    let slot_ok = m_seq.agent_slot_pool_len <= m_seq.max_population.saturating_add(64);
    checks.push(SoundnessCheck {
        name: "bounded_slot_reuse",
        passed: slot_ok,
        detail: format!(
            "pool_len={} max_pop={}",
            m_seq.agent_slot_pool_len, m_seq.max_population
        ),
    });

    // 4. All 10 ablation causality checks (90 sim-days = 12,960 ticks)
    let abl_ticks = 90u64 * auton_core::TICKS_PER_DAY;
    let base_cfg = ProfileConfig::research_default(0xAB1A_7100, size);
    let base_sim = run_for_ticks(base_cfg.clone(), agents, abl_ticks, false)?;
    let base_m = base_sim.collect_metrics()?;
    let base_finite = base_sim.verify_all_finite().is_ok();

    type AblationCase = (
        &'static str,
        fn(&mut AblationConfig),
        fn(&crate::WorldMetrics, &crate::WorldMetrics) -> bool,
    );
    let cases: [AblationCase; 10] = [
        ("ablate_pathogens", |a| a.ablate_pathogens = true, |_, m| m.peak_pathogen_load == 0.0),
        ("ablate_signals", |a| a.ablate_signals = true, |_, m| m.signal_exchanges == 0),
        ("ablate_grammar", |a| a.ablate_grammar = true, |_, m| m.grammar_nodes_total == 0),
        ("ablate_passes", |a| a.ablate_passes = true, |b, m| b.state_hash_no_cfg_hex != m.state_hash_no_cfg_hex),
        ("ablate_empowerment", |a| a.ablate_empowerment = true, |_, m| m.distinct_options_active == 0),
        ("ablate_curiosity", |a| a.ablate_curiosity = true, |b, m| b.state_hash_no_cfg_hex != m.state_hash_no_cfg_hex),
        ("ablate_imitation", |a| a.ablate_imitation = true, |b, m| b.state_hash_no_cfg_hex != m.state_hash_no_cfg_hex),
        ("ablate_tom", |a| a.ablate_tom = true, |_, m| m.mean_valence == 0.0 && m.mean_attachment == 0.0 && m.mean_fear == 0.0),
        ("ablate_affiliation", |a| a.ablate_affiliation = true, |_, m| m.social_contacts == 0),
        ("ablate_beacon", |a| a.ablate_beacon = true, |b, m| b.em_pulses_emitted > m.em_pulses_emitted),
    ];

    for (name, toggle, predicate) in cases {
        let mut cfg = base_cfg.clone();
        toggle(&mut cfg.ablations);
        let sim = run_for_ticks(cfg, agents, abl_ticks, false)?;
        let is_finite = sim.verify_all_finite().is_ok();
        let m = sim.collect_metrics()?;
        let hash_diff = m.state_hash_no_cfg_hex != base_m.state_hash_no_cfg_hex;
        let pred_ok = predicate(&base_m, &m);
        let passed = base_finite && is_finite && hash_diff && pred_ok;
        checks.push(SoundnessCheck {
            name,
            passed,
            detail: format!(
                "finite={is_finite} hash_diff={hash_diff} pred_ok={pred_ok}"
            ),
        });
    }

    let all_passed = checks.iter().all(|c| c.passed);
    Ok(SoundnessReport { checks, all_passed })
}
