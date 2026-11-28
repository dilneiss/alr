//! Minimal end-to-end check of the semantic backend.
//!
//! Prints the encoder dimension, a similarity pair and a three-way NLI result.
//! It uses only verified local artifacts; if a model is missing it says so
//! instead of fabricating a vector.

use alr_semantic::encoder::cosine;
use alr_semantic::{E5OnnxEncoder, EntailmentBackend, ModelStore, NliOnnxBackend, SemanticEncoder};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = ModelStore::from_env();
    println!("model store: {}", store.root().display());
    for manifest in store.list()? {
        println!(
            "- {} ({}) {} {}",
            manifest.slug,
            manifest.family.as_str(),
            manifest.repo,
            manifest.revision
        );
    }
    let encoder = E5OnnxEncoder::load(&store, "e5-small", 4)?;
    println!(
        "encoder: {} dim={}",
        encoder.model_id(),
        encoder.dimension()
    );
    let a = encoder.encode_query("The customer wants a refund for the last order")?;
    let b = encoder.encode_passage("I would like my money back for order 1234")?;
    let c = encoder.encode_passage("How do I reset the dashboard password?")?;
    println!("cos(refund, refund)    = {:.4}", cosine(&a, &b));
    println!("cos(refund, password)  = {:.4}", cosine(&a, &c));
    println!("first 5 dims: {:?}", &a[..5]);

    let nli = NliOnnxBackend::load(&store, "minilmv2-l6-mnli", 4)?;
    println!("nli: {} labels={:?}", nli.model_id(), nli.labels());
    for (premise, hypothesis) in [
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
    ] {
        let result = nli.infer(premise, hypothesis)?;
        println!(
            "{:?} -> {} {:?}",
            result.label,
            result.label.as_str(),
            result.probabilities
        );
    }
    Ok(())
}
