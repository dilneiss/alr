//! V9.1 Semantic Knowledge Compiler tests: contextual composition, safe PII masking,
//! PT-BR negative concord vs outcome negation, missing-candidate rejection, backward
//! compatibility with V9.0 ALRSR1 artifacts, invariance, and corrupt-payload guards.

use alr_models::classifiers::SparseFeatureConfig;
use alr_models::dynamic_choice::{decide_with_representation, Candidate, DynamicChoiceOptions};
use alr_models::intent_representation::{extract_intent_representation, IntentPolarity};
use alr_models::knowledge_artifact::{
    ArtifactOptions, Capability, ClassifierSection, FeatureSchema, KnowledgeArtifact, Prototype,
    Provenance, Quantization,
};
use alr_models::semantic_compiler::{
    extract_text_features, train_semantic_model, ContrastiveGroup, RepresentationFlavor,
    SemanticCompilerModel, SemanticTrainConfig, REPR_VERSION_V9_0, REPR_VERSION_V9_1,
    SEMANTIC_REPR_MAGIC,
};
use alr_models::semantic_v91::calibrate_semantic_model_v91;
use std::collections::BTreeSet;

fn train_v91_test_model() -> (SemanticCompilerModel, Vec<(String, String)>) {
    let base_cands = vec![
        "A payment processed more than once for one purchase".to_string(),
        "Customer asks to freeze debit card temporarily blocking new spending".to_string(),
        "Customer wants to cancel an outgoing bank transfer immediately".to_string(),
        "Expected refund reimbursement has not arrived yet".to_string(),
        "Customer insists on keeping existing account or transfer active".to_string(),
    ];
    let groups = vec![
        ContrastiveGroup {
            query: "two duplicate charges appeared on Google Pay checkout".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(0),
            teacher_probs: Some(vec![0.88, 0.03, 0.03, 0.03, 0.03]),
        },
        ContrastiveGroup {
            query: "cobranca duplicada na compra com cartao PIX".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(0),
            teacher_probs: Some(vec![0.88, 0.03, 0.03, 0.03, 0.03]),
        },
        ContrastiveGroup {
            query: "freeze my debit card at the ATM until tomorrow".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(1),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "bloqueei meu cartao temporariamente sem encerrar".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(1),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "cancel my pending outgoing wire TED transfer now".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(2),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "meu estorno ainda nao caiu na conta bancaria".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(3),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "nao quero cancelar meu plano mantenha ativo".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(4),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "what is the distance from Lisbon to Porto by train".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: None,
            teacher_probs: None,
        },
    ];

    let mut m = train_semantic_model(
        &groups,
        None,
        &[],
        &SemanticTrainConfig {
            flavor: RepresentationFlavor::DistilledContextualV91,
            dim: 32,
            subword_buckets: 256,
            max_vocab: 2048,
            seed: 11,
            epochs: 12,
            learning_rate: 0.03,
            temperature: 0.14,
            repr_version: REPR_VERSION_V9_1,
            enable_contextual: true,
            enable_fusion: true,
            teacher_kl_weight: 0.40,
            ..SemanticTrainConfig::default()
        },
    )
    .expect("train V9.1 test model");

    let named = vec![
        ("dup_charge".to_string(), base_cands[0].clone()),
        ("temp_freeze".to_string(), base_cands[1].clone()),
        ("cancel_wire".to_string(), base_cands[2].clone()),
        ("refund_missing".to_string(), base_cands[3].clone()),
        ("keep_active".to_string(), base_cands[4].clone()),
    ];
    let cal_id = vec![
        (
            "two charges billed for single checkout".into(),
            named.clone(),
            "dup_charge".into(),
        ),
        (
            "freeze debit card temporarily".into(),
            named.clone(),
            "temp_freeze".into(),
        ),
        (
            "abort outgoing transfer right away".into(),
            named.clone(),
            "cancel_wire".into(),
        ),
        (
            "refund still missing after cancellation".into(),
            named.clone(),
            "refund_missing".into(),
        ),
    ];
    let cal_oos = vec![
        ("weather forecast tomorrow afternoon".into(), named.clone()),
        ("recipe for homemade lasagna".into(), named.clone()),
    ];
    calibrate_semantic_model_v91(&mut m, &cal_id, &cal_oos, 0.05, 0.10, "v9-1-unit-cal");
    (m, named)
}

