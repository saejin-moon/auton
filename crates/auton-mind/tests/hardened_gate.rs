//! targeted mutation-gap regression tests for auton-mind

use auton_mind::EmpowermentError;
use auton_mind::empowerment::{
    ForwardTransition, outcome_bucket, query_context_model, update_forward_slice,
};
use auton_mind::social::{Genome64, ReproMode, dialect_intelligibility};

/// m08: transitions with err_ema >= 0.75 are excluded from empowerment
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

    // err_q scale is 64: 47/64 = 0.734375 < 0.75 (reachable)
    let set_err_q = |m: &mut [ForwardTransition], action_id: u8, err_q: u8| {
        let slot = m
            .iter_mut()
            .find(|s| s.occupied() && s.ctx_hash == ctx_hash && s.action_id == action_id)
            .expect("inserted transition must exist");
        slot.err_q = err_q;
    };

    // both below 0.75 -> empowerment = ln(2)
    set_err_q(&mut model, 0, 47);
    set_err_q(&mut model, 1, 47);
    let q_both = query_context_model(&model, ctx_hash, false).expect("valid query");
    assert!(
        (q_both.empowerment - 2.0f32.ln()).abs() < 1e-4,
        "expected ln(2) when both err_q=47 (<0.75), got {}",
        q_both.empowerment
    );

    // 0.75 (48/64), 0.875 (56/64), and 1.0 (64/64) must all be excluded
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

/// m09: action_id == 16 must be rejected at exact boundary
#[test]
fn m09_update_forward_slice_rejects_action_id_16_boundary() {
    let mut model = [ForwardTransition::default(); 16];
    let mut hw = 0u16;

    assert!(update_forward_slice(&mut model, &mut hw, 0x42, 15, 0x99, 0.1, 1, false).is_ok());

    let err_16 = update_forward_slice(&mut model, &mut hw, 0x42, 16, 0x99, 0.1, 2, false);
    assert_eq!(
        err_16,
        Err(EmpowermentError::InvalidActionId { action_id: 16 })
    );

    let err_17 = update_forward_slice(&mut model, &mut hw, 0x42, 17, 0x99, 0.1, 3, false);
    assert_eq!(
        err_17,
        Err(EmpowermentError::InvalidActionId { action_id: 17 })
    );
}

/// m15: binary_sexual requires opposite sex_locus
#[test]
fn m15_binary_sexual_compatible_mate_requires_opposite_sex_locus() {
    let make_binary_genome = |sex_locus_bit: bool| {
        let mut bytes = [0u8; 64];
        // byte 32 & 0x03 == 3 selects binary_sexual
        bytes[32] = 0x03;
        // byte 2 & 0x04 encodes sex_locus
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

    assert!(false_a.compatible_mate(&true_a));
    assert!(true_a.compatible_mate(&false_a));

    assert!(!false_a.compatible_mate(&false_b));
    assert!(!true_a.compatible_mate(&true_b));
}

/// m14 (equivalent): sq_dist > 29.67 guard yields the same 0.05 floor as clamping
#[test]
fn m14_equivalent_dialect_intelligibility_floor_and_identity() {
    let a = [0.0f32; 8];
    let identical = dialect_intelligibility(&a, &a);
    assert!((identical - 1.0).abs() < 1e-6);

    // sq_dist = 30.25 (> 29.67) and 100.0 both clamp to 0.05
    let mut b_near_cutoff = [0.0f32; 8];
    b_near_cutoff[0] = 5.5;
    let mut b_far = [0.0f32; 8];
    b_far[0] = 10.0;

    assert!((dialect_intelligibility(&a, &b_near_cutoff) - 0.05).abs() < 1e-6);
    assert!((dialect_intelligibility(&a, &b_far) - 0.05).abs() < 1e-6);
}
