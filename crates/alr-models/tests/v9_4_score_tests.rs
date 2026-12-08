//! V9.4 Score, Quantitative Engine, Capability Enforcement & Decoupled Choice Integration Tests.

use alr_models::classifiers::SparseFeatureConfig;
use alr_models::dynamic_score::{
    enforce_cumulative_ordinal_simplex, parse_multi_criteria_rubric, parse_rubric, score,
    score_multi_criteria,
};
use alr_models::knowledge_artifact::{
    ArtifactOptions, BackgroundHead, Capability, ClassifierSection, FeatureSchema,
    KnowledgeArtifact, Prototype, Provenance, Quantization, RejectionConfig,
};
use alr_models::noul_predicates::{evaluate_predicate, PredicateDecision, PredicateExpr};
use alr_models::open_world::BG_LABEL;
use alr_models::quantity::{
    convert_quantity_decimal, evaluate_quantitative_entailment, extract_quantity_evidence,
    score_rubric_quantitative_alignment, CurrencyCode, DecimalValue, LocaleAmbiguity,
    QuantitativeVerdict, UnitId,
};
use alr_models::semantic_compiler::{
    ContrastiveGroup, RepresentationFlavor, SemanticCompilerModel, SemanticTrainConfig,
    REPR_VERSION_V9_2, REPR_VERSION_V9_4,
};
use alr_models::semantic_v92::{
    fit_compact_reranker_v92, fit_factorized_heads_staged_v92, fit_router_v92,
    train_semantic_model_v92,
};
use alr_models::semantic_v93::{
    train_semantic_v93_model, ChoiceTaskRegime, V93ChoiceExample, V93RelationPair, V93TrainConfig,
};
use alr_models::semantic_v94::{
    calibrate_v94_score_model, decide_v94_choice, evaluate_score_v94, fit_v94_decoupled_choice,
    train_v94_score_model, ScoreCalExample, ScoreTrainConfig, ScoreTrainExample,
};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

fn severity_rubric_json(direction: &str, min: f64, max: f64) -> serde_json::Value {
    let mut levels = vec![
        "compliant: normal operation without impact",
        "watch: minor UI glitch quickly resolved",
        "deviation: delayed processing affecting some orders",
        "outage: major service block halting checkout",
        "critical: severe fund loss or customer data breach",
    ];
    if direction == "descending" {
        levels.reverse();
    }
    json!({
        "rubric_id": format!("sev_{direction}_{min}_{max}"),
        "direction": direction,
        "min": min,
        "max": max,
        "levels": levels,
    })
}

#[test]
fn pava_fix_preserves_subpeak_probabilities_and_monotone_simplex() {
    let rb = parse_rubric(&severity_rubric_json("ascending", 0.0, 4.0)).unwrap();
    let out = score("Delayed processing affecting some orders right now.", &rb);
    assert!(!out.abstained);
    assert!(out.monotone);
    assert_eq!(out.monotone_violations, 0);
    assert!(!out.action_authorized);
    // V8.6 density-PAVA used to crush all 5 levels to [0.2; 5]; fixed scoring peaks sharply.
    assert!(
        out.probabilities[2] > 0.35 && out.probabilities[2] > out.probabilities[0] + 0.25,
        "expected peaked level 2 probabilities, got {:?}",
        out.probabilities
    );
    let (_, _, viols) = enforce_cumulative_ordinal_simplex(&[0.05, 0.20, 0.50, 0.20, 0.05]);
    assert_eq!(viols, 0);
}

#[test]
fn scale_and_direction_invariance_hold_across_six_scales() {
    let query = "Major service block halting checkout across region.";
    let ref_rb = parse_rubric(&severity_rubric_json("ascending", 0.0, 4.0)).unwrap();
    let ref_out = score(query, &ref_rb);
    for (lo, hi) in [
        (0.0, 1.0),
        (0.0, 4.0),
        (1.0, 5.0),
        (0.0, 10.0),
        (0.0, 100.0),
        (-10.0, 10.0),
    ] {
        let rb = parse_rubric(&severity_rubric_json("ascending", lo, hi)).unwrap();
        let o = score(query, &rb);
        assert!(
            (o.normalized - ref_out.normalized).abs() < 1e-6,
            "scale {lo}..{hi} drifted normalized score: {} vs {}",
            o.normalized,
            ref_out.normalized
        );
        assert!(!o.action_authorized);
    }

    let r_asc = parse_rubric(&severity_rubric_json("ascending", 1.0, 5.0)).unwrap();
    let r_desc = parse_rubric(&severity_rubric_json("descending", 1.0, 5.0)).unwrap();
    let o_asc = score(query, &r_asc);
    let o_desc = score(query, &r_desc);
    assert!(
        (o_asc.score - o_desc.score).abs() < 1e-3,
        "ascending vs descending diverged: {} vs {}",
        o_asc.score,
        o_desc.score
    );
}

