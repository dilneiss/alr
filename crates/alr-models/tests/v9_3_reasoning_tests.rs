//! V9.3 reasoning, neural student serialization, dynamic Noul integration, and Choice invariant tests.

use alr_models::dynamic_choice::{decide_with_representation, Candidate, DynamicChoiceOptions};
use alr_models::frozen_candidate::{inspect_candidate_file, FrozenModelArtifact};
use alr_models::jev_playground::{JevQuestionInput, JevTypedJudgeEngine, NoulDecisionState};
use alr_models::noul_v93::{
    evaluate_noul_open_world_records_scoped, evaluate_noul_open_world_scoped, evaluate_noul_v93,
    normalize_state_text_for_noul, ConflictKind,
};
use alr_models::semantic_compiler::{
    ContrastiveGroup, RepresentationFlavor, SemanticCompilerModel, SemanticTrainConfig,
    REPR_VERSION_V9_2, REPR_VERSION_V9_3,
};
use alr_models::semantic_v92::{
    fit_compact_reranker_v92, fit_factorized_heads_staged_v92, fit_router_v92,
    train_semantic_model_v92,
};
use alr_models::semantic_v93::{
    fit_task_conditioned_choice_v93, predict_relation_with_model, train_semantic_v93_model,
    ChoiceTaskRegime, V93ChoiceExample, V93ChoiceFitMode, V93RelationPair, V93TrainConfig,
};

fn build_tiny_v93_model() -> SemanticCompilerModel {
    let base_cands = vec![
        "Duplicate payment processed twice for one checkout".to_string(),
        "Customer requests wire transfer cancellation".to_string(),
        "Login failed due to suspended card portal lockout".to_string(),
    ];
    let groups = vec![
        ContrastiveGroup {
            query: "charged twice after single purchase".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(0),
            teacher_probs: Some(vec![0.88, 0.06, 0.06]),
        },
        ContrastiveGroup {
            query: "cobranca duplicada no cartao".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(0),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "cancel my outgoing bank wire".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(1),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "account portal locked cannot sign in".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(2),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "forecast sunny tomorrow morning".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: None,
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
            epochs: 10,
            learning_rate: 0.03,
            repr_version: REPR_VERSION_V9_2,
            enable_contextual: true,
            enable_fusion: true,
            trained_on: "v93-unit".into(),
            ..SemanticTrainConfig::default()
        },
    )
    .expect("train v92 base");

    let named = vec![
        ("dup".to_string(), base_cands[0].clone()),
        ("wire".to_string(), base_cands[1].clone()),
        ("lock".to_string(), base_cands[2].clone()),
    ];
    let fit_id = vec![
        (
            "charged twice on one purchase".into(),
            named.clone(),
            "dup".into(),
        ),
        (
            "cancel outgoing wire now".into(),
            named.clone(),
            "wire".into(),
        ),
        (
            "portal locked cannot sign in".into(),
            named.clone(),
            "lock".into(),
        ),
    ];
    let fit_oos = vec![("recommend pizza place nearby".into(), named.clone())];
    fit_compact_reranker_v92(&mut base, &fit_id, &fit_oos, 3).expect("reranker");
    fit_router_v92(&mut base, &fit_id).expect("router");
    fit_factorized_heads_staged_v92(
        &mut base, &fit_id, &fit_oos, &fit_id, &fit_oos, 0.10, "unit", true,
    )
    .expect("heads");

    let rel_pairs = vec![
        V93RelationPair {
            premise: "Payment settled and receipt issued.".into(),
            hypothesis: "The payment settled.".into(),
            target_probs: [0.92, 0.04, 0.04],
            weight: 1.0,
        },
        V93RelationPair {
            premise: "The payment was declined and never completed.".into(),
            hypothesis: "The payment settled.".into(),
            target_probs: [0.03, 0.93, 0.04],
            weight: 1.0,
        },
        V93RelationPair {
            premise: "If payment clears tomorrow we will ship.".into(),
            hypothesis: "The payment settled.".into(),
            target_probs: [0.05, 0.05, 0.90],
            weight: 1.0,
        },
        V93RelationPair {
            premise: "Pagamento confirmado e recibo emitido.".into(),
            hypothesis: "O pagamento foi confirmado.".into(),
            target_probs: [0.92, 0.04, 0.04],
            weight: 1.0,
        },
        V93RelationPair {
            premise: "Nenhum pagamento foi confirmado ainda.".into(),
            hypothesis: "O pagamento foi confirmado.".into(),
            target_probs: [0.03, 0.93, 0.04],
            weight: 1.0,
        },
    ];
    let mut model = train_semantic_v93_model(
        &base,
        &rel_pairs,
        &V93TrainConfig {
            use_sequence_encoder: true,
            seq_hidden: 16,
            attn_dim: 16,
            mlp_hidden: 32,
            epochs: 12,
            batch_size: 4,
            learning_rate: 0.025,
            seed: 11,
            teacher_id: "v93-unit".into(),
            ..Default::default()
        },
    )
    .expect("train v93");

    let fit_choice = vec![
        V93ChoiceExample {
            query: "charged twice after checkout".into(),
            candidates: named.clone(),
            gold_label: Some("dup".into()),
            regime_hint: ChoiceTaskRegime::OpenWorldIntent,
            weight: 1.0,
        },
        V93ChoiceExample {
            query: "cancel outgoing bank wire".into(),
            candidates: named.clone(),
            gold_label: Some("wire".into()),
            regime_hint: ChoiceTaskRegime::LexicalTrust,
            weight: 1.0,
        },
        V93ChoiceExample {
            query: "Payment settled and receipt issued.".into(),
            candidates: vec![
                ("ent".into(), "The payment settled.".into()),
                ("non".into(), "The payment failed.".into()),
            ],
            gold_label: Some("ent".into()),
            regime_hint: ChoiceTaskRegime::PropositionEntailment,
            weight: 1.0,
        },
        V93ChoiceExample {
            query: "recommend restaurants downtown".into(),
            candidates: named,
            gold_label: None,
            regime_hint: ChoiceTaskRegime::OpenWorldIntent,
            weight: 1.0,
        },
    ];
    fit_task_conditioned_choice_v93(
        &mut model,
        &fit_choice,
        &fit_choice,
        V93ChoiceFitMode::T6FullV93,
    )
    .expect("fit v93 choice");
    model
}

