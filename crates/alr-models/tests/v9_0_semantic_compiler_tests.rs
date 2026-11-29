//! V9.0 Semantic Knowledge Compiler unit & contract tests (`ALRSR1`, `ALRKA1`, `frozen_candidate`).

use alr_models::classifiers::SparseFeatureConfig;
use alr_models::dynamic_choice::{decide_with_representation, Candidate, DynamicChoiceOptions};
use alr_models::external_datasets::sha256_file;
use alr_models::frozen_candidate::{
    evaluate_submission_manifest_v2, inspect_candidate_file, FrozenCandidateSpec,
    FrozenModelArtifact, FrozenSubmissionManifest, SUBMISSION_MANIFEST_SCHEMA,
};
use alr_models::knowledge_artifact::{
    ArtifactCalibration, ArtifactOptions, BackgroundHead, Capability, ClassifierSection,
    FeatureSchema, KnowledgeArtifact, Prototype, Provenance, Quantization, RejectionConfig,
};
use alr_models::open_world::BG_LABEL;
use alr_models::semantic_compiler::{
    calibrate_semantic_model, train_semantic_model, ContrastiveGroup, RepresentationFlavor,
    SemanticCompilerModel, SemanticTrainConfig, SEMANTIC_REPR_MAGIC,
};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

fn train_demo_semantic_model() -> SemanticCompilerModel {
    let base_cands = vec![
        "A payment processed more than once for one purchase".to_string(),
        "Customer wants to halt an outgoing wire transfer immediately".to_string(),
        "Customer explicitly requests keeping account or transfer active".to_string(),
        "Customer cannot sign into the web portal due to password lockout".to_string(),
    ];
    let groups = vec![
        ContrastiveGroup {
            query: "two charges appeared on my statement for one purchase".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(0),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "twin debits hit my card after a single checkout".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(0),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "stop my pending outgoing wire payment now".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(1),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "do not cancel my active transfer keep it running".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(2),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "cannot sign into my portal account password locked out".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(3),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "what is the weather forecast tomorrow in seattle".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: None,
            teacher_probs: None,
        },
    ];
    let mut model = train_semantic_model(
        &groups,
        None,
        &[],
        &SemanticTrainConfig {
            flavor: RepresentationFlavor::CalibratedHybridR4,
            dim: 32,
            subword_buckets: 256,
            max_vocab: 2048,
            epochs: 10,
            learning_rate: 0.03,
            ..SemanticTrainConfig::default()
        },
    )
    .expect("train semantic model");

    let named_cands: Vec<(String, String)> = vec![
        ("dup_charge".into(), base_cands[0].clone()),
        ("cancel_wire".into(), base_cands[1].clone()),
        ("keep_active".into(), base_cands[2].clone()),
        ("login_fail".into(), base_cands[3].clone()),
    ];
    let cal_id = vec![
        (
            "twin debits hit after checkout".into(),
            named_cands.clone(),
            "dup_charge".into(),
        ),
        (
            "two charges appeared on statement".into(),
            named_cands.clone(),
            "dup_charge".into(),
        ),
        (
            "stop pending outgoing wire payment".into(),
            named_cands.clone(),
            "cancel_wire".into(),
        ),
        (
            "cannot sign in portal password locked".into(),
            named_cands.clone(),
            "login_fail".into(),
        ),
        (
            "do not cancel keep transfer active".into(),
            named_cands.clone(),
            "keep_active".into(),
        ),
    ];
    let cal_oos = vec![
        (
            "recommend best Italian restaurant in town".into(),
            named_cands.clone(),
        ),
        (
            "tomorrow morning sunny weather forecast".into(),
            named_cands,
        ),
    ];
    calibrate_semantic_model(&mut model, &cal_id, &cal_oos, 0.05, "unit-cal-v9");
    model.spec.calibration.min_raw_support = 0.01;
    model.spec.calibration.platt_a = 1.0;
    model.spec.calibration.platt_b = -0.2;
    model.spec.calibration.accept_prob = 0.35;
    model
}