#[test]
fn multi_criteria_aggregation_and_abstention_propagate_uncertainty() {
    let mc = parse_multi_criteria_rubric(&json!({
        "rubric_id": "cs_audit",
        "min": 0.0,
        "max": 100.0,
        "criteria": [
            {
                "criterion_id": "empathy",
                "weight": 1.0,
                "critical": true,
                "rubric": {
                    "direction": "ascending",
                    "min": 0.0,
                    "max": 3.0,
                    "levels": [
                        "rude dismissive blame shifting",
                        "curt reply without acknowledgment",
                        "courteous acknowledgment",
                        "empathetic warm sincere apology"
                    ]
                }
            },
            {
                "criterion_id": "refund",
                "weight": 2.0,
                "critical": true,
                "rubric": {
                    "direction": "ascending",
                    "min": 0.0,
                    "max": 3.0,
                    "levels": [
                        "unresolved no refund offered",
                        "partial promise pending review",
                        "delayed settlement pending verification",
                        "immediate complete refund confirmation"
                    ]
                }
            }
        ]
    }))
    .unwrap();

    let good = score_multi_criteria(
        "Warm sincere apology plus immediate complete refund confirmation sent.",
        &mc,
        score,
    );
    assert!(!good.abstained);
    assert!(good.overall_score > 75.0, "got {}", good.overall_score);
    assert!(!good.action_authorized);

    let gib = score_multi_criteria("zzz qqq xyz", &mc, score);
    assert!(gib.abstained);
    assert!((gib.predictive_uncertainty - 1.0).abs() < 1e-6);
    assert!(!gib.action_authorized);
}

#[test]
fn typed_quantitative_engine_enforces_units_currencies_locales_and_entities() {
    // Valid decimal unit & currency conversions
    let hr = convert_quantity_decimal(
        DecimalValue::from_str_exact("90").unwrap(),
        UnitId::Minute,
        UnitId::Hour,
    )
    .unwrap();
    assert!((hr.to_f64() - 1.5).abs() < 1e-9);

    let kg = convert_quantity_decimal(
        DecimalValue::from_str_exact("10").unwrap(),
        UnitId::Pound,
        UnitId::Kilogram,
    )
    .unwrap();
    assert!((kg.to_f64() - 4.5359237).abs() < 1e-6);

    // Rejected incompatible families / currencies / percentage vs pp
    assert!(convert_quantity_decimal(
        DecimalValue::from_str_exact("100").unwrap(),
        UnitId::CurrencyMajor(CurrencyCode::Brl),
        UnitId::CurrencyMajor(CurrencyCode::Usd),
    )
    .is_err());
    assert!(convert_quantity_decimal(
        DecimalValue::from_str_exact("5").unwrap(),
        UnitId::Percent,
        UnitId::PercentagePoint,
    )
    .is_err());

    let pred = evaluate_predicate(
        &PredicateExpr::GreaterThan {
            field: "amount".into(),
            value: 50.0,
            unit: Some("usd".into()),
        },
        r#"{"amount": "R$ 200,00"}"#,
    );
    assert_eq!(pred.decision, PredicateDecision::Abstain);

    // Locale ambiguity guard
    let amb = extract_quantity_evidence("Latency measured at 1.500");
    assert_eq!(amb[0].locale_ambiguity, LocaleAmbiguity::Ambiguous);
    let exact_pt = extract_quantity_evidence("O valor foi R$ 1.250,50 hoje.");
    assert!((exact_pt[0].canonical_f64 - 1250.50).abs() < 1e-6);

    // Multi-quantity entity slot binding vs numeric comparison
    let q_swap = evaluate_quantitative_entailment(
        "Primary account balance is $500; secondary account balance is $150.",
        "Secondary account balance is $500.",
    );
    assert_eq!(q_swap.verdict, QuantitativeVerdict::False);

    let (qm_ok, qc_ok) = score_rubric_quantitative_alignment(
        "Temperature stayed at 6 celsius.",
        "safe limit under 8 celsius",
    );
    let (qm_bad, qc_bad) = score_rubric_quantitative_alignment(
        "Temperature hit 15 celsius.",
        "safe limit under 8 celsius",
    );
    assert!(qm_ok > 0.0 && qc_ok == 0.0, "qm_ok={qm_ok} qc_ok={qc_ok}");
    assert!(
        qc_bad > 0.0 && qm_bad == 0.0,
        "qm_bad={qm_bad} qc_bad={qc_bad}"
    );
}