#[test]
fn v9_3_noul_4state_bilingual_negation_correction_conflict_and_entities() {
    let out_pos = evaluate_noul_v93(
        "The card was blocked at 10:00 and remains blocked.",
        "The card was blocked",
        None,
        None,
    );
    assert_eq!(out_pos.state, NoulDecisionState::True);
    assert!(!out_pos.action_authorized);

    let out_concord = evaluate_noul_v93(
        "Nao ha nenhuma cobranca pendente na fatura.",
        "Ha cobranca pendente na fatura.",
        None,
        None,
    );
    assert_eq!(out_concord.state, NoulDecisionState::False);

    let out_corr = evaluate_noul_v93(
        "Initial draft said approved, but actually the request was denied.",
        "The request was approved",
        None,
        None,
    );
    assert_eq!(out_corr.state, NoulDecisionState::False);

    let out_conflict = evaluate_noul_v93(
        "System log states card is active. Fraud service reports card is not active.",
        "Card is active",
        None,
        None,
    );
    assert_eq!(out_conflict.state, NoulDecisionState::ConflictingEvidence);
    assert_eq!(out_conflict.conflict_kind, ConflictKind::Polarity);

    let out_cond = evaluate_noul_v93(
        "If the customer verifies identity tomorrow, the limit may increase.",
        "The limit was increased",
        None,
        None,
    );
    assert_eq!(out_cond.state, NoulDecisionState::Unknown);

    let out_unit = evaluate_noul_v93(
        "Package weight measured at 2 kg before dispatch.",
        "Package weighs over 1500 g",
        None,
        None,
    );
    assert_eq!(out_unit.state, NoulDecisionState::True);

    let out_swap = evaluate_noul_v93("Alice paid Bob.", "Bob paid Alice", None, None);
    assert_eq!(out_swap.state, NoulDecisionState::False);
    assert_eq!(out_swap.conflict_kind, ConflictKind::RoleSwap);

    let msg =
        normalize_state_text_for_noul(r#"{"customer_message":"O cartao foi desbloqueado agora."}"#);
    assert!(msg.contains("desbloqueado"));
}

#[test]
fn independent_records_do_not_bind_pronouns_with_neural_encoder() {
    let model = build_tiny_v93_model();
    for records in [
        ["The card is active.", "It is locked."],
        ["It is locked.", "The card is active."],
    ] {
        let out = evaluate_noul_open_world_records_scoped(
            &records,
            "The card is locked",
            Some(&model),
            None,
            None,
        );
        assert!(out.used_neural_encoder);
        let pronoun = out
            .evidence_items
            .iter()
            .find(|slot| slot.text == "It is locked")
            .expect("pronoun retained for audit");
        assert_eq!(pronoun.neutral_score, 1.0);
        assert_eq!(pronoun.entail_score, 0.0);
        assert_eq!(pronoun.contradict_score, 0.0);
        assert!(!out.action_authorized);
    }
}

#[test]
fn open_world_reverse_action_cannot_be_resolved_by_neural_fallback() {
    let model = build_tiny_v93_model();
    for state in ["Alice paid Bob.", "Alice paid Bob. Alice paid Bob."] {
        let out =
            evaluate_noul_open_world_scoped(state, "Bob paid Alice", Some(&model), None, None);
        assert!(out.used_neural_encoder);
        assert_eq!(out.state, NoulDecisionState::Unknown, "{out:?}");
        assert!(!out.decided && !out.action_authorized);
        assert!(out
            .evidence_items
            .iter()
            .all(|slot| slot.neutral_score == 1.0));
    }
}

#[test]
fn v9_3_neural_sequence_model_serialization_parity_and_invariance() {
    let model = build_tiny_v93_model();
    assert_eq!(model.spec.repr_version, REPR_VERSION_V9_3);
    assert_eq!(model.spec.v93.as_ref().expect("v93").subversion, 2);
    assert!(model.spec.v93.as_ref().expect("v93").gru_fwd.is_some());

    let bytes = model.to_section_bytes().expect("serialize");
    let reloaded = SemanticCompilerModel::from_section_bytes(&bytes).expect("reload");
    reloaded.validate().expect("validate reloaded");

    let p1 = predict_relation_with_model(&model, "Payment settled cleanly.", "Payment settled.")
        .expect("probs1");
    let p2 = predict_relation_with_model(&reloaded, "Payment settled cleanly.", "Payment settled.")
        .expect("probs2");
    for i in 0..3 {
        assert!((p1[i] - p2[i]).abs() < 1e-12, "mismatch at {i}");
    }

    // Choice order invariance, identifier invariance, and zero autonomous action authorization.
    let opts = DynamicChoiceOptions::default();
    let cands_a = vec![
        Candidate::new(
            "alpha_1",
            "Duplicate payment processed twice for one checkout",
        ),
        Candidate::new("beta_2", "Customer requests wire transfer cancellation"),
        Candidate::new(
            "gamma_3",
            "Login failed due to suspended card portal lockout",
        ),
    ];
    let cands_b = vec![cands_a[2].clone(), cands_a[0].clone(), cands_a[1].clone()];
    let cands_id = vec![
        Candidate::new(
            "zz_other_0",
            "Duplicate payment processed twice for one checkout",
        ),
        Candidate::new("xx_other_1", "Customer requests wire transfer cancellation"),
        Candidate::new(
            "yy_other_2",
            "Login failed due to suspended card portal lockout",
        ),
    ];

    let out_a = decide_with_representation(
        "charged twice after single purchase",
        &cands_a,
        None,
        Some(&reloaded),
        &opts,
    );
    let out_b = decide_with_representation(
        "charged twice after single purchase",
        &cands_b,
        None,
        Some(&reloaded),
        &opts,
    );
    let out_id = decide_with_representation(
        "charged twice after single purchase",
        &cands_id,
        None,
        Some(&reloaded),
        &opts,
    );
    assert!(out_a.order_invariant);
    assert!(out_a.identifier_invariant);
    assert_eq!(out_a.choice, out_b.choice);
    assert_eq!(out_a.abstained, out_id.abstained);
    assert_eq!(
        out_a.choice.as_deref() == Some("alpha_1"),
        out_id.choice.as_deref() == Some("zz_other_0")
    );
}

#[test]
fn v9_3_dynamic_noul_with_representation_preserves_legacy_when_absent() {
    let model = build_tiny_v93_model();
    let engine = JevTypedJudgeEngine::new();
    let q = JevQuestionInput {
        r#type: "noul".to_string(),
        instructions: None,
        proposition: Some("A conta foi bloqueada.".to_string()),
        criteria: None,
        threshold: None,
    };

    // Absent representation preserves V8.7 evidence strategy and leaves v93_reasoning empty.
    let legacy = engine.evaluate_dynamic_noul_with_representation(
        "Nao ha conta bloqueada no sistema.",
        &q,
        None,
    );
    assert!(legacy.v93_reasoning.is_none());
    assert_ne!(legacy.assessment.strategy, "v93_semantic_reasoning");

    // Loaded V9.3 representation unlocks canonical 4-state reasoning + structured evidence items.
    let sem = engine.evaluate_dynamic_noul_with_representation(
        "O painel afirma que a conta foi bloqueada, porem o suporte informou que nao foi bloqueada.",
        &q,
        Some(&model),
    );
    assert_eq!(sem.assessment.strategy, "v93_semantic_reasoning");
    let v93 = sem.v93_reasoning.expect("v93_reasoning populated");
    assert_eq!(v93.state, NoulDecisionState::ConflictingEvidence);
    assert!(!v93.action_authorized);
    assert!(!v93.evidence_items.is_empty());
}

#[test]
fn v9_3_frozen_semantic_noul_spec_serde_and_inspect() {
    let spec = FrozenModelArtifact::SemanticNoulSpec {
        dataset_id: "v9_3_reasoning_suite".to_string(),
        representation_path: "candidates/v93_primary.alrka".to_string(),
        representation_sha256: "abc123".to_string(),
    };
    let encoded = serde_json::to_vec(&spec).expect("serialize");
    let decoded: FrozenModelArtifact = serde_json::from_slice(&encoded).expect("deserialize");
    assert_eq!(decoded.weight_ram_bytes(), 0);

    let tmp_path =
        std::env::temp_dir().join(format!("alr-v93-inspect-{}.json", std::process::id()));
    std::fs::write(&tmp_path, &encoded).expect("write spec");
    let info = inspect_candidate_file(&tmp_path).expect("inspect candidate");
    let _ = std::fs::remove_file(&tmp_path);
    assert_eq!(info.format, "semantic_noul");
    assert!(info
        .capabilities
        .iter()
        .any(|c| c == "semantic_representation"));
    assert!(info.evaluable);
}
