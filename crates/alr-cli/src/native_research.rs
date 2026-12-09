//! Explicit, hash-bound, local research bundle. Never grants a capability
//! or changes the canonical answer. Production builds exclude this module.
use alr_models::decisions::{
    compile_native_compositional_question, compile_native_verified_logic_question, DecisionsRequest,
};
use alr_models::knowledge_artifact::sha256_hex;
use alr_models::research_native_graph::NativeGraph;
use alr_models::research_native_linker::NativeSymbolLinker;
use alr_models::research_native_logic::NativeLogicModel;
use alr_models::research_native_logic_verifier::NativeLogicVerifier;
use alr_models::research_native_numeric_template::NativeNumericTemplate;
use alr_models::research_native_program::NativeProgramModel;
use alr_models::research_native_tree_plan::NativeTreePlanner;
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::io::Read;
use std::path::{Component, Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Artifact {
    path: String,
    sha256: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bundle {
    schema: String,
    baseline_sha256: String,
    graph: Artifact,
    numeric: Artifact,
    #[serde(default)]
    numeric_template: Option<Artifact>,
    logic: Artifact,
    linker: Artifact,
    #[serde(default)]
    logic_verifier: Option<Artifact>,
    #[serde(default)]
    factored_logic_search: bool,
    #[serde(default)]
    tree_planner: Option<Artifact>,
    #[serde(default)]
    document_tree: bool,
}
fn bounded_read(path: &Path, max: u64) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    std::fs::File::open(path)?
        .take(max + 1)
        .read_to_end(&mut out)?;
    ensure!(out.len() as u64 <= max, "artifact size budget");
    Ok(out)
}
fn artifact(root: &Path, a: &Artifact, max: u64) -> Result<Vec<u8>> {
    let rel = Path::new(&a.path);
    ensure!(
        rel.components().all(|c| matches!(c, Component::Normal(_))) && !a.path.is_empty(),
        "invalid bundle-relative path"
    );
    let path = root.join(rel).canonicalize()?;
    ensure!(
        path.starts_with(root) && path.is_file(),
        "artifact outside bundle"
    );
    let bytes = bounded_read(&path, max)?;
    ensure!(sha256_hex(&bytes) == a.sha256, "artifact hash mismatch");
    Ok(bytes)
}
pub fn evaluate(
    path: &Path,
    expected: &str,
    baseline: &str,
    request: &DecisionsRequest,
) -> Result<Value> {
    let bytes = bounded_read(path, 64 * 1024)?;
    ensure!(sha256_hex(&bytes) == expected, "bundle hash mismatch");
    let bundle: Bundle = serde_json::from_slice(&bytes)?;
    ensure!(
        bundle.schema == "ALR-NATIVE-COMPOSITION-1" && bundle.baseline_sha256 == baseline,
        "bundle baseline mismatch"
    );
    let root = path
        .canonicalize()?
        .parent()
        .context("bundle directory")?
        .to_path_buf();
    let graph = NativeGraph::load(
        &artifact(&root, &bundle.graph, 64 * 1024 * 1024)?,
        &bundle.graph.sha256,
    )?;
    let numeric = NativeProgramModel::load(
        &artifact(&root, &bundle.numeric, 16 * 1024 * 1024)?,
        &bundle.numeric.sha256,
        &bundle.graph.sha256,
    )?;
    let numeric = if let Some(a) = &bundle.numeric_template {
        numeric.with_template_planner(NativeNumericTemplate::load(
            &artifact(&root, a, 16 * 1024 * 1024)?,
            &a.sha256,
            &bundle.graph.sha256,
        )?)?
    } else {
        numeric
    };
    let logic = NativeLogicModel::load(
        &artifact(&root, &bundle.logic, 16 * 1024 * 1024)?,
        &bundle.logic.sha256,
        &bundle.graph.sha256,
    )?;
    let linker = NativeSymbolLinker::load(
        &artifact(&root, &bundle.linker, 4 * 1024 * 1024)?,
        &bundle.linker.sha256,
        &bundle.logic.sha256,
    )?;
    let verifier = bundle
        .logic_verifier
        .as_ref()
        .map(|a| {
            NativeLogicVerifier::load(
                &artifact(&root, a, 16 * 1024 * 1024)?,
                &a.sha256,
                &bundle.logic.sha256,
            )
        })
        .transpose()?;
    ensure!(
        !bundle.factored_logic_search || verifier.is_some(),
        "factored search requires complete verifier"
    );
    let logic = if bundle.factored_logic_search {
        logic.with_factored_search()
    } else {
        logic
    };
    let logic = if let Some(a) = &bundle.tree_planner {
        ensure!(
            !bundle.factored_logic_search && verifier.is_none(),
            "tree planner supplies its own complete-tree scoring"
        );
        logic.with_tree_planner(NativeTreePlanner::load(
            &artifact(&root, a, 16 * 1024 * 1024)?,
            &a.sha256,
            &bundle.logic.sha256,
            &bundle.graph.sha256,
        )?)?
    } else {
        logic
    };
    let mut reports = Map::new();
    let logic = if bundle.document_tree {
        logic.with_document_tree()?
    } else {
        logic
    };
    for id in request.questions.keys() {
        let arithmetic = match compile_native_compositional_question(request, id, &graph, &numeric)
        {
            Ok(v) => serde_json::to_value(v)?,
            Err(e) => {
                json!({"status":"unsupported","error":e.to_string(),"semantic_verified":false,"action_authorized":false})
            }
        };
        let logical = match compile_native_verified_logic_question(
            request,
            id,
            &graph,
            &logic,
            Some(&linker),
            verifier.as_ref(),
        ) {
            Ok(v) => serde_json::to_value(v)?,
            Err(e) => {
                json!({"status":"unsupported","error":e.to_string(),"semantic_verified":false,"action_authorized":false})
            }
        };
        let a = arithmetic["conditional_replay"]["consensus_option"].as_u64();
        let l = logical["conditional_replay"]["consensus_option"].as_u64();
        let agreement = a.filter(|v| Some(*v) == l);
        reports.insert(id.clone(),json!({"numeric":arithmetic,"logic":logical,"conditional_cross_compiler_agreement":agreement,"semantic_verified":false,"action_authorized":false}));
    }
    Ok(
        json!({"schema":"ALR-NATIVE-COMPOSITION-1","bundle_sha256":expected,"baseline_sha256":baseline,
        "graph_sha256":bundle.graph.sha256,"numeric_sha256":bundle.numeric.sha256,"logic_sha256":bundle.logic.sha256,"linker_sha256":bundle.linker.sha256,
        "numeric_template_sha256":bundle.numeric_template.as_ref().map(|a|&a.sha256),
        "logic_verifier_sha256":bundle.logic_verifier.as_ref().map(|a|&a.sha256),
        "factored_logic_search":bundle.factored_logic_search,
        "tree_planner_sha256":bundle.tree_planner.as_ref().map(|a|&a.sha256),
        "document_tree":bundle.document_tree,
        "reports":reports,"semantic_verified":false,"action_authorized":false,"production_override":false}),
    )
}
