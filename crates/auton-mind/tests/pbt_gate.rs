//! Stage 1B blind property-based test gate for `auton-mind`.

use auton_core::rng::DetRng;
use auton_core::snapshot::{SnapshotLimits, decode_snapshot, encode_snapshot};
use auton_mind::arena::{HotAgentState, ObservableSurface};
use auton_mind::belief::{
    ChunkTile, EPISODE_CAPACITY, Episode, actr_activation, record_episode_slice,
};
use auton_mind::empowerment::{
    ForwardTransition, estimate_empowerment, outcome_bucket, predict_action_stats,
    quantize_context_and_external, quantize_external_scene, query_context_model,
    update_forward_slice,
};
use auton_mind::grammar::{
    ExprNode, PeerPattern, bind_lexicon_slice, decode_symbol, eval_expr_pred, extract_expr_motor,
    intern_expr_slice, LexiconEntry,
};
use auton_mind::options::{
    MAX_OPTION_STEPS, MotorPrim, ObservedMotorTrace, OptionStep, TypedOption,
    imitate_observed_slice,
};
use auton_mind::slab::{SlabHandle, TierPool};
use auton_mind::social::{
    Genome64, TomModel, dialect_intelligibility, find_tom, meta_contrast_salience,
    record_social_slice,
};
use auton_mind::wheel::{LocalWheel, TimingWheel};
use auton_mind::{
    AgentId, ArenaError, EmpowermentError, SlabError, SocialError, WheelError,
};
use proptest::prelude::*;
use serde::{de::DeserializeOwned, Serialize};
use std::collections::BTreeMap;

fn make_agent_id(index: u32, generation: u32) -> AgentId {
    AgentId::try_new(index, generation.max(1)).expect("non-zero generation")
}

fn roundtrip_serde<T: Serialize + DeserializeOwned>(val: &T) -> T {
    let mut buf = Vec::new();
    encode_snapshot(&mut buf, val, 1).expect("encode_snapshot should succeed");
    decode_snapshot(&buf[..], SnapshotLimits::default()).expect("decode_snapshot should succeed")
}

// -----------------------------------------------------------------------------
// Strategies
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
enum SlabOp {
    Alloc { tier: u8, tag: u32 },
    Promote { pick: usize },
    Demote { pick: usize },
    Free { pick: usize },
}

fn arb_slab_op() -> impl Strategy<Value = SlabOp> {
    prop_oneof![
        4 => (0u8..=3u8, any::<u32>()).prop_map(|(tier, tag)| SlabOp::Alloc { tier, tag }),
        2 => (0usize..128).prop_map(|pick| SlabOp::Promote { pick }),
        2 => (0usize..128).prop_map(|pick| SlabOp::Demote { pick }),
        2 => (0usize..128).prop_map(|pick| SlabOp::Free { pick }),
    ]
}

fn arb_finite_f32(lo: f32, hi: f32) -> impl Strategy<Value = f32> {
    (0u32..=100_000u32).prop_map(move |n| lo + (hi - lo) * (n as f32 / 100_000.0))
}

fn arb_dialect() -> impl Strategy<Value = [f32; 8]> {
    prop::array::uniform8(arb_finite_f32(-4.0, 4.0))
}

fn arb_motor_prim() -> impl Strategy<Value = MotorPrim> {
    (0u8..16u8).prop_map(|v| MotorPrim::try_from_u8(v).expect("0..16 valid"))
}

fn arb_peer_pattern() -> impl Strategy<Value = PeerPattern> {
    prop_oneof![
        Just(PeerPattern::AnyNearby),
        (any::<u32>(), 1u32..=u32::MAX)
            .prop_map(|(idx, g)| PeerPattern::Individual(make_agent_id(idx, g))),
        (any::<u64>(), any::<u64>())
            .prop_map(|(mask, value)| PeerPattern::SurfaceMask { mask, value }),
        (any::<u64>(), any::<u64>())
            .prop_map(|(mask, value)| PeerPattern::ScentMask { mask, value }),
        any::<u64>().prop_map(PeerPattern::MarkMotif),
    ]
}

