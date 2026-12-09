//! Native logical compilation from raw text and canonical Decisions.
use alr_models::decisions::{compile_native_verified_logic_question, DecisionsRequest};
use alr_models::research_native_graph::NativeGraph;
use alr_models::research_native_linker::NativeSymbolLinker;
use alr_models::research_native_logic::NativeLogicModel;
use alr_models::research_native_logic_verifier::NativeLogicVerifier;
use alr_models::research_native_tree_plan::NativeTreePlanner;
use anyhow::Result;
use serde::Deserialize;
use serde_json::json;
use std::io::{self, BufRead, Read, Write};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Input {
    Raw {
        text: String,
    },
    Decisions {
        request: Box<DecisionsRequest>,
        question_id: String,
    },
}
fn main() -> Result<()> {
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    let document_tree = args.last().is_some_and(|x| x == "--document-tree");
    if document_tree {
        args.pop();
    }
    let planner = if args.len() >= 3 && args[args.len() - 3] == "--tree-planner" {
        let tail = args.split_off(args.len() - 3);
        Some((tail[1].clone(), tail[2].clone()))
    } else {
        None
    };
    let factored = args.last().is_some_and(|x| x == "--factored-search");
    if factored {
        args.pop();
    }
    anyhow::ensure!(
        matches!(args.len(), 4 | 6 | 8),
        "expected graph path/hash, logic path/hash, optional linker and verifier path/hash"
    );
    let graph = NativeGraph::load(&std::fs::read(&args[0])?, &args[1])?;
    anyhow::ensure!(
        !factored || args.len() == 8,
        "factored search requires complete verifier"
    );
    let model = NativeLogicModel::load(&std::fs::read(&args[2])?, &args[3], &args[1])?;
    let model = if factored {
        model.with_factored_search()
    } else {
        model
    };
    let model = if let Some((path, sha)) = planner {
        anyhow::ensure!(
            !factored && args.len() != 8,
            "tree planner supplies its own complete-tree scoring"
        );
        model.with_tree_planner(NativeTreePlanner::load(
            &std::fs::read(path)?,
            &sha,
            &args[3],
            &args[1],
        )?)?
    } else {
        model
    };
    let linker = if args.len() >= 6 {
        Some(NativeSymbolLinker::load(
            &std::fs::read(&args[4])?,
            &args[5],
            &args[3],
        )?)
    } else {
        None
    };
    let model = if document_tree {
        model.with_document_tree()?
    } else {
        model
    };
    let verifier = if args.len() == 8 {
        Some(NativeLogicVerifier::load(
            &std::fs::read(&args[6])?,
            &args[7],
            &args[3],
        )?)
    } else {
        None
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
        let result=(|| -> Result<serde_json::Value> {
            Ok(match serde_json::from_str::<Input>(&line)? {
                Input::Raw{text}=>json!({"candidates":model.decode_with_verifier(&graph,&text,verifier.as_ref())?,"semantic_verified":false,"action_authorized":false}),
                Input::Decisions{request,question_id}=>serde_json::to_value(compile_native_verified_logic_question(&request,&question_id,&graph,&model,linker.as_ref(),verifier.as_ref())?)?,
            })
        })().unwrap_or_else(|e|json!({"status":"unsupported","error":e.to_string(),"semantic_verified":false,"action_authorized":false}));
        serde_json::to_writer(&mut out, &result)?;
        writeln!(out)?;
        out.flush()?;
    }
    Ok(())
}
