//! Offline research filter. Read one query/set per JSON line from stdin and return
//! canonical lexical and frozen semantic features. No server or dataset access.
use alr_models::dynamic_choice::{decide, Candidate, DynamicChoiceOptions};
use alr_models::knowledge_artifact::sha256_hex;
use alr_models::semantic_compiler::{extract_text_features, SemanticCompilerModel};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::io::{self, BufRead, Write};

#[derive(Deserialize)]
struct Request {
    q: String,
    c: Vec<(String, String)>,
}

fn main() -> anyhow::Result<()> {
    let raw = std::fs::read("models/frozen/v9.0/candidates/v9_r4_dim64.alrsr1")?;
    anyhow::ensure!(
        sha256_hex(&raw) == "5578cfba4781d5ba6a0216f4c18370f102a988a1e2de4ead4df304b8a3482ae5",
        "frozen R4 digest mismatch"
    );
    let model = SemanticCompilerModel::from_bytes(&raw)?;
    let mut out = io::BufWriter::new(io::stdout().lock());
    let opts = DynamicChoiceOptions::default();
    for line in io::stdin().lock().lines() {
        let r: Request = serde_json::from_str(&line?)?;
        let c: Vec<_> = r.c.iter().map(|(id, d)| Candidate::new(id, d)).collect();
        let lex = decide(&r.q, &c, None, &opts);
        let sem = model.decide(&r.q, &r.c);
        let q = extract_text_features(&r.q);
        let lex_map: HashMap<_, _> = lex.ranking.iter().map(|x| (&x.label, x)).collect();
        let sem_map: HashMap<_, _> = sem.ranking.iter().map(|x| (&x.label, x)).collect();
        let pairs: Vec<_> =
            r.c.iter()
                .map(|(id, _)| {
                    let a = lex_map[id];
                    let b = sem_map[id];
                    (
                        a.alignment,
                        a.matched.len(),
                        b.raw_logit,
                        b.compatibility_prob,
                        &b.features,
                        &b.description_sha256,
                    )
                })
                .collect();
        serde_json::to_writer(
            &mut out,
            &json!({
                "x": pairs,
                "r0": [lex.ranking.first().map(|x| &x.label), lex.choice, lex.confidence, lex.margin],
                "r4": [sem.ranking.first().map(|x| &x.label), sem.choice, sem.confidence, sem.margin],
                "q": [q.raw_units.len(), q.is_cmd_negated as usize, q.is_outcome_neg as usize, q.is_quoted_or_hypothetical as usize, q.has_clause_negation as usize],
                "duplicate": !lex.duplicate_descriptions.is_empty(), "reason": sem.reason
            }),
        )?;
        out.write_all(b"\n")?;
    }
    out.flush()?;
    Ok(())
}