fn arb_expr_node() -> impl Strategy<Value = ExprNode> {
    prop_oneof![
        Just(ExprNode::Empty),
        (0u8..8u8, any::<u8>(), any::<bool>()).prop_map(|(field, threshold_bin, greater_than)| {
            ExprNode::SensorPred {
                field,
                threshold_bin,
                greater_than,
            }
        }),
        (0u8..16u8, 0u8..16u8).prop_map(|(prim, param)| ExprNode::MotorAtom { prim, param }),
        (0u16..32u16, 0u16..32u16).prop_map(|(lhs, rhs)| ExprNode::Seq { lhs, rhs }),
        (0u16..32u16, 0u16..32u16).prop_map(|(cause, effect)| ExprNode::Cause { cause, effect }),
        (0u16..32u16, 0u16..32u16, 0u16..32u16).prop_map(|(cond, then_br, else_br)| {
            ExprNode::Cond {
                cond,
                then_br,
                else_br,
            }
        }),
        (0u16..32u16).prop_map(|inner| ExprNode::Neg { inner }),
        (0u16..32u16, 0u16..32u16, 1u8..8u8)
            .prop_map(|(cond, body, max_iters)| ExprNode::Loop {
                cond,
                body,
                max_iters,
            }),
        (arb_peer_pattern(), 0u16..32u16, 0u16..32u16).prop_map(|(pattern, cond, action)| {
            ExprNode::ExpectOther {
                pattern,
                cond,
                action,
            }
        }),
    ]
}

fn arb_option_step() -> impl Strategy<Value = OptionStep> {
    (arb_motor_prim(), 0u8..16u8, any::<u8>())
        .prop_map(|(prim, param, cond)| OptionStep::try_new(prim, param, cond).expect("valid step"))
}

fn arb_typed_option() -> impl Strategy<Value = TypedOption> {
    (
        any::<u32>(),
        any::<u32>(),
        prop::array::uniform8(arb_option_step()),
        any::<i16>(),
        any::<u16>(),
        1u8..=(MAX_OPTION_STEPS as u8),
        1u8..=8u8,
        1u8..=6u8,
        0u8..=3u8,
    )
        .prop_map(
            |(init_mask, term_mask, steps, reward_q, uses, len, max_gas, macro_ticks, flags)| {
                let mut opt = TypedOption {
                    init_mask,
                    term_mask,
                    steps,
                    reward_q,
                    uses,
                    len_distinct: len & 0x0F,
                    max_gas,
                    macro_ticks,
                    flags,
                };
                opt.refresh_distinct();
                opt
            },
        )
}

fn arb_genome() -> impl Strategy<Value = Genome64> {
    prop::collection::vec(any::<u8>(), 64).prop_map(|v| {
        let mut arr = [0u8; 64];
        arr.copy_from_slice(&v);
        Genome64(arr)
    })
}

fn arb_fm_geom() -> impl Strategy<Value = usize> {
    prop_oneof![Just(16usize), Just(64usize), Just(256usize), Just(512usize)]
}

// -----------------------------------------------------------------------------
// 1. slab
// -----------------------------------------------------------------------------

