//! Stage 3B Blind Test-Hardener gate for `auton-mind`.
//!
//! Targeted regression tests for surviving mutants:
//! - **M08** (`empowerment::query_context_model`): transitions with prediction error EMA in `[0.75, 1.0]`
//!   must be excluded from reachable/empowerment calculation (`err < 0.75`, not `err <= 1.0`).
//! - **M09** (`empowerment::update_forward_slice`): exact boundary `action_id == 16` must return
//!   `Err(EmpowermentError::InvalidActionId { action_id: 16 })`.
//! - **M15** (`social::Genome64::compatible_mate`): `BinarySexual` must accept opposite `sex_locus`
//!   and reject equal `sex_locus`.
//! - **M14** (`social::dialect_intelligibility`): documented equivalent mutant (see below).

use auton_mind::EmpowermentError;
use auton_mind::empowerment::{
    ForwardTransition, outcome_bucket, query_context_model, update_forward_slice,
};
use auton_mind::social::{Genome64, ReproMode, dialect_intelligibility};

/// Kills **M08**: transitions with `err_ema >= 0.75` (including exact boundary `0.75`,
/// interior `0.875`, and upper boundary `1.0`) must be excluded from empowerment.
#[test]
fn m08_query_context_model_excludes_err_ema_at_or_above_0_75() {
    let ctx_hash = 0xCAFE_BABEu32;
    let post_a = 100u32;
    let post_b = (101u32..10_000u32)
        .find(|&p| outcome_bucket(p) != outcome_bucket(post_a))
        .expect("must find a distinct outcome bucket");

    let mut model = [ForwardTransition::default(); 16];
    let mut hw = 0u16;

    update_forward_slice(&mut model, &mut hw, ctx_hash, 0, post_a, 0.25, 1, false)
        .expect("valid insert for action 0");
    update_forward_slice(&mut model, &mut hw, ctx_hash, 1, post_b, 0.25, 2, false)
        .expect("valid insert for action 1");

    // err_q scale is 64: 47/64 = 0.734375 < 0.75 (reachable).
    let set_err_q = |m: &mut [ForwardTransition], action_id: u8, err_q: u8| {
        let slot = m
            .iter_mut()
            .find(|s| s.occupied() && s.ctx_hash == ctx_hash && s.action_id == action_id)
            .expect("inserted transition must exist");
        slot.err_q = err_q;
    };

    // Baseline: both transitions strictly below 0.75 -> empowerment = ln(2).
    set_err_q(&mut model, 0, 47);
    set_err_q(&mut model, 1, 47);
    let q_both = query_context_model(&model, ctx_hash, false).expect("valid query");
    assert!(
        (q_both.empowerment - 2.0f32.ln()).abs() < 1e-4,
        "expected ln(2) when both err_q=47 (<0.75), got {}",
        q_both.empowerment
    );

    // Exact boundary 0.75 (48/64), interior 0.875 (56/64), and 1.0 (64/64) must all be excluded.
    for excluded_err_q in [48u8, 56u8, 64u8] {
        set_err_q(&mut model, 0, 47);
        set_err_q(&mut model, 1, excluded_err_q);
        let q = query_context_model(&model, ctx_hash, false).expect("valid query");
        assert!(
            q.empowerment.abs() < 1e-5,
            "expected ln(1)=0.0 when action 1 has err_q={excluded_err_q} (>=0.75), got {}",
            q.empowerment
        );
    }
}

/// Kills **M09**: exact boundary `action_id == 16` must be rejected with
/// `Err(EmpowermentError::InvalidActionId { action_id: 16 })`.
#[test]
fn m09_update_forward_slice_rejects_action_id_16_boundary() {
    let mut model = [ForwardTransition::default(); 16];
    let mut hw = 0u16;

    // Last valid action id (15) succeeds.
    assert!(update_forward_slice(&mut model, &mut hw, 0x42, 15, 0x99, 0.1, 1, false).is_ok());

    // Exact boundary (16) must fail.
    let err_16 = update_forward_slice(&mut model, &mut hw, 0x42, 16, 0x99, 0.1, 2, false);
    assert_eq!(
        err_16,
        Err(EmpowermentError::InvalidActionId { action_id: 16 })
    );

    // Beyond boundary (17) must also fail.
    let err_17 = update_forward_slice(&mut model, &mut hw, 0x42, 17, 0x99, 0.1, 3, false);
    assert_eq!(
        err_17,
        Err(EmpowermentError::InvalidActionId { action_id: 17 })
    );
}

/// Kills **M15**: `BinarySexual` compatibility requires opposite `sex_locus` values.
#[test]
fn m15_binary_sexual_compatible_mate_requires_opposite_sex_locus() {
    let make_binary_genome = |sex_locus_bit: bool| {
        let mut bytes = [0u8; 64];
        // byte 32 & 0x03 == 3 selects ReproMode::BinarySexual.
        bytes[32] = 0x03;
        // byte 2 & 0x04 encodes sex_locus.
        bytes[2] = if sex_locus_bit { 0x04 } else { 0x00 };
        Genome64(bytes)
    };

    let false_a = make_binary_genome(false);
    let false_b = make_binary_genome(false);
    let true_a = make_binary_genome(true);
    let true_b = make_binary_genome(true);

    assert_eq!(false_a.repro_mode(), ReproMode::BinarySexual);
    assert_eq!(true_a.repro_mode(), ReproMode::BinarySexual);
    assert!(!false_a.sex_locus());
    assert!(true_a.sex_locus());

    // Opposite sex_locus must be compatible (symmetrically).
    assert!(false_a.compatible_mate(&true_a));
    assert!(true_a.compatible_mate(&false_a));

    // Equal sex_locus must be rejected.
    assert!(!false_a.compatible_mate(&false_b));
    assert!(!true_a.compatible_mate(&true_b));
}

/// Documents **M14** (`social::dialect_intelligibility`, fast-path `sq_dist > 29.67` vs
/// `clamp_finite(exp(-0.55 * sqrt(sq_dist)), 0.05, 1.0)`).
///
/// **Equivalent mutant**: for `sq_dist > 29.67`, `exp(-0.55 * sqrt(sq_dist)) <= 0.05`,
/// so removing or altering the fast-path guard produces the exact same clamped output `0.05`.
/// This test only pins the observable floor and identity behavior.
#[test]
fn m14_equivalent_dialect_intelligibility_floor_and_identity() {
    let a = [0.0f32; 8];
    let identical = dialect_intelligibility(&a, &a);
    assert!((identical - 1.0).abs() < 1e-6);

    // sq_dist = 30.25 (> 29.67) and sq_dist = 100.0 both clamp to 0.05.
    let mut b_near_cutoff = [0.0f32; 8];
    b_near_cutoff[0] = 5.5;
    let mut b_far = [0.0f32; 8];
    b_far[0] = 10.0;

    assert!((dialect_intelligibility(&a, &b_near_cutoff) - 0.05).abs() < 1e-6);
    assert!((dialect_intelligibility(&a, &b_far) - 0.05).abs() < 1e-6);
}
