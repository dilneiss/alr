//! Bounded-memory retention experiment.
//!
//! The previous round reported "zero forgetting", which was vacuous: incremental
//! `fit` kept every example, so nothing could be lost. This experiment enforces a
//! hard capacity and reports what actually happens when examples are evicted.
//!
//! Protocol per (capacity, policy):
//!
//! 1. Learn domain A, evaluate every learned domain.
//! 2. Learn domain B, evaluate A and B.
//! 3. ... until domain E.
//! 4. Record per-domain accuracy after each stage.
//!
//! Reported:
//! * retained accuracy (final stage, per domain and mean),
//! * average forgetting (best accuracy after learning minus final, per domain),
//! * backward transfer (final minus first measurement of that domain),
//! * evictions and memory utilization.
//!
//! The dataset is synthetic and clearly labelled as such. It measures the storage
//! policy, not language understanding.

use alr_models::learner::{BoundedExampleStore, EvictionPolicy, LabeledExample, PrototypeLearner};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const TRAIN: [&str; 12] = [
    "meu pedido {e} foi cobrado duas vezes no cartao",
    "apareceu cobranca repetida da loja {e} na fatura",
    "paguei duas vezes o mesmo pedido de {e}",
    "a fatura de {e} veio com o mesmo valor duas vezes",
    "cobraram de novo o pedido que ja tinha sido pago em {e}",
    "duplicou a cobranca do pedido {e} no meu extrato",
    "consta pagamento em dobro para a loja {e}",
    "o valor de {e} foi debitado mais de uma vez",
    "recebi duas cobrancas iguais do pedido {e}",
    "a compra em {e} gerou duas linhas iguais na fatura",
    "foi cobrado novamente sem eu pedir nada novo em {e}",
    "meu cartao mostra duas compras iguais em {e}",
];

const HOLD_BILLING: [&str; 12] = [
    "vi cobranca duplicada da loja {e} no aplicativo",
    "o mesmo pedido de {e} entrou duas vezes na conta",
    "cobranca em dobro apareceu no extrato de {e}",
    "pagamento repetido do pedido {e} no cartao",
    "duas vezes o mesmo valor de {e} na fatura",
    "consta duas cobrancas do pedido {e}",
    "fui cobrado duas vezes pela compra em {e}",
    "a loja {e} lancou o valor duas vezes",
    "extrato mostra pagamento duplicado de {e}",
    "o pedido {e} foi debitado em duplicidade",
    "apareceu de novo a cobranca de {e}",
    "duplicaram o valor pago em {e}",
];

const HOLD_ACCESS: [&str; 12] = [
    "nao consigo entrar na minha conta do {e}",
    "esqueci a senha do aplicativo {e}",
    "meu login do {e} nao funciona",
    "bloquearam o acesso a conta {e}",
    "a senha do {e} expirou e nao consigo trocar",
    "nao recebo o codigo de verificacao do {e}",
    "perdi o acesso ao painel do {e}",
    "conta {e} pede senha que eu nao tenho",
    "o {e} diz que meu usuario nao existe",
    "nao abre a sessao no site do {e}",
    "preciso recuperar o acesso a conta {e}",
    "o aplicativo {e} recusa meu login",
];

const HOLD_CANCEL: [&str; 12] = [
    "quero cancelar a assinatura do {e}",
    "nao quero mais o plano do {e}",
    "cancele meu pedido feito no {e}",
    "desisto da compra no {e}",
    "quero encerrar a conta no {e}",
    "como faco para cancelar o servico do {e}",
    "pare de cobrar a mensalidade do {e}",
    "nao quero renovar com o {e}",
    "quero desativar minha conta {e}",
    "cancele o plano anual do {e}",
    "desmarcar a renovacao automatica do {e}",
    "preciso encerrar o contrato com {e}",
];

const HOLD_DELIVERY: [&str; 12] = [
    "meu pedido do {e} nao chegou",
    "a entrega do {e} esta atrasada",
    "o rastreio do {e} nao atualiza",
    "comprei no {e} e nada chegou",
    "o prazo do pedido {e} ja passou",
    "cadê a encomenda do {e}",
    "a transportadora do {e} nao entregou",
    "pedido do {e} parado no centro de distribuicao",
    "o {e} prometeu entrega para ontem",
    "nao recebi o produto comprado no {e}",
    "o pedido {e} sumiu no rastreamento",
    "entrega do {e} nunca apareceu",
];

const HOLD_REFUND: [&str; 12] = [
    "quero meu dinheiro de volta do {e}",
    "solicito reembolso da compra no {e}",
    "devolucao com estorno do valor pago em {e}",
    "o {e} precisa devolver o que paguei",
    "quero estorno da cobranca do {e}",
    "pedido devolvido e sem reembolso do {e}",
    "cadê o estorno do {e}",
    "solicitei devolucao e nada de reembolso no {e}",
    "quero cancelar e receber o valor de volta do {e}",
    "o {e} nao devolveu meu pagamento",
    "reembolso pendente da compra em {e}",
    "preciso do estorno da fatura do {e}",
];