proptest! {
    #[test]
    fn slab_handle_rejects_invalid_and_null_reservation(tier in 0u8..=10u8, idx in any::<u32>()) {
        let res = SlabHandle::try_new(tier, idx);
        let expected_ok = tier <= SlabHandle::MAX_TIER
            && idx <= SlabHandle::MAX_INDEX
            && !(tier == SlabHandle::MAX_TIER && idx == SlabHandle::MAX_INDEX);
        prop_assert_eq!(res.is_ok(), expected_ok);
        if let Ok(h) = res {
            prop_assert!(!h.is_null());
            prop_assert_eq!(h.tier(), Some(tier));
            prop_assert_eq!(h.index(), Some(idx as usize));
        }
    }

    #[test]
    fn slab_tier_pool_model_no_aliasing_and_no_double_free(ops in prop::collection::vec(arb_slab_op(), 1..120)) {
        let mut pool: TierPool<u32, 4, 8, 16, 32> = TierPool::default();
        let mut model: Vec<(SlabHandle, u8, u32)> = Vec::new();
        let mut next_unique: u32 = 1;

        for op in ops {
            match op {
                SlabOp::Alloc { tier, tag } => {
                    let h = pool.alloc(tier).expect("alloc should succeed");
                    prop_assert!(!h.is_null());
                    prop_assert_eq!(h.tier(), Some(tier));
                    let marker = tag.wrapping_add(next_unique).max(1);
                    next_unique = next_unique.wrapping_add(1);
                    let sl = pool.slice_mut(h).expect("slice_mut on fresh handle");
                    prop_assert!(!sl.is_empty());
                    sl[0] = marker;
                    model.push((h, tier, marker));
                }
                SlabOp::Promote { pick } => {
                    if !model.is_empty() {
                        let idx = pick % model.len();
                        let (old_h, old_tier, marker) = model[idx];
                        let new_h = pool.promote(old_h).expect("promote should succeed");
                        let expected_tier = (old_tier + 1).min(SlabHandle::MAX_TIER);
                        prop_assert_eq!(new_h.tier(), Some(expected_tier));
                        let sl = pool.slice(new_h).expect("slice on promoted handle");
                        prop_assert_eq!(sl[0], marker);
                        model[idx] = (new_h, expected_tier, marker);
                    }
                }
                SlabOp::Demote { pick } => {
                    if !model.is_empty() {
                        let idx = pick % model.len();
                        let (old_h, old_tier, _marker) = model[idx];
                        let new_h = pool.demote_keep_tail(old_h).expect("demote should succeed");
                        let expected_tier = old_tier.saturating_sub(1);
                        prop_assert_eq!(new_h.tier(), Some(expected_tier));
                        let sl = pool.slice(new_h).expect("slice on demoted handle");
                        let cur_marker = sl[0];
                        model[idx] = (new_h, expected_tier, cur_marker);
                    }
                }
                SlabOp::Free { pick } => {
                    if !model.is_empty() {
                        let idx = pick % model.len();
                        let (h, _tier, _marker) = model.swap_remove(idx);
                        pool.free(h).expect("first free should succeed");
                        let dbl = pool.free(h);
                        prop_assert!(
                            matches!(dbl, Err(SlabError::AlreadyFree { .. })),
                            "double free must return AlreadyFree, got {:?}", dbl
                        );
                        prop_assert!(pool.slice(h).is_err(), "freed handle must fail slice()");
                    }
                }
            }

            // No aliasing between live handles and exact marker preservation
            for i in 0..model.len() {
                let (hi, ti, mi) = model[i];
                prop_assert_eq!(hi.tier(), Some(ti));
                let si = pool.slice(hi).expect("live handle slice must succeed");
                prop_assert_eq!(si[0], mi);
                for &(hj, _, _) in &model[i + 1..] {
                    prop_assert_ne!(hi, hj, "two live handles must never alias");
                }
            }

            pool.validate().expect("pool.validate() must pass after every valid op");
        }

        // Drain remaining live handles and validate empty pool
        for (h, _, _) in model {
            pool.free(h).expect("final free should succeed");
        }
        pool.validate().expect("pool.validate() must pass when empty");
    }
}

// -----------------------------------------------------------------------------
// 2. arena
// -----------------------------------------------------------------------------

