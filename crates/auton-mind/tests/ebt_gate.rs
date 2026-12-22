//! Stage 1A Blind Evidence-Based Tests (EBT) for `auton-mind`.
//!
//! Written solely against `specs/auton-mind/SPEC.md` and `crates/auton-mind/src/lib.rs`.

use auton_core::rng::DetRng;
use auton_mind::arena::{
    AgentHandles, AgentMind, HOT_FLAG_ALIVE, HOT_FLAG_HELD_ITEM, HOT_FLAG_MOUNTED, HotAgentState,
    ObservableSurface,
};
use auton_mind::belief::{
    ChunkTile, EPISODE_CAPACITY, Episode, actr_activation, recall_salient_cached,
    record_episode_slice,
};
use auton_mind::empowerment::{
    FORWARD_MODEL_CAPACITY, ForwardTransition, estimate_empowerment, outcome_bucket,
    predict_action_stats, quantize_context_and_external, quantize_external_scene,
    query_context_model, rehash_forward_slice, update_forward_slice,
};
use auton_mind::grammar::{
    ExprNode, GRAMMAR_CAPACITY, LEXICON_CAPACITY, LexiconEntry, PeerPattern, active_expr_count,
    bind_lexicon_slice, decode_symbol, eval_expr_pred, extract_expr_motor, intern_expr_slice,
};
use auton_mind::options::{
    MotorPrim, OPTION_CAPACITY, ObservedMotorTrace, OptionStep, TypedOption,
    imitate_observed_slice,
};
use auton_mind::slab::{MindSlab, SlabHandle, TierPool};
use auton_mind::social::{
    CachedPhenotype, Genome64, ReproMode, SignalChannel, SignalPacket, TOM_CAPACITY, TomModel,
    dialect_intelligibility, dialect_quantized_u16, drift_dialect, find_tom,
    meta_contrast_salience, record_social_slice, rehash_tom_slice,
};
use auton_mind::wheel::{LocalWheel, TimingWheel};
use auton_mind::{
    AgentId, ArenaError, EmpowermentError, OptionError, SlabError, SocialError, WheelError,
};
use serde::Deserialize;
use serde::de::{MapAccess, SeqAccess, Visitor};
use std::collections::BTreeSet;

fn aid(index: u32, generation: u32) -> AgentId {
    AgentId::try_new(index, generation).expect("valid AgentId")
}

fn rng(seed: u64) -> DetRng {
    DetRng::new(seed, 1, 0xA0_01)
}

// Minimal serde Deserializer producing `{ buckets: [] }` with zero extra crates.
struct EmptyBucketsDeserializer;

impl<'de> serde::Deserializer<'de> for EmptyBucketsDeserializer {
    type Error = serde::de::value::Error;

    fn deserialize_any<V: Visitor<'de>>(self, _v: V) -> Result<V::Value, Self::Error> {
        Err(serde::de::Error::custom("expected struct"))
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        struct EmptyBucketsMap {
            done: bool,
        }
        impl<'de> MapAccess<'de> for EmptyBucketsMap {
            type Error = serde::de::value::Error;
            fn next_key_seed<K: serde::de::DeserializeSeed<'de>>(
                &mut self,
                seed: K,
            ) -> Result<Option<K::Value>, Self::Error> {
                if self.done {
                    Ok(None)
                } else {
                    self.done = true;
                    seed.deserialize(serde::de::value::StrDeserializer::new("buckets"))
                        .map(Some)
                }
            }
            fn next_value_seed<Val: serde::de::DeserializeSeed<'de>>(
                &mut self,
                seed: Val,
            ) -> Result<Val::Value, Self::Error> {
                struct EmptySeq;
                impl<'de> SeqAccess<'de> for EmptySeq {
                    type Error = serde::de::value::Error;
                    fn next_element_seed<T: serde::de::DeserializeSeed<'de>>(
                        &mut self,
                        _seed: T,
                    ) -> Result<Option<T::Value>, Self::Error> {
                        Ok(None)
                    }
                }
                struct EmptySeqDe;
                impl<'de> serde::Deserializer<'de> for EmptySeqDe {
                    type Error = serde::de::value::Error;
                    fn deserialize_any<V2: Visitor<'de>>(
                        self,
                        visitor: V2,
                    ) -> Result<V2::Value, Self::Error> {
                        visitor.visit_seq(EmptySeq)
                    }
                    serde::forward_to_deserialize_any! {
                        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
                        bytes byte_buf option unit unit_struct newtype_struct seq tuple
                        tuple_struct map struct enum identifier ignored_any
                    }
                }
                seed.deserialize(EmptySeqDe)
            }
        }
        visitor.visit_map(EmptyBucketsMap { done: false })
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map enum identifier ignored_any
    }
}

// -----------------------------------------------------------------------------
// Byte-layout assertions
// -----------------------------------------------------------------------------

