//! Generates deterministic valid OpenWorld ALRKA1 fixture artifacts and pinned
//! evaluation dataset JSON for V8.9 qualification scripts.

use alr_models::classifiers::SparseFeatureConfig;
use alr_models::knowledge_artifact::{
    sha256_hex, ArtifactCalibration, ArtifactOptions, BackgroundHead, Capability,
    ClassifierSection, FeatureSchema, KnowledgeArtifact, Prototype, Provenance, Quantization,
    RejectionConfig,
};
use alr_models::open_world::BG_LABEL;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn make_artifact(tag: &str, open_world: bool) -> Vec<u8> {
    let config = SparseFeatureConfig::default();
    let mut vocab: Vec<String> = Vec::new();
    for text in ["refund", "card", "weather", tag] {
        for token in alr_models::classifiers::extract_sparse_tokens(text, &config) {
            if !vocab.contains(&token) {
                vocab.push(token);
            }
        }
    }
    let tok = |word: &str| -> u32 {
        let tokens = alr_models::classifiers::extract_sparse_tokens(word, &config);
        vocab.iter().position(|t| tokens.contains(t)).unwrap() as u32
    };
    let features = vocab.len();
    let refund = tok("refund") as usize;
    let card = tok("card") as usize;
    let weather = tok("weather") as usize;
    let (classes, weights) = if open_world {
        let mut w = vec![0u8; features * 3];
        w[refund * 3] = 120;
        w[card * 3 + 1] = 120;
        w[weather * 3 + 2] = 127;
        (
            vec![
                "refund".to_string(),
                "card".to_string(),
                BG_LABEL.to_string(),
            ],
            w,
        )
    } else {
        let mut w = vec![0u8; features * 2];
        w[refund * 2] = 120;
        w[card * 2 + 1] = 120;
        (vec!["refund".to_string(), "card".to_string()], w)
    };
    let classifier = ClassifierSection {
        quant: Quantization::Int8,
        classes,
        bias: if open_world {
            vec![0.0, 0.0, 0.0]
        } else {
            vec![0.0, 0.0]
        },
        row_scales: vec![0.01; features],
        weights,
    };
    let schema = FeatureSchema {
        config: config.clone(),
        vocab: vocab.clone(),
        idf: vec![1.0; features],
    };
    let positives = vec![
        Prototype {
            label: "refund".to_string(),
            features: vec![(tok("refund"), 1.0)],
        },
        Prototype {
            label: "card".to_string(),
            features: vec![(tok("card"), 1.0)],
        },
    ];
    let negatives = if open_world {
        vec![Prototype {
            label: BG_LABEL.to_string(),
            features: vec![(tok("weather"), 1.0)],
        }]
    } else {
        Vec::new()
    };
    let mut capabilities = BTreeSet::from([
        Capability::ClosedWorld,
        Capability::Choice,
        Capability::Compressed,
        Capability::Calibrated,
    ]);
    if open_world {
        capabilities.insert(Capability::OpenWorld);
    }
    let gate = if open_world {
        Some(RejectionConfig {
            profile: "open_world".to_string(),
            min_top_prob: 0.40,
            min_bg_logit_margin: -10.0,
            min_pos_proto_sim: 0.20,
            max_bg_proto_sim: 0.90,
            min_known_energy: -50.0,
            per_class_min_prob: BTreeMap::new(),
            combiner: None,
            min_combined: 0.0,
            fitted_on: "unit".to_string(),
        })
    } else {
        None
    };
    let background = if open_world {
        Some(BackgroundHead {
            label: BG_LABEL.to_string(),
            energy_mean_known: 0.0,
            energy_std_known: 0.1,
            calibrated_far_on_calibration: 0.01,
            positive_rows: 100,
            negative_rows: 100,
        })
    } else {
        None
    };
    let mut art = KnowledgeArtifact::new(
        capabilities,
        schema,
        classifier,
        positives,
        negatives,
        ArtifactOptions {
            background,
            rejection: gate,
            ..Default::default()
        },
        Provenance {
            artifact_id: tag.to_string(),
            dataset_id: "fixture".to_string(),
            source_revision: "v89".to_string(),
            dataset_revision: "test".to_string(),
            created_at: "2026-11-29T00:00:00Z".to_string(),
            pipeline: "v89 fixture".to_string(),
            train_rows: 30,
            calibration_rows: 100,
            validation_rows: 200,
            seeds: vec![7],
            missing_components: Vec::new(),
            supersedes: None,
            migrated_from: None,
        },
    );
    art.calibration = Some(ArtifactCalibration {
        method: "temperature".to_string(),
        temperature: 1.0,
        ece: 0.02,
        brier: 0.08,
        nll: 0.2,
        samples: 100,
        fitted_on: "calibration".to_string(),
        classifier_sha256: art.classifier_sha256(),
    });
    art.to_bytes().expect("artifact bytes")
}

fn write_eval(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut lines = Vec::new();
    for index in 0..100 {
        let (text, label) = if index % 2 == 0 {
            ("refund please", "refund")
        } else {
            ("card please", "card")
        };
        lines.push(json!({"text": text, "label": label, "is_oos": false}).to_string());
    }
    for index in 0..100 {
        lines.push(
            json!({"text": format!("weather forecast {index}"), "label": "oos", "is_oos": true})
                .to_string(),
        );
    }
    let body = lines.join("\n") + "\n";
    let eval_path = dir.join("eval-dataset.jsonl");
    std::fs::write(&eval_path, body.as_bytes())?;
    let eval_sha = sha256_hex(body.as_bytes());
    let ds = json!([{
        "dataset_id": "fixture",
        "path": eval_path.display().to_string(),
        "sha256": eval_sha,
        "split": "operational_eval",
        "notes": "v8.9 deterministic fixture"
    }]);
    std::fs::write(dir.join("datasets.json"), serde_json::to_vec_pretty(&ds)?)?;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/v89-fixtures"));
    std::fs::create_dir_all(&out_dir)?;
    write_eval(&out_dir)?;
    for (name, tag, open_world) in [
        ("art_a.alrka", "v89-art-a", true),
        ("art_b.alrka", "v89-art-b", true),
        ("art_c.alrka", "v89-art-c", true),
        ("art_d.alrka", "v89-art-d", true),
        ("art_closed.alrka", "v89-art-closed", false),
    ] {
        std::fs::write(out_dir.join(name), make_artifact(tag, open_world))?;
    }
    Ok(())
}