proptest! {
    #[test]
    fn arena_hot_vitals_roundtrip_and_stay_finite(
        idx in any::<u32>(),
        generation in 1u32..=u32::MAX,
        hydration in arb_finite_f32(-5.0, 5.0),
        temp_c in arb_finite_f32(-500.0, 500.0),
        integrity in arb_finite_f32(-5.0, 5.0),
        pain in arb_finite_f32(-5.0, 5.0),
        fatigue in arb_finite_f32(-5.0, 5.0),
        pathogen in arb_finite_f32(-5.0, 5.0),
        immune in arb_finite_f32(-5.0, 5.0),
        aff_stress in arb_finite_f32(-5.0, 5.0),
        gestation in arb_finite_f32(-5.0, 5.0),
    ) {
        let mut s = HotAgentState::new(make_agent_id(idx, generation));
        let unit_eps = 1.0 / 65535.0 + 1e-6;
        let temp_eps = 300.0 / 32767.0 + 1e-4;

        let check_unit = |got: f32, raw: f32| -> Result<(), TestCaseError> {
            let expected = raw.clamp(0.0, 1.0);
            prop_assert!(got.is_finite());
            prop_assert!((0.0..=1.0).contains(&got));
            prop_assert!((got - expected).abs() <= unit_eps, "got={got} expected={expected}");
            Ok(())
        };

        s.set_hydration(hydration);
        check_unit(s.hydration(), hydration)?;
        s.set_tissue_integrity(integrity);
        check_unit(s.tissue_integrity(), integrity)?;
        s.set_pain(pain);
        check_unit(s.pain(), pain)?;
        s.set_fatigue(fatigue);
        check_unit(s.fatigue(), fatigue)?;
        s.set_pathogen_load(pathogen);
        check_unit(s.pathogen_load(), pathogen)?;
        s.set_immune_response(immune);
        check_unit(s.immune_response(), immune)?;
        s.set_affiliation_stress(aff_stress);
        check_unit(s.affiliation_stress(), aff_stress)?;
        s.set_gestation_progress(gestation);
        check_unit(s.gestation_progress(), gestation)?;

        s.set_core_temp_c(temp_c);
        let got_t = s.core_temp_c();
        let exp_t = temp_c.clamp(-300.0, 300.0);
        prop_assert!(got_t.is_finite());
        prop_assert!((-300.0..=300.0).contains(&got_t));
        prop_assert!((got_t - exp_t).abs() <= temp_eps, "got={got_t} expected={exp_t}");

        // Non-finite inputs must stay finite
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            s.set_hydration(bad);
            s.set_core_temp_c(bad);
            prop_assert!(s.hydration().is_finite());
            prop_assert!(s.core_temp_c().is_finite());
        }
    }

    #[test]
    fn arena_surface_posture_validation(
        juvenile in any::<bool>(),
        hungry in any::<bool>(),
        injured in any::<bool>(),
        repro in any::<bool>(),
        mating_cue in 0u8..=20u8,
    ) {
        let res = ObservableSurface::try_pack_posture(juvenile, hungry, injured, repro, mating_cue);
        if mating_cue <= 7 {
            let p = res.expect("mating_cue <= 7 must succeed");
            let surf = ObservableSurface::new(0, 0, 0, 0).with_posture(p);
            prop_assert_eq!(surf.posture_u16(), p);
        } else {
            prop_assert!(
                matches!(res, Err(ArenaError::InvalidMatingCue { .. })),
                "expected InvalidMatingCue, got {:?}", res
            );
        }
    }
}

// -----------------------------------------------------------------------------
// 3. belief
// -----------------------------------------------------------------------------

proptest! {
    #[test]
    fn belief_actr_activation_always_finite(
        access in any::<u16>(),
        life in any::<u32>(),
        valence in arb_finite_f32(-100.0, 100.0),
        decay in arb_finite_f32(-2.0, 2.0),
    ) {
        let a = actr_activation(access, life, valence, decay);
        prop_assert!(a.is_finite(), "actr_activation returned non-finite {a}");
    }

    #[test]
    fn belief_low_salience_episode_ignored(
        tick in any::<u32>(),
        prim in 0u8..16u8,
        cue in any::<u32>(),
        x in any::<u16>(),
        y in any::<u16>(),
        homeo in arb_finite_f32(-0.02, 0.02),
        err in arb_finite_f32(0.0, 0.02),
    ) {
        let mut eps = vec![Episode::default(); EPISODE_CAPACITY];
        let mut hw = 0u16;
        let mut sal_pos = Some((ChunkTile { x: 1, y: 2 }, 300));
        let mut sal_neg = Some((ChunkTile { x: 3, y: 4 }, -300));
        let ep = Episode::try_pack(true, tick, prim, cue, ChunkTile { x, y }, homeo, err, 1)
            .expect("valid prim");
        let res = record_episode_slice(&mut eps, &mut hw, tick, 0.5, ep, &mut sal_pos, &mut sal_neg)
            .expect("record should not error");
        prop_assert_eq!(res, None);
        prop_assert_eq!(sal_pos, Some((ChunkTile { x: 1, y: 2 }, 300)));
        prop_assert_eq!(sal_neg, Some((ChunkTile { x: 3, y: 4 }, -300)));
    }
}