fn build_tiny_v94_model() -> SemanticCompilerModel {
    let base_cands = vec![
        "A payment processed more than once".to_string(),
        "Customer wants to cancel wire transfer".to_string(),
        "Portal login locked out".to_string(),
    ];
    let groups = vec![
        ContrastiveGroup {
            query: "charged twice on purchase".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(0),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "cancel my wire transfer".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(1),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "locked out unable to sign in".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(2),
            teacher_probs: None,
        },
    ];
    let mut base = train_semantic_model_v92(
        &groups,
        None,
        &[],
        &SemanticTrainConfig {
            flavor: RepresentationFlavor::DistilledContextualV91,
            dim: 32,
            subword_buckets: 256,
            max_vocab: 1024,
            epochs: 6,
            learning_rate: 0.03,
            repr_version: REPR_VERSION_V9_2,
            enable_contextual: true,
            enable_fusion: true,
            ..Default::default()
        },
    )
    .unwrap();
    let named = vec![
        ("dup".to_string(), base_cands[0].clone()),
        ("wire".to_string(), base_cands[1].clone()),
        ("login".to_string(), base_cands[2].clone()),
    ];
    let fit_id = vec![
        ("charged twice".into(), named.clone(), "dup".into()),
        ("cancel wire".into(), named.clone(), "wire".into()),
    ];
    fit_compact_reranker_v92(&mut base, &fit_id, &[], 2).unwrap();
    fit_router_v92(&mut base, &fit_id).unwrap();
    fit_factorized_heads_staged_v92(&mut base, &fit_id, &[], &fit_id, &[], 0.1, "v94-t", true)
        .unwrap();

    let rel_pairs = vec![
        V93RelationPair {
            premise: "Payment settled cleanly.".into(),
            hypothesis: "Payment settled.".into(),
            target_probs: [0.9, 0.05, 0.05],
            weight: 1.0,
        },
        V93RelationPair {
            premise: "Payment was declined.".into(),
            hypothesis: "Payment settled.".into(),
            target_probs: [0.05, 0.9, 0.05],
            weight: 1.0,
        },
    ];
    let v93 = train_semantic_v93_model(
        &base,
        &rel_pairs,
        &V93TrainConfig {
            use_sequence_encoder: true,
            seq_hidden: 16,
            attn_dim: 16,
            mlp_hidden: 24,
            epochs: 6,
            batch_size: 2,
            ..Default::default()
        },
    )
    .unwrap();

    let rb = parse_rubric(&severity_rubric_json("ascending", 0.0, 4.0)).unwrap();
    let train_ex = vec![
        ScoreTrainExample {
            query: "Normal operation completed with zero errors.".into(),
            rubric: rb.clone(),
            gold_level: 0,
            gold_norm: 0.0,
            teacher_probs: None,
            weight: 1.0,
        },
        ScoreTrainExample {
            query: "Severe fund loss and customer data breach detected.".into(),
            rubric: rb.clone(),
            gold_level: 4,
            gold_norm: 1.0,
            teacher_probs: None,
            weight: 1.0,
        },
    ];
    let mut v94 = train_v94_score_model(
        &v93,
        &train_ex,
        &ScoreTrainConfig {
            epochs: 12,
            ..Default::default()
        },
    )
    .unwrap();
    let cal_ex = vec![
        ScoreCalExample {
            query: "Normal operation without impact.".into(),
            rubric: rb.clone(),
            gold_norm: 0.0,
            expect_abstain: false,
        },
        ScoreCalExample {
            query: "Severe customer data breach.".into(),
            rubric: rb.clone(),
            gold_norm: 1.0,
            expect_abstain: false,
        },
        ScoreCalExample {
            query: "zzz qqq".into(),
            rubric: rb.clone(),
            gold_norm: 0.5,
            expect_abstain: true,
        },
    ];
    calibrate_v94_score_model(&mut v94, &cal_ex).unwrap();

    let choice_fit = vec![
        V93ChoiceExample {
            query: "charged twice on card".into(),
            candidates: named.clone(),
            gold_label: Some("dup".into()),
            regime_hint: ChoiceTaskRegime::LexicalTrust,
            weight: 1.0,
        },
        V93ChoiceExample {
            query: "pizza pasta weather".into(),
            candidates: named,
            gold_label: None,
            regime_hint: ChoiceTaskRegime::LexicalTrust,
            weight: 1.0,
        },
    ];
    fit_v94_decoupled_choice(&mut v94, &choice_fit, &choice_fit).unwrap();
    v94
}