#[test]
fn byte_layouts_match_spec() {
    assert_eq!(core::mem::size_of::<ObservableSurface>(), 8);
    assert_eq!(core::mem::size_of::<HotAgentState>(), 64);
    assert_eq!(core::mem::size_of::<SlabHandle>(), 4);
    assert_eq!(core::mem::size_of::<Episode>(), 16);
    assert_eq!(core::mem::size_of::<ForwardTransition>(), 20);
    assert_eq!(core::mem::size_of::<LexiconEntry>(), 16);
    assert_eq!(core::mem::size_of::<OptionStep>(), 2);
    assert_eq!(core::mem::size_of::<TypedOption>(), 32);
    assert_eq!(core::mem::size_of::<TomModel>(), 20);
    assert_eq!(core::mem::size_of::<Genome64>(), 64);

    assert_eq!(core::mem::align_of::<ObservableSurface>(), 8);
    assert_eq!(core::mem::align_of::<HotAgentState>(), 8);
    assert_eq!(core::mem::align_of::<SlabHandle>(), 4);
    assert_eq!(core::mem::align_of::<Episode>(), 4);
    assert_eq!(core::mem::align_of::<ForwardTransition>(), 4);
    assert_eq!(core::mem::align_of::<LexiconEntry>(), 8);
    assert_eq!(core::mem::align_of::<OptionStep>(), 1);
    assert_eq!(core::mem::align_of::<TypedOption>(), 4);
    assert_eq!(core::mem::align_of::<TomModel>(), 4);
    assert_eq!(core::mem::align_of::<Genome64>(), 1);
}

// -----------------------------------------------------------------------------
// slab
// -----------------------------------------------------------------------------

#[test]
fn slab_handle_try_new_validation() {
    assert!(SlabHandle::NULL.is_null());
    assert_eq!(SlabHandle::NULL.tier(), None);
    assert_eq!(SlabHandle::NULL.index(), None);

    let h = SlabHandle::try_new(2, 42).expect("valid handle");
    assert!(!h.is_null());
    assert_eq!(h.tier(), Some(2));
    assert_eq!(h.index(), Some(42));

    assert!(matches!(
        SlabHandle::try_new(4, 0),
        Err(SlabError::InvalidTier { tier: 4 })
    ));
    assert!(matches!(
        SlabHandle::try_new(0, SlabHandle::MAX_INDEX + 1),
        Err(SlabError::IndexOverflow { .. })
    ));
    assert!(matches!(
        SlabHandle::try_new(SlabHandle::MAX_TIER, SlabHandle::MAX_INDEX),
        Err(SlabError::ReservedNullHandle)
    ));
}

#[test]
fn tier_pool_alloc_slice_promote_free_roundtrip() {
    let mut pool: TierPool<u32, 4, 8, 16, 32> = TierPool::default();
    let h0 = pool.alloc(0).expect("alloc tier 0");
    {
        let s = pool.slice_mut(h0).expect("slice_mut");
        assert_eq!(s.len(), 4);
        for (i, slot) in s.iter_mut().enumerate() {
            *slot = (i as u32) + 10;
        }
    }
    let h1 = pool.promote(h0).expect("promote tier 0 -> 1");
    assert_eq!(h1.tier(), Some(1));
    let s1 = pool.slice(h1).expect("slice tier 1");
    assert_eq!(s1.len(), 8);
    assert_eq!(&s1[..4], &[10, 11, 12, 13]);

    // Old handle is freed on promote and must be rejected.
    assert!(matches!(
        pool.slice(h0),
        Err(SlabError::StaleHandle { .. } | SlabError::InvalidHandle { .. })
    ));
    pool.free(h1).expect("free tier 1");
    pool.validate().expect("pool validates cleanly");
}

#[test]
fn tier_pool_double_free_and_stale_handle_rejected() {
    let mut pool: TierPool<u16, 4, 8, 16, 32> = TierPool::default();
    let h = pool.alloc(0).expect("alloc");
    pool.free(h).expect("first free ok");

    assert!(matches!(
        pool.free(h),
        Err(SlabError::AlreadyFree { .. })
    ));
    assert!(matches!(
        pool.slice(h),
        Err(SlabError::StaleHandle { .. } | SlabError::InvalidHandle { .. })
    ));
    assert!(matches!(
        pool.slice_mut(h),
        Err(SlabError::StaleHandle { .. } | SlabError::InvalidHandle { .. })
    ));

    let bogus = SlabHandle::try_new(1, 99).expect("valid syntax bogus idx");
    assert!(matches!(
        pool.slice(bogus),
        Err(SlabError::InvalidHandle { .. })
    ));
    pool.validate().expect("validate remains clean");
}

#[test]
fn tier_pool_import_slice_and_overflow_rejection() {
    let mut pool: TierPool<u32, 4, 8, 16, 32> = TierPool::default();
    let items: Vec<u32> = (1..=6).collect();
    let h = pool.import_slice(&items).expect("import fits tier 1");
    assert_eq!(h.tier(), Some(1));
    assert_eq!(&pool.slice(h).expect("slice")[..6], items.as_slice());

    let too_big = vec![0u32; 33];
    assert!(matches!(
        pool.import_slice(&too_big),
        Err(SlabError::SliceTooLarge { len: 33, max: 32 })
    ));
    pool.validate().expect("validate");
}