const TRAIN_ACCESS: [&str; 12] = [
    "nao consigo fazer login no {e}",
    "esqueci minha senha e nao entro no {e}",
    "usuario bloqueado no sistema {e}",
    "o {e} nao aceita minha senha",
    "cadê o link de recuperacao de senha do {e}",
    "minha conta {e} foi bloqueada",
    "nao consigo acessar o painel do {e}",
    "o login do {e} da erro",
    "preciso redefinir a senha do {e}",
    "perdi a senha da conta {e}",
    "o {e} nao manda o codigo por sms",
    "minha sessao no {e} cai toda hora",
];

const TRAIN_CANCEL: [&str; 12] = [
    "quero cancelar meu plano do {e}",
    "nao quero continuar com o {e}",
    "cancele meu cadastro no {e}",
    "quero dar baixa na assinatura do {e}",
    "pare a cobranca mensal do {e}",
    "quero encerrar o servico do {e}",
    "desisto do plano {e}",
    "nao quero renovar o contrato do {e}",
    "cancele a assinatura anual do {e}",
    "quero sair do {e}",
    "por favor encerre minha conta no {e}",
    "solicito o cancelamento do plano {e}",
];

const TRAIN_DELIVERY: [&str; 12] = [
    "meu pedido do {e} nao chegou ainda",
    "a encomenda do {e} esta atrasada",
    "o rastreamento do {e} nao anda",
    "faz dias que espero a entrega do {e}",
    "o produto do {e} nao foi entregue",
    "prazo de entrega do {e} venceu",
    "o pedido do {e} esta parado",
    "nao recebi nada do {e} ate agora",
    "o {e} nao cumpriu o prazo",
    "a entrega do {e} sumiu",
    "comprei no {e} e o pacote nao veio",
    "o pedido {e} continua em transito ha semanas",
];

const TRAIN_REFUND: [&str; 12] = [
    "quero o dinheiro de volta do {e}",
    "solicito estorno da compra no {e}",
    "quero reembolso do valor pago em {e}",
    "o {e} precisa me devolver o valor",
    "pedi devolucao e quero o reembolso do {e}",
    "cadê meu estorno do {e}",
    "quero receber de volta o que paguei no {e}",
    "reembolso da compra feita no {e}",
    "o {e} nao estornou meu pagamento",
    "devolucao do produto com estorno do {e}",
    "preciso do reembolso da fatura do {e}",
    "quero cancelar e ter o valor devolvido pelo {e}",
];

fn fill(templates: &[&str], entity: &str) -> Vec<String> {
    templates.iter().map(|t| t.replace("{e}", entity)).collect()
}

struct Domain {
    label: &'static str,
    train: Vec<String>,
    holdout: Vec<String>,
}

fn domains() -> Vec<Domain> {
    // Each domain owns a distinct entity. The first version of this experiment
    // reused entities across domains and the learner followed the entity name
    // instead of the intent (50% accuracy on every domain, always the wrong half).
    // Retention can only be measured once entity confusion is removed.
    let entities = [
        "Mercadinho Sol",
        "Padaria Bom Pao",
        "Loja Verde",
        "Cafe Central",
        "Pet Shop Amigo",
    ];
    let mut out = Vec::new();
    let specs: Vec<(&'static str, Vec<String>, [&str; 12])> = vec![
        (
            "billing_duplicate",
            TRAIN.iter().map(|t| t.to_string()).collect(),
            HOLD_BILLING,
        ),
        (
            "account_access",
            TRAIN_ACCESS.iter().map(|t| t.to_string()).collect(),
            HOLD_ACCESS,
        ),
        (
            "cancellation",
            TRAIN_CANCEL.iter().map(|t| t.to_string()).collect(),
            HOLD_CANCEL,
        ),
        (
            "delivery_delay",
            TRAIN_DELIVERY.iter().map(|t| t.to_string()).collect(),
            HOLD_DELIVERY,
        ),
        (
            "refund_request",
            TRAIN_REFUND.iter().map(|t| t.to_string()).collect(),
            HOLD_REFUND,
        ),
    ];
    for (index, (label, base, holdout_templates)) in specs.into_iter().enumerate() {
        let entity = entities[index % entities.len()];
        let mut train: Vec<String> = Vec::new();
        for template in &base {
            let text = if template.contains('{') {
                template.replace("{e}", entity)
            } else {
                template.clone()
            };
            train.push(text);
        }
        // First 12 train sentences are enough for the prototype; the rest of the
        // budget pressure comes from the five domains combined.
        let holdout = fill(&holdout_templates, entity);
        out.push(Domain {
            label,
            train,
            holdout,
        });
    }
    out
}

#[derive(Default, Clone)]
struct StageResult {
    accuracy: f64,
    coverage: f64,
    correct: usize,
    total: usize,
}

fn evaluate(learner: &PrototypeLearner, texts: &[String], label: &str) -> StageResult {
    let mut correct = 0;
    let mut decided = 0;
    for text in texts {
        let prediction = learner.predict(text);
        if !prediction.abstained {
            decided += 1;
            if prediction.label == label {
                correct += 1;
            }
        }
    }
    StageResult {
        accuracy: if decided == 0 {
            0.0
        } else {
            correct as f64 / decided as f64
        },
        coverage: decided as f64 / texts.len().max(1) as f64,
        correct,
        total: texts.len(),
    }
}

