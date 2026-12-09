//! Research-only composition of source-bound logical and numeric hypotheses.
//! All branches replay against one validated Decisions inventory. No branch
//! may turn an unverified semantic interpretation into an authorized answer.
use super::*;
use crate::quantity::SymbolicOptionProof;
use crate::research_numeric_program::{
    execute_numeric, Instruction, NumericProgram, NumericRecord, NumericReplay, NumericResult,
};
use crate::research_proposition_program::{
    execute, source_token_ranges, LogicalState, ProgramCase, ProgramOutcome, SourceProgram,
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompositionalQuestion {
    request: DecisionsRequest,
    question_id: String,
    sources: Vec<SourceIdentity>,
    hypotheses: Vec<Hypothesis>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceIdentity {
    evidence_id: String,
    sha256: String,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hypothesis {
    mode: String,
    // When present, the theory must contain the entire active inventory.
    logical_sources: Vec<LogicalSource>,
    alternatives: Vec<Alternative>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LogicalSource {
    evidence_id: String,
    #[serde(default)]
    token_ranges: Vec<[usize; 2]>,
    #[serde(default)]
    program: Vec<String>,
    #[serde(default)]
    windows: Vec<LogicalWindow>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LogicalWindow {
    utf8_range: [usize; 2],
    sha256: String,
    token_ranges: Vec<[usize; 2]>,
    program: Vec<String>,
}
#[derive(Debug, Serialize)]
struct WindowOrigin {
    window_id: String,
    evidence_id: String,
    evidence_sha256: String,
    utf8_range: [usize; 2],
    window_sha256: String,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Alternative {
    description_sha256: String,
    expression: Expression,
}
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Expression {
    Logic {
        token_ranges: Vec<[usize; 2]>,
        program: Vec<String>,
    },
    Numeric {
        program: Vec<Instruction>,
    },
    And {
        children: Vec<Expression>,
    },
    Or {
        children: Vec<Expression>,
    },
    Not {
        child: Box<Expression>,
    },
}
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Trace {
    Logic {
        proof: Box<ProgramOutcome>,
    },
    Numeric {
        proof: Box<NumericReplay>,
    },
    ScopeLimited {
        proof: Box<NumericReplay>,
        reason: &'static str,
    },
    IndependentRecords {
        evidence_ids: Vec<String>,
        children: Vec<ExpressionOutcome>,
        scope_disagreement: bool,
    },
    Composite {
        operator: &'static str,
        children: Vec<ExpressionOutcome>,
        contributors: Vec<usize>,
    },
}
#[derive(Debug, Serialize)]
struct ExpressionOutcome {
    state: LogicalState,
    trace: Trace,
}
#[derive(Debug, Serialize)]
struct HypothesisOutcome {
    alternatives: Vec<ExpressionOutcome>,
    conditional_option: Option<usize>,
    window_origins: Vec<WindowOrigin>,
}
#[derive(Debug, Serialize)]
pub struct CompositionalReplay {
    hypotheses: Vec<HypothesisOutcome>,
    consensus_option: Option<usize>,
    consensus_status: &'static str,
    ordinal_score: Option<f64>,
    native_option: Option<usize>,
    native_agreement: bool,
    joint_scope_allowed: bool,
    semantic_verified: bool,
    action_authorized: bool,
}
const MAX_HYPOTHESES: usize = 4;
const MAX_NODES: usize = 16;

struct ReplayContext<'a> {
    mode: &'a str,
    premises: &'a [SourceProgram],
    records: &'a [NumericRecord],
    description: &'a str,
    digest: &'a str,
    record_scope: Option<usize>,
}
fn composite(operator: &'static str, children: Vec<ExpressionOutcome>) -> ExpressionOutcome {
    // Fail closed on contradictory theories and execution failures even
    // if another branch appears decisive. Never infer false from absence.
    let exceptional = [
        LogicalState::Inconsistent,
        LogicalState::BudgetExhausted,
        LogicalState::Unsupported,
    ];
    let mut contributors = Vec::new();
    let state = if let Some(error) = exceptional
        .into_iter()
        .find(|e| children.iter().any(|c| &c.state == e))
    {
        contributors.extend(
            children
                .iter()
                .enumerate()
                .filter_map(|(i, c)| (c.state == error).then_some(i)),
        );
        error
    } else {
        match operator {
            "not" => {
                contributors.push(0);
                match children[0].state {
                    LogicalState::True => LogicalState::False,
                    LogicalState::False => LogicalState::True,
                    _ => LogicalState::Unknown,
                }
            }
            "and" => {
                if let Some(i) = children.iter().position(|c| c.state == LogicalState::False) {
                    contributors.push(i);
                    LogicalState::False
                } else if children.iter().all(|c| c.state == LogicalState::True) {
                    contributors.extend(0..children.len());
                    LogicalState::True
                } else {
                    LogicalState::Unknown
                }
            }
            "or" => {
                if let Some(i) = children.iter().position(|c| c.state == LogicalState::True) {
                    contributors.push(i);
                    LogicalState::True
                } else if children.iter().all(|c| c.state == LogicalState::False) {
                    contributors.extend(0..children.len());
                    LogicalState::False
                } else {
                    LogicalState::Unknown
                }
            }
            _ => unreachable!(),
        }
    };
    ExpressionOutcome {
        state,
        trace: Trace::Composite {
            operator,
            children,
            contributors,
        },
    }
}
fn replay(
    expr: &Expression,
    context: &ReplayContext<'_>,
    remaining: &mut usize,
    depth: usize,
) -> Result<ExpressionOutcome> {
    anyhow::ensure!(*remaining > 0 && depth <= 5, "expression budget");
    *remaining -= 1;
    let mut id = "compiled_constraint".to_owned();
    while context.records.iter().any(|r| r.id == id) {
        id.push('_');
    }
    match expr {
        Expression::Logic {
            token_ranges,
            program,
        } => {
            anyhow::ensure!(
                !context.premises.is_empty()
                    && source_token_ranges(context.description) == *token_ranges,
                "missing theory or changed token ranges"
            );
            let proof = execute(&ProgramCase {
                premises: context.premises.to_vec(),
                claims: vec![SourceProgram {
                    id,
                    text: context.description.into(),
                    sha256: context.digest.into(),
                    program: program.clone(),
                }],
                mode: context.mode.into(),
                primitive: "noul".into(),
                score_anchors: vec![],
            })?;
            Ok(ExpressionOutcome {
                state: proof.states[0].clone(),
                trace: Trace::Logic {
                    proof: Box::new(proof),
                },
            })
        }
        Expression::Numeric { program } => {
            let mut records = context.records.to_vec();
            let n = records.len();
            records.push(NumericRecord {
                id,
                text: context.description.into(),
                sha256: context.digest.into(),
            });
            let proof = execute_numeric(&NumericProgram {
                records,
                program: program.clone(),
            })?;
            anyhow::ensure!(
                proof.final_source_spans.iter().any(|s| s.record < n),
                "numeric leaf lacks evidence dependency"
            );
            if let Some(selected) = context.record_scope {
                let used: BTreeSet<_> = proof
                    .final_source_spans
                    .iter()
                    .filter_map(|s| (s.record < n).then_some(s.record))
                    .collect();
                if used.len() != 1 || !used.contains(&selected) {
                    return Ok(ExpressionOutcome {
                        state: if used.len() > 1 {
                            LogicalState::Unsupported
                        } else {
                            LogicalState::Unknown
                        },
                        trace: Trace::ScopeLimited {
                            proof: Box::new(proof),
                            reason: if used.len() > 1 {
                                "joint_scope_required"
                            } else {
                                "not_bound_to_this_record"
                            },
                        },
                    });
                }
            }
            let NumericResult::Boolean { value } = proof.result else {
                bail!("numeric leaf is not a proposition")
            };
            Ok(ExpressionOutcome {
                state: if value {
                    LogicalState::True
                } else {
                    LogicalState::False
                },
                trace: Trace::Numeric {
                    proof: Box::new(proof),
                },
            })
        }
        Expression::And { children } | Expression::Or { children } => {
            anyhow::ensure!(
                (2..=8).contains(&children.len()),
                "invalid connective arity"
            );
            let results = children
                .iter()
                .map(|c| replay(c, context, remaining, depth + 1))
                .collect::<Result<Vec<_>>>()?;
            Ok(composite(
                if matches!(expr, Expression::And { .. }) {
                    "and"
                } else {
                    "or"
                },
                results,
            ))
        }
        Expression::Not { child } => Ok(composite(
            "not",
            vec![replay(child, context, remaining, depth + 1)?],
        )),
    }
}
fn option(kind: DecisionQuestionType, out: &[ExpressionOutcome]) -> Option<usize> {
    if kind == DecisionQuestionType::Noul {
        return match out.first()?.state {
            LogicalState::True => Some(0),
            LogicalState::False => Some(1),
            _ => None,
        };
    }
    let winners: Vec<_> = out
        .iter()
        .enumerate()
        .filter_map(|(i, c)| (c.state == LogicalState::True).then_some(i))
        .collect();
    if winners.len() == 1
        && out
            .iter()
            .enumerate()
            .all(|(i, c)| i == winners[0] || c.state == LogicalState::False)
    {
        Some(winners[0])
    } else {
        None
    }
}
#[derive(Debug, Serialize)]
pub struct CompilationSource {
    pub evidence_id: String,
    pub excerpt: String,
    pub sha256: String,
    pub token_ranges: Vec<[usize; 2]>,
}
#[derive(Debug, Serialize)]
pub struct CompilationAlternative {
    pub description: String,
    pub description_sha256: String,
    pub token_ranges: Vec<[usize; 2]>,
}
#[derive(Debug, Serialize)]
pub struct CompilationInventory {
    pub sources: Vec<CompilationSource>,
    pub alternatives: Vec<CompilationAlternative>,
    pub primitive: DecisionQuestionType,
    pub score_anchors: Vec<f64>,
    pub choice_labels: Vec<String>,
    pub joint_scope_allowed: bool,
}

struct PreparedCompilation {
    inventory: CompilationInventory,
    native_options: Vec<String>,
    shared: SharedBatchContext,
}
fn prepare(req: &DecisionsRequest, question_id: &str) -> Result<PreparedCompilation> {
    validate_decisions_request(req)?;
    anyhow::ensure!(
        req.reference_time.is_some()
            && req.state.is_none()
            && req.evidence.len() <= 16
            && req.evidence.iter().all(|r| r.supersedes.is_none()),
        "unsupported research request"
    );
    let q = req.questions.get(question_id).context("missing question")?;
    anyhow::ensure!(!inverse_option_intent(q, req), "inverse intent unsupported");
    let (descriptions, native_options, anchors, choice_labels) = match q.question_type {
        DecisionQuestionType::Noul => {
            let p = q.proposition.as_ref().context("missing proposition")?;
            (
                vec![p.clone()],
                event_noul_alternatives(p).to_vec(),
                vec![],
                vec![],
            )
        }
        DecisionQuestionType::Choice => {
            let candidates =
                parse_choice_candidates(q.criteria.as_ref().context("missing criteria")?)?;
            let labels = candidates.iter().map(|c| c.label.clone()).collect();
            let opts: Vec<_> = candidates.into_iter().map(|c| c.description).collect();
            (opts.clone(), opts, vec![], labels)
        }
        DecisionQuestionType::Score => {
            let rubric = parse_rubric(q.criteria.as_ref().context("missing criteria")?)?;
            let anchors = (0..rubric.levels.len())
                .map(|i| rubric.level_scale_value(i))
                .collect();
            let opts: Vec<_> = rubric.levels.into_iter().map(|l| l.description).collect();
            (opts.clone(), opts, anchors, vec![])
        }
    };
    anyhow::ensure!(
        !descriptions.is_empty() && descriptions.len() <= 10,
        "alternative budget"
    );
    let shared = prepare_shared_context(
        req,
        DecisionExecutionProfile::Fast,
        &DecisionsEvalContext::default(),
    );
    let items: Vec<_> = shared.active.iter().map(|r| &r.item).collect();
    anyhow::ensure!(!items.is_empty(), "empty active inventory");
    let joint_scope_allowed =
        items.len() == 1 || strict_option_joint_scope(&items, req.reference_time.as_deref());
    anyhow::ensure!(
        shared
            .active
            .iter()
            .all(|r| !r.injection_detected && r.clean_excerpt == r.item.excerpt.trim()),
        "incomplete or altered inventory"
    );
    let sources = shared
        .active
        .iter()
        .map(|r| CompilationSource {
            evidence_id: r.item.id.clone(),
            excerpt: r.item.excerpt.clone(),
            sha256: sha256_hex(r.item.excerpt.as_bytes()),
            token_ranges: source_token_ranges(&r.item.excerpt),
        })
        .collect();
    let alternatives = descriptions
        .into_iter()
        .map(|description| CompilationAlternative {
            description_sha256: sha256_hex(description.as_bytes()),
            token_ranges: source_token_ranges(&description),
            description,
        })
        .collect();
    Ok(PreparedCompilation {
        inventory: CompilationInventory {
            sources,
            alternatives,
            primitive: q.question_type,
            score_anchors: anchors,
            choice_labels,
            joint_scope_allowed,
        },
        native_options,
        shared,
    })
}
pub fn prepare_compositional_inventory(
    req: &DecisionsRequest,
    question_id: &str,
) -> Result<CompilationInventory> {
    Ok(prepare(req, question_id)?.inventory)
}

/// Native learned quantitative hypotheses from raw Decisions requests. No
/// annotations or caller-supplied programs enter generation. The learned
/// verifier ranks proposals, while replay checks exact computation and scope.
/// This research interface never replaces the authorized answer.
#[derive(Debug, Serialize)]
pub struct NativeCompositionReport {
    pub inventory: CompilationInventory,
    pub alternatives: Vec<NativeAlternativeReport>,
    pub conditional_replay: Option<CompositionalReplay>,
    pub semantic_verified: bool,
    pub action_authorized: bool,
}
#[derive(Debug, Serialize)]
pub struct NativeAlternativeReport {
    pub description_sha256: String,
    pub candidates: Vec<crate::research_native_program::ExecutedCandidate>,
    pub selected_index: Option<usize>,
    pub error: Option<String>,
}
pub fn compile_native_compositional_question(
    req: &DecisionsRequest,
    question_id: &str,
    graph: &crate::research_native_graph::NativeGraph,
    model: &crate::research_native_program::NativeProgramModel,
) -> Result<NativeCompositionReport> {
    let inventory = prepare_compositional_inventory(req, question_id)?;
    let records: Vec<_> = inventory
        .sources
        .iter()
        .map(|s| NumericRecord {
            id: s.evidence_id.clone(),
            text: s.excerpt.clone(),
            sha256: s.sha256.clone(),
        })
        .collect();
    anyhow::ensure!(
        !records.iter().any(|r| r.id == "question"),
        "reserved research question identifier"
    );
    let mut reports = Vec::new();
    let mut alternatives = Vec::new();
    for alt in &inventory.alternatives {
        let mut input = records.clone();
        input.push(NumericRecord {
            id: "question".into(),
            text: alt.description.clone(),
            sha256: alt.description_sha256.clone(),
        });
        let mut report = NativeAlternativeReport {
            description_sha256: alt.description_sha256.clone(),
            candidates: vec![],
            selected_index: None,
            error: None,
        };
        match model.propose(graph, &input, &alt.description) {
            Ok(proposals) => {
                report.candidates = model.execute_candidates(&input, proposals);
                // Structural admission only. Reject dead instructions and
                // question-only computations. Do not inspect truth to select.
                report.selected_index = report.candidates.iter().position(|c| {
                    matches!(c.replay.result, NumericResult::Boolean { .. })
                        && c.replay
                            .final_source_spans
                            .iter()
                            .any(|s| s.record < records.len())
                        && c.replay.used_steps.len() == c.proposal.program.len()
                        && (inventory.joint_scope_allowed
                            || c.replay
                                .final_source_spans
                                .iter()
                                .filter_map(|s| (s.record < records.len()).then_some(s.record))
                                .collect::<BTreeSet<_>>()
                                .len()
                                == 1)
                });
                if let Some(i) = report.selected_index {
                    alternatives.push(Alternative {
                        description_sha256: alt.description_sha256.clone(),
                        expression: Expression::Numeric {
                            program: report.candidates[i].proposal.program.clone(),
                        },
                    });
                }
            }
            Err(e) => report.error = Some(e.to_string()),
        }
        reports.push(report);
    }
    let conditional_replay = if alternatives.len() == inventory.alternatives.len() {
        let input = CompositionalQuestion {
            request: req.clone(),
            question_id: question_id.to_owned(),
            sources: inventory
                .sources
                .iter()
                .map(|s| SourceIdentity {
                    evidence_id: s.evidence_id.clone(),
                    sha256: s.sha256.clone(),
                })
                .collect(),
            hypotheses: vec![Hypothesis {
                mode: "source".into(),
                logical_sources: vec![],
                alternatives,
            }],
        };
        Some(replay_compositional_question(&input)?)
    } else {
        None
    };
    Ok(NativeCompositionReport {
        inventory,
        alternatives: reports,
        conditional_replay,
        semantic_verified: false,
        action_authorized: false,
    })
}
/// Complete-coverage windows: never silently truncate a record or omit a
/// sentence. Byte offsets are relative to the original evidence.
fn native_logic_windows(text: &str) -> Result<Vec<[usize; 2]>> {
    native_logic_windows_with_limit(text, 64)
}
fn native_logic_windows_with_limit(text: &str, max_tokens: usize) -> Result<Vec<[usize; 2]>> {
    let ranges = source_token_ranges(text);
    anyhow::ensure!(!ranges.is_empty(), "empty logic source");
    if ranges.len() <= max_tokens {
        return Ok(vec![[0, text.len()]]);
    }
    let mut start = 0;
    let mut cursor = 0;
    let mut windows = Vec::new();
    while cursor < ranges.len() {
        let limit = (cursor + max_tokens).min(ranges.len());
        let end_token = if limit == ranges.len() {
            limit
        } else {
            (cursor + 1..=limit)
                .rev()
                .find(|&i| {
                    let [a, b] = ranges[i - 1];
                    matches!(&text[a..b], "." | "!" | "?")
                        && text[b..ranges[i][0]].chars().any(char::is_whitespace)
                })
                .context("no complete sentence boundary within token budget")?
        };
        let end = if end_token == ranges.len() {
            text.len()
        } else {
            ranges[end_token][0]
        };
        windows.push([start, end]);
        start = end;
        cursor = end_token;
        anyhow::ensure!(windows.len() <= 16, "window budget");
    }
    Ok(windows)
}

#[derive(Debug, Serialize)]
pub struct NativeLogicWindowReport {
    pub evidence_id: Option<String>,
    pub utf8_range: [usize; 2],
    pub sha256: String,
    pub candidates: Vec<crate::research_native_logic::LogicProposal>,
}

#[derive(Debug, Serialize)]
pub struct NativeLogicReport {
    pub inventory: CompilationInventory,
    pub windows: Vec<NativeLogicWindowReport>,
    pub complete_hypotheses: Vec<Vec<usize>>,
    pub linked_partitions: Vec<Option<crate::research_native_linker::LinkedPrograms>>,
    pub conditional_replay: Option<CompositionalReplay>,
    pub semantic_verified: bool,
    pub action_authorized: bool,
}

/// Decode the entire active inventory and every alternative, retaining a
/// bounded beam of complete interpretations ranked before proof execution.
/// A formally inconsistent or unsupported interpretation is never discarded
/// to obtain an artificial consensus. No caller provides logical programs.
pub fn compile_native_logic_question(
    req: &DecisionsRequest,
    question_id: &str,
    graph: &crate::research_native_graph::NativeGraph,
    model: &crate::research_native_logic::NativeLogicModel,
) -> Result<NativeLogicReport> {
    compile_native_linked_logic_question(req, question_id, graph, model, None)
}

/// Retain both the literal-symbol and learned-identity interpretation of
/// each selected complete program. The linker is never allowed to erase
/// disagreement or become an authority on its own.
pub fn compile_native_linked_logic_question(
    req: &DecisionsRequest,
    question_id: &str,
    graph: &crate::research_native_graph::NativeGraph,
    model: &crate::research_native_logic::NativeLogicModel,
    linker: Option<&crate::research_native_linker::NativeSymbolLinker>,
) -> Result<NativeLogicReport> {
    compile_native_verified_logic_question(req, question_id, graph, model, linker, None)
}
pub fn compile_native_verified_logic_question(
    req: &DecisionsRequest,
    question_id: &str,
    graph: &crate::research_native_graph::NativeGraph,
    model: &crate::research_native_logic::NativeLogicModel,
    linker: Option<&crate::research_native_linker::NativeSymbolLinker>,
    verifier: Option<&crate::research_native_logic_verifier::NativeLogicVerifier>,
) -> Result<NativeLogicReport> {
    let inventory = prepare_compositional_inventory(req, question_id)?;
    let mut windows = Vec::new();
    let mut source_windows = Vec::new();
    for source in &inventory.sources {
        let start = windows.len();
        let ranges = if model.document_tree_enabled() {
            native_logic_windows_with_limit(&source.excerpt, 256)?
        } else {
            native_logic_windows(&source.excerpt)?
        };
        for range in ranges {
            let text = &source.excerpt[range[0]..range[1]];
            let candidates = model.decode_with_verifier(graph, text, verifier)?;
            windows.push(NativeLogicWindowReport {
                evidence_id: Some(source.evidence_id.clone()),
                utf8_range: range,
                sha256: sha256_hex(text.as_bytes()),
                candidates,
            });
        }
        source_windows.push(start..windows.len());
        anyhow::ensure!(windows.len() <= 16, "expanded theory budget");
    }
    let premises_count = windows.len();
    for alt in &inventory.alternatives {
        windows.push(NativeLogicWindowReport {
            evidence_id: None,
            utf8_range: [0, alt.description.len()],
            sha256: alt.description_sha256.clone(),
            candidates: model.decode_with_verifier(graph, &alt.description, verifier)?,
        });
    }
    let mut beam = vec![(0.0f32, Vec::<usize>::new())];
    for window in &windows {
        let mut next = Vec::new();
        for (score, selection) in &beam {
            for (i, p) in window.candidates.iter().enumerate() {
                let mut chosen = selection.clone();
                chosen.push(i);
                next.push((score + p.score, chosen));
            }
        }
        next.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        next.truncate(if linker.is_some() {
            MAX_HYPOTHESES / 2
        } else {
            MAX_HYPOTHESES
        });
        beam = next;
    }
    let complete_hypotheses: Vec<_> = beam
        .into_iter()
        .flat_map(|(_, b)| {
            if linker.is_some() {
                vec![b.clone(), b]
            } else {
                vec![b]
            }
        })
        .collect();
    let mut hypotheses = Vec::new();
    let mut linked_partitions = Vec::new();
    for (h, chosen) in complete_hypotheses.iter().enumerate() {
        let linked = if h % 2 == 1 {
            linker
                .map(|l| {
                    let proposals: Vec<_> = windows
                        .iter()
                        .zip(chosen)
                        .map(|(w, i)| &w.candidates[*i])
                        .collect();
                    l.link(model, &proposals)
                })
                .transpose()?
        } else {
            None
        };
        let program = |i: usize| {
            linked.as_ref().map_or_else(
                || windows[i].candidates[chosen[i]].executable.clone(),
                |p| p.programs[i].clone(),
            )
        };
        let logical_sources = inventory
            .sources
            .iter()
            .zip(&source_windows)
            .map(|(source, indices)| {
                let logical_windows = indices
                    .clone()
                    .map(|i| {
                        let w = &windows[i];
                        let text = &source.excerpt[w.utf8_range[0]..w.utf8_range[1]];
                        LogicalWindow {
                            utf8_range: w.utf8_range,
                            sha256: w.sha256.clone(),
                            token_ranges: source_token_ranges(text),
                            program: program(i),
                        }
                    })
                    .collect();
                LogicalSource {
                    evidence_id: source.evidence_id.clone(),
                    token_ranges: vec![],
                    program: vec![],
                    windows: logical_windows,
                }
            })
            .collect();
        let alternatives = inventory
            .alternatives
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let j = premises_count + i;
                Alternative {
                    description_sha256: a.description_sha256.clone(),
                    expression: Expression::Logic {
                        token_ranges: a.token_ranges.clone(),
                        program: program(j),
                    },
                }
            })
            .collect();
        hypotheses.push(Hypothesis {
            mode: match (model.document_tree_enabled(), linked.is_some()) {
                (true, true) => "document_linked_source",
                (true, false) => "document_source",
                (false, true) => "linked_source",
                (false, false) => "source",
            }
            .into(),
            logical_sources,
            alternatives,
        });
        linked_partitions.push(linked);
    }
    let conditional_replay = if hypotheses.is_empty() {
        None
    } else {
        Some(replay_compositional_question(&CompositionalQuestion {
            request: req.clone(),
            question_id: question_id.into(),
            sources: inventory
                .sources
                .iter()
                .map(|s| SourceIdentity {
                    evidence_id: s.evidence_id.clone(),
                    sha256: s.sha256.clone(),
                })
                .collect(),
            hypotheses,
        })?)
    };
    Ok(NativeLogicReport {
        inventory,
        windows,
        complete_hypotheses,
        linked_partitions,
        conditional_replay,
        semantic_verified: false,
        action_authorized: false,
    })
}

pub fn replay_compositional_question(input: &CompositionalQuestion) -> Result<CompositionalReplay> {
    let req = &input.request;
    anyhow::ensure!(
        (1..=MAX_HYPOTHESES).contains(&input.hypotheses.len()),
        "hypothesis budget"
    );
    let PreparedCompilation {
        inventory,
        native_options,
        shared,
    } = prepare(req, &input.question_id)?;
    let q = req
        .questions
        .get(&input.question_id)
        .context("missing question")?;
    let anchors = inventory.score_anchors;
    let joint_scope_allowed = inventory.joint_scope_allowed;
    let descriptions: Vec<_> = inventory
        .alternatives
        .into_iter()
        .map(|a| a.description)
        .collect();
    anyhow::ensure!(
        inventory.sources.len() == input.sources.len(),
        "incomplete source inventory"
    );
    let mut ids = BTreeSet::new();
    let mut records = Vec::new();
    for source in &input.sources {
        let r = shared
            .active
            .iter()
            .find(|r| r.item.id == source.evidence_id)
            .context("excluded or missing source")?;
        anyhow::ensure!(
            ids.insert(&source.evidence_id)
                && sha256_hex(r.item.excerpt.as_bytes()) == source.sha256,
            "duplicate or modified source"
        );
        records.push(NumericRecord {
            id: r.item.id.clone(),
            text: r.item.excerpt.clone(),
            sha256: source.sha256.clone(),
        });
    }
    let mut outcomes = Vec::new();
    for hypothesis in &input.hypotheses {
        anyhow::ensure!(
            matches!(
                hypothesis.mode.as_str(),
                "source" | "linked_source" | "document_source" | "document_linked_source"
            ) && hypothesis.alternatives.len() == descriptions.len(),
            "invalid hypothesis inventory"
        );
        let mut premises = Vec::new();
        let mut window_origins = Vec::new();
        if !hypothesis.logical_sources.is_empty() {
            anyhow::ensure!(
                hypothesis.logical_sources.len() == records.len(),
                "incomplete theory"
            );
            let mut seen = BTreeSet::new();
            for source in &hypothesis.logical_sources {
                let r = records
                    .iter()
                    .find(|r| r.id == source.evidence_id)
                    .context("unknown theory record")?;
                anyhow::ensure!(seen.insert(&source.evidence_id), "duplicate theory binding");
                if source.windows.is_empty() {
                    anyhow::ensure!(
                        source_token_ranges(&r.text) == source.token_ranges
                            && !source.program.is_empty(),
                        "invalid theory binding"
                    );
                    premises.push(SourceProgram {
                        id: r.id.clone(),
                        text: r.text.clone(),
                        sha256: r.sha256.clone(),
                        program: source.program.clone(),
                    });
                    window_origins.push(WindowOrigin {
                        window_id: r.id.clone(),
                        evidence_id: r.id.clone(),
                        evidence_sha256: r.sha256.clone(),
                        utf8_range: [0, r.text.len()],
                        window_sha256: r.sha256.clone(),
                    });
                } else {
                    anyhow::ensure!(
                        source.program.is_empty()
                            && source.token_ranges.is_empty()
                            && source.windows.len() <= 16,
                        "mixed or oversized window inventory"
                    );
                    let mut cursor = 0;
                    for w in &source.windows {
                        let [start, end] = w.utf8_range;
                        anyhow::ensure!(
                            start == cursor && start < end,
                            "incomplete or overlapping window coverage"
                        );
                        let text = r.text.get(start..end).context("invalid window boundary")?;
                        anyhow::ensure!(
                            !text.trim().is_empty()
                                && sha256_hex(text.as_bytes()) == w.sha256
                                && source_token_ranges(text) == w.token_ranges
                                && !w.program.is_empty(),
                            "invalid window binding"
                        );
                        let mut id = format!("compiled_window_{}", premises.len());
                        while records.iter().any(|r| r.id == id)
                            || premises.iter().any(|p| p.id == id)
                        {
                            id.push('_');
                        }
                        premises.push(SourceProgram {
                            id: id.clone(),
                            text: text.into(),
                            sha256: w.sha256.clone(),
                            program: w.program.clone(),
                        });
                        window_origins.push(WindowOrigin {
                            window_id: id,
                            evidence_id: r.id.clone(),
                            evidence_sha256: r.sha256.clone(),
                            utf8_range: [start, end],
                            window_sha256: w.sha256.clone(),
                        });
                        cursor = end;
                    }
                    anyhow::ensure!(cursor == r.text.len(), "incomplete final window");
                }
                anyhow::ensure!(premises.len() <= 16, "expanded theory budget");
            }
        }
        let mut alternatives = Vec::new();
        let scopes: Vec<Option<usize>> = if joint_scope_allowed {
            vec![None]
        } else {
            (0..records.len()).map(Some).collect()
        };
        let mut independent_results = Vec::new();
        for scope in scopes {
            let local_premises: Vec<_> = premises
                .iter()
                .filter(|p| {
                    scope.is_none_or(|i| {
                        window_origins
                            .iter()
                            .any(|o| o.window_id == p.id && o.evidence_id == records[i].id)
                    })
                })
                .cloned()
                .collect();
            let mut remaining = MAX_NODES;
            let mut local_alternatives = Vec::new();
            for (description, alternative) in descriptions.iter().zip(&hypothesis.alternatives) {
                anyhow::ensure!(
                    sha256_hex(description.as_bytes()) == alternative.description_sha256,
                    "modified alternative"
                );
                local_alternatives.push(replay(
                    &alternative.expression,
                    &ReplayContext {
                        mode: &hypothesis.mode,
                        premises: &local_premises,
                        records: &records,
                        description,
                        digest: &alternative.description_sha256,
                        record_scope: scope,
                    },
                    &mut remaining,
                    0,
                )?);
            }
            if joint_scope_allowed {
                alternatives = local_alternatives;
            } else {
                independent_results.push(local_alternatives);
            }
        }
        let record_options: Vec<_> = independent_results
            .iter()
            .map(|r| option(q.question_type, r))
            .collect();
        if !joint_scope_allowed {
            for _ in 0..descriptions.len() {
                let children: Vec<_> = independent_results
                    .iter_mut()
                    .map(|r| r.remove(0))
                    .collect();
                let has_true = children.iter().any(|c| c.state == LogicalState::True);
                let has_false = children.iter().any(|c| c.state == LogicalState::False);
                // Disagreement between independently scoped records is not a
                // proven contradiction at a common instant.
                let disagreement = has_true && has_false;
                let state = [
                    LogicalState::Inconsistent,
                    LogicalState::BudgetExhausted,
                    LogicalState::Unsupported,
                ]
                .into_iter()
                .find(|e| children.iter().any(|c| c.state == *e))
                .unwrap_or(if disagreement {
                    LogicalState::Unknown
                } else if has_true {
                    LogicalState::True
                } else if has_false {
                    LogicalState::False
                } else {
                    LogicalState::Unknown
                });
                alternatives.push(ExpressionOutcome {
                    state,
                    trace: Trace::IndependentRecords {
                        evidence_ids: records.iter().map(|r| r.id.clone()).collect(),
                        children,
                        scope_disagreement: disagreement,
                    },
                });
            }
        }
        let conditional_option = option(q.question_type, &alternatives)
            .filter(|i| joint_scope_allowed || record_options.contains(&Some(*i)));
        outcomes.push(HypothesisOutcome {
            conditional_option,
            alternatives,
            window_origins,
        });
    }
    let first = outcomes[0].conditional_option;
    let consensus_option =
        first.filter(|i| outcomes.iter().all(|h| h.conditional_option == Some(*i)));
    let consensus_status = if consensus_option.is_some() {
        "conditional_agreement"
    } else if outcomes.iter().any(|h| {
        h.alternatives
            .iter()
            .any(|a| a.state == LogicalState::Inconsistent)
    }) {
        "inconsistent_hypothesis"
    } else if outcomes.iter().any(|h| h.conditional_option != first) {
        "hypothesis_disagreement"
    } else {
        "insufficient_conditional_proof"
    };
    let excerpts: Vec<_> = shared
        .active
        .iter()
        .map(|r| r.clean_excerpt.as_str())
        .collect();
    let native: Vec<_> = native_options.iter().map(String::as_str).collect();
    let native_option = if explicit_option_conflict_indices(&native, &shared, req, q).is_none() {
        match exact_option_proof(&excerpts, &native, &shared, req, q) {
            Some((SymbolicOptionProof::Unique(i), _)) => Some(i),
            _ => None,
        }
    } else {
        None
    };
    Ok(CompositionalReplay {
        hypotheses: outcomes,
        consensus_option,
        consensus_status,
        ordinal_score: if q.question_type == DecisionQuestionType::Score {
            consensus_option.map(|i| anchors[i])
        } else {
            None
        },
        native_option,
        native_agreement: consensus_option.is_some() && consensus_option == native_option,
        joint_scope_allowed,
        semantic_verified: false,
        action_authorized: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_windows_cover_utf8_without_truncation() {
        let text = format!(
            "  {}.  {}.  ",
            "Élio corre ".repeat(20),
            "Érica caminha ".repeat(20)
        );
        let windows = native_logic_windows(&text).unwrap();
        assert!(windows.len() > 1);
        assert_eq!(windows[0][0], 0);
        assert_eq!(windows.last().unwrap()[1], text.len());
        for pair in windows.windows(2) {
            assert_eq!(pair[0][1], pair[1][0]);
        }
        for [a, b] in windows {
            assert!(source_token_ranges(&text[a..b]).len() <= 64);
        }
        assert!(native_logic_windows(&"word ".repeat(65)).is_err());
    }
    #[test]
    fn independent_records_cannot_prove_a_joint_conjunction_without_validity() {
        let claim = "Pip runs and sleeps";
        let texts = ["Pip runs", "Pip sleeps"];
        let sources: Vec<_> = texts
            .iter()
            .enumerate()
            .map(|(i, t)| json!({"evidence_id":format!("e{i}"),"sha256":sha256_hex(t.as_bytes())}))
            .collect();
        let logical:Vec<_>=texts.iter().enumerate().map(|(i,t)|json!({"evidence_id":format!("e{i}"),"token_ranges":source_token_ranges(t),"program":["a1","p1","p0"]})).collect();
        let evidence:Vec<_>=texts.iter().enumerate().map(|(i,t)|json!({"id":format!("e{i}"),"excerpt":t,"subject_id":"pip","valid_until":"2027-01-01T00:00:00Z"})).collect();
        let mut p:CompositionalQuestion=serde_json::from_value(json!({
            "request":{"reference_time":"2026-01-01T00:00:00Z","subject":{"id":"pip"},"evidence":evidence,"questions":{"q":{"type":"noul","proposition":claim}}},
            "question_id":"q","sources":sources,
            "hypotheses":[{"mode":"source","logical_sources":logical,"alternatives":[{"description_sha256":sha256_hex(claim.as_bytes()),"expression":{"kind":"logic","token_ranges":source_token_ranges(claim),"program":["and","a1","p1","p0","a1","p3","p0"]}}]}]
        })).unwrap();
        let r = replay_compositional_question(&p).unwrap();
        assert!(!r.joint_scope_allowed);
        assert_eq!(r.consensus_option, None);
        for record in &mut p.request.evidence {
            record.valid_from = Some("2025-01-01T00:00:00Z".into());
        }
        let r = replay_compositional_question(&p).unwrap();
        assert!(r.joint_scope_allowed);
        assert_eq!(r.consensus_option, Some(0));
        assert!(!r.semantic_verified && !r.action_authorized);
    }
    fn fixture() -> CompositionalQuestion {
        let s = "Pip has 20 units";
        let q = "Pip has more than 15 units";
        serde_json::from_value(json!({
          "request":{"reference_time":"2026-01-01T00:00:00Z","subject":{"id":"pip"},"evidence":[{"id":"e","excerpt":s,"subject_id":"pip"}],"questions":{"q":{"type":"noul","proposition":q}}},
          "question_id":"q","sources":[{"evidence_id":"e","sha256":sha256_hex(s.as_bytes())}],
          "hypotheses":[{"mode":"source","logical_sources":[{"evidence_id":"e","token_ranges":source_token_ranges(s),"program":["a1","p1","p0"]}],
          "alternatives":[{"description_sha256":sha256_hex(q.as_bytes()),"expression":{"kind":"and","children":[{"kind":"logic","token_ranges":source_token_ranges(q),"program":["a1","p1","p0"]},{"kind":"numeric","program":[{"op":"greater","args":[{"kind":"source","record":0,"start":8,"end":10},{"kind":"source","record":1,"start":18,"end":20}]}]}]}}]}]
        })).unwrap()
    }
    #[test]
    fn hybrid_composition_binds_complete_sources_and_rejects_changed_inventory() {
        let mut p = fixture();
        let r = replay_compositional_question(&p).unwrap();
        assert_eq!(r.consensus_option, Some(0));
        assert!(!r.semantic_verified && !r.action_authorized);
        p.sources.clear();
        assert!(replay_compositional_question(&p).is_err());
    }
    #[test]
    fn missing_logical_fact_is_not_a_negative_numeric_conclusion() {
        let mut p = fixture();
        p.hypotheses[0].logical_sources[0].program = vec!["a1".into(), "p3".into(), "p0".into()];
        let r = replay_compositional_question(&p).unwrap();
        assert_eq!(r.consensus_option, None);
        assert_eq!(r.hypotheses[0].alternatives[0].state, LogicalState::Unknown);
    }
    #[test]
    fn window_origins_cover_original_bytes_and_reject_missing_ranges() {
        let mut p = fixture();
        let a = "Pip has 20 units. ";
        let b = "Mira sleeps.";
        let text = format!("{a}{b}");
        p.request.evidence[0].excerpt = text.clone();
        p.sources[0].sha256 = sha256_hex(text.as_bytes());
        let s = &mut p.hypotheses[0].logical_sources[0];
        s.program.clear();
        s.token_ranges.clear();
        s.windows = vec![
            LogicalWindow {
                utf8_range: [0, a.len()],
                sha256: sha256_hex(a.as_bytes()),
                token_ranges: source_token_ranges(a),
                program: vec!["a1".into(), "p1".into(), "p0".into()],
            },
            LogicalWindow {
                utf8_range: [a.len(), text.len()],
                sha256: sha256_hex(b.as_bytes()),
                token_ranges: source_token_ranges(b),
                program: vec!["a1".into(), "p1".into(), "p0".into()],
            },
        ];
        let result = replay_compositional_question(&p).unwrap();
        assert_eq!(result.consensus_option, Some(0));
        assert_eq!(result.hypotheses[0].window_origins.len(), 2);
        assert_eq!(
            result.hypotheses[0].window_origins[1].utf8_range,
            [a.len(), text.len()]
        );
        p.hypotheses[0].logical_sources[0].windows.pop();
        assert!(replay_compositional_question(&p).is_err());
    }
}