#[test]
fn mind_slab_demote_dormant_rehashes_forward_model() {
    let mut slab = MindSlab::default();
    let mut ep_h = slab.episodes.alloc(2).expect("alloc episodes tier 2");
    let mut fm_h = slab.forward.alloc(1).expect("alloc forward tier 1");

    // Populate a few transitions across distinct contexts in tier 1 (64 slots).
    let mut hw = 0u16;
    let ctx_samples = [(0x1234_u32, 1u8, 0x5678_u32), (0x9ABC_u32, 2u8, 0xDEF0_u32), (0x0F0F_u32, 3u8, 0xF0F0_u32)];
    {
        let fm = slab.forward.slice_mut(fm_h).expect("fm slice_mut");
        for &(ctx, act, post) in &ctx_samples {
            update_forward_slice(fm, &mut hw, ctx, act, post, 0.5, 10, false)
                .expect("update forward");
        }
    }

    slab.demote_dormant(&mut ep_h, &mut fm_h)
        .expect("demote dormant");
    assert_eq!(ep_h.tier(), Some(0));
    assert_eq!(fm_h.tier(), Some(0));

    // After demotion to tier 0 (16 slots = 4x4), every retained transition must sit in its
    // canonical rehashed set so `query_context_model` and `predict_action_stats` succeed cleanly.
    let fm0 = slab.forward.slice(fm_h).expect("fm tier 0 slice");
    assert_eq!(fm0.len(), 16);
    let mut found_any = 0usize;
    for &(ctx, act, _post) in &ctx_samples {
        let q = query_context_model(fm0, ctx, false).expect("query after demote");
        assert!(q.empowerment.is_finite());
        if let Some((_exp, _err, _cnt)) = predict_action_stats(fm0, ctx, act).expect("predict") {
            found_any += 1;
        }
    }
    assert!(
        found_any >= 1,
        "at least one retained transition must remain findable after demote_dormant rehash"
    );
    slab.validate().expect("slab validate after demote");
}

#[test]
fn mind_slab_free_agent_and_validate() {
    let mut slab = MindSlab::default();
    let handles = AgentHandles {
        episodes: slab.episodes.alloc(0).expect("ep"),
        forward: slab.forward.alloc(0).expect("fm"),
        options: slab.options.alloc(0).expect("op"),
        grammar: slab.grammar.alloc(0).expect("gr"),
        lexicon: slab.lexicon.alloc(0).expect("lx"),
        toms: slab.toms.alloc(0).expect("tm"),
    };
    slab.free_agent(handles).expect("free_agent");
    slab.validate().expect("validate after free_agent");

    // Second free must fail cleanly.
    assert!(slab.free_agent(handles).is_err());
}

// -----------------------------------------------------------------------------
// arena
// -----------------------------------------------------------------------------

#[test]
fn observable_surface_packing_and_mating_cue_validation() {
    let p = ObservableSurface::try_pack_posture(true, false, true, false, 5)
        .expect("valid mating cue 0..=7");
    let surf = ObservableSurface::new(0x1111, 0x2222, 0x3333, p);
    assert_eq!(surf.posture_u16(), p);
    assert_eq!(surf.with_dialect(0xAAAA).with_carried(0xBBBB).with_posture(0xCCCC).posture_u16(), 0xCCCC);

    assert!(matches!(
        ObservableSurface::try_pack_posture(false, false, false, false, 8),
        Err(ArenaError::InvalidMatingCue { value: 8 })
    ));
}

#[test]
fn hot_agent_state_flags_and_vitals_roundtrip_and_clamping() {
    let mut s = HotAgentState::new(aid(7, 2));
    s.validate().expect("default new state valid");

    s.set_alive(true);
    s.set_has_held_item(true);
    s.set_mounted(false);
    assert!(s.alive());
    assert!(s.has_held_item());
    assert!(!s.is_mounted());
    assert_eq!(s.flags, HOT_FLAG_ALIVE | HOT_FLAG_HELD_ITEM);
    s.set_mounted(true);
    assert_eq!(s.flags, HOT_FLAG_ALIVE | HOT_FLAG_HELD_ITEM | HOT_FLAG_MOUNTED);

    s.set_hydration(0.75);
    assert!((s.hydration() - 0.75).abs() < 1e-3);
    s.set_hydration(5.0);
    assert!((s.hydration() - 1.0).abs() < 1e-4);
    s.set_hydration(-2.0);
    assert!((s.hydration() - 0.0).abs() < 1e-4);

    s.set_core_temp_c(37.0);
    assert!((s.core_temp_c() - 37.0).abs() < 0.05);
    s.set_core_temp_c(999.0);
    assert!((s.core_temp_c() - 300.0).abs() < 0.05);
    s.set_core_temp_c(-999.0);
    assert!((s.core_temp_c() + 300.0).abs() < 0.05);

    s.set_tissue_integrity(0.8);
    s.set_pain(0.2);
    s.set_fatigue(0.3);
    s.set_pathogen_load(0.1);
    s.set_immune_response(0.6);
    s.set_affiliation_stress(0.4);
    s.set_gestation_progress(0.5);
    assert!(s.tissue_integrity() > 0.79 && s.tissue_integrity() < 0.81);
    assert!(s.pain() > 0.19 && s.pain() < 0.21);
    assert!(s.fatigue() > 0.29 && s.fatigue() < 0.31);
    assert!(s.pathogen_load() > 0.09 && s.pathogen_load() < 0.11);
    assert!(s.immune_response() > 0.59 && s.immune_response() < 0.61);
    assert!(s.affiliation_stress() > 0.39 && s.affiliation_stress() < 0.41);
    assert!(s.gestation_progress() > 0.49 && s.gestation_progress() < 0.51);
    s.validate().expect("state remains valid after vital writes");
}

