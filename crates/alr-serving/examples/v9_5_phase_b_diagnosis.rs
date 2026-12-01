//! ALR V9.5 Phase B Diagnosis:
//! 1. Quantifies Ranking Ceiling vs Acceptance Errors (`v9.5-ranking-diagnosis.json`) across all dev splits.
//! 2. Quantifies Candidate Description Phrasing Sensitivity across 9 styles (`v9.5-description-robustness.json`).
//! 3. Audits V9.2-V9.4 trainable vs frozen capacities, OOV rates, and train/inference parity (`v9.5-training-capacity.json`).
//! 4. Exports dev evaluation & description probes (`data/cache/v9_5_diag_*.jsonl`) so local ONNX teachers
//!    can be benchmarked on identical inputs by `scripts/v9_5_diagnose_teachers.py`.

#[path = "common/mod.rs"]
#[allow(dead_code)]
mod common;
#[path = "common/v9_data.rs"]
mod v9_data;

use alr_models::external_datasets::sha256_hex;
use alr_models::semantic_compiler::SemanticCompilerModel;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use v9_data::{
    collect_dev_eval_views, rank_candidates_only, read_json, read_jsonl, DescPair, IdCase,
    NamedCand, NaturalSplits, OosCase, SuiteMeta,
};

#[derive(Deserialize)]
struct LockedCandidateEntry {
    path: String,
    sha256: String,
    #[serde(default)]
    weight_ram_bytes: usize,
}

#[derive(Deserialize)]
struct V94SelectionLock {
    primary_candidate: String,
    locked: BTreeMap<String, LockedCandidateEntry>,
}

#[derive(Deserialize)]
struct V93ReasoningRow {
    split: String,
    task: String,
    #[serde(default)]
    language: String,
    #[serde(default)]
    family: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    text: String,
}

fn write_pretty(path: &str, v: &Value) {
    if let Some(p) = Path::new(path).parent() {
        std::fs::create_dir_all(p).expect("mkdir");
    }
    std::fs::write(
        path,
        format!("{}\n", serde_json::to_string_pretty(v).unwrap()),
    )
    .unwrap();
}

fn detailed_ranking_and_acceptance(
    split_name: &str,
    model: Option<&SemanticCompilerModel>,
    id_cases: &[IdCase],
    missing_cases: &[OosCase],
) -> Value {
    let mut top1 = 0usize;
    let mut r2 = 0usize;
    let mut r3 = 0usize;
    let mut r5 = 0usize;
    let mut r10 = 0usize;
    let mut mrr_sum = 0.0f64;

    let mut right_acc = 0usize;
    let mut right_abstain = 0usize;
    let mut wrong_acc = 0usize;
    let mut wrong_abstain = 0usize;
    let mut override_cnt = 0usize;
    let mut rank_buckets = [0usize; 6]; // 1, 2-3, 4-5, 6-10, >10, not_found

    for (q, cands, gold) in id_cases {
        let (choice, abstained, _reason, _conf, ranking, overriding) =
            rank_candidates_only(model, q, cands);
        if overriding {
            override_cnt += 1;
        }
        let pos = ranking.iter().position(|l| l == gold);
        match pos {
            Some(0) => {
                top1 += 1;
                r2 += 1;
                r3 += 1;
                r5 += 1;
                r10 += 1;
                mrr_sum += 1.0;
                rank_buckets[0] += 1;
            }
            Some(idx) => {
                mrr_sum += 1.0 / (idx as f64 + 1.0);
                if idx < 2 {
                    r2 += 1;
                }
                if idx < 3 {
                    r3 += 1;
                    rank_buckets[1] += 1;
                } else if idx < 5 {
                    rank_buckets[2] += 1;
                } else if idx < 10 {
                    rank_buckets[3] += 1;
                } else {
                    rank_buckets[4] += 1;
                }
                if idx < 5 {
                    r5 += 1;
                }
                if idx < 10 {
                    r10 += 1;
                }
            }
            None => {
                rank_buckets[5] += 1;
            }
        }
        let pred_right = !abstained && choice.as_deref() == Some(gold.as_str());
        let top1_right = pos == Some(0);
        if !abstained {
            if pred_right {
                right_acc += 1;
            } else {
                wrong_acc += 1;
            }
        } else if top1_right {
            right_abstain += 1;
        } else {
            wrong_abstain += 1;
        }
    }

    let mut miss_fa = 0usize;
    for (q, cands) in missing_cases {
        let (_, abs, _, _, _, _) = rank_candidates_only(model, q, cands);
        if !abs {
            miss_fa += 1;
        }
    }

    let n = id_cases.len().max(1) as f64;
    let mn = missing_cases.len().max(1) as f64;
    let acc_total = right_acc + wrong_acc;
    json!({
        "split": split_name,
        "id_count": id_cases.len(),
        "missing_count": missing_cases.len(),
        "top1_oracle_acceptance_upper_bound": top1 as f64 / n,
        "recall_at_2": r2 as f64 / n,
        "recall_at_3": r3 as f64 / n,
        "recall_at_5": r5 as f64 / n,
        "recall_at_10": r10 as f64 / n,
        "mrr": mrr_sum / n,
        "correct_resolution": right_acc as f64 / n,
        "coverage": acc_total as f64 / n,
        "selective_accuracy": if acc_total > 0 { right_acc as f64 / acc_total as f64 } else { 0.0 },
        "missing_far": miss_fa as f64 / mn,
        "error_decomposition": {
            "ranked_right_and_accepted": right_acc,
            "ranked_right_but_rejected_by_policy": right_abstain,
            "ranked_wrong_and_accepted": wrong_acc,
            "ranked_wrong_and_abstained": wrong_abstain,
            "override_count": override_cnt,
            "fraction_of_top1_lost_to_acceptance_rejection": if top1 > 0 { right_abstain as f64 / top1 as f64 } else { 0.0 },
        },
        "rank_distribution": {
            "rank_1": rank_buckets[0],
            "rank_2_3": rank_buckets[1],
            "rank_4_5": rank_buckets[2],
            "rank_6_10": rank_buckets[3],
            "rank_gt_10": rank_buckets[4],
        }
    })
}

