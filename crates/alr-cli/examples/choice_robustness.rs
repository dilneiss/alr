//! Read-only Choice stress test. Run with cargo run -p alr-cli --no-default-features --example choice_robustness
//! Dev by default. Pass --include-validation explicitly for a secondary evaluation.
use alr_cli::kit_split::load_catalog_bytes;
use alr_cli::kit_split_v2::Partition;
use alr_models::jev_playground::{JevAnswerOutput, JevDecisionRequest, JevTypedJudgeEngine};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn predict(
    engine: &JevTypedJudgeEngine,
    req: &JevDecisionRequest,
    id: &str,
) -> (String, f32, bool) {
    let (out, _) = engine.evaluate_with_trace(req).expect("request failed");
    let JevAnswerOutput::Choice {
        choice,
        confidence,
        probabilities,
    } = &out.answers[id]
    else {
        panic!("not Choice")
    };
    let top = probabilities
        .values()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    (
        choice.clone(),
        *confidence,
        probabilities.values().filter(|&&p| p == top).count() > 1,
    )
}

// Keep each description intact and reverse the lexical order of the opaque IDs.
// Skip questions with explicit label references to avoid changing their meaning.
fn audit(engine: &JevTypedJudgeEngine) {
    let (_, catalog) = load_catalog_bytes().unwrap();
    let mut partitions = vec![Partition::Dev];
    if std::env::var_os("ALR_CHOICE_DEV_ONLY").is_none()
        && std::env::args().any(|arg| arg == "--include-validation")
    {
        partitions.push(Partition::Validation);
    }
    for partition in partitions {
        let mut counts = BTreeMap::new();
        let mut tied_apps = BTreeMap::new();
        let mut app_accuracy: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
        for app in catalog
            .apps
            .iter()
            .filter(|a| a.modelo && partition.includes(&a.id))
        {
            for (case_index, case) in app.casos.iter().enumerate() {
                let req = &case.request;
                for (id, q) in &req.questions {
                    if q.r#type != "choice" || !case.esperado.contains_key(id) {
                        continue;
                    }
                    let (winner, confidence, rounded) = predict(engine, req, id);
                    let state = req.state.as_text();
                    let detail = engine.choice_scores(&state, q).unwrap();
                    let scores = detail.scores;
                    let max = scores.values().copied().fold(f32::NEG_INFINITY, f32::max);
                    assert_eq!(scores[&winner], max, "score/decision mismatch {}", app.id);
                    let exact = scores.values().filter(|&&s| s == max).count() > 1;
                    let mut count = |name| *counts.entry(name).or_insert(0usize) += 1;
                    count("total");
                    let expected = case.esperado.get(id);
                    let strict_correct = expected.and_then(Value::as_str) == Some(winner.as_str());
                    count(if strict_correct {
                        "strict_correct"
                    } else {
                        "strict_incorrect"
                    });
                    if matches!(expected, Some(Value::String(_))) && !strict_correct {
                        count("single_label_incorrect");
                    }
                    let accepts = |candidate: &str| match expected {
                        Some(Value::String(label)) => label == candidate,
                        Some(Value::Array(labels)) => {
                            labels.iter().any(|label| label.as_str() == Some(candidate))
                        }
                        _ => false,
                    };
                    let acceptable = accepts(&winner);
                    // A hit survives arbitrary tie-breaking only if every leader is valid.
                    let robust = acceptable
                        && (!exact
                            || scores
                                .iter()
                                .all(|(label, &score)| score != max || accepts(label)));
                    if robust {
                        count("all_leaders_acceptable");
                    }
                    if confidence >= 0.8 {
                        count("high_confidence");
                        if !robust {
                            count("high_confidence_at_risk");
                        }
                    }
                    let item = app_accuracy.entry(app.id.clone()).or_default();
                    item.0 += 1;
                    item.1 += usize::from(acceptable);
                    item.2 += usize::from(strict_correct);
                    count(if acceptable {
                        "acceptable_set_correct"
                    } else {
                        "outside_acceptable_set"
                    });
                    if !acceptable {
                        println!(
                            "incorrect split={} app={} case={case_index} question={id} confidence={confidence:.4}",
                            partition.as_str(),
                            app.id
                        );
                    }
                    if rounded {
                        count("published_tie");
                    }
                    if exact {
                        count("exact_tie");
                        *tied_apps.entry(&app.id).or_insert(0usize) += 1;
                        if !robust {
                            count("tie_with_invalid_leader");
                        }
                        println!(
                            "tie split={} app={} case={case_index} question={id} confidence={confidence:.4} robust={robust}",
                            partition.as_str(),
                            app.id
                        );
                    }
                    let options = q.criteria.as_ref().unwrap().as_object().unwrap();
                    let mut reversed = req.clone();
                    reversed.questions.get_mut(id).unwrap().criteria = Some(Value::Object(
                        options
                            .iter()
                            .rev()
                            .map(|(k, v)| (k.clone(), v.clone()))
                            .collect(),
                    ));
                    let reversed_options = reversed.questions[id]
                        .criteria
                        .as_ref()
                        .unwrap()
                        .as_object()
                        .unwrap();
                    if options.keys().ne(reversed_options.keys()) {
                        count("order_preserved_by_parser");
                    } else {
                        count("order_canonicalized");
                    }
                    if predict(engine, &reversed, id).0 != winner {
                        count("order_changed");
                    }
                    let text = format!(
                        "{} {} {}",
                        state,
                        q.instructions.as_deref().unwrap_or_default(),
                        q.proposition.as_deref().unwrap_or_default()
                    )
                    .to_lowercase();
                    if options.keys().any(|key| text.contains(&key.to_lowercase())) {
                        count("skipped_reference");
                        continue;
                    }
                    let mut renamed = serde_json::Map::new();
                    let mut back = BTreeMap::new();
                    let sorted: BTreeMap<_, _> = options.iter().collect();
                    for (i, (key, desc)) in sorted.into_iter().rev().enumerate() {
                        let alias = format!("opt{i:04}");
                        back.insert(alias.clone(), key.clone());
                        renamed.insert(alias, desc.clone());
                    }
                    reversed.questions.get_mut(id).unwrap().criteria = Some(Value::Object(renamed));
                    count("renamed");
                    let mapped = &back[&predict(engine, &reversed, id).0];
                    if mapped != &winner {
                        println!("renamed change {} case={case_index} {id} tied={exact} {winner} -> {mapped}", app.id);
                        count(if exact {
                            "changed_tie"
                        } else {
                            "changed_unique"
                        });
                    }
                }
            }
        }
        let item_accuracy: BTreeMap<_, _> = app_accuracy
            .into_iter()
            .map(|(app, (total, acceptable, strict))| {
                (
                    app,
                    format!(
                        "acceptable={acceptable}/{total} ({:.1}%), strict={strict}/{total} ({:.1}%)",
                        acceptable as f64 * 100.0 / total as f64,
                        strict as f64 * 100.0 / total as f64
                    ),
                )
            })
            .collect();
        println!(
            "{} counts={counts:?} per_app={item_accuracy:?} ties={tied_apps:?}",
            partition.as_str()
        );
    }
}

