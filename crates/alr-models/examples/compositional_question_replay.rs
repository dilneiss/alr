//! Run bounded, typed research hypotheses through the canonical request.
use alr_models::decisions::{
    prepare_compositional_inventory, replay_compositional_question, CompositionalQuestion,
    DecisionsRequest,
};
use serde::Deserialize;
use std::io::{self, BufRead, Read, Write};
fn main() -> anyhow::Result<()> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct PrepareInput {
        request: DecisionsRequest,
        question_id: String,
    }
    let args: Vec<_> = std::env::args().skip(1).collect();
    anyhow::ensure!(
        args.is_empty() || args == ["--prepare"],
        "unsupported arguments"
    );
    let prepare = !args.is_empty();
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    loop {
        let mut line = String::new();
        let n = (&mut input).take(1_000_001).read_line(&mut line)?;
        if n == 0 {
            break;
        }
        anyhow::ensure!(n <= 1_000_000, "oversized frame");
        let result = if prepare {
            match serde_json::from_str::<PrepareInput>(&line) {
                Ok(p) => match prepare_compositional_inventory(&p.request, &p.question_id) {
                    Ok(r) => serde_json::to_value(r)?,
                    Err(e) => {
                        serde_json::json!({"status":"invalid_inventory","error":e.to_string()})
                    }
                },
                Err(e) => serde_json::json!({"status":"invalid_input","error":e.to_string()}),
            }
        } else {
            match serde_json::from_str::<CompositionalQuestion>(&line) {
                Ok(p) => match replay_compositional_question(&p) {
                    Ok(r) => serde_json::to_value(r)?,
                    Err(e) => {
                        serde_json::json!({"status":"invalid_proposal","error":e.to_string(),"semantic_verified":false,"action_authorized":false})
                    }
                },
                Err(e) => {
                    serde_json::json!({"status":"invalid_input","error":e.to_string(),"semantic_verified":false,"action_authorized":false})
                }
            }
        };
        serde_json::to_writer(&mut output, &result)?;
        writeln!(output)?;
        output.flush()?;
    }
    Ok(())
}