fn build_alrka_with_semantic(repr: Option<SemanticCompilerModel>) -> KnowledgeArtifact {
    let config = SparseFeatureConfig::default();
    let mut vocab = Vec::new();
    for t in ["refund", "card", "weather"] {
        for tok in alr_models::classifiers::extract_sparse_tokens(t, &config) {
            if !vocab.contains(&tok) {
                vocab.push(tok);
            }
        }
    }
    let idx = |w: &str| -> u32 {
        let toks = alr_models::classifiers::extract_sparse_tokens(w, &config);
        vocab.iter().position(|t| toks.contains(t)).unwrap() as u32
    };
    let r_idx = idx("refund");
    let c_idx = idx("card");
    let w_idx = idx("weather");
    let n_f = vocab.len();
    let mut weights = vec![0u8; n_f * 3];
    weights[r_idx as usize * 3] = 120;
    weights[c_idx as usize * 3 + 1] = 120;
    weights[w_idx as usize * 3 + 2] = 127;

    let mut capabilities = BTreeSet::from([
        Capability::ClosedWorld,
        Capability::Choice,
        Capability::Compressed,
        Capability::OpenWorld,
        Capability::Calibrated,
    ]);
    if repr.is_some() {
        capabilities.insert(Capability::SemanticRepresentation);
    }

    let mut art = KnowledgeArtifact::new(
        capabilities,
        FeatureSchema {
            config,
            vocab,
            idf: vec![1.0; n_f],
        },
        ClassifierSection {
            quant: Quantization::Int8,
            classes: vec!["refund".into(), "card".into(), BG_LABEL.into()],
            bias: vec![0.0; 3],
            row_scales: vec![0.01; n_f],
            weights,
        },
        vec![
            Prototype {
                label: "refund".into(),
                features: vec![(r_idx, 1.0)],
            },
            Prototype {
                label: "card".into(),
                features: vec![(c_idx, 1.0)],
            },
        ],
        vec![Prototype {
            label: BG_LABEL.into(),
            features: vec![(w_idx, 1.0)],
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
            semantic_representation: repr,
            ..Default::default()
        },
        Provenance {
            artifact_id: "v9-sem-unit".into(),
            dataset_id: "unit".into(),
            source_revision: "v9.0".into(),
            dataset_revision: "unit".into(),
            created_at: "2026-11-29T00:00:00Z".into(),
            pipeline: "v9_unit".into(),
            train_rows: 6,
            calibration_rows: 4,
            validation_rows: 4,
            seeds: vec![11],
            missing_components: Vec::new(),
            supersedes: None,
            migrated_from: None,
        },
    );
    art.calibration = Some(ArtifactCalibration {
        method: "temperature".into(),
        temperature: 1.0,
        ece: 0.02,
        brier: 0.08,
        nll: 0.2,
        samples: 10,
        fitted_on: "calibration".into(),
        classifier_sha256: art.classifier_sha256(),
    });
    art
}

#[test]
fn alrsr1_and_alrka1_roundtrip_and_tamper_bounds_rejection() {
    let model = train_demo_semantic_model();
    let alrsr_bytes = model.to_bytes().expect("encode ALRSR1");
    let decoded_sr = SemanticCompilerModel::from_bytes(&alrsr_bytes).expect("decode ALRSR1");
    assert_eq!(decoded_sr.spec.dim, 32);

    // Flipping integrity byte or payload byte must fail closed.
    let mut bad_sig = alrsr_bytes.clone();
    let last = bad_sig.len() - 1;
    bad_sig[last] ^= 0x5A;
    assert!(SemanticCompilerModel::from_bytes(&bad_sig).is_err());

    let mut bad_payload = alrsr_bytes.clone();
    bad_payload[20] ^= 0x01;
    assert!(SemanticCompilerModel::from_bytes(&bad_payload).is_err());

    // Bounds check: reject excessive dimension metadata before allocating payload buffers.
    let mut oversized = Vec::from(SEMANTIC_REPR_MAGIC);
    oversized.extend_from_slice(&1u16.to_le_bytes());
    let spec_json = json!({
        "flavor": "calibrated_hybrid_r4",
        "dim": 9999,
        "vocab": [],
        "vocab_idf": [],
        "vocab_scales": [],
        "subword_buckets": 64,
        "subword_scales": [],
        "mean_center": [],
        "proj_q": [],
        "proj_q_bias": [],
        "proj_c": [],
        "proj_c_bias": [],
        "hadamard_weights": [],
        "head_weights": [],
        "head_bias": 0.0,
        "logit_temp": 0.14,
        "calibration": {},
        "provenance": {}
    })
    .to_string();
    let mut sec = (spec_json.len() as u32).to_le_bytes().to_vec();
    sec.extend_from_slice(spec_json.as_bytes());
    oversized.extend_from_slice(&(sec.len() as u32).to_le_bytes());
    oversized.extend_from_slice(&sec);
    oversized.extend_from_slice(&alr_models::knowledge_artifact::sha256_bytes(&oversized));
    assert!(SemanticCompilerModel::from_bytes(&oversized).is_err());

    // Embed inside ALRKA1 SEC_SEMANTIC_REPRESENTATION and verify capability validation + roundtrip.
    let art = build_alrka_with_semantic(Some(decoded_sr));
    let ka_bytes = art.to_bytes().expect("encode ALRKA1");
    let loaded_ka = KnowledgeArtifact::from_bytes(&ka_bytes).expect("decode ALRKA1");
    assert!(loaded_ka
        .capabilities
        .contains(&Capability::SemanticRepresentation));
    assert!(loaded_ka.semantic_representation().is_some());

    // Declaring capability without section (or vice versa) must fail validation.
    let mut broken = build_alrka_with_semantic(None);
    broken
        .capabilities
        .insert(Capability::SemanticRepresentation);
    assert!(broken.validate().is_err());
}

#[test]
fn representation_invariance_guards_and_r0_compat() {
    let model = train_demo_semantic_model();
    let cands = vec![
        Candidate::new(
            "dup_charge",
            "A payment processed more than once for one purchase",
        ),
        Candidate::new(
            "cancel_wire",
            "Customer wants to halt an outgoing wire transfer immediately",
        ),
        Candidate::new(
            "keep_active",
            "Customer explicitly requests keeping account or transfer active",
        ),
        Candidate::new(
            "login_fail",
            "Customer cannot sign into the web portal due to password lockout",
        ),
    ];
    let opts = DynamicChoiceOptions::default();

    // Order & ID invariance + paraphrase matching under learned representation.
    let q = "two debits appeared on my statement for one checkout";
    let o1 = decide_with_representation(q, &cands, None, Some(&model), &opts);
    let mut rev = cands.clone();
    rev.reverse();
    let o2 = decide_with_representation(q, &rev, None, Some(&model), &opts);
    assert_eq!(o1.choice, Some("dup_charge".to_string()));
    assert_eq!(o1.choice, o2.choice);
    assert!(o1.order_invariant && o1.identifier_invariant);

    let renamed: Vec<Candidate> = cands
        .iter()
        .enumerate()
        .map(|(i, c)| Candidate::new(&format!("opaque_{i}"), &c.description))
        .collect();
    let o3 = decide_with_representation(q, &renamed, None, Some(&model), &opts);
    assert_eq!(o3.choice, Some("opaque_0".to_string()));
    assert!((o1.confidence - o3.confidence).abs() < 1e-12);

    // Quoted or hypothetical speech must abstain rather than authorizing false intent.
    let quoted = decide_with_representation(
        "The training guide example reads \"cancel my wire transfer\" for agents",
        &cands,
        None,
        Some(&model),
        &opts,
    );
    assert!(quoted.abstained && quoted.missing_candidate);

    // Command negation must distinguish keep-active from halting transfer.
    let negated = decide_with_representation(
        "do not cancel my wire transfer please keep it active",
        &cands,
        None,
        Some(&model),
        &opts,
    );
    assert_ne!(negated.choice.as_deref(), Some("cancel_wire"));

    // Falling back with repr=None matches legacy R0 baseline behavior cleanly.
    let r0 = decide_with_representation(
        "I need to keep my account active",
        &cands,
        None,
        None,
        &opts,
    );
    assert_eq!(r0.choice.as_deref(), Some("keep_active"));
}

#[test]
fn frozen_manifest_inspect_and_verify_only_for_semantic_choice() {
    let dir: PathBuf =
        std::env::temp_dir().join(format!("alr-v9-sem-frozen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("binaries")).unwrap();

    let model = train_demo_semantic_model();
    let sr_path = dir.join("binaries/repr.alrsr1");
    std::fs::write(&sr_path, model.to_bytes().unwrap()).unwrap();
    let (sr_sha, _) = sha256_file(&sr_path).unwrap();

    let ka_path = dir.join("binaries/repr.alrka");
    let ka = build_alrka_with_semantic(Some(model));
    std::fs::write(&ka_path, ka.to_bytes().unwrap()).unwrap();

    let sr_info = inspect_candidate_file(&sr_path).expect("inspect ALRSR1");
    assert_eq!(sr_info.format, "alrsr1");
    assert!(sr_info.evaluable);
    assert!(sr_info
        .capabilities
        .contains(&"semantic_representation".to_string()));

    let ka_info = inspect_candidate_file(&ka_path).expect("inspect ALRKA1");
    assert!(ka_info.evaluable);

    let spec = FrozenModelArtifact::SemanticChoiceSpec {
        dataset_id: "synth_dyn".into(),
        default_candidates: vec![Candidate::new(
            "dup_charge",
            "A payment processed more than once",
        )],
        representation_path: "binaries/repr.alrsr1".into(),
        representation_sha256: sr_sha,
        verifier_path: None,
        verifier_sha256: None,
        options: DynamicChoiceOptions::default(),
    };
    let spec_bytes = serde_json::to_vec_pretty(&spec).unwrap();
    let spec_path = dir.join("binaries/c_sem.json");
    std::fs::write(&spec_path, &spec_bytes).unwrap();
    let (spec_sha, _) = sha256_file(&spec_path).unwrap();

    let cal_bytes = serde_json::to_vec_pretty(&json!({
        "schema": 1,
        "candidate_id": "v9_sem",
        "dataset_id": "synth_dyn",
        "fitted_on_split": "calibration",
        "selection_basis": "unit",
        "calibrator": { "kind": "identity" },
        "cal_samples": 10,
        "cal_nll": 0.1,
        "cal_ece": 0.02
    }))
    .unwrap();
    let cal_path = dir.join("binaries/cal.json");
    std::fs::write(&cal_path, &cal_bytes).unwrap();
    let (cal_sha, _) = sha256_file(&cal_path).unwrap();

    let mut mf = FrozenSubmissionManifest {
        schema: SUBMISSION_MANIFEST_SCHEMA,
        round: "v9.0-unit".into(),
        git_revision: "unit".into(),
        snapshot_id: "unit".into(),
        toolchain: "rustc-unit".into(),
        hardware: json!({"arch":"x86_64"}),
        created_at: "2026-11-29T00:00:00Z".into(),
        reconstruction_note: "unit".into(),
        maintainer_eval_command: "alr final-eval --verify-only".into(),
        candidates: vec![FrozenCandidateSpec {
            candidate_id: "v9_sem".into(),
            dataset_id: "synth_dyn".into(),
            status: "candidate".into(),
            artifact_kind: "semantic_choice".into(),
            artifact_path: "binaries/c_sem.json".into(),
            artifact_sha256: spec_sha,
            artifact_bytes: spec_bytes.len() as u64,
            weight_ram_bytes: sr_info.bytes as usize,
            teacher_artifact_path: None,
            teacher_artifact_sha256: None,
            calibrator_path: "binaries/cal.json".into(),
            calibrator_sha256: cal_sha,
            calibrator_method: "identity".into(),
            thresholds: json!({"accept_prob": 0.40}),
            training_config: json!({"dim": 32}),
            feature_config: json!({"schema": "alrsr1"}),
            model_revision: "v9.0-unit".into(),
            dataset_manifest_sha256: "unit".into(),
            dev_split_sha256: "unit".into(),
            val_predictions_path: None,
            val_predictions_sha256: None,
            validation_metrics: json!({"accuracy": 0.5, "far": 0.05}),
        }],
        manifest_sha256: String::new(),
    };
    mf.finalize_hash();
    let mf_path = dir.join("submission-manifest.json");
    std::fs::write(&mf_path, serde_json::to_vec_pretty(&mf).unwrap()).unwrap();

    let verified = evaluate_submission_manifest_v2(&mf_path, None, false, None)
        .expect("verify-only passes cleanly");
    assert!(!verified.ledger_recorded);
    assert!(verified.input_files_unchanged);
    assert_eq!(verified.unsupported_count, 0);
    let _ = std::fs::remove_dir_all(&dir);
}