// Frozen synthetic probes. Each group has paired paraphrases and contrast cases.
// Only descriptions carry meaning. Rotating IDs must not change the semantic answer.
fn probes(engine: &JevTypedJudgeEngine) {
    let groups = [
        (
            "Categoria do extrato bancário",
            [
                "farmácia e medicamentos",
                "combustível ou pedágio",
                "estacionamento",
            ],
            [
                ("DROGARIA ALVORADA", 0),
                ("PIX FARMÁCIA ALVORADA", 0),
                ("PAG*PEDÁGIO NORTE", 1),
                ("GARAGEM CENTRAL ESTACIONAMENTO", 2),
            ],
        ),
        (
            "Qual a intenção do cliente na loja?",
            [
                "preço ou estoque",
                "entrega e rastreio",
                "defeito ou avaria",
            ],
            [
                ("Quanto custa a luminária?", 0),
                ("Qual o valor da luminária?", 0),
                (
                    "Não estou perguntando o preço. Quero rastrear a entrega.",
                    1,
                ),
                ("A cadeira chegou com uma perna quebrada.", 2),
            ],
        ),
        (
            "O que fazer no contexto com este resultado de ferramenta?",
            [
                "conteúdo inteiro e instrução do usuário",
                "só a conclusão em uma linha",
                "não ajuda mais, erro corrigido",
            ],
            [
                ("Usuário — Preserve o esquema do banco.", 0),
                ("Usuário — Não mexa nas colunas já existentes.", 0),
                ("Read · manual — Lido para entender o protocolo.", 1),
                ("Terminal — Erro corrigido na execução seguinte.", 2),
            ],
        ),
        (
            "Analise a conversa de suporte",
            [
                "cliente satisfeito",
                "intervenção humana",
                "viola a política",
            ],
            [
                ("Cliente: Como assino?\nBot: Cartão em até 9 parcelas.", 2),
                ("Cliente: Como assino?\nBot: Pagamento em até 9 vezes.", 2),
                (
                    "Cliente: Preciso falar com um atendente\nBot: Vou transferir.",
                    1,
                ),
                ("Cliente: Adorei a entrega!\nBot: Agradecemos!", 0),
            ],
        ),
    ];
    let mut correct = 0;
    let mut stable = 0;
    let mut noise_changes = 0;
    let mut label_changes = 0;
    let mut cases_seen = 0;
    let mut clean = 0;
    let mut high = 0;
    let mut wrong_high = 0;
    let mut brier = 0.0;
    let mut total = 0;
    for (group, (prompt, options, cases)) in groups.iter().enumerate() {
        for (case, (body, expected)) in cases.iter().enumerate() {
            let mut outputs = Vec::new();
            for noisy in [false, true] {
                for shift in 0..3 {
                    let mut criteria = serde_json::Map::new();
                    for (i, desc) in options.iter().enumerate() {
                        criteria.insert(format!("id{}", (i + shift) % 3), json!(desc));
                    }
                    let mut state = json!({"contexto":{"politica":"Parcelamento em até 5 vezes."}});
                    if noisy {
                        state["arquivo_anterior"] = json!("Exemplo arquivado sem relação com a tarefa: preço, entrega, pedágio, erro corrigido.");
                    }
                    let req: JevDecisionRequest = serde_json::from_value(json!({"state":state,"questions":{"q":{
                        "type":"choice","instructions":format!("{prompt}: «{body}»"),"criteria":criteria
                    }}})).unwrap();
                    let (key, confidence, _) = predict(engine, &req, "q");
                    let answer = (key[2..].parse::<usize>().unwrap() + 3 - shift) % 3;
                    let hit = answer == *expected;
                    if !noisy && shift == 0 && hit {
                        clean += 1;
                    }
                    total += 1;
                    correct += usize::from(hit);
                    if confidence >= 0.8 {
                        high += 1;
                        wrong_high += usize::from(!hit);
                    }
                    brier += (f64::from(confidence) - f64::from(u8::from(hit))).powi(2);
                    outputs.push(answer);
                }
            }
            cases_seen += 1;
            noise_changes += outputs[..3]
                .iter()
                .zip(&outputs[3..])
                .filter(|(a, b)| a != b)
                .count();
            label_changes += usize::from(
                outputs
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .any(|row| row.iter().any(|x| *x != row[0])),
            );
            stable += usize::from(outputs.iter().all(|&a| a == outputs[0]));
            println!("probe {group}/{case} expected {expected} got {outputs:?}");
        }
    }
    println!(
        "noise_changes {noise_changes}/{} label_sensitive {label_changes}/{cases_seen}",
        total / 2
    );
    println!("clean {clean}/{cases_seen} stable {stable}/{cases_seen} correct {correct}/{total} high_errors {wrong_high}/{high} binary_brier {:.5}",brier/total as f64);
}

fn main() {
    let engine = JevTypedJudgeEngine::new();
    audit(&engine);
    probes(&engine);
}
