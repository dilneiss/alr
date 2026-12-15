//! Emits the vectors used for the numerical-equivalence check against the
//! Python reference (`scripts/verify_semantic_reference.py`).
//!
//! The point is not that both use the same ONNX graph — they do — but that the
//! tokenizer, padding, attention mask, pooling and normalization implemented
//! here agree with the reference to within float32 tolerance. A mismatch in any
//! of them changes every downstream measurement.

use alr_semantic::encoder::cosine;
use alr_semantic::{E5OnnxEncoder, EntailmentBackend, ModelStore, NliOnnxBackend, SemanticEncoder};
use serde_json::json;
use std::io::Write;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out_path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "data/audit/v4-reference-rust.json".to_string());
    let store = ModelStore::from_env();
    let encoder = E5OnnxEncoder::load(&store, "e5-small", 4)?;

    let query = "The customer wants a refund for the last order";
    let passages = [
        "I would like my money back for order 1234",
        "How do I reset the dashboard password?",
        "O cliente pediu o reembolso do pedido 7788", // i18n-exempt: Portuguese semantic benchmark input
    ];
    let q = encoder.encode_query(query)?;
    let ps = encoder.encode_batch_mode(
        &passages.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        alr_semantic::encoder::EncodeMode::Passage,
    )?;

    let nli = NliOnnxBackend::load(&store, "minilmv2-l6-mnli", 4)?;
    let pairs = [
        (
            "The customer never requested a refund. They only asked for a copy of the invoice.",
            "The customer requested a refund.",
        ),
        (
            "The customer was charged twice for the same order.",
            "The customer was billed twice.",
        ),
        (
            "The customer requested an invoice.",
            "The customer wants to cancel the subscription.",
        ),
        (
            "O cliente pediu uma cópia da fatura.", // i18n-exempt: Portuguese semantic benchmark input
            "O cliente pediu um reembolso.", // i18n-exempt: Portuguese semantic benchmark input
        ),
    ];
    let mut nli_rows = Vec::new();
    for (premise, hypothesis) in pairs {
        let r = nli.infer(premise, hypothesis)?;
        nli_rows.push(json!({
            "premise": premise,
            "hypothesis": hypothesis,
            "label": r.label.as_str(),
            "probabilities": r.probabilities,
        }));
    }

    let payload = json!({
        "encoder_model": encoder.model_id(),
        "nli_model": nli.model_id(),
        "query": query,
        "query_vector": q,
        "passages": passages,
        "passage_vectors": ps,
        "cosines": [cosine(&q, &ps[0]), cosine(&q, &ps[1]), cosine(&q, &ps[2])],
        "nli": nli_rows,
    });
    if let Some(parent) = std::path::Path::new(&out_path).parent() {
        std::fs::create_dir_all(parent).ok();
    }
    let mut file = std::fs::File::create(&out_path)?;
    file.write_all(serde_json::to_string_pretty(&payload)?.as_bytes())?;
    println!("wrote {out_path}");
    Ok(())
}
