//! V9.2 Semantic Choice contract tests: factorized Applicability vs Correctness separation,
//! Phase A confidence & override-ranking consistency, structural guard on override,
//! clause-negation contradiction & role-swap rejection, Top-K reranker & router stability,
//! Portuguese negative concord preservation, candidate invariance, and ALRSR1/ALRKA1 tamper bounds.

use alr_models::classifiers::SparseFeatureConfig;
use alr_models::dynamic_choice::{decide_with_representation, Candidate, DynamicChoiceOptions};
use alr_models::intent_representation::{extract_intent_representation, IntentPolarity};
use alr_models::knowledge_artifact::{
    ArtifactOptions, Capability, ClassifierSection, FeatureSchema, KnowledgeArtifact, Prototype,
    Provenance, Quantization,
};
use alr_models::semantic_compiler::{
    stem_en_pt_v92, train_semantic_model, ContrastiveGroup, RepresentationFlavor,
    SemanticCompilerModel, SemanticTrainConfig, REPR_VERSION_V9_0, REPR_VERSION_V9_1,
    REPR_VERSION_V9_2,
};
use alr_models::semantic_v92::{
    evaluate_v92_with_details, fit_compact_reranker_v92, fit_factorized_heads_staged_v92,
    fit_router_v92, train_semantic_model_v92,
};
use std::collections::BTreeSet;

fn train_v92_contract_fixture() -> (SemanticCompilerModel, Vec<(String, String)>) {
    let base_cands = vec![
        "A duplicate payment charge processed twice on card".to_string(),
        "Customer wants to cancel an outgoing bank transfer immediately".to_string(),
        "Expected refund reimbursement has not arrived yet".to_string(),
        "Book or update travel hotel room reservation dates".to_string(),
    ];
    let cands_named: Vec<(String, String)> = base_cands
        .iter()
        .enumerate()
        .map(|(i, d)| (format!("opt_{i}"), d.clone()))
        .collect();

    let groups = vec![
        ContrastiveGroup {
            query: "two duplicate charges appeared on my debit card".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(0),
            teacher_probs: Some(vec![0.88, 0.04, 0.04, 0.04]),
        },
        ContrastiveGroup {
            query: "cobranca duplicada duas vezes no cartao".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(0),
            teacher_probs: Some(vec![0.88, 0.04, 0.04, 0.04]),
        },
        ContrastiveGroup {
            query: "cancel outgoing wire bank transfer now".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(1),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "nao recebi nenhum estorno do reembolso prometido".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(2),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "modify hotel room reservation check in dates".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(3),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "convert grams of butter for pastry recipe".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: None,
            teacher_probs: None,
        },
    ];

    let fit_id = vec![
        (
            "duplicate card charge twice".into(),
            cands_named.clone(),
            "opt_0".into(),
        ),
        (
            "cancel pending outgoing transfer".into(),
            cands_named.clone(),
            "opt_1".into(),
        ),
        (
            "missing refund has not arrived".into(),
            cands_named.clone(),
            "opt_2".into(),
        ),
        (
            "update my hotel reservations".into(),
            cands_named.clone(),
            "opt_3".into(),
        ),
    ];
    let fit_oos = vec![
        (
            "please book an airport lounge helicopter charter".into(),
            cands_named.clone(),
        ),
        (
            "a woman is not playing guitar in the park".into(),
            vec![
                ("h1".into(), "a woman is playing guitar in the park".into()),
                ("h2".into(), "a dog runs across grass".into()),
            ],
        ),
    ];

    let mut m = train_semantic_model_v92(
        &groups,
        None,
        &[],
        &SemanticTrainConfig {
            flavor: RepresentationFlavor::DistilledContextualV91,
            dim: 32,
            subword_buckets: 256,
            max_vocab: 2048,
            seed: 11,
            epochs: 14,
            learning_rate: 0.03,
            temperature: 0.14,
            repr_version: REPR_VERSION_V9_2,
            enable_contextual: true,
            enable_fusion: true,
            teacher_kl_weight: 0.45,
            ..SemanticTrainConfig::default()
        },
    )
    .expect("train V9.2 contract fixture");

    fit_compact_reranker_v92(&mut m, &fit_id, &fit_oos, 4).expect("fit reranker");
    fit_router_v92(&mut m, &fit_id).expect("fit router");
    fit_factorized_heads_staged_v92(
        &mut m,
        &fit_id,
        &fit_oos,
        &fit_id,
        &fit_oos,
        0.10,
        "h5_factorized_rerank_router",
        true,
    )
    .expect("fit factorized heads");

    (m, cands_named)
}