#[test]
fn hot_agent_state_rejects_non_finite_and_negative_zero() {
    let base = HotAgentState::new(aid(1, 1));
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.0_f32] {
        let mut s_e = base;
        s_e.energy_kcal = bad;
        assert!(matches!(
            s_e.validate(),
            Err(ArenaError::NonFiniteField { .. })
        ));

        let mut s_z = base;
        s_z.z = bad;
        assert!(matches!(
            s_z.validate(),
            Err(ArenaError::NonFiniteField { .. })
        ));
    }

    let mut bad_flags = base;
    bad_flags.flags = 0x08;
    assert!(matches!(
        bad_flags.validate(),
        Err(ArenaError::InvalidFlags { flags: 0x08 })
    ));
}

#[test]
fn agent_mind_creation_pheno_and_validation() {
    let g = Genome64::random(&mut rng(42), 3).expect("random genome");
    let mut mind = AgentMind::new(g, [0.0; 8]).expect("create AgentMind");
    mind.validate().expect("valid mind");
    let p1 = mind.pheno();
    mind.rebuild_pheno();
    assert_eq!(p1, mind.pheno());

    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.0_f32] {
        let mut d = [0.0; 8];
        d[3] = bad;
        assert!(AgentMind::new(g, d).is_err());

        let mut m2 = mind.clone();
        m2.recent_cp_ema = bad;
        assert!(m2.validate().is_err());
    }
}

// -----------------------------------------------------------------------------
// belief
// -----------------------------------------------------------------------------

#[test]
fn episode_pack_unpack_and_invalid_motor_prim() {
    let tile = ChunkTile { x: 12, y: 34 };
    let mut ep = Episode::try_pack(true, 100, 3, 0xCAFE, tile, 1.25, 0.5, 4)
        .expect("pack valid episode");
    assert!(ep.occupied());
    assert_eq!(ep.motor_prim(), 3);
    assert_eq!(ep.location, tile);
    assert!((ep.homeo_delta() - 1.25).abs() < 0.01);
    assert!((ep.prediction_error() - 0.5).abs() < 0.05);
    let before = ep.access_count();
    ep.bump_access();
    assert!(ep.access_count() >= before);

    assert!(Episode::try_pack(true, 1, 16, 0, tile, 0.0, 0.0, 1).is_err());
}

#[test]
fn actr_activation_finite_bounds_and_extremes() {
    let samples = [
        (0u16, 0u32, 0.0f32, 0.5f32),
        (1, 1, 0.5, 0.5),
        (64, 100_000, 10.0, 0.35),
        (u16::MAX, u32::MAX, f32::NAN, 0.5),
        (10, 50, f32::INFINITY, 0.8),
        (10, 50, -5.0, 0.99),
    ];
    for &(cnt, life, val, dec) in &samples {
        let a = actr_activation(cnt, life, val, dec);
        assert!(a.is_finite(), "actr_activation must be finite for {:?}", (cnt, life, val, dec));
    }
}

#[test]
fn record_episode_empty_slice_guard_does_not_mutate_salient() {
    let mut empty: [Episode; 0] = [];
    let mut hw = 0u16;
    let mut pos = Some((ChunkTile { x: 1, y: 1 }, 500));
    let mut neg = Some((ChunkTile { x: 2, y: 2 }, -500));
    let ep = Episode::try_pack(true, 10, 0, 1, ChunkTile { x: 9, y: 9 }, 5.0, 2.0, 1)
        .expect("pack");

    let res = record_episode_slice(&mut empty, &mut hw, 10, 0.5, ep, &mut pos, &mut neg)
        .expect("empty slice should not error");
    assert_eq!(res, None);
    assert_eq!(pos, Some((ChunkTile { x: 1, y: 1 }, 500)));
    assert_eq!(neg, Some((ChunkTile { x: 2, y: 2 }, -500)));
    assert_eq!(recall_salient_cached(pos, neg, true), Some(ChunkTile { x: 1, y: 1 }));
    assert_eq!(recall_salient_cached(pos, neg, false), Some(ChunkTile { x: 2, y: 2 }));
}

#[test]
fn record_episode_ignores_low_salience_and_non_finite() {
    let mut buf = vec![Episode::default(); 16];
    let mut hw = 0u16;
    let mut pos = None;
    let mut neg = None;
    let tile = ChunkTile { x: 3, y: 4 };

    let low = Episode::try_pack(true, 1, 0, 1, tile, 0.01, 0.01, 1).expect("pack");
    assert_eq!(
        record_episode_slice(&mut buf, &mut hw, 1, 0.5, low, &mut pos, &mut neg).expect("record"),
        None
    );
    assert_eq!(pos, None);
    assert_eq!(neg, None);

    let nan_ep = Episode::try_pack(true, 2, 0, 2, tile, f32::NAN, f32::INFINITY, 1).expect("pack");
    assert_eq!(
        record_episode_slice(&mut buf, &mut hw, 2, 0.5, nan_ep, &mut pos, &mut neg).expect("record"),
        None
    );
    assert_eq!(pos, None);
    assert_eq!(neg, None);
}