fn minimal_sparse_ka(caps: BTreeSet<Capability>, sem: SemanticCompilerModel) -> KnowledgeArtifact {
    let config = SparseFeatureConfig::default();
    let vocab = vec![
        "refund".to_string(),
        "card".to_string(),
        "weather".to_string(),
    ];
    let mut weights = vec![0u8; 9];
    weights[0] = 120;
    weights[4] = 120;
    weights[8] = 127;
    KnowledgeArtifact::new(
        caps,
        FeatureSchema {
            config,
            vocab,
            idf: vec![1.0; 3],
        },
        ClassifierSection {
            quant: Quantization::Int8,
            classes: vec!["refund".into(), "card".into(), BG_LABEL.into()],
            bias: vec![0.0; 3],
            row_scales: vec![0.01; 3],
            weights,
        },
        vec![
            Prototype {
                label: "refund".into(),
                features: vec![(0, 1.0)],
            },
            Prototype {
                label: "card".into(),
                features: vec![(1, 1.0)],
            },
        ],
        vec![Prototype {
            label: BG_LABEL.into(),
            features: vec![(2, 1.0)],
        }],
        ArtifactOptions {
            background: Some(BackgroundHead {
                label: BG_LABEL.into(),
                energy_mean_known: 0.0,
                energy_std_known: 0.1,
                calibrated_far_on_calibration: 0.01,
                positive_rows: 10,
                negative_rows: 10,
            }),
            rejection: Some(RejectionConfig {
                profile: "open_world".into(),
                min_top_prob: 0.4,
                min_bg_logit_margin: -10.0,
                min_pos_proto_sim: 0.2,
                max_bg_proto_sim: 0.9,
                min_known_energy: -50.0,
                per_class_min_prob: BTreeMap::new(),
                combiner: None,
                min_combined: 0.0,
                fitted_on: "unit".into(),
            }),
            semantic_representation: Some(sem),
            ..Default::default()
        },
        Provenance {
            artifact_id: "v94-cap-test".into(),
            dataset_id: "fixture".into(),
            source_revision: "v9.4".into(),
            dataset_revision: "test".into(),
            created_at: "2026-12-01T00:00:00Z".into(),
            pipeline: "v94-unit".into(),
            train_rows: 10,
            calibration_rows: 10,
            validation_rows: 10,
            seeds: vec![11],
            missing_components: Vec::new(),
            supersedes: None,
            migrated_from: None,
        },
    )
}

