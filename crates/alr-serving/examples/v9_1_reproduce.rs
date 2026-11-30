//! Read dev query/candidate JSONL on stdin; emit native decisions in input order.
use alr_models::{
    dynamic_choice::{self, Candidate, DynamicChoiceOptions},
    knowledge_artifact::KnowledgeArtifact,
    semantic_compiler::SemanticCompilerModel,
};
use serde::Deserialize;
use serde_json::json;
use std::io::{self, BufRead, Write};

#[derive(Deserialize)]
struct Query {
    text: String,
    candidates: Vec<(String, String)>,
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).expect("r0 or model path");
    let model = if path == "r0" {
        None
    } else {
        let bytes = std::fs::read(&path)?;
        let model = if path.ends_with(".alrka") {
            KnowledgeArtifact::from_bytes(&bytes)?
                .semantic_representation
                .expect("semantic section")
        } else {
            SemanticCompilerModel::from_bytes(&bytes)?
        };
        Some(model)
    };
    let mut stdout = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        let q: Query = serde_json::from_str(&line?)?;
        let (top, choice, confidence) = if let Some(m) = &model {
            let x = m.decide(&q.text, &q.candidates);
            (
                x.ranking.first().map(|v| v.label.clone()),
                x.choice,
                x.confidence,
            )
        } else {
            let candidates: Vec<_> = q
                .candidates
                .iter()
                .map(|(l, d)| Candidate::new(l, d))
                .collect();
            let x = dynamic_choice::decide(
                &q.text,
                &candidates,
                None,
                &DynamicChoiceOptions::default(),
            );
            (
                x.ranking.first().map(|v| v.label.clone()),
                x.choice,
                x.confidence,
            )
        };
        serde_json::to_writer(&mut stdout, &json!([top, choice, confidence]))?;
        writeln!(stdout)?;
    }
    Ok(())
}