#[test]
fn record_episode_trauma_survives_tournament_eviction() {
    let mut buf = vec![Episode::default(); EPISODE_CAPACITY];
    let mut hw = 0u16;
    let mut pos = None;
    let mut neg = None;

    let trauma_cue = 0xDEAD_BEEF_u32;
    let trauma = Episode::try_pack(
        true,
        10,
        1,
        trauma_cue,
        ChunkTile { x: 7, y: 8 },
        -2.8,
        1.5,
        1,
    )
    .expect("pack trauma");
    record_episode_slice(&mut buf, &mut hw, 10, 0.5, trauma, &mut pos, &mut neg)
        .expect("record trauma");

    for i in 0..(EPISODE_CAPACITY + 64) {
        let mild = Episode::try_pack(
            true,
            11 + i as u32,
            0,
            i as u32,
            ChunkTile { x: 1, y: 1 },
            0.1,
            0.05,
            1,
        )
        .expect("pack mild");
        record_episode_slice(&mut buf, &mut hw, 11 + i as u32, 0.5, mild, &mut pos, &mut neg)
            .expect("record mild");
    }

    assert!(
        buf.iter().any(|e| e.occupied() && e.target_cue == trauma_cue),
        "high-salience trauma episode must survive ACT-R K=8 tournament eviction"
    );
    assert_eq!(recall_salient_cached(pos, neg, false), Some(ChunkTile { x: 7, y: 8 }));
}

// -----------------------------------------------------------------------------
// empowerment
// -----------------------------------------------------------------------------

#[test]
fn quantize_context_and_external_deterministic_and_bounded() {
    let ext_a = quantize_external_scene(10.0, 2.0, 1, 35.0, true, false, true, 0x05);
    let ext_b = quantize_external_scene(10.0, 2.0, 1, 35.0, true, false, true, 0x05);
    assert_eq!(ext_a, ext_b);
    assert!(ext_a <= u16::MAX as u64);

    let (ctx1, low1) = quantize_context_and_external(
        0.5, 0.5, 0.0, 0.1, 0.2, 10.0, 2, 1, 35.0, true, 2.0, false, true, 0.8, false, false, 0x05,
    );
    let (ctx2, low2) = quantize_context_and_external(
        0.5, 0.5, 0.0, 0.1, 0.2, 10.0, 2, 1, 35.0, true, 2.0, false, true, 0.8, false, false, 0x05,
    );
    assert_eq!((ctx1, low1), (ctx2, low2));
    assert!(ctx1 < (1u32 << 31));
}

#[test]
fn outcome_bucket_in_range() {
    for h in [0u32, 1, 42, 0x1234_5678, u32::MAX] {
        assert!(outcome_bucket(h) < 64);
    }
}

#[test]
fn forward_non_canonical_slice_lengths_return_invalid_geometry() {
    for bad_len in [0usize, 1, 7, 15, 17, 63, 65, 128, 255, 257, 511, 513] {
        let mut buf = vec![ForwardTransition::default(); bad_len];
        let mut hw = 0u16;
        assert!(matches!(
            query_context_model(&buf, 123, false),
            Err(EmpowermentError::InvalidGeometry { len }) if len == bad_len
        ));
        assert!(matches!(
            predict_action_stats(&buf, 123, 0),
            Err(EmpowermentError::InvalidGeometry { len }) if len == bad_len
        ));
        assert!(matches!(
            estimate_empowerment(&buf, 123, false),
            Err(EmpowermentError::InvalidGeometry { len }) if len == bad_len
        ));
        assert!(matches!(
            update_forward_slice(&mut buf, &mut hw, 123, 0, 456, 0.0, 1, false),
            Err(EmpowermentError::InvalidGeometry { len }) if len == bad_len
        ));
        assert!(matches!(
            rehash_forward_slice(&mut buf, bad_len),
            Err(EmpowermentError::InvalidGeometry { len }) if len == bad_len
        ));
    }
}

#[test]
fn forward_update_query_empowerment_and_ablation() {
    let mut model = vec![ForwardTransition::default(); 64];
    let mut hw = 0u16;
    let ctx = 0x4242_u32;

    // Pick three distinct post_ctx hashes guaranteed to land in distinct outcome buckets.
    let mut buckets = BTreeSet::new();
    let mut posts = Vec::new();
    for candidate in 100u32..10_000 {
        let b = outcome_bucket(candidate);
        if buckets.insert(b) {
            posts.push(candidate);
            if posts.len() == 3 {
                break;
            }
        }
    }
    assert_eq!(posts.len(), 3);

    for (act, &post) in posts.iter().enumerate() {
        for rep in 0..8u32 {
            let upd = update_forward_slice(
                &mut model,
                &mut hw,
                ctx,
                act as u8,
                post,
                0.2,
                rep + 1,
                false,
            )
            .expect("update forward");
            assert!(upd.curiosity_cp.is_finite() && upd.curiosity_cp >= 0.0);
        }
    }

    let emp = estimate_empowerment(&model, ctx, false).expect("empowerment");
    assert!(emp > 1.05 && emp < 1.15, "expected ~ln(3), got {emp}");
    assert_eq!(estimate_empowerment(&model, ctx, true).expect("ablated emp"), 0.0);

    let ablated_upd = update_forward_slice(&mut model, &mut hw, ctx, 0, posts[0], 0.2, 20, true)
        .expect("ablated curiosity");
    assert_eq!(ablated_upd.curiosity_cp, 0.0);
}