#[test]
fn v94_artifact_capability_and_roundtrip_enforcement() {
    let m94 = build_tiny_v94_model();
    assert_eq!(m94.spec.repr_version, REPR_VERSION_V9_4);
    assert!(m94
        .spec
        .v94
        .as_ref()
        .is_some_and(|v| v.choice_policy.is_some()));

    let bytes = m94.to_bytes().expect("encode v94 alrsr1");
    let decoded = SemanticCompilerModel::from_bytes(&bytes).expect("decode v94 alrsr1");
    let rb = parse_rubric(&severity_rubric_json("ascending", 0.0, 4.0)).unwrap();
    let o1 = evaluate_score_v94(&m94, "Severe fund loss and data breach detected.", &rb);
    let o2 = evaluate_score_v94(&decoded, "Severe fund loss and data breach detected.", &rb);
    assert!((o1.score - o2.score).abs() < 1e-9);
    assert!(!o2.action_authorized);

    // ALRSR1 tamper fails integrity verification
    let mut bad = bytes.clone();
    let last = bad.len() - 3;
    bad[last] ^= 0xFF;
    assert!(SemanticCompilerModel::from_bytes(&bad).is_err());

    // Capability enforcement: SemanticRepresentation without Score must NOT report supports_semantic_score()
    let ka_no_score = minimal_sparse_ka(
        BTreeSet::from([
            Capability::ClosedWorld,
            Capability::Choice,
            Capability::Compressed,
            Capability::OpenWorld,
            Capability::SemanticRepresentation,
        ]),
        decoded.clone(),
    );
    assert!(!ka_no_score.supports_semantic_score());
    let ka_no_score_bytes = ka_no_score.to_bytes().unwrap();
    let ka_no_score_back = KnowledgeArtifact::from_bytes(&ka_no_score_bytes).unwrap();
    assert!(!ka_no_score_back.supports_semantic_score());

    // Declaring Score + SemanticRepresentation WITH v94 passes and sets supports_semantic_score()
    let ka_with_score = minimal_sparse_ka(
        BTreeSet::from([
            Capability::ClosedWorld,
            Capability::Choice,
            Capability::Score,
            Capability::Compressed,
            Capability::OpenWorld,
            Capability::SemanticRepresentation,
        ]),
        decoded.clone(),
    );
    assert!(ka_with_score.supports_semantic_score());
    let ka_bytes = ka_with_score.to_bytes().unwrap();
    let ka_back = KnowledgeArtifact::from_bytes(&ka_bytes).unwrap();
    assert!(ka_back.supports_semantic_score());

    // Declaring Score + SemanticRepresentation WITHOUT v94 (e.g. a V9.3 representation) is rejected!
    let mut legacy_sem = decoded;
    legacy_sem.spec.v94 = None;
    let bad_ka = minimal_sparse_ka(
        BTreeSet::from([
            Capability::ClosedWorld,
            Capability::Choice,
            Capability::Score,
            Capability::Compressed,
            Capability::OpenWorld,
            Capability::SemanticRepresentation,
        ]),
        legacy_sem,
    );
    assert!(bad_ka.to_bytes().is_err());

    // V9.5 §7 security regression: `"Premise: "` prefix and cross-lingual heuristics never bypass Score abstention
    let gib_prefix = evaluate_score_v94(
        &m94,
        "Premise: bananas orbit galaxies on Tuesday || Hypothesis: unrelated astronomy",
        &rb,
    );
    assert!(
        gib_prefix.abstained,
        "prefix gibberish must abstain: {gib_prefix:?}"
    );
    assert!(!gib_prefix.action_authorized);

    let xling_gib = evaluate_score_v94(
        &m94,
        "nao para com bananas gastronomia astronomia hoje",
        &rb,
    );
    assert!(
        xling_gib.abstained,
        "unrelated cross-lingual query must abstain: {xling_gib:?}"
    );
    assert!(!xling_gib.action_authorized);
}

#[test]
fn v94_choice_evidence_tracks_final_ranking_after_quantitative_guard() {
    let model = build_tiny_v94_model();
    let query = "Primary account balance is $500; secondary account balance is $150.";
    let candidates = vec![
        (
            "primary_150".to_string(),
            "Primary account balance is $150.".to_string(),
        ),
        (
            "primary_500".to_string(),
            "Primary account balance is $500.".to_string(),
        ),
    ];

    let out = decide_v94_choice(&model, query, &candidates);
    assert!(
        out.ranking.len() >= 2,
        "expected ranked candidates: {out:?}"
    );
    let evidence = out
        .decision_evidence
        .as_ref()
        .expect("choice decision should expose evidence");
    assert_eq!(
        evidence.raw_semantic_top_label.as_deref(),
        Some(out.ranking[0].label.as_str()),
        "semantic evidence must describe the final post-guard ranking"
    );
}