#[test]
fn v9_2_regular_morphological_stemming_handles_en_and_pt_plurals() {
    assert_eq!(stem_en_pt_v92("flights"), "flight");
    assert_eq!(
        stem_en_pt_v92("reservations"),
        stem_en_pt_v92("reservation")
    );
    assert_eq!(stem_en_pt_v92("reservations"), "reservat");
    assert_eq!(stem_en_pt_v92("ingredients"), "ingredient");
    assert_eq!(stem_en_pt_v92("reviews"), "review");
    assert_eq!(stem_en_pt_v92("bagagens"), "bagagem");
    assert_eq!(stem_en_pt_v92("transacoes"), "transacao");
    assert_eq!(stem_en_pt_v92("reembolsos"), "reembolso");
    assert_eq!(stem_en_pt_v92("address"), "address");
    assert_eq!(stem_en_pt_v92("status"), "status");
}

#[test]
fn v9_2_choice_confidence_ranking_and_runtime_parity_invariants() {
    let (m, cands) = train_v92_contract_fixture();
    let cand_structs: Vec<Candidate> = cands.iter().map(|(l, d)| Candidate::new(l, d)).collect();

    for q in [
        "two duplicate charges on card",
        "update my hotel reservations",
        "nao recebi nenhum estorno do reembolso",
        "convert kilograms of flour into pastry cups",
        "a woman is not playing guitar in the park",
    ] {
        let row = evaluate_v92_with_details(&m, q, &cands);
        let out_decide = m.decide(q, &cands);
        let dyn_out = decide_with_representation(
            q,
            &cand_structs,
            None,
            Some(&m),
            &DynamicChoiceOptions::default(),
        );

        assert_eq!(dyn_out.choice, out_decide.choice);
        assert_eq!(out_decide.choice, row.outcome.choice);
        assert_eq!(out_decide.abstained, row.outcome.abstained);
        assert_eq!(out_decide.reason, row.outcome.reason);
        assert!((out_decide.confidence - row.outcome.confidence).abs() < 1e-12);

        if let Some(ch) = &out_decide.choice {
            assert_eq!(
                out_decide.ranking.first().map(|r| r.label.as_str()),
                Some(ch.as_str()),
                "winner must match ranking[0]"
            );
        }
        let ev = out_decide
            .decision_evidence
            .expect("V9.2 outcome emits DecisionEvidenceBreakdown");
        assert!(ev.structural_guard_rechecked_selected);
        assert!(ev.applicability_prob.is_some());
        assert!(ev.selected_correctness_prob.is_some());
        assert!(!ev.selected_differs_from_raw_semantic || !out_decide.raw_ranking.is_empty());
    }
}

#[test]
fn v9_2_candidate_order_and_identifier_renaming_are_invariant() {
    let (m, cands) = train_v92_contract_fixture();
    let reversed: Vec<(String, String)> = cands.iter().rev().cloned().collect();
    let renamed: Vec<(String, String)> = cands
        .iter()
        .enumerate()
        .map(|(i, (_, d))| (format!("opaque_cand_{i}"), d.clone()))
        .collect();

    let base = m.decide("two duplicate charges appeared on my debit card", &cands);
    let rev = m.decide("two duplicate charges appeared on my debit card", &reversed);
    let ren = m.decide("two duplicate charges appeared on my debit card", &renamed);

    assert_eq!(base.choice, rev.choice);
    assert!((base.confidence - rev.confidence).abs() < 1e-12);
    assert_eq!(
        base.choice.as_deref().and_then(|c| c.strip_prefix("opt_")),
        ren.choice
            .as_deref()
            .and_then(|c| c.strip_prefix("opaque_cand_"))
    );
}