#[test]
fn forward_rehash_preserves_entries_and_reports_overflow() {
    let mut buf = vec![ForwardTransition::default(); 64];
    let mut hw = 0u16;
    let mut inserted = Vec::new();
    for i in 0..5u32 {
        let ctx = 0x100 + i * 17;
        let post = 0x900 + i * 31;
        update_forward_slice(&mut buf, &mut hw, ctx, (i % 8) as u8, post, 0.1, i + 1, false)
            .expect("insert");
        inserted.push((ctx, (i % 8) as u8));
    }

    // Rehash into larger buffer (256 slots) should drop 0 entries.
    let mut grown = vec![ForwardTransition::default(); 256];
    grown[..64].copy_from_slice(&buf);
    let dropped = rehash_forward_slice(&mut grown, 64).expect("rehash grow");
    assert_eq!(dropped, 0);
    for (ctx, act) in inserted {
        assert!(predict_action_stats(&grown, ctx, act).expect("predict").is_some());
    }

    // Rehash into canonical 16 slots must succeed and return a valid dropped count.
    let mut full = vec![ForwardTransition::default(); FORWARD_MODEL_CAPACITY];
    let mut full_hw = 0u16;
    for i in 0..32u32 {
        update_forward_slice(&mut full, &mut full_hw, i * 13 + 7, (i % 8) as u8, i * 29 + 3, 0.0, i, false)
            .expect("fill");
    }
    let _dropped_shrink = rehash_forward_slice(&mut full[..16], 16).expect("rehash shrink");
}

// -----------------------------------------------------------------------------
// grammar
// -----------------------------------------------------------------------------

#[test]
fn grammar_intern_reserves_slot_zero_and_dedups() {
    let mut pool = vec![ExprNode::Empty; GRAMMAR_CAPACITY];
    let a = ExprNode::SensorPred { field: 1, threshold_bin: 3, greater_than: true };
    let r1 = intern_expr_slice(&mut pool, a).expect("intern a");
    let r2 = intern_expr_slice(&mut pool, a).expect("intern a again");
    assert_ne!(r1.index, 0);
    assert_eq!(r1.index, r2.index);
    assert_eq!(pool[0], ExprNode::Empty);
    assert_eq!(active_expr_count(&pool), 1);
}

#[test]
fn grammar_expect_other_incorporates_pattern() {
    let mut pool = vec![ExprNode::Empty; 16];
    let n1 = ExprNode::ExpectOther {
        pattern: PeerPattern::Individual(aid(1, 1)),
        cond: 0,
        action: 0,
    };
    let n2 = ExprNode::ExpectOther {
        pattern: PeerPattern::Individual(aid(2, 1)),
        cond: 0,
        action: 0,
    };
    let r1 = intern_expr_slice(&mut pool, n1).expect("intern n1");
    let r2 = intern_expr_slice(&mut pool, n2).expect("intern n2");
    assert_ne!(r1.index, r2.index);
    assert!(PeerPattern::Individual(aid(1, 1)).matches(aid(1, 1), 0, 0, None));
    assert!(!PeerPattern::Individual(aid(1, 1)).matches(aid(2, 1), 0, 0, None));
}

#[test]
fn grammar_eval_and_extract_terminate_on_cycles() {
    let mut pool = vec![ExprNode::Empty; 16];
    pool[1] = ExprNode::Neg { inner: 1 }; // direct self-cycle
    pool[2] = ExprNode::Seq { lhs: 3, rhs: 2 };
    pool[3] = ExprNode::MotorAtom { prim: 4, param: 7 };
    let sensors = [0u8; 8];

    let _ = eval_expr_pred(&pool, 1, &sensors, 0);
    let _ = eval_expr_pred(&pool, 1, &sensors, 8);
    assert_eq!(extract_expr_motor(&pool, 2, 0), Some((4, 7)));
    assert_eq!(extract_expr_motor(&pool, 2, 8), None);
}

#[test]
fn lexicon_bind_decode_and_ablation() {
    let mut lex = vec![LexiconEntry::default(); LEXICON_CAPACITY];
    let mut len = 0u8;
    let sym = 0x0F0F_0F0F_0F0F_0F0F_u64;
    bind_lexicon_slice(&mut lex, &mut len, sym, 3, 0.9, 1).expect("bind");
    assert_eq!(decode_symbol(&lex, len, sym, false, false), Some(3));
    // Flip 5 bits (> Hamming distance 4) => None.
    assert_eq!(decode_symbol(&lex, len, sym ^ 0x1F, false, false), None);
    // Ablations => None.
    assert_eq!(decode_symbol(&lex, len, sym, true, false), None);
    assert_eq!(decode_symbol(&lex, len, sym, false, true), None);
}

// -----------------------------------------------------------------------------
// options
// -----------------------------------------------------------------------------