#[test]
fn v9_1_safe_pii_masking_preserves_domain_terms_and_redacts_pii() {
    let ext = extract_text_features(
        "My Google Pay card at ATM using PIX and TED failed for user@example.com account 99887766",
    );
    let masked_toks: Vec<&str> = ext.masked_units.iter().map(|u| u.token.as_str()).collect();
    assert!(masked_toks.contains(&"google"), "masked={masked_toks:?}");
    assert!(masked_toks.contains(&"pay"), "masked={masked_toks:?}");
    assert!(masked_toks.contains(&"atm"), "masked={masked_toks:?}");
    assert!(masked_toks.contains(&"pix"), "masked={masked_toks:?}");
    assert!(masked_toks.contains(&"ted"), "masked={masked_toks:?}");
    assert!(
        !masked_toks
            .iter()
            .any(|t| t.contains("99887766") || t.contains("example")),
        "PII leaked in masked tokens: {masked_toks:?}"
    );
}

#[test]
fn v9_1_portuguese_negative_concord_and_outcome_negation_distinguished() {
    let keep = extract_intent_representation("Não quero cancelar meu cartão não");
    assert_eq!(keep.polarity, IntentPolarity::ActionNegated);

    let outcome = extract_intent_representation("Não recebi meu estorno até hoje");
    assert_eq!(outcome.polarity, IntentPolarity::OutcomeNegationReport);

    let hyp = extract_intent_representation("Se eu precisasse cancelar, como funcionaria?");
    assert_eq!(hyp.polarity, IntentPolarity::ConditionalOrHypothetical);
}