fn run(capacity: usize, policy: EvictionPolicy) -> Value {
    let domains = domains();
    let mut store = BoundedExampleStore::new(capacity, policy);
    let mut learner = PrototypeLearner::new();
    // history[domain_index] = accuracy after each stage it was measured in.
    let mut history: Vec<Vec<f64>> = vec![Vec::new(); domains.len()];
    let mut last: BTreeMap<String, StageResult> = BTreeMap::new();

    for (stage, domain) in domains.iter().enumerate() {
        for text in &domain.train {
            store.insert(LabeledExample::new(text.clone(), domain.label));
        }
        // Learning consulted this domain, so its examples count as used.
        store.touch_label(domain.label);
        learner.fit_fresh(&store.examples());
        for (index, earlier) in domains.iter().enumerate().take(stage + 1) {
            let result = evaluate(&learner, &earlier.holdout, earlier.label);
            history[index].push(result.accuracy);
            last.insert(earlier.label.to_string(), result);
        }
    }

    let mut forgetting = Vec::new();
    let mut backward = Vec::new();
    for (index, domain) in domains.iter().enumerate() {
        let series = &history[index];
        if series.is_empty() {
            continue;
        }
        let best = series.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let final_acc = *series.last().expect("non-empty");
        forgetting.push(best - final_acc);
        backward.push(final_acc - series[0]);
        let _ = domain;
    }
    let mean = |values: &[f64]| -> f64 {
        if values.is_empty() {
            0.0
        } else {
            values.iter().sum::<f64>() / values.len() as f64
        }
    };

    json!({
        "capacity": capacity,
        "policy": format!("{policy:?}").to_lowercase(),
        "evictions": store.evictions(),
        "seen": store.seen(),
        "retained_examples": store.len(),
        "utilization": store.utilization(),
        "retained_accuracy": mean(&last.values().map(|r| r.accuracy).collect::<Vec<_>>()),
        "mean_coverage": mean(&last.values().map(|r| r.coverage).collect::<Vec<_>>()),
        "average_forgetting": mean(&forgetting),
        "backward_transfer": mean(&backward),
        "per_domain": last.iter().map(|(label, r)| (label.clone(), json!({
            "accuracy": r.accuracy,
            "coverage": r.coverage,
            "correct": r.correct,
            "total": r.total,
        }))).collect::<BTreeMap<_, _>>(),
    })
}

fn dump() {
    let domains = domains();
    let mut store = BoundedExampleStore::new(4096, EvictionPolicy::Fifo);
    for domain in &domains {
        for text in &domain.train {
            store.insert(LabeledExample::new(text.clone(), domain.label));
        }
    }
    let mut learner = PrototypeLearner::new();
    learner.fit_fresh(&store.examples());
    for domain in &domains {
        println!("--- {} ({} holdout)", domain.label, domain.holdout.len());
        let correct = domain
            .holdout
            .iter()
            .filter(|text| {
                let p = learner.predict(text);
                !p.abstained && p.label == domain.label
            })
            .count();
        println!("  {}/{} correct", correct, domain.holdout.len());
        for text in domain.holdout.iter().take(2) {
            let p = learner.predict(text);
            println!("  {:>18} conf {:.2} :: {}", p.label, p.confidence, text);
        }
    }
}

fn main() {
    if std::env::args().any(|a| a == "--dump") {
        dump();
        return;
    }
    let json_output = std::env::args().any(|a| a == "--json");
    let policies = [
        EvictionPolicy::Fifo,
        EvictionPolicy::Lru,
        EvictionPolicy::Reservoir,
        EvictionPolicy::Diversity,
    ];
    let capacities = [32usize, 64, 128, 4096];
    let mut runs = Vec::new();
    for capacity in capacities {
        for policy in policies {
            runs.push(run(capacity, policy));
        }
    }

    if json_output {
        let artifact = json!({
            "benchmark": "ALR bounded-memory retention",
            "dataset": "synthetic, 5 intents, template-generated, pt-BR",
            "note": "measuring the storage policy, not language understanding",
            "capacities": capacities,
            "policies": policies.iter().map(|p| format!("{p:?}").to_lowercase()).collect::<Vec<_>>(),
            "runs": runs,
        });
        println!("{}", serde_json::to_string_pretty(&artifact).expect("json"));
        return;
    }

    println!("capacity policy      evict  retained_acc  forgetting  backward  coverage");
    for run in &runs {
        let get = |key: &str| run[key].as_f64().unwrap_or(0.0);
        println!(
            "{:>8} {:<10} {:>5}  {:>11.1}%  {:>10.1}%  {:>8.1}%  {:>7.1}%",
            run["capacity"],
            run["policy"].as_str().unwrap_or(""),
            run["evictions"],
            get("retained_accuracy") * 100.0,
            get("average_forgetting") * 100.0,
            get("backward_transfer") * 100.0,
            get("mean_coverage") * 100.0
        );
    }
}