// -----------------------------------------------------------------------------
// 4. empowerment
// -----------------------------------------------------------------------------

proptest! {
    #[test]
    fn empowerment_quantizers_and_bucket_bounds(
        flora in arb_finite_f32(-10.0, 5000.0),
        water in arb_finite_f32(-10.0, 500.0),
        held in any::<u8>(),
        hot_temp in arb_finite_f32(-100.0, 300.0),
        mark in any::<bool>(),
        asm in any::<bool>(),
        fauna in any::<bool>(),
        posture in any::<u16>(),
        energy in arb_finite_f32(-1.0, 2.0),
        hyd in arb_finite_f32(-1.0, 2.0),
        terr in arb_finite_f32(-100.0, 100.0),
        pain in arb_finite_f32(-1.0, 2.0),
        fatigue in arb_finite_f32(-1.0, 2.0),
        peers in any::<u8>(),
        light in arb_finite_f32(-1.0, 2.0),
        scent in any::<bool>(),
        em in any::<bool>(),
        hash in any::<u32>(),
    ) {
        let ext = quantize_external_scene(flora, water, held, hot_temp, mark, asm, fauna, posture);
        prop_assert_eq!(ext & !0xFFFF, 0);

        let (ctx, _ext16) = quantize_context_and_external(
            energy, hyd, terr, pain, fatigue, flora, peers, held, hot_temp,
            mark, water, asm, fauna, light, scent, em, posture,
        );
        prop_assert!(ctx < (1u32 << 31));
        prop_assert!(outcome_bucket(hash) < 64);
    }

    #[test]
    fn empowerment_update_query_equivalence_and_finiteness(
        geom in arb_fm_geom(),
        events in prop::collection::vec(
            (any::<u32>(), 0u8..16u8, any::<u32>(), arb_finite_f32(-3.0, 3.0), any::<bool>()),
            1..80,
        ),
        probe_ctx in any::<u32>(),
    ) {
        let mut model = vec![ForwardTransition::default(); geom];
        let mut hw = 0u16;
        let mut tick = 1u32;

        for (ctx, action, post_ctx, delta, ablate_cp) in events {
            let upd = update_forward_slice(
                &mut model, &mut hw, ctx, action, post_ctx, delta, tick, ablate_cp,
            ).expect("valid geometry and action");
            prop_assert!(upd.curiosity_cp.is_finite());
            prop_assert!(upd.curiosity_cp >= 0.0);
            if ablate_cp {
                prop_assert_eq!(upd.curiosity_cp, 0.0);
            }
            tick = tick.wrapping_add(1);
        }

        let q = query_context_model(&model, probe_ctx, false).expect("valid geom");
        let q_abl = query_context_model(&model, probe_ctx, true).expect("valid geom");
        let e = estimate_empowerment(&model, probe_ctx, false).expect("valid geom");
        let e_abl = estimate_empowerment(&model, probe_ctx, true).expect("valid geom");

        prop_assert!(q.empowerment.is_finite() && q.empowerment >= 0.0);
        prop_assert_eq!(q.empowerment, e);
        prop_assert_eq!(q_abl.empowerment, 0.0);
        prop_assert_eq!(e_abl, 0.0);

        for action in 0u8..16u8 {
            let st = predict_action_stats(&model, probe_ctx, action).expect("valid geom");
            prop_assert_eq!(st.is_some(), q.predictions[action as usize].is_some());
            if let Some((exp, err, _)) = st {
                prop_assert!(exp.is_finite());
                prop_assert!(err.is_finite());
            }
        }
    }

    #[test]
    fn empowerment_rejects_non_canonical_geometry(len in 0usize..=600usize) {
        prop_assume!(!matches!(len, 16 | 64 | 256 | 512));
        let model = vec![ForwardTransition::default(); len];
        prop_assert!(
            matches!(
                query_context_model(&model, 0, false),
                Err(EmpowermentError::InvalidGeometry { .. })
            ),
            "expected InvalidGeometry for len {}", len
        );
    }
}

