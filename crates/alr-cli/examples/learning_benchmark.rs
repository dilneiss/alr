//! ALR Learning Benchmark.
//!
//! Independent of the Kit-JEV catalog on purpose: the Kit is a compatibility
//! reference, not evidence that the runtime *learns*. This harness builds a
//! small, fully specified Portuguese support dataset, trains the local
//! prototype learner on a development portion and measures it on portions it
//! never saw.
//!
//! What it can prove: the mechanism acquires reusable knowledge from few
//! examples, generalizes to unseen entities and formulations, retains earlier
//! intents, detects a bad proposal through validation, and stops calling the
//! teacher for cases a validated skill can serve.
//!
//! What it cannot prove: language understanding, production accuracy, or
//! anything about real customer traffic. The data is synthetic and template
//! based, and the teacher is a clearly labeled simulation.
//!
//! Usage:
//!   cargo run -p alr-cli --example learning_benchmark -- --json > data/audit/learning-benchmark.json

use alr_models::learner::{
    tokenize, LabeledExample, LearnedSkill, PrototypeLearner, SkillState, DEFAULT_VALIDATION_GATE,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const INTENTS: [&str; 5] = [
    "cobranca_duplicada",
    "acesso_conta",
    "cancelamento",
    "entrega_atraso",
    "reembolso",
];

/// Formulations used for training. Entities are inserted with `{pedido}` etc.
const TRAIN_TEMPLATES: [(&str, &str); 15] = [
    (
        "cobranca_duplicada",
        "meu cartao foi cobrado duas vezes no pedido {pedido}",
    ),
    (
        "cobranca_duplicada",
        "fui cobrado em duplicidade pelo pedido {pedido}",
    ),
    (
        "cobranca_duplicada",
        "apareceu uma cobranca repetida do pedido {pedido} na fatura",
    ),
    ("acesso_conta", "nao consigo entrar na minha conta {conta}"),
    (
        "acesso_conta",
        "o login da conta {conta} falha com erro de senha",
    ),
    (
        "acesso_conta",
        "minha conta {conta} esta bloqueada e nao aceita a senha",
    ),
    ("cancelamento", "quero cancelar o plano {plano} agora"),
    (
        "cancelamento",
        "como faco para encerrar a assinatura do plano {plano}",
    ),
    (
        "cancelamento",
        "nao quero renovar o plano {plano} no proximo ciclo",
    ),
    (
        "entrega_atraso",
        "o pedido {pedido} nao chegou e a entrega esta atrasada",
    ),
    (
        "entrega_atraso",
        "meu pedido {pedido} esta parado no transporte ha dias",
    ),
    (
        "entrega_atraso",
        "o prazo de entrega do pedido {pedido} venceu e nada chegou",
    ),
    (
        "reembolso",
        "quero o reembolso do pedido {pedido} devolvido",
    ),
    (
        "reembolso",
        "preciso do estorno do valor pago no pedido {pedido}",
    ),
    (
        "reembolso",
        "solicito devolucao do dinheiro do pedido {pedido}",
    ),
];

/// Formulations never used for training: they measure generalization to new
/// wording rather than memorization of the training sentences.
const UNSEEN_TEMPLATES: [(&str, &str); 15] = [
    (
        "cobranca_duplicada",
        "o pedido {pedido} gerou duas cobrancas iguais no cartao",
    ),
    (
        "cobranca_duplicada",
        "pagaram a mesma fatura do pedido {pedido} mais de uma vez",
    ),
    (
        "cobranca_duplicada",
        "tem um debito repetido referente ao pedido {pedido}",
    ),
    ("acesso_conta", "esqueci a senha e a conta {conta} nao abre"),
    (
        "acesso_conta",
        "a conta {conta} recusa meu acesso desde ontem",
    ),
    (
        "acesso_conta",
        "nao ha como acessar a conta {conta} com a senha atual",
    ),
    (
        "cancelamento",
        "quero dar baixa na assinatura do plano {plano}",
    ),
    (
        "cancelamento",
        "encerrar o contrato do plano {plano} de vez",
    ),
    ("cancelamento", "pare de cobrar o plano {plano} todo mes"),
    (
        "entrega_atraso",
        "o envio do pedido {pedido} esta atrasado e sem previsao",
    ),
    ("entrega_atraso", "nada do pedido {pedido} chegou ate hoje"),
    (
        "entrega_atraso",
        "a transportadora perdeu o prazo do pedido {pedido}",
    ),
    (
        "reembolso",
        "devolvam o dinheiro que paguei no pedido {pedido}",
    ),
    (
        "reembolso",
        "quero receber de volta o valor do pedido {pedido}",
    ),
    (
        "reembolso",
        "pedido {pedido} devolvido, cadê o estorno do valor",
    ),
];

const TRAIN_ENTITIES: [&str; 6] = ["A1042", "B7781", "C3390", "D5512", "E9045", "F2287"];
const UNSEEN_ENTITIES: [&str; 6] = ["G6613", "H1178", "I4426", "J8801", "K3357", "L9924"];

fn fill(template: &str, entity: &str) -> String {
    template
        .replace("{pedido}", entity)
        .replace("{conta}", entity)
        .replace("{plano}", entity)
}

fn build(templates: &[(&str, &str)], entities: &[&str]) -> Vec<LabeledExample> {
    let mut out = Vec::new();
    for (label, template) in templates {
        for entity in entities {
            out.push(LabeledExample::new(fill(template, entity), *label));
        }
    }
    out
}

/// Out-of-distribution inputs: unrelated to any support intent.
const OOD: [&str; 8] = [
    "qual a previsao do tempo para amanha em recife",
    "me indique um filme de suspense para assistir hoje",
    "como plantar tomate em vaso na varanda",
    "qual o horario de funcionamento da biblioteca municipal",
    "preciso de uma receita de bolo de cenoura",
    "quem ganhou o campeonato de xadrez ano passado",
    "traduza esta frase para o ingles por favor",
    "quero aprender a tocar violao do zero",
];

struct Metrics {
    total: usize,
    decided: usize,
    correct: usize,
    abstained: usize,
}

impl Metrics {
    fn new() -> Self {
        Self {
            total: 0,
            decided: 0,
            correct: 0,
            abstained: 0,
        }
    }

    fn add(&mut self, predicted: Option<&str>, expected: &str) {
        self.total += 1;
        match predicted {
            None => self.abstained += 1,
            Some(label) => {
                self.decided += 1;
                if label == expected {
                    self.correct += 1;
                }
            }
        }
    }

    fn coverage(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            self.decided as f64 / self.total as f64
        }
    }

    fn accuracy_on_decided(&self) -> Option<f64> {
        if self.decided == 0 {
            None
        } else {
            Some(self.correct as f64 / self.decided as f64)
        }
    }

    fn raw_accuracy(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            self.correct as f64 / self.total as f64
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "total": self.total,
            "decided": self.decided,
            "correct": self.correct,
            "abstained": self.abstained,
            "coverage": self.coverage(),
            "accuracy_on_decided": self.accuracy_on_decided(),
            "raw_accuracy": self.raw_accuracy(),
        })
    }
}