#[test]
fn motor_prim_try_from_u8_rejects_out_of_range() {
    for v in 0u8..16 {
        assert!(MotorPrim::try_from_u8(v).is_ok());
    }
    for v in [16u8, 17, 32, 255] {
        assert!(matches!(
            MotorPrim::try_from_u8(v),
            Err(OptionError::InvalidPrimitive { value }) if value == v
        ));
    }
    assert!(OptionStep::try_new(MotorPrim::Move, 16, 0).is_err());
}

#[test]
fn typed_option_mutate_preserves_invariants() {
    let mut op = TypedOption::single(MotorPrim::Move, 2, 0x1234).expect("single option");
    let mut r = rng(99);
    for _ in 0..64 {
        op.mutate(&mut r).expect("mutate");
        let len = op.step_len();
        assert!((1..=8).contains(&len));
        assert!(op.max_gas <= 8);
        assert!((1..=6).contains(&op.macro_ticks));
    }
}

#[test]
fn imitate_observed_strips_cond_collapses_echo_and_respects_ablation() {
    let mut ops = vec![TypedOption::default(); OPTION_CAPACITY];
    let mut mask = 0u64;
    let trace = [
        ObservedMotorTrace { pre_ctx_hash: 1, prim: MotorPrim::Grasp, param: 1, post_ctx_hash: 2 },
        ObservedMotorTrace { pre_ctx_hash: 2, prim: MotorPrim::Grasp, param: 1, post_ctx_hash: 2 },
        ObservedMotorTrace { pre_ctx_hash: 2, prim: MotorPrim::Move, param: 0, post_ctx_hash: 3 },
        ObservedMotorTrace { pre_ctx_hash: 3, prim: MotorPrim::Move, param: 0, post_ctx_hash: 4 },
        ObservedMotorTrace { pre_ctx_hash: 4, prim: MotorPrim::Ingest, param: 2, post_ctx_hash: 5 },
    ];

    let ablated = imitate_observed_slice(&mut ops, &mut mask, &trace, true).expect("ablated");
    assert_eq!(ablated.slot, None);

    let res = imitate_observed_slice(&mut ops, &mut mask, &trace, false).expect("imitate");
    let slot = res.slot.expect("inserted slot");
    let learned = ops[slot];
    assert!(learned.occupied());
    // Consecutive non-Move Grasp collapsed, consecutive Moves retained => 4 steps.
    assert_eq!(learned.step_len(), 4);
    for i in 0..learned.step_len() {
        assert_eq!(learned.steps[i].cond_expr, 0);
    }
    assert_eq!(learned.steps[0].prim().expect("prim"), MotorPrim::Grasp);
    assert_eq!(learned.steps[1].prim().expect("prim"), MotorPrim::Move);
    assert_eq!(learned.steps[2].prim().expect("prim"), MotorPrim::Move);
    assert_eq!(learned.steps[3].prim().expect("prim"), MotorPrim::Ingest);
}

// -----------------------------------------------------------------------------
// social
// -----------------------------------------------------------------------------

#[test]
fn genome_random_recombine_fresh_rng_and_phenotype_bounds() {
    let mut repro_seen = [false; 4];
    let mut saw_solitary = false;
    for i in 0u64..200 {
        let mut r_a = rng(1000 + i * 3);
        let mut r_b = rng(1001 + i * 3);
        let mut r_c = rng(1002 + i * 3);
        let ga = Genome64::random(&mut r_a, i as u16).expect("ga");
        let gb = Genome64::random(&mut r_b, (i + 1) as u16).expect("gb");
        let child = Genome64::recombine(&ga, &gb, &mut r_c).expect("recombine");
        let pheno = CachedPhenotype::from_genome(&child);

        assert!(ga.basal_kcal_per_day().is_finite() && ga.basal_kcal_per_day() > 100.0);
        assert!((8.0..=38.0).contains(&ga.thermal_pref_c()));
        assert!(pheno.energy_cap.is_finite());
        let rm = match ga.repro_mode() {
            ReproMode::AsexualFission => 0,
            ReproMode::Hermaphrodite => 1,
            ReproMode::MultiMatingType => 2,
            ReproMode::BinarySexual => 3,
        };
        repro_seen[rm] = true;
        if ga.affiliation_polarity() <= 0.0 {
            saw_solitary = true;
        }
    }
    assert!(repro_seen.iter().all(|&s| s), "all 4 ReproMode variants should appear");
    assert!(saw_solitary, "solitary agents should appear across 200 genomes");
}

#[test]
fn tom_model_lookup_update_eviction_and_invalid_geometry() {
    for bad_len in [0usize, 1, 2, 3, 5, 6, 12, 24] {
        let mut bad = vec![TomModel::default(); bad_len];
        let mut bloom = 0u64;
        assert!(matches!(
            find_tom(&bad, bloom, aid(1, 1)),
            Err(SocialError::InvalidGeometry { len }) if len == bad_len
        ));
        assert!(matches!(
            record_social_slice(&mut bad, &mut bloom, aid(1, 1), 0.1, 0.1, 0.0, 0.0, 0.0, 0.1, 1),
            Err(SocialError::InvalidGeometry { len }) if len == bad_len
        ));
    }

    let mut toms = vec![TomModel::default(); TOM_CAPACITY];
    let mut bloom = 0u64;
    let peer = aid(5, 1);
    record_social_slice(&mut toms, &mut bloom, peer, 0.8, 0.5, 0.1, 0.0, 0.2, 0.6, 10)
        .expect("record social");
    let found = find_tom(&toms, bloom, peer).expect("find tom").expect("present");
    assert!(found.valence_ema().is_finite());
    assert!(found.familiarity() > 0.0);
}