// -----------------------------------------------------------------------------
// 5. grammar
// -----------------------------------------------------------------------------

proptest! {
    #[test]
    fn grammar_expr_node_serde_roundtrip(node in arb_expr_node()) {
        let decoded = roundtrip_serde(&node);
        prop_assert_eq!(decoded, node);
    }

    #[test]
    fn grammar_intern_preserves_slot_zero_and_deduplicates(
        nodes in prop::collection::vec(arb_expr_node(), 1..40),
    ) {
        let mut pool = vec![ExprNode::Empty; 32];
        for node in nodes {
            if matches!(node, ExprNode::Empty) {
                continue;
            }
            let r1 = intern_expr_slice(&mut pool, node).expect("intern should succeed");
            let r2 = intern_expr_slice(&mut pool, node).expect("re-intern should succeed");
            prop_assert_eq!(pool[0], ExprNode::Empty, "slot 0 must stay Empty sentinel");
            prop_assert!((r1.index as usize) < pool.len());
            prop_assert_eq!(r1.index, r2.index, "duplicate intern must return same slot");
        }
    }

    #[test]
    fn grammar_eval_and_extract_terminate_on_cycles(
        sensors in prop::array::uniform8(any::<u8>()),
        start in 0u16..8u16,
    ) {
        let mut pool = vec![ExprNode::Empty; 8];
        pool[1] = ExprNode::Neg { inner: 2 };
        pool[2] = ExprNode::Cond { cond: 1, then_br: 3, else_br: 1 };
        pool[3] = ExprNode::Seq { lhs: 4, rhs: 1 };
        pool[4] = ExprNode::Loop { cond: 2, body: 3, max_iters: 7 };
        pool[5] = ExprNode::Cause { cause: 6, effect: 5 };
        pool[6] = ExprNode::MotorAtom { prim: 0, param: 1 };

        let _ = eval_expr_pred(&pool, start, &sensors, 0);
        let _ = extract_expr_motor(&pool, start, 0);
    }

    #[test]
    fn grammar_lexicon_bind_and_ablation(
        symbol in any::<u64>(),
        expr_idx in 0u16..16u16,
        conf in arb_finite_f32(0.25, 1.0),
        tick in any::<u32>(),
    ) {
        let mut lex = vec![LexiconEntry::default(); 16];
        let mut lex_len = 0u8;
        let _ = bind_lexicon_slice(&mut lex, &mut lex_len, symbol, expr_idx, conf, tick)
            .expect("bind should succeed");
        prop_assert!((lex_len as usize) <= lex.len());
        prop_assert_eq!(decode_symbol(&lex, lex_len, symbol, true, false), None);
        prop_assert_eq!(decode_symbol(&lex, lex_len, symbol, false, true), None);
    }
}

// -----------------------------------------------------------------------------
// 6. options
// -----------------------------------------------------------------------------