#[test]
fn v9_1_alrsr1_and_alrka1_roundtrip_and_corruption_guards() {
    let (model, named) = train_v91_test_model();
    assert_eq!(model.spec.repr_version, REPR_VERSION_V9_1);
    assert!(model.spec.missing_head.is_some());
    assert!(model.spec.fusion.is_some());

    let sr_bytes = model.to_bytes().expect("serialize V9.1 ALRSR1");
    assert!(sr_bytes.starts_with(SEMANTIC_REPR_MAGIC));
    let decoded = SemanticCompilerModel::from_bytes(&sr_bytes).expect("decode V9.1 ALRSR1");
    assert_eq!(decoded.spec.repr_version, REPR_VERSION_V9_1);
    assert_eq!(decoded.spec.vocab.len(), model.spec.vocab.len());

    // Tamper missing_head length -> must reject cleanly instead of panicking.
    let mut broken = decoded.clone();
    broken.spec.missing_head = Some(alr_models::semantic_compiler::MissingCandidateSpec {
        weights: vec![0.1, 0.2],
        bias: 0.0,
        accept_prob: 0.5,
        min_sem_margin: 0.01,
    });
    assert!(broken.validate().is_err());

    // Corrupt trailing digest -> must fail integrity check.
    let mut corrupt = sr_bytes.clone();
    let last = corrupt.len() - 1;
    corrupt[last] ^= 0xFF;
    assert!(SemanticCompilerModel::from_bytes(&corrupt).is_err());

    // Wrap into ALRKA1 section 13 and reload.
    let ka = KnowledgeArtifact::new(
        BTreeSet::from([
            Capability::ClosedWorld,
            Capability::Choice,
            Capability::Compressed,
            Capability::SemanticRepresentation,
        ]),
        FeatureSchema {
            config: SparseFeatureConfig::default(),
            vocab: vec!["dummy".into()],
            idf: vec![1.0],
        },
        ClassifierSection {
            quant: Quantization::Int8,
            classes: vec!["in_scope".into()],
            bias: vec![0.0],
            row_scales: vec![0.1],
            weights: vec![1],
        },
        vec![Prototype {
            label: "in_scope".into(),
            features: vec![(0, 1.0)],
        }],
        Vec::new(),
        ArtifactOptions {
            semantic_representation: Some(decoded.clone()),
            ..ArtifactOptions::default()
        },
        Provenance {
            artifact_id: "v9-1-unit".into(),
            dataset_id: "unit".into(),
            source_revision: "v9.1".into(),
            dataset_revision: "unit".into(),
            created_at: "2026-11-29T00:00:00Z".into(),
            pipeline: "v9_1_unit".into(),
            train_rows: 8,
            calibration_rows: 6,
            validation_rows: 4,
            seeds: vec![11],
            missing_components: Vec::new(),
            supersedes: None,
            migrated_from: None,
        },
    );
    let ka_bytes = ka.to_bytes().expect("encode ALRKA1");
    let ka_loaded = KnowledgeArtifact::from_bytes(&ka_bytes).expect("decode ALRKA1");
    let sem_reloaded = ka_loaded
        .semantic_representation
        .as_ref()
        .expect("embedded semantic section 13");
    assert_eq!(sem_reloaded.spec.repr_version, REPR_VERSION_V9_1);

    // Order & identifier invariance on dynamic choice wrapper.
    let dcands: Vec<Candidate> = named.iter().map(|(l, d)| Candidate::new(l, d)).collect();
    let d_orig = decide_with_representation(
        "duplicate billing twice after checkout",
        &dcands,
        None,
        Some(&decoded),
        &DynamicChoiceOptions::default(),
    );
    let mut rev = dcands.clone();
    rev.reverse();
    let d_rev = decide_with_representation(
        "duplicate billing twice after checkout",
        &rev,
        None,
        Some(&decoded),
        &DynamicChoiceOptions::default(),
    );
    assert_eq!(d_orig.choice, d_rev.choice);
    assert_eq!(d_orig.abstained, d_rev.abstained);

    let renamed: Vec<Candidate> = dcands
        .iter()
        .enumerate()
        .map(|(i, c)| Candidate::new(&format!("opt_{i}"), &c.description))
        .collect();
    let d_ren = decide_with_representation(
        "duplicate billing twice after checkout",
        &renamed,
        None,
        Some(&decoded),
        &DynamicChoiceOptions::default(),
    );
    let orig_idx = d_orig
        .choice
        .as_ref()
        .and_then(|c| dcands.iter().position(|x| &x.label == c));
    let ren_idx = d_ren
        .choice
        .as_ref()
        .and_then(|c| renamed.iter().position(|x| &x.label == c));
    assert_eq!(orig_idx, ren_idx);
}

#[test]
fn v9_1_backwards_compatible_with_frozen_v9_0_artifact() {
    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let v90_path = manifest_dir.join("../../models/frozen/v9.0/candidates/v9_r4_dim64.alrsr1");
    if !v90_path.is_file() {
        return;
    }
    let bytes = std::fs::read(&v90_path).expect("read frozen V9.0 artifact");
    let model = SemanticCompilerModel::from_bytes(&bytes).expect("decode frozen V9.0 ALRSR1");
    assert_eq!(model.spec.repr_version, REPR_VERSION_V9_0);
    let out = model.decide(
        "i was charged twice for my hotel room",
        &[
            (
                "dup".to_string(),
                "Payment processed more than once for one purchase".to_string(),
            ),
            (
                "freeze".to_string(),
                "Freeze lost credit or debit card".to_string(),
            ),
        ],
    );
    assert!(!out.ranking.is_empty());
    assert!(out.confidence.is_finite());
}