#[test]
fn tom_model_rehash_slice_preserves_models() {
    let mut toms = vec![TomModel::default(); 8];
    let mut bloom = 0u64;
    let p1 = aid(1, 1);
    let p2 = aid(2, 1);
    record_social_slice(&mut toms, &mut bloom, p1, 0.5, 0.2, 0.0, 0.0, 0.0, 0.3, 1)
        .expect("record p1");
    record_social_slice(&mut toms, &mut bloom, p2, -0.4, 0.0, 0.7, 0.5, 0.0, 0.4, 2)
        .expect("record p2");

    let mut grown = vec![TomModel::default(); 16];
    grown[..8].copy_from_slice(&toms);
    let dropped = rehash_tom_slice(&mut grown, 8).expect("rehash tom");
    assert_eq!(dropped, 0);
    assert!(find_tom(&grown, bloom, p1).expect("find p1").is_some());
    assert!(find_tom(&grown, bloom, p2).expect("find p2").is_some());
}

#[test]
fn signal_packet_dialect_intelligibility_drift_and_meta_contrast() {
    let mut a = [0.5f32; 8];
    let b = [0.5f32; 8];
    let pkt = SignalPacket {
        sender: aid(1, 1),
        channel: SignalChannel::Acoustic,
        sender_surface: ObservableSurface::new(0x00FF, 0x1111, 0, 0),
        sender_scent: 0xABCD,
        waveform_bits: 0x1234,
        dialect: a,
        arousal: 0.7,
    };
    assert!((dialect_intelligibility(&pkt.dialect, &b) - 1.0).abs() < 1e-4);

    let far = [10.0f32; 8];
    assert!((dialect_intelligibility(&a, &far) - 0.05).abs() < 1e-5);

    assert!(matches!(
        drift_dialect(&mut a, &far, f32::NAN),
        Err(SocialError::NonFiniteRate)
    ));
    let _q = drift_dialect(&mut a, &far, 0.1).expect("drift ok");
    let _dq = dialect_quantized_u16(&a);

    let self_surf = ObservableSurface::new(0xFFFF, 0x0000, 0x0000, 0x0000);
    let peers = [
        ObservableSurface::new(0xFFFF, 0x0000, 0x0000, 0x0000),
        ObservableSurface::new(0xFFFF, 0x0000, 0x0000, 0x0000),
        ObservableSurface::new(0x0000, 0x0000, 0x0000, 0x0000),
        ObservableSurface::new(0x0000, 0x0000, 0x0000, 0x0000),
    ];
    let mcr = meta_contrast_salience(self_surf, &peers);
    for v in mcr {
        assert!(v.is_finite() && (0.0..=8.0).contains(&v));
    }
    assert!(mcr[0] > 4.0, "expected strong band-0 meta-contrast, got {}", mcr[0]);
}

// -----------------------------------------------------------------------------
// wheel
// -----------------------------------------------------------------------------

#[test]
fn timing_wheel_zero_horizon_rejected_and_schedule_drain_sorted() {
    assert!(matches!(TimingWheel::new(0), Err(WheelError::ZeroHorizon)));
    let mut w = TimingWheel::new(8).expect("valid wheel");
    let a1 = aid(1, 1);
    let a2 = aid(2, 1);
    let a3 = aid(3, 1);

    w.schedule(5, a3).expect("schedule a3");
    w.schedule(5, a1).expect("schedule a1");
    w.schedule(13, a2).expect("schedule a2 one horizon later");

    let drained_5 = w.drain_tick(5).expect("drain 5");
    assert_eq!(drained_5, vec![a1, a3]);
    let drained_13 = w.drain_tick(13).expect("drain 13");
    assert_eq!(drained_13, vec![a2]);
    w.validate().expect("wheel valid");
}

#[test]
fn local_wheel_zero_horizon_rejected_and_schedule_drain_sorted() {
    assert!(matches!(LocalWheel::new(0), Err(WheelError::ZeroHorizon)));
    let mut lw = LocalWheel::new(8).expect("valid local wheel");
    lw.schedule(4, 9).expect("sched 9");
    lw.schedule(4, 2).expect("sched 2");
    lw.schedule(12, 7).expect("sched 7 future horizon");

    let mut out = Vec::new();
    lw.drain_tick_into(4, &mut out).expect("drain 4");
    assert_eq!(out, vec![2, 9]);
    out.clear();
    lw.drain_tick_into(12, &mut out).expect("drain 12");
    assert_eq!(out, vec![7]);
    lw.validate().expect("local wheel valid");
}

#[test]
fn timing_wheel_and_local_wheel_empty_buckets_validate_rejected() {
    let tw = TimingWheel::deserialize(EmptyBucketsDeserializer).expect("deserialize tw");
    assert!(matches!(tw.validate(), Err(WheelError::EmptyBuckets)));

    let lw = LocalWheel::deserialize(EmptyBucketsDeserializer).expect("deserialize lw");
    assert!(matches!(lw.validate(), Err(WheelError::EmptyBuckets)));
}