proptest! {
    #[test]
    fn options_typed_option_serde_roundtrip_and_bounds(opt in arb_typed_option()) {
        let decoded = roundtrip_serde(&opt);
        prop_assert_eq!(decoded, opt);
        prop_assert!(decoded.step_len() <= MAX_OPTION_STEPS);
        prop_assert!(decoded.distinct_prim_count() <= decoded.step_len());
    }

    #[test]
    fn options_motor_prim_try_from_u8_domain(v in any::<u8>()) {
        let res = MotorPrim::try_from_u8(v);
        prop_assert_eq!(res.is_ok(), v < 16);
    }

    #[test]
    fn options_mutate_preserves_bounds(seed in any::<u64>(), tick in any::<u64>(), mut opt in arb_typed_option()) {
        let mut rng = DetRng::new(seed, tick, 0x0971);
        opt.mutate(&mut rng).expect("mutate should succeed");
        prop_assert!((1..=MAX_OPTION_STEPS).contains(&opt.step_len()));
        prop_assert!(opt.max_gas <= 8);
        prop_assert!((1..=6).contains(&opt.macro_ticks));
    }

    #[test]
    fn options_imitation_ablation_and_strips_cond_expr(
        prims in prop::collection::vec((arb_motor_prim(), 0u8..8u8, any::<u32>(), any::<u32>()), 1..8),
    ) {
        let trace: Vec<ObservedMotorTrace> = prims
            .into_iter()
            .map(|(prim, param, pre_ctx_hash, post_ctx_hash)| ObservedMotorTrace {
                pre_ctx_hash,
                prim,
                param,
                post_ctx_hash,
            })
            .collect();

        let mut ops_abl = vec![TypedOption::default(); 8];
        let mut mask_abl = 0u64;
        let res_abl = imitate_observed_slice(&mut ops_abl, &mut mask_abl, &trace, true)
            .expect("ablate imitation");
        prop_assert_eq!(res_abl.slot, None);

        let mut ops = vec![TypedOption::default(); 8];
        let mut mask = 0u64;
        let res = imitate_observed_slice(&mut ops, &mut mask, &trace, false)
            .expect("imitate");
        if let Some(slot) = res.slot {
            let opt = ops[slot];
            for i in 0..opt.step_len() {
                prop_assert_eq!(opt.steps[i].cond_expr, 0, "imitation must strip cond_expr");
            }
        }
    }
}

// -----------------------------------------------------------------------------
// 7. social
// -----------------------------------------------------------------------------

proptest! {
    #[test]
    fn social_dialect_intelligibility_symmetry_and_bounds(a in arb_dialect(), b in arb_dialect()) {
        let ab = dialect_intelligibility(&a, &b);
        let ba = dialect_intelligibility(&b, &a);
        let aa = dialect_intelligibility(&a, &a);

        prop_assert!(ab.is_finite() && (0.05..=1.0).contains(&ab));
        prop_assert!(ba.is_finite() && (0.05..=1.0).contains(&ba));
        prop_assert!((ab - ba).abs() <= 1e-6, "asymmetric: ab={ab} ba={ba}");
        prop_assert!((aa - 1.0).abs() <= 1e-5, "self-intelligibility must be ~1.0, got {aa}");
    }

    #[test]
    fn social_genome_recombine_deterministic_with_fresh_rng(
        a in arb_genome(),
        b in arb_genome(),
        seed in any::<u64>(),
        tick in any::<u64>(),
        domain in any::<u64>(),
    ) {
        let mut rng1 = DetRng::new(seed, tick, domain);
        let mut rng2 = DetRng::new(seed, tick, domain);
        let c1 = Genome64::recombine(&a, &b, &mut rng1).expect("recombine 1");
        let c2 = Genome64::recombine(&a, &b, &mut rng2).expect("recombine 2");
        prop_assert_eq!(c1, c2);
    }

    #[test]
    fn social_genome_phenotype_bounds(g in arb_genome()) {
        let bmr = g.basal_kcal_per_day();
        let tpref = g.thermal_pref_c();
        prop_assert!(bmr.is_finite() && bmr > 100.0, "bmr={bmr}");
        prop_assert!(tpref.is_finite() && (8.0..=38.0).contains(&tpref), "tpref={tpref}");
    }

    #[test]
    fn social_meta_contrast_finite_and_bounded(
        self_surf in any::<u64>(),
        peers in prop::collection::vec(any::<u64>(), 0..16),
    ) {
        let peer_surfs: Vec<ObservableSurface> = peers.into_iter().map(ObservableSurface).collect();
        let mcr = meta_contrast_salience(ObservableSurface(self_surf), &peer_surfs);
        for v in mcr {
            prop_assert!(v.is_finite() && (0.0..=8.0).contains(&v), "mcr={v}");
        }
    }

    #[test]
    fn social_tom_rejects_invalid_geometry(len in 0usize..=100usize) {
        let is_valid = len >= 4 && len % 4 == 0 && (len / 4).is_power_of_two();
        prop_assume!(!is_valid);
        let mut toms = vec![TomModel::default(); len];
        let mut bloom = 0u64;
        let id = make_agent_id(0, 1);
        prop_assert!(
            matches!(find_tom(&toms, bloom, id), Err(SocialError::InvalidGeometry { .. })),
            "find_tom expected InvalidGeometry for len {}", len
        );
        prop_assert!(
            matches!(
                record_social_slice(&mut toms, &mut bloom, id, 0.1, 0.0, 0.0, 0.0, 0.0, 0.1, 1),
                Err(SocialError::InvalidGeometry { .. })
            ),
            "record_social_slice expected InvalidGeometry for len {}", len
        );
    }
}

