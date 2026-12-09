//! Raw native inference and optional frozen-beam comparison.
use alr_models::decisions::{compile_native_compositional_question, DecisionsRequest};
use alr_models::research_native_graph::NativeGraph;
use alr_models::research_native_numeric_template::NativeNumericTemplate;
use alr_models::research_native_program::NativeProgramModel;
use alr_models::research_numeric_program::{Instruction, NumericRecord};
use anyhow::Result;
use serde::Deserialize;
use serde_json::json;
use std::io::{self, BufRead, Read, Write};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Input {
    Features {
        records: Vec<NumericRecord>,
        question: String,
    },
    Raw {
        records: Vec<NumericRecord>,
        question: String,
        #[serde(default)]
        programs: Vec<Vec<Instruction>>,
    },
    Decisions {
        request: Box<DecisionsRequest>,
        question_id: String,
    },
}
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    anyhow::ensure!(
        args.len() == 4 || args.len() == 6,
        "expected graph path/hash and verifier path/hash, optional template path/hash"
    );
    let graph = NativeGraph::load(&std::fs::read(&args[0])?, &args[1])?;
    let model = NativeProgramModel::load(&std::fs::read(&args[2])?, &args[3], &args[1])?;
    let model = if args.len() == 6 {
        model.with_template_planner(NativeNumericTemplate::load(
            &std::fs::read(&args[4])?,
            &args[5],
            &args[1],
        )?)?
    } else {
        model
    };
    let mut input = io::stdin().lock();
    let mut out = io::stdout().lock();
    loop {
        let mut line = String::new();
        let count = (&mut input).take(2_000_001).read_line(&mut line)?;
        if count == 0 {
            break;
        }
        anyhow::ensure!(count <= 2_000_000, "frame budget");
        let result = (|| -> Result<serde_json::Value> {
            Ok(match serde_json::from_str::<Input>(&line)? {
                Input::Features { records, question } => {
                    json!({"features":model.features(&graph,&records,&question)?,"semantic_verified":false,"action_authorized":false})
                }
                Input::Raw {
                    records,
                    question,
                    programs,
                } => {
                    let proposals = if programs.is_empty() {
                        model.propose(&graph, &records, &question)?
                    } else {
                        model.rank_programs(&graph, &records, &question, &programs)?
                    };
                    json!({"status":"conditional_programs","candidates":model.execute_candidates(&records,proposals),"semantic_verified":false,"action_authorized":false})
                }
                Input::Decisions {
                    request,
                    question_id,
                } => serde_json::to_value(compile_native_compositional_question(
                    &request,
                    &question_id,
                    &graph,
                    &model,
                )?)?,
            })
        })();
        let result=result.unwrap_or_else(|e|json!({"status":"unsupported","error":e.to_string(),"semantic_verified":false,"action_authorized":false}));
        serde_json::to_writer(&mut out, &result)?;
        writeln!(out)?;
        out.flush()?;
    }
    Ok(())
}