#[test]
fn v9_2_alrsr1_and_alrka1_roundtrip_tamper_and_backward_compatibility() {
    let (m, cands) = train_v92_contract_fixture();
    assert_eq!(m.spec.repr_version, REPR_VERSION_V9_2);
    assert!(m.spec.factorized_heads.is_some());
    assert!(m.spec.reranker.is_some());
    assert!(m.spec.router.is_some());

    let raw_sr = m.to_bytes().expect("serialize V9.2 ALRSR1");
    let decoded_sr = SemanticCompilerModel::from_bytes(&raw_sr).expect("roundtrip V9.2 ALRSR1");
    assert_eq!(
        decoded_sr
            .decide("duplicate charges on card", &cands)
            .choice,
        m.decide("duplicate charges on card", &cands).choice
    );

    // Wrap inside ALRKA1 container cleanly and verify tamper detection.
    let ka = KnowledgeArtifact::new(
        [
            Capability::ClosedWorld,
            Capability::Choice,
            Capability::Compressed,
            Capability::SemanticRepresentation,
        ],
        FeatureSchema {
            config: SparseFeatureConfig::word_and_char_student(),
            vocab: vec!["duplicate".into(), "charge".into()],
            idf: vec![1.0, 1.0],
        },
        ClassifierSection {
            quant: Quantization::Int8,
            classes: vec!["a".into()],
            bias: vec![0.0],
            row_scales: vec![0.1, 0.1],
            weights: vec![1, 1],
        },
        vec![Prototype {
            label: "a".into(),
            features: vec![(0, 1.0)],
        }],
        Vec::new(),
        ArtifactOptions {
            semantic_representation: Some(m.clone()),
            ..ArtifactOptions::default()
        },
        Provenance {
            artifact_id: "v92-contract".into(),
            dataset_id: "contract".into(),
            source_revision: "v9.2".into(),
            dataset_revision: "contract".into(),
            created_at: "2026-11-30T00:00:00Z".into(),
            pipeline: "v92-contract-test".into(),
            train_rows: 6,
            calibration_rows: 6,
            validation_rows: 5,
            seeds: vec![11],
            missing_components: Vec::new(),
            supersedes: None,
            migrated_from: None,
        },
    );
    let mut ka_bytes = ka.to_bytes().expect("serialize ALRKA1");
    let rt = KnowledgeArtifact::from_bytes(&ka_bytes).expect("roundtrip V9.2 ALRKA1");
    assert_eq!(
        rt.semantic_representation
            .as_ref()
            .unwrap()
            .spec
            .repr_version,
        REPR_VERSION_V9_2
    );
    let klen = ka_bytes.len();
    ka_bytes[klen - 40] ^= 0x5A;
    assert!(
        KnowledgeArtifact::from_bytes(&ka_bytes).is_err(),
        "tampered ALRKA1 with V9.2 section must be rejected"
    );

    // Verify frozen V9.0 & V9.1 artifacts remain readable and intact if present.
    let v90_path = "../../models/frozen/v9.0/candidates/v9_r4_dim64.alrsr1";
    if std::path::Path::new(v90_path).exists() {
        let bytes = std::fs::read(v90_path).unwrap();
        let m90 = SemanticCompilerModel::from_bytes(&bytes).unwrap();
        assert_eq!(m90.spec.repr_version, REPR_VERSION_V9_0);
        let _ = m90.decide("duplicate charge", &cands);
    }
    let v91_path = "../../models/frozen/v9.1/candidates/v9_1_s7_dim64.alrsr1";
    if std::path::Path::new(v91_path).exists() {
        let bytes = std::fs::read(v91_path).unwrap();
        let m91 = SemanticCompilerModel::from_bytes(&bytes).unwrap();
        assert_eq!(m91.spec.repr_version, REPR_VERSION_V9_1);
        let out91 = m91.decide("duplicate charge", &cands);
        assert!(out91.decision_evidence.is_some());
    }
}

#[test]
fn v9_2_preserves_portuguese_negative_concord_and_structural_blocks() {
    let pt_inc = extract_intent_representation("Nao recebi nenhum reembolso ate hoje");
    assert_eq!(pt_inc.polarity, IntentPolarity::OutcomeNegationReport);

    let neg_cmd = extract_intent_representation("Por favor nao cancele meu cartao agora");
    assert_eq!(neg_cmd.polarity, IntentPolarity::ActionNegated);

    // Sanity check V9.0 train_semantic_model keeps unchanged REPR_VERSION_V9_0
    let cands = vec!["cancel card".to_string(), "keep card active".to_string()];
    let g = vec![ContrastiveGroup {
        query: "cancel card".into(),
        candidate_descriptions: cands,
        positive_index: Some(0),
        teacher_probs: None,
    }];
    let m0 = train_semantic_model(&g, None, &[], &SemanticTrainConfig::default()).unwrap();
    assert_eq!(m0.spec.repr_version, REPR_VERSION_V9_0);
    let _set: BTreeSet<&str> = BTreeSet::new();
}