// -----------------------------------------------------------------------------
// 8. wheel
// -----------------------------------------------------------------------------

proptest! {
    #[test]
    fn wheel_timing_wheel_exact_tick_delivery(
        horizon in 1usize..=32usize,
        base_tick in 0u64..1_000u64,
        entries in prop::collection::vec((0u64..=80u64, 0u32..50u32, 1u32..=4u32), 1..100),
    ) {
        let mut wheel = TimingWheel::new(horizon).expect("non-zero horizon");
        let mut expected: BTreeMap<u64, Vec<AgentId>> = BTreeMap::new();
        let mut max_tick = base_tick;

        for (offset, idx, generation) in entries {
            let t = base_tick + offset;
            let id = make_agent_id(idx, generation);
            wheel.schedule(t, id).expect("schedule should succeed");
            expected.entry(t).or_default().push(id);
            if t > max_tick {
                max_tick = t;
            }
        }
        for ids in expected.values_mut() {
            ids.sort();
            ids.dedup();
        }

        wheel.validate().expect("wheel validate");

        for t in base_tick..=max_tick {
            let mut got = wheel.drain_tick(t).expect("drain_tick");
            got.sort();
            got.dedup();
            let want = expected.remove(&t).unwrap_or_default();
            prop_assert_eq!(got, want, "mismatch at tick {}", t);
        }
        prop_assert!(expected.is_empty(), "some scheduled entries were never delivered");
    }

    #[test]
    fn wheel_local_wheel_exact_tick_delivery(
        horizon in 1usize..=32usize,
        base_tick in any::<u32>(),
        entries in prop::collection::vec((0u32..=80u32, 0u32..200u32), 1..100),
    ) {
        let mut wheel = LocalWheel::new(horizon).expect("non-zero horizon");
        let mut expected: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        let mut max_off = 0u32;

        for (offset, slot) in entries {
            let t = base_tick.wrapping_add(offset);
            wheel.schedule(t, slot).expect("schedule should succeed");
            expected.entry(offset).or_default().push(slot);
            if offset > max_off {
                max_off = offset;
            }
        }
        for slots in expected.values_mut() {
            slots.sort();
            slots.dedup();
        }

        wheel.validate().expect("local wheel validate");

        let mut out = Vec::new();
        for offset in 0..=max_off {
            out.clear();
            let t = base_tick.wrapping_add(offset);
            wheel.drain_tick_into(t, &mut out).expect("drain_tick_into");
            out.sort();
            out.dedup();
            let want = expected.remove(&offset).unwrap_or_default();
            prop_assert_eq!(&out, &want, "mismatch at offset {} (tick {})", offset, t);
        }
        prop_assert!(expected.is_empty(), "some scheduled local entries were never delivered");
    }

    #[test]
    fn wheel_zero_horizon_rejected(_dummy in 0u8..1u8) {
        prop_assert!(matches!(TimingWheel::new(0), Err(WheelError::ZeroHorizon)));
        prop_assert!(matches!(LocalWheel::new(0), Err(WheelError::ZeroHorizon)));
    }
}