type RobustnessStyleRow = (
    String,
    String,
    Vec<(String, &'static str)>,
    Vec<(String, BTreeMap<String, String>)>,
);

fn build_description_robustness_suite() -> Vec<RobustnessStyleRow> {
    // 8 distinct customer intents across EN + PT-BR with 4 phrasing queries each (32 queries)
    // and 9 candidate description variants per intent!
    struct Spec {
        label: &'static str,
        queries: Vec<(&'static str, &'static str)>, // (query, lang)
        descs: Vec<(&'static str, &'static str)>,   // (style, desc)
    }
    let specs = vec![
        Spec {
            label: "duplicate_card_charge",
            queries: vec![
                ("Why did two identical transactions come off my card at checkout?", "en"),
                ("My statement shows billed twice for a single coffee purchase.", "en"),
                ("Fui cobrado duas vezes pela mesma compra no cartao.", "pt-BR"),
                ("Apareceram dois debitos identicos para um unico pedido.", "pt-BR"),
            ],
            descs: vec![
                ("label_only", "duplicate_card_charge"),
                ("short_desc", "Card billed twice"),
                ("natural_desc", "Customer reports two identical settled card charges for one purchase"),
                ("paraphrase_desc", "Simultaneous dual debit entries posted from a single merchant tap"),
                ("long_desc", "Detailed billing investigation where an issuer statement displays two cleared debit line items sharing merchant code, timestamp window, and exact monetary amount from one terminal event"),
                ("implicit_desc", "Available account balance dropped by double the receipt total after paying once"),
                ("cross_lingual_desc", "Cliente relata duas cobrancas identicas liquidadas no cartao para uma unica compra"),
                ("noisy_desc", "QUEUE#14 duplicate_card_charge // billed 2x!! [urgent-ops-tier2]"),
                ("overlapping_desc", "Customer account card payment transaction billing dispute regarding duplicate settled charge"),
            ],
        },
        Spec {
            label: "cancel_outgoing_transfer",
            queries: vec![
                ("Stop the bank wire I submitted five minutes ago before it clears.", "en"),
                ("Can you recall my pending outbound transfer immediately?", "en"),
                ("Preciso cancelar a transferencia bancaria que acabei de enviar.", "pt-BR"),
                ("Interromper remessa de envio antes da liquidacao.", "pt-BR"),
            ],
            descs: vec![
                ("label_only", "cancel_outgoing_transfer"),
                ("short_desc", "Cancel outgoing wire"),
                ("natural_desc", "Customer wants to stop and reverse a recently submitted outbound bank transfer"),
                ("paraphrase_desc", "Abort an un-settled outgoing payment instruction before clearing house settlement"),
                ("long_desc", "Time-critical recall workflow for a newly initiated outbound bank wire or instant transfer prior to beneficiary settlement window closing"),
                ("implicit_desc", "Wrong recipient IBAN typed a moment ago and money has not arrived yet"),
                ("cross_lingual_desc", "Cliente solicita cancelar e reverter transferencia de saida enviada agora pouco"),
                ("noisy_desc", "OPS-WIRE STOP! cancel_outgoing_transfer / recall remittance asap ##9"),
                ("overlapping_desc", "Customer account card payment transaction billing dispute regarding cancelling outbound transfer"),
            ],
        },
        Spec {
            label: "account_locked_login",
            queries: vec![
                ("I entered the wrong passcode three times and got locked out of the portal.", "en"),
                ("Access denied after password reset loop on mobile sign in.", "en"),
                ("Minha conta foi bloqueada apos errar a senha no aplicativo.", "pt-BR"),
                ("Nao consigo entrar no portal porque meu acesso esta suspenso por tentativas.", "pt-BR"),
            ],
            descs: vec![
                ("label_only", "account_locked_login"),
                ("short_desc", "Portal access locked"),
                ("natural_desc", "User cannot authenticate into portal due to automatic lockout after failed sign-ins"),
                ("paraphrase_desc", "Authentication credentials suspended following repeated invalid login attempts"),
                ("long_desc", "Security lockout state triggered automatically on mobile or web banking dashboard after consecutive wrong passcodes requiring identity re-verification to restore session entry"),
                ("implicit_desc", "Screen says wait twenty-four hours or contact support to sign in again"),
                ("cross_lingual_desc", "Usuario nao consegue autenticar no portal devido a bloqueio apos tentativas de senha"),
                ("noisy_desc", "AUTH_FAIL account_locked_login!! reset pwd lockout (no-2fa)"),
                ("overlapping_desc", "Customer account card payment transaction portal authentication dispute regarding login lockout"),
            ],
        },
        Spec {
            label: "increase_card_limit",
            queries: vec![
                ("Raise my monthly credit spending ceiling before I travel abroad.", "en"),
                ("I need a higher card purchasing cap for equipment costs.", "en"),
                ("Quero aumentar o limite mensal do meu cartao de credito.", "pt-BR"),
                ("Solicito expansao temporaria do teto de gastos no cartao.", "pt-BR"),
            ],
            descs: vec![
                ("label_only", "increase_card_limit"),
                ("short_desc", "Raise credit ceiling"),
                ("natural_desc", "Customer requests an upward adjustment to daily or monthly card credit spending limit"),
                ("paraphrase_desc", "Expand authorized purchasing capacity and maximum credit allocation threshold"),
                ("long_desc", "Underwriting evaluation request to temporarily or permanently raise maximum allowed monthly spend and POS ceiling on an active payment card"),
                ("implicit_desc", "Bookings exceed my current maximum credit line of two thousand dollars"),
                ("cross_lingual_desc", "Cliente solicita elevacao do teto mensal de gastos e limite de credito no cartao"),
                ("noisy_desc", "LIMIT++ increase_card_limit // ceiling bump request VIP"),
                ("overlapping_desc", "Customer account card payment transaction limit adjustment inquiry regarding credit ceiling increase"),
            ],
        },
        Spec {
            label: "international_fx_fee",
            queries: vec![
                ("Why is there an unexpected foreign currency conversion fee on my trip receipt?", "en"),
                ("High exchange rate surcharge added on euro purchase.", "en"),
                ("Por que cobraram taxa de cambio internacional na compra em euro?", "pt-BR"),
                ("Tarifa extra de moeda estrangeira nao esperada na fatura.", "pt-BR"),
            ],
            descs: vec![
                ("label_only", "international_fx_fee"),
                ("short_desc", "Foreign exchange surcharge"),
                ("natural_desc", "Customer questions unexpected currency conversion markup or cross-border fee"),
                ("paraphrase_desc", "Inquiry into overseas FX spread and multi-currency transaction tariff"),
                ("long_desc", "Post-settlement dispute or clarification covering dynamic currency conversion markup, FX spread percentage, and cross-border assessment fees on foreign merchant spend"),
                ("implicit_desc", "Receipt in Lisbon was 50 euros yet statement posted much more in dollars"),
                ("cross_lingual_desc", "Cliente questiona tarifa inesperada de conversao cambial e compra internacional"),
                ("noisy_desc", "FX_SPREAD? international_fx_fee! euro markup surcharge"),
                ("overlapping_desc", "Customer account card payment transaction billing dispute regarding international conversion fee"),
            ],
        },
        Spec {
            label: "damaged_package_refund",
            queries: vec![
                ("The glass monitor arrived cracked in the box so I want a full reimbursement.", "en"),
                ("Package delivered broken and shattered request money back.", "en"),
                ("O produto chegou quebrado na caixa e quero reembolso integral.", "pt-BR"),
                ("Recebi o item avariado no transporte solicito estorno.", "pt-BR"),
            ],
            descs: vec![
                ("label_only", "damaged_package_refund"),
                ("short_desc", "Damaged item refund"),
                ("natural_desc", "Customer seeks reimbursement because shipped merchandise arrived physically broken"),
                ("paraphrase_desc", "Full monetary return claimed for goods shattered during courier transit"),
                ("long_desc", "Merchant claims workflow triggered when physical parcels arrive cracked, dented, or inoperable requiring photo inspection and buyer refund payout"),
                ("implicit_desc", "Box corner crushed when courier left it and screen shows only spiderweb cracks"),
                ("cross_lingual_desc", "Cliente pede estorno financeiro pois a encomenda chegou fisicamente danificada"),
                ("noisy_desc", "RMA-BRK damaged_package_refund -> crushed box photo"),
                ("overlapping_desc", "Customer account card payment transaction refund dispute regarding physically damaged shipment"),
            ],
        },
        Spec {
            label: "report_lost_card",
            queries: vec![
                ("I left my wallet in a taxi please freeze my physical debit card right now.", "en"),
                ("Lost my plastic card somewhere downtown need immediate block.", "en"),
                ("Perdi minha carteira no onibus preciso bloquear o cartao fisico.", "pt-BR"),
                ("Extraviou meu cartao de debito quero congelar imediatamente.", "pt-BR"),
            ],
            descs: vec![
                ("label_only", "report_lost_card"),
                ("short_desc", "Block lost physical card"),
                ("natural_desc", "Customer reports misplaced or stolen card and needs immediate freeze and reissue"),
                ("paraphrase_desc", "Emergency hotlist and replacement order for missing physical payment credential"),
                ("long_desc", "High-priority fraud prevention control suspending a misplaced or stolen plastic payment card against contactless or chip transactions while ordering replacement mail delivery"),
                ("implicit_desc", "Cannot find my leather cardholder after commuting this morning"),
                ("cross_lingual_desc", "Cliente comunica extravio ou roubo do cartao e solicita bloqueio imediato e segunda via"),
                ("noisy_desc", "SOS LOST-CARD report_lost_card // taxi freeze!!"),
                ("overlapping_desc", "Customer account card payment transaction security dispute regarding misplaced lost plastic card"),
            ],
        },
        Spec {
            label: "cancel_recurring_plan",
            queries: vec![
                ("Stop billing my card every month for the streaming membership I no longer watch.", "en"),
                ("Unsubscribe and end auto-renewal on my annual software subscription.", "en"),
                ("Cancele a cobranca mensal recorrente dessa assinatura de plano.", "pt-BR"),
                ("Encerrar renovacao automatica do servico anual agora.", "pt-BR"),
            ],
            descs: vec![
                ("label_only", "cancel_recurring_plan"),
                ("short_desc", "End auto-renew subscription"),
                ("natural_desc", "Customer wants to terminate an ongoing recurring membership and stop future renewals"),
                ("paraphrase_desc", "Opt out of periodic subscription billing cycles before next scheduled debit"),
                ("long_desc", "Subscription lifecycle management canceling automated monthly or annual recurring billing agreements while preserving access until current paid cycle expiration"),
                ("implicit_desc", "Still getting billed 19.99 every thirtieth for an app I deleted months ago"),
                ("cross_lingual_desc", "Cliente deseja encerrar assinatura recorrente mensal e impedir futuras renovacoes automaticas"),
                ("noisy_desc", "CHURN cancel_recurring_plan [auto-renew OFF]"),
                ("overlapping_desc", "Customer account card payment transaction billing dispute regarding recurring subscription renewal"),
            ],
        },
    ];

    let styles = vec![
        "label_only",
        "short_desc",
        "natural_desc",
        "paraphrase_desc",
        "long_desc",
        "implicit_desc",
        "cross_lingual_desc",
        "noisy_desc",
        "overlapping_desc",
    ];

    let mut style_maps: Vec<(String, BTreeMap<String, String>)> = Vec::new();
    for st in &styles {
        let mut m = BTreeMap::new();
        for sp in &specs {
            let desc = sp
                .descs
                .iter()
                .find(|(s, _)| s == st)
                .map(|(_, d)| (*d).to_string())
                .unwrap();
            m.insert(sp.label.to_string(), desc);
        }
        style_maps.push(((*st).to_string(), m));
    }

    let mut flat_queries = Vec::new();
    for sp in &specs {
        for (q, lang) in &sp.queries {
            flat_queries.push((
                sp.label.to_string(),
                *lang,
                vec![(q.to_string(), sp.label.to_string())],
            ));
        }
    }
    // pack cleaner: return queries + style_maps
    let _ = flat_queries;
    let queries_out: Vec<(String, &'static str)> = specs
        .iter()
        .flat_map(|sp| {
            sp.queries
                .iter()
                .map(move |(q, _lang)| ((*q).to_string(), sp.label))
        })
        .collect();
    // Wait, store lang too cleanly via encoding into vec
    vec![(
        "suite_meta".to_string(),
        String::new(),
        queries_out,
        style_maps,
    )]
}

fn eval_desc_probes(
    model: Option<&SemanticCompilerModel>,
    probes: &[(String, String, &'static str)], // (query, lang, gold)
    style_maps: &[(String, BTreeMap<String, String>)],
) -> Value {
    let mut per_style = serde_json::Map::new();
    let mut nat_top1_preds: Vec<Option<String>> = Vec::new();
    let mut style_top1s = Vec::new();

    for (style, map) in style_maps {
        let cands: Vec<NamedCand> = map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        let mut top1 = 0usize;
        let mut r3 = 0usize;
        let mut r5 = 0usize;
        let mut cr = 0usize;
        let mut cov = 0usize;
        let mut mrr = 0.0f64;
        let mut preds = Vec::with_capacity(probes.len());
        let mut flips = 0usize;

        for (i, (q, _lang, gold)) in probes.iter().enumerate() {
            let (choice, abs, _reason, _conf, ranking, _) = rank_candidates_only(model, q, &cands);
            let top_pred = ranking.first().cloned();
            if style == "natural_desc" {
                nat_top1_preds.push(top_pred.clone());
            } else if i < nat_top1_preds.len() && nat_top1_preds[i] != top_pred {
                flips += 1;
            }
            preds.push(top_pred);
            let pos = ranking.iter().position(|l| l == gold);
            if pos == Some(0) {
                top1 += 1;
            }
            if pos.is_some_and(|p| p < 3) {
                r3 += 1;
            }
            if pos.is_some_and(|p| p < 5) {
                r5 += 1;
            }
            if let Some(p) = pos {
                mrr += 1.0 / (p as f64 + 1.0);
            }
            if !abs {
                cov += 1;
                if choice.as_deref() == Some(*gold) {
                    cr += 1;
                }
            }
        }
        let n = probes.len() as f64;
        let t1 = top1 as f64 / n;
        style_top1s.push(t1);
        per_style.insert(
            style.clone(),
            json!({
                "top1": t1,
                "recall_at_3": r3 as f64 / n,
                "recall_at_5": r5 as f64 / n,
                "mrr": mrr / n,
                "coverage": cov as f64 / n,
                "correct_resolution": cr as f64 / n,
                "rank1_flip_rate_vs_natural": if style == "natural_desc" { 0.0 } else { flips as f64 / n },
            }),
        );
    }
    let min_t1 = style_top1s.iter().copied().fold(1.0f64, f64::min);
    let max_t1 = style_top1s.iter().copied().fold(0.0f64, f64::max);
    let mean_t1 = style_top1s.iter().sum::<f64>() / style_top1s.len().max(1) as f64;
    json!({
        "mean_top1": mean_t1,
        "min_top1": min_t1,
        "max_top1": max_t1,
        "top1_spread": max_t1 - min_t1,
        "styles": per_style,
    })
}

fn oov_rate_on_cases(vocab: &[String], id_cases: &[IdCase]) -> Value {
    let vset: BTreeSet<&str> = vocab.iter().map(String::as_str).collect();
    let mut q_tot = 0usize;
    let mut q_hit = 0usize;
    let mut c_tot = 0usize;
    let mut c_hit = 0usize;
    for (q, cands, _) in id_cases {
        for raw_w in q.split(|c: char| !c.is_alphanumeric()) {
            let low = alr_models::quantity::fold_lower_ascii(raw_w);
            if low.len() >= 2 {
                q_tot += 1;
                if vset.contains(low.as_str()) {
                    q_hit += 1;
                }
            }
        }
        if let Some((_, d)) = cands.first() {
            for raw_w in d.split(|c: char| !c.is_alphanumeric()) {
                let low = alr_models::quantity::fold_lower_ascii(raw_w);
                if low.len() >= 2 {
                    c_tot += 1;
                    if vset.contains(low.as_str()) {
                        c_hit += 1;
                    }
                }
            }
        }
    }
    json!({
        "query_tokens": q_tot,
        "query_vocab_oov_rate": 1.0 - (q_hit as f64 / q_tot.max(1) as f64),
        "cand_sample_tokens": c_tot,
        "cand_vocab_oov_rate": 1.0 - (c_hit as f64 / c_tot.max(1) as f64),
    })
}

fn main() {
    let lock: V94SelectionLock = read_json("data/datasets/dev_export/v9_4_cache/selection.json");
    let primary_entry = &lock.locked[&lock.primary_candidate];
    let raw = std::fs::read(&primary_entry.path).unwrap();
    assert_eq!(sha256_hex(&raw), primary_entry.sha256);
    let m94 = SemanticCompilerModel::from_bytes(&raw).unwrap();

    let splits: NaturalSplits = read_json("data/eval/v9/natural_splits.json");
    let bank_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/banking77_descriptions.json");
    let clinc_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/clinc150_descriptions.json");
    let (dev_views, _, _) = collect_dev_eval_views(&splits, &bank_descs, &clinc_descs);

    let v93_rows: Vec<V93ReasoningRow> = read_jsonl("data/eval/v9/v9_3_reasoning_suite.jsonl");
    let v93_meta: SuiteMeta = read_json("data/eval/v9/v9_3_reasoning_meta.json");
    let fams: Vec<String> = v93_meta.unseen_eval_families.keys().cloned().collect();
    let nn_en_pool: Vec<NamedCand> = fams
        .iter()
        .map(|f| (f.clone(), v93_meta.unseen_eval_families[f].desc_en.clone()))
        .collect();
    let nn_pt_pool: Vec<NamedCand> = fams
        .iter()
        .map(|f| (f.clone(), v93_meta.unseen_eval_families[f].desc_pt.clone()))
        .collect();
    let (mut nn_en_id, mut nn_en_miss, mut nn_pt_id, mut nn_pt_miss) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for r in v93_rows
        .iter()
        .filter(|r| r.split == "eval" && r.task == "near_neighbor_choice")
    {
        if r.language == "en" {
            if r.label == "__missing__" {
                nn_en_miss.push((r.text.clone(), nn_en_pool.clone()));
            } else {
                nn_en_id.push((r.text.clone(), nn_en_pool.clone(), r.family.clone()));
            }
        } else if r.label == "__missing__" {
            nn_pt_miss.push((r.text.clone(), nn_pt_pool.clone()));
        } else {
            nn_pt_id.push((r.text.clone(), nn_pt_pool.clone(), r.family.clone()));
        }
    }

    let split_list: Vec<(&str, &Vec<IdCase>, &Vec<OosCase>)> = vec![
        (
            "banking77",
            &dev_views["banking77"].0,
            &dev_views["banking77"].1,
        ),
        (
            "banking77_paraphrase",
            &dev_views["banking77_paraphrase"].0,
            &dev_views["banking77_paraphrase"].1,
        ),
        (
            "clinc150",
            &dev_views["clinc150"].0,
            &dev_views["clinc150"].1,
        ),
        (
            "clinc150_paraphrase",
            &dev_views["clinc150_paraphrase"].0,
            &dev_views["clinc150_paraphrase"].1,
        ),
        (
            "clinc150_natural_oos",
            &dev_views["clinc150_natural_oos"].0,
            &dev_views["clinc150_natural_oos"].1,
        ),
        ("assin2", &dev_views["assin2"].0, &dev_views["assin2"].1),
        (
            "legacy_en",
            &dev_views["legacy_en"].0,
            &dev_views["legacy_en"].1,
        ),
        (
            "legacy_pt-BR",
            &dev_views["legacy_pt-BR"].0,
            &dev_views["legacy_pt-BR"].1,
        ),
        (
            "v91_bilingual_en",
            &dev_views["v91_bilingual_en"].0,
            &dev_views["v91_bilingual_en"].1,
        ),
        (
            "v91_bilingual_pt-BR",
            &dev_views["v91_bilingual_pt-BR"].0,
            &dev_views["v91_bilingual_pt-BR"].1,
        ),
        (
            "v92_untouched_en",
            &dev_views["v92_untouched_en"].0,
            &dev_views["v92_untouched_en"].1,
        ),
        (
            "v92_untouched_pt-BR",
            &dev_views["v92_untouched_pt-BR"].0,
            &dev_views["v92_untouched_pt-BR"].1,
        ),
        ("v93_near_neighbor_en", &nn_en_id, &nn_en_miss),
        ("v93_near_neighbor_pt_br", &nn_pt_id, &nn_pt_miss),
    ];

    let mut r0_map = serde_json::Map::new();
    let mut v94_map = serde_json::Map::new();
    let mut diag_export_lines = Vec::new();
    for (name, ids, miss) in &split_list {
        r0_map.insert(
            (*name).to_string(),
            detailed_ranking_and_acceptance(name, None, ids, miss),
        );
        v94_map.insert(
            (*name).to_string(),
            detailed_ranking_and_acceptance(name, Some(&m94), ids, miss),
        );
        for (i, (q, cands, gold)) in ids.iter().enumerate() {
            diag_export_lines.push(
                json!({
                    "split": name,
                    "kind": "id",
                    "idx": i,
                    "query": q,
                    "gold": gold,
                    "candidates": cands.iter().map(|(l, d)| json!({"label": l, "description": d})).collect::<Vec<_>>(),
                })
                .to_string(),
            );
        }
        for (i, (q, cands)) in miss.iter().enumerate() {
            diag_export_lines.push(
                json!({
                    "split": name,
                    "kind": "missing",
                    "idx": i,
                    "query": q,
                    "gold": Value::Null,
                    "candidates": cands.iter().map(|(l, d)| json!({"label": l, "description": d})).collect::<Vec<_>>(),
                })
                .to_string(),
            );
        }
    }
    std::fs::create_dir_all("data/cache").unwrap();
    std::fs::write(
        "data/cache/v9_5_diag_eval.jsonl",
        diag_export_lines.join("\n") + "\n",
    )
    .unwrap();

    write_pretty(
        "data/audit/v9/v9.5-ranking-diagnosis.json",
        &json!({
            "schema": 1,
            "note": "oracle_acceptance_upper_bound == Top-1 over candidate ranking, strictly diagnostic only (never reported as decision accuracy).",
            "lexical_r0": r0_map,
            "v94_dim96_seed11": v94_map,
        }),
    );

    // 2. Description Robustness Audit
    let desc_bundle = build_description_robustness_suite();
    let raw_probes = &desc_bundle[0].2;
    let style_maps = &desc_bundle[0].3;
    let probes_typed: Vec<(String, String, &'static str)> = raw_probes
        .iter()
        .enumerate()
        .map(|(i, (q, gold))| {
            let lang = if (i % 4) < 2 { "en" } else { "pt-BR" };
            (q.clone(), lang.to_string(), *gold)
        })
        .collect();
    let r0_desc = eval_desc_probes(None, &probes_typed, style_maps);
    let v94_desc = eval_desc_probes(Some(&m94), &probes_typed, style_maps);

    let mut desc_export = Vec::new();
    for (style, map) in style_maps {
        let cands: Vec<Value> = map
            .iter()
            .map(|(k, v)| json!({"label": k, "description": v}))
            .collect();
        for (i, (q, lang, gold)) in probes_typed.iter().enumerate() {
            desc_export.push(
                json!({
                    "style": style,
                    "idx": i,
                    "lang": lang,
                    "query": q,
                    "gold": gold,
                    "candidates": cands,
                })
                .to_string(),
            );
        }
    }
    std::fs::write(
        "data/cache/v9_5_desc_probes.jsonl",
        desc_export.join("\n") + "\n",
    )
    .unwrap();

    write_pretty(
        "data/audit/v9/v9.5-description-robustness.json",
        &json!({
            "schema": 1,
            "probe_count": probes_typed.len(),
            "intents_count": 8,
            "styles_count": style_maps.len(),
            "lexical_r0": r0_desc,
            "v94_dim96_seed11": v94_desc,
        }),
    );

    // 3. Training Capacity & Feature Parity Audit
    let vocab_q_bytes = m94.spec.vocab.len() * m94.spec.dim;
    let subword_q_bytes = m94.spec.subword_buckets * m94.spec.dim;
    let v92_static_bytes = vocab_q_bytes
        + subword_q_bytes
        + (m94.spec.proj_q.len()
            + m94.spec.proj_c.len()
            + m94.spec.proj_q_bias.len()
            + m94.spec.proj_c_bias.len()
            + m94.spec.ctx_proj_left.len()
            + m94.spec.ctx_proj_right.len()
            + m94.spec.ctx_neg_proj.len()
            + m94.spec.ctx_gate_weights.len()
            + m94.spec.hadamard_weights.len()
            + m94.spec.head_weights.len()
            + m94.spec.extra_head_weights.len()
            + m94.spec.vocab_idf.len()
            + m94.spec.vocab_scales.len()
            + m94.spec.subword_scales.len())
            * 4;
    let v93_bytes = m94
        .spec
        .v93
        .as_ref()
        .map(|v| v.weight_ram_bytes())
        .unwrap_or(0);
    let v94_bytes = m94
        .spec
        .v94
        .as_ref()
        .map(|v| v.weight_ram_bytes())
        .unwrap_or(0);
    let total_bytes = m94.weight_ram_bytes();

    write_pretty(
        "data/audit/v9/v9.5-training-capacity.json",
        &json!({
            "schema": 1,
            "primary_candidate": lock.primary_candidate,
            "weight_ram_bytes_reported": primary_entry.weight_ram_bytes,
            "weight_ram_bytes_computed": total_bytes,
            "component_breakdown_bytes": {
                "v92_frozen_vocab_subword_projections": v92_static_bytes,
                "vocab_q_int8_bytes": vocab_q_bytes,
                "vocab_size": m94.spec.vocab.len(),
                "subword_q_int8_bytes": subword_q_bytes,
                "subword_buckets": m94.spec.subword_buckets,
                "dim": m94.spec.dim,
                "v93_sequence_bigru_xattn_noul": v93_bytes,
                "v94_score_and_decoupled_choice": v94_bytes,
                "fraction_frozen_in_v93_v94": v92_static_bytes as f64 / total_bytes.max(1) as f64,
            },
            "structural_diagnosis": [
                "V9.3 and V9.4 froze ALL V9.2 word embeddings (vocab_q), subword buckets (subword_q), and contextual projections (ctx_proj_*).",
                "V9.3 BiGRU + CrossAttention trained exclusively on Noul 3-way entailment/contradiction/neutral pairs, NEVER on multi-candidate Choice contrastive ranking or multilingual paraphrase retrieval.",
                "V9.4 Score froze both V9.2 and V9.3 representations and trained only 4-dim latent_proj + small level MLP + 16-weight direct_weights + 3x16 Choice policy heads.",
                "Tokenization uses regex ASCII-folded word stems + FNV-1a hashed char n-grams rather than true multilingual SentencePiece/Unigram subword tokenization matching e5-small/mDeBERTa."
            ],
            "oov_rates": {
                "banking77": oov_rate_on_cases(&m94.spec.vocab, &dev_views["banking77"].0),
                "banking77_paraphrase": oov_rate_on_cases(&m94.spec.vocab, &dev_views["banking77_paraphrase"].0),
                "v92_untouched_en": oov_rate_on_cases(&m94.spec.vocab, &dev_views["v92_untouched_en"].0),
                "v92_untouched_pt_br": oov_rate_on_cases(&m94.spec.vocab, &dev_views["v92_untouched_pt-BR"].0),
            }
        }),
    );

    println!("V9.5 Phase B Rust diagnosis completed cleanly.");
}