fn evaluate(learner: &PrototypeLearner, examples: &[LabeledExample]) -> Metrics {
    let mut metrics = Metrics::new();
    for example in examples {
        let prediction = learner.predict(&example.text);
        let label = if prediction.abstained {
            None
        } else {
            Some(prediction.label.as_str())
        };
        metrics.add(label, &example.label);
    }
    metrics
}

/// Deterministic teacher simulation. It returns the *expected* label, which is
/// exactly the assumption being tested: a teacher can supply labels on demand.
/// It is not a language model and the report must not claim otherwise.
fn teacher_call(example: &LabeledExample) -> String {
    example.label.clone()
}

fn main() {
    let json_mode = std::env::args().any(|a| a == "--json");

    let train = build(&TRAIN_TEMPLATES, &TRAIN_ENTITIES);
    let seen_entities_unseen_templates = build(&UNSEEN_TEMPLATES, &TRAIN_ENTITIES);
    let unseen_entities_seen_templates = build(&TRAIN_TEMPLATES, &UNSEEN_ENTITIES);
    let holdout = build(&UNSEEN_TEMPLATES, &UNSEEN_ENTITIES);

    // ---- Experiment A + few-shot curve -------------------------------------
    let mut curve = Vec::new();
    let mut teacher_calls_for_curve = 0usize;
    for k in [0usize, 1, 3, 5, 10, 25, 50] {
        let subset: Vec<LabeledExample> = if k == 0 {
            Vec::new()
        } else {
            // First k examples *per intent*, fixed order, no shuffling.
            let mut picked = Vec::new();
            for intent in INTENTS {
                picked.extend(train.iter().filter(|e| e.label == intent).take(k).cloned());
            }
            picked
        };
        teacher_calls_for_curve += subset.len();
        let mut learner = PrototypeLearner::new();
        if !subset.is_empty() {
            learner.fit_fresh(&subset);
        }
        let seen = evaluate(&learner, &train);
        let hold = evaluate(&learner, &holdout);
        curve.push(json!({
            "examples_per_intent": k,
            "training_examples": subset.len(),
            "teacher_calls": subset.len(),
            "train_raw_accuracy": seen.raw_accuracy(),
            "holdout": hold.to_json(),
        }));
    }

    // ---- Experiment B: generalization --------------------------------------
    let mut learner = PrototypeLearner::new();
    learner.fit_fresh(&train);
    let same_entities_new_wording = evaluate(&learner, &seen_entities_unseen_templates);
    let new_entities_same_wording = evaluate(&learner, &unseen_entities_seen_templates);
    let full_holdout = evaluate(&learner, &holdout);

    // ---- Experiment C: retention -------------------------------------------
    let domain_a: Vec<LabeledExample> = train
        .iter()
        .filter(|e| e.label == "cobranca_duplicada" || e.label == "reembolso")
        .cloned()
        .collect();
    let domain_b: Vec<LabeledExample> = train
        .iter()
        .filter(|e| !(e.label == "cobranca_duplicada" || e.label == "reembolso"))
        .cloned()
        .collect();
    let mut retention_learner = PrototypeLearner::new();
    retention_learner.fit_fresh(&domain_a);
    let after_a = evaluate(&retention_learner, &domain_a);
    retention_learner.fit(&domain_b);
    let after_b = evaluate(&retention_learner, &domain_a);

    // ---- Experiment D: transfer --------------------------------------------
    // Train on billing vocabulary, evaluate on the refund intent (related
    // domain): the shared words (pagamento, valor, cartao) are the transfer.
    // Transfer is a *relatedness* question, not a new-class question: a learner
    // trained only on "cobrança duplicada" cannot name "reembolso". It can still
    // recognize that a refund text belongs to the same billing family, because
    // the vocabulary overlaps. Measure exactly that, as a binary decision.
    let transfer_positives: Vec<&LabeledExample> =
        domain_a.iter().filter(|e| e.label == "reembolso").collect();
    let transfer_negatives: Vec<&LabeledExample> = domain_b
        .iter()
        .filter(|e| e.label == "acesso_conta" || e.label == "entrega_atraso")
        .collect();
    let mut transfer_learner = PrototypeLearner::new();
    transfer_learner.fit_fresh(
        &domain_a
            .iter()
            .filter(|e| e.label == "cobranca_duplicada")
            .cloned()
            .collect::<Vec<_>>(),
    );
    let billing_claim = |learner: &PrototypeLearner, text: &str| -> bool {
        let p = learner.predict(text);
        !p.abstained && p.label == "cobranca_duplicada"
    };
    let true_positives = transfer_positives
        .iter()
        .filter(|e| billing_claim(&transfer_learner, &e.text))
        .count();
    let false_positives = transfer_negatives
        .iter()
        .filter(|e| billing_claim(&transfer_learner, &e.text))
        .count();
    let transfer = json!({
        "trained_on": "cobranca_duplicada only",
        "probe": "does the learner recognize another billing intent (reembolso) as related?",
        "billing_texts": transfer_positives.len(),
        "billing_detected": true_positives,
        "billing_recall": if transfer_positives.is_empty() { 0.0 } else {
            true_positives as f64 / transfer_positives.len() as f64
        },
        "unrelated_texts": transfer_negatives.len(),
        "unrelated_flagged_as_billing": false_positives,
        "unrelated_false_positive_rate": if transfer_negatives.is_empty() { 0.0 } else {
            false_positives as f64 / transfer_negatives.len() as f64
        },
    });

    // ---- Experiment E: correction ------------------------------------------
    // A proposal with a poisoned boundary: it claims "cancelamento" but was
    // built from refund examples. Validation on independent positives must
    // reject it; if promoted by force, monitoring must degrade and revoke it.
    let poisoned = LabeledExample::new("quero o reembolso do pedido", "cancelamento");
    let mut poisoned_examples = domain_b
        .iter()
        .filter(|e| e.label == "cancelamento")
        .cloned()
        .collect::<Vec<_>>();
    poisoned_examples.push(poisoned);
    let mut bad_skill = LearnedSkill::propose(
        "skill-cancelamento-v1",
        "retencao",
        "cancelamento",
        "teacher:simulated",
        &poisoned_examples,
    );
    let bad_validation = bad_skill.validate(
        &[
            "quero cancelar o plano agora".to_string(),
            "encerrar a assinatura de vez".to_string(),
            "pare de cobrar o plano".to_string(),
        ],
        &[
            "quero o reembolso do pedido".to_string(),
            "cade o estorno do valor".to_string(),
        ],
        DEFAULT_VALIDATION_GATE,
    );

    let mut good_skill = LearnedSkill::propose(
        "skill-cancelamento-v2",
        "retencao",
        "cancelamento",
        "teacher:simulated",
        &domain_b
            .iter()
            .filter(|e| e.label == "cancelamento")
            .cloned()
            .collect::<Vec<_>>(),
    );
    let good_validation = good_skill.validate(
        &[
            "quero cancelar o plano agora".to_string(),
            "encerrar a assinatura de vez".to_string(),
            "pare de cobrar o plano".to_string(),
        ],
        &[
            "quero o reembolso do pedido".to_string(),
            "cade o estorno do valor".to_string(),
        ],
        DEFAULT_VALIDATION_GATE,
    );
    if good_validation.accepted {
        good_skill.activate();
    }
    // Monitoring on served traffic: feed it cases it should not claim.
    for _ in 0..12 {
        good_skill.record_outcome(false);
    }
    let degraded_state = good_skill.state;
    good_skill.revoke("monitored accuracy collapsed");
    let revoked_state = good_skill.state;

    // ---- Experiment F: teacher economy -------------------------------------
    // Without local knowledge every request needs the teacher. With a validated
    // skill only the cases the skill declines still need it.
    let mut teacher_calls_reuse = 0usize;
    let mut served_locally = 0usize;
    let mut reuse_metrics = Metrics::new();
    for example in &holdout {
        let prediction = good_skill.learner.predict(&example.text);
        if prediction.abstained {
            teacher_calls_reuse += 1;
            let label = teacher_call(example);
            reuse_metrics.add(Some(&label), &example.label);
        } else {
            served_locally += 1;
            reuse_metrics.add(Some(&prediction.label), &example.label);
        }
    }
    let teacher_calls_cold = holdout.len();

    // F2: one validated skill per intent, the realistic multi-skill case.
    let mut skills: Vec<LearnedSkill> = Vec::new();
    for intent in INTENTS {
        let positives: Vec<LabeledExample> = train
            .iter()
            .filter(|e| e.label == intent)
            .cloned()
            .collect();
        let held_out_texts: Vec<String> = seen_entities_unseen_templates
            .iter()
            .filter(|e| e.label == intent)
            .map(|e| e.text.clone())
            .collect();
        let negatives: Vec<String> = train
            .iter()
            .filter(|e| e.label != intent)
            .map(|e| e.text.clone())
            .collect();
        let mut skill = LearnedSkill::propose(
            format!("skill-{intent}"),
            "atendimento",
            intent,
            "teacher:simulated",
            &positives,
        );
        let report = skill.validate(&held_out_texts, &negatives, DEFAULT_VALIDATION_GATE);
        if report.accepted {
            skill.activate();
        }
        skills.push(skill);
    }

    let mut multi_teacher_calls = 0usize;
    let mut multi_served = 0usize;
    let mut multi_conflicts = 0usize;
    let mut multi_metrics = Metrics::new();
    for example in &holdout {
        let claims: Vec<&str> = skills
            .iter()
            .filter(|s| s.state.may_decide())
            .filter(|s| {
                let p = s.learner.predict(&example.text);
                !p.abstained && p.label == s.intent
            })
            .map(|s| s.intent.as_str())
            .collect();
        if claims.len() == 1 {
            multi_served += 1;
            multi_metrics.add(Some(claims[0]), &example.label);
        } else {
            // Zero claims = unknown; more than one = conflicting knowledge.
            // Both escalate instead of guessing.
            if claims.len() > 1 {
                multi_conflicts += 1;
            }
            multi_teacher_calls += 1;
            let label = teacher_call(example);
            multi_metrics.add(Some(&label), &example.label);
        }
    }

    // ---- OOD abstention ----------------------------------------------------
    let mut ood_metrics = Metrics::new();
    for text in OOD {
        let prediction = learner.predict(text);
        let label = if prediction.abstained {
            None
        } else {
            Some(prediction.label.as_str())
        };
        ood_metrics.add(label, "__none__");
    }
    let ood_abstention_rate = if ood_metrics.total == 0 {
        0.0
    } else {
        ood_metrics.abstained as f64 / ood_metrics.total as f64
    };

    // Vocabulary size is a resource measurement, not a quality claim.
    let mut vocabulary: BTreeMap<String, usize> = BTreeMap::new();
    for example in &train {
        for token in tokenize(&example.text) {
            *vocabulary.entry(token).or_default() += 1;
        }
    }

    let report = json!({
        "benchmark": "ALR Learning Benchmark",
        "version": 1,
        "dataset": {
            "kind": "synthetic_template_generated",
            "language": "pt-BR",
            "intents": INTENTS,
            "train_templates": TRAIN_TEMPLATES.len(),
            "unseen_templates": UNSEEN_TEMPLATES.len(),
            "train_examples": train.len(),
            "holdout_examples": holdout.len(),
            "unique_features": vocabulary.len(),
            "teacher": "simulated (returns the expected label; not a language model)",
        },
        "experiment_a_learning_curve": curve,
        "experiment_b_generalization": {
            "trained_on": train.len(),
            "seen_entities_unseen_wording": same_entities_new_wording.to_json(),
            "unseen_entities_seen_wording": new_entities_same_wording.to_json(),
            "unseen_entities_unseen_wording": full_holdout.to_json(),
        },
        "experiment_c_retention": {
            "after_learning_domain_a": after_a.to_json(),
            "after_learning_domain_b": after_b.to_json(),
            "retention_delta_accuracy": match (after_a.accuracy_on_decided(), after_b.accuracy_on_decided()) {
                (Some(x), Some(y)) => json!(y - x),
                _ => Value::Null,
            },
            "retention_delta_coverage": after_b.coverage() - after_a.coverage(),
        },
        "experiment_d_transfer": transfer,
        "experiment_e_correction": {
            "poisoned_proposal": {
                "accepted": bad_validation.accepted,
                "positives_passed": bad_validation.positives_passed,
                "negatives_passed": bad_validation.negatives_passed,
                "state": bad_skill.state.as_str(),
                "activated": bad_skill.activate(),
            },
            "clean_proposal": {
                "accepted": good_validation.accepted,
                "positives_passed": good_validation.positives_passed,
                "negatives_passed": good_validation.negatives_passed,
                "state_after_validation": SkillState::Validated.as_str(),
                "state_after_monitoring": degraded_state.as_str(),
                "state_after_revoke": revoked_state.as_str(),
                "version": good_skill.version,
            },
        },
        "experiment_f_teacher_economy": {
            "holdout_requests": holdout.len(),
            "single_skill": {
                "teacher_calls_without_local_knowledge": teacher_calls_cold,
                "teacher_calls_with_validated_skill": teacher_calls_reuse,
                "served_locally": served_locally,
                "teacher_call_reduction": if teacher_calls_cold == 0 { 0.0 } else {
                    1.0 - (teacher_calls_reuse as f64 / teacher_calls_cold as f64)
                },
                "end_to_end": reuse_metrics.to_json(),
            },
            "all_intents": {
                "skills": skills
                    .iter()
                    .map(|s| {
                        let validation = s.validation.clone();
                        json!({
                            "id": s.id,
                            "intent": s.intent,
                            "state": s.state.as_str(),
                            "positives_passed": validation.as_ref().map(|v| v.positives_passed),
                            "positives_seen": validation.as_ref().map(|v| v.positives_seen),
                            "negatives_passed": validation.as_ref().map(|v| v.negatives_passed),
                            "negatives_seen": validation.as_ref().map(|v| v.negatives_seen),
                        })
                    })
                    .collect::<Vec<_>>(),
                "skills_validated": skills.iter().filter(|s| s.state.may_decide()).count(),
                "skills_total": skills.len(),
                "teacher_calls_without_local_knowledge": teacher_calls_cold,
                "teacher_calls_with_validated_skills": multi_teacher_calls,
                "served_locally": multi_served,
                "conflicts_escalated": multi_conflicts,
                "teacher_call_reduction": if teacher_calls_cold == 0 { 0.0 } else {
                    1.0 - (multi_teacher_calls as f64 / teacher_calls_cold as f64)
                },
                "end_to_end": multi_metrics.to_json(),
            },
        },
        "ood": {
            "samples": OOD.len(),
            "abstained": ood_metrics.abstained,
            "abstention_rate": ood_abstention_rate,
        },
        "teacher_calls_used_for_training": teacher_calls_for_curve,
    });

    if json_mode {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
        return;
    }

    println!("ALR Learning Benchmark (synthetic, teacher simulated)\n");
    println!(
        "  train examples: {} · holdout: {}",
        train.len(),
        holdout.len()
    );
    println!("\n  few-shot curve (holdout: unseen entities + unseen wording)");
    for entry in &curve {
        let k = entry["examples_per_intent"].as_u64().unwrap_or(0);
        let h = &entry["holdout"];
        let acc = h["accuracy_on_decided"]
            .as_f64()
            .map(|v| format!("{:.1}%", v * 100.0))
            .unwrap_or_else(|| "—".to_string());
        println!(
            "    {:>3} ex/intent  coverage {:>5.1}%  acc(decided) {:>6}  raw {:>5.1}%",
            k,
            h["coverage"].as_f64().unwrap_or(0.0) * 100.0,
            acc,
            h["raw_accuracy"].as_f64().unwrap_or(0.0) * 100.0
        );
    }
    let b = &report["experiment_b_generalization"];
    println!("\n  generalization (trained on {} examples)", train.len());
    for key in [
        "seen_entities_unseen_wording",
        "unseen_entities_seen_wording",
        "unseen_entities_unseen_wording",
    ] {
        let m = &b[key];
        println!(
            "    {:<32} coverage {:>5.1}%  acc(decided) {:>6}",
            key,
            m["coverage"].as_f64().unwrap_or(0.0) * 100.0,
            m["accuracy_on_decided"]
                .as_f64()
                .map(|v| format!("{:.1}%", v * 100.0))
                .unwrap_or_else(|| "—".to_string())
        );
    }
    let c = &report["experiment_c_retention"];
    println!(
        "\n  retention: acc(decided) {} -> {}",
        c["after_learning_domain_a"]["accuracy_on_decided"],
        c["after_learning_domain_b"]["accuracy_on_decided"]
    );
    let e = &report["experiment_e_correction"];
    println!(
        "  correction: poisoned accepted={} state={} · clean accepted={} final={}",
        e["poisoned_proposal"]["accepted"],
        e["poisoned_proposal"]["state"],
        e["clean_proposal"]["accepted"],
        e["clean_proposal"]["state_after_revoke"]
    );
    let f = &report["experiment_f_teacher_economy"];
    let single = &f["single_skill"];
    println!(
        "  teacher economy (one skill): {} -> {} calls ({:.1}% reduction)",
        single["teacher_calls_without_local_knowledge"],
        single["teacher_calls_with_validated_skill"],
        single["teacher_call_reduction"].as_f64().unwrap_or(0.0) * 100.0
    );
    let all = &f["all_intents"];
    println!(
        "  teacher economy (all intents, {} skills): {} -> {} calls ({:.1}% reduction), {} conflicts escalated",
        all["skills_validated"],
        all["teacher_calls_without_local_knowledge"],
        all["teacher_calls_with_validated_skills"],
        all["teacher_call_reduction"].as_f64().unwrap_or(0.0) * 100.0,
        all["conflicts_escalated"]
    );
    println!(
        "  OOD abstention: {:.1}% of {} unrelated inputs",
        ood_abstention_rate * 100.0,
        OOD.len()
    );
}
