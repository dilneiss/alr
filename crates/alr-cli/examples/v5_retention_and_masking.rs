//! V5 Byte-Bounded Retention (§18) & Causal Entity Masking Ablation (§19).
//!
//! Runs strictly on development exports (`train`, `calibration`, `validation`):
//! - Part 1 (§18): Sequential 10-domain learning on CLINC150 (150 classes, 10 domains)
//!   across multiple domain orders + seeds, and sequential stream on Banking77,
//!   comparing `FIFO`, `LRU`, `Reservoir`, `Diversity`, `ClassBalancedReservoir`,
//!   and byte-capped memory budgets (`max_bytes`).
//! - Part 2 (§19): Causal ablation reconstructing the pre-masking baseline
//!   (`FeatureMaskMode::NoneRaw`) vs `FullMask` vs `SelectiveMask` vs `DualChannel`
//!   across identical splits/seeds on Banking77, CLINC150, entity-swap tests, and
//!   identity-dependent security checks.
//!
//! Outputs `data/audit/v5/v5-retention.json` and `data/audit/v5/v5-masking-ablation.json`.

use alr_models::classifiers::{LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier};
use alr_models::external_datasets::{DatasetStore, DevDatasetBundle, IntentExample};
use alr_models::learner::{
    mask_entities, mask_entities_selective, tokenize, BoundedExampleStore, EvictionPolicy,
    FeatureMaskMode, LabeledExample, PrototypeLearner,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

fn eval_prototype_subset(
    learner: &PrototypeLearner,
    rows: &[&IntentExample],
) -> (usize, usize, f64) {
    let mut hits = 0usize;
    let total = rows.len();
    for ex in rows {
        let p = learner.predict(&ex.text);
        if !p.abstained && p.label == ex.label {
            hits += 1;
        }
    }
    (hits, total, hits as f64 / total.max(1) as f64)
}

fn eval_clinc_sequential_retention(
    bundle: &DevDatasetBundle,
    policy: EvictionPolicy,
    cap_entries: usize,
    max_bytes: Option<usize>,
    domain_order: &[String],
) -> Value {
    let mut store = BoundedExampleStore::new(cap_entries, policy).with_min_per_label_floor(1);
    if let Some(bytes) = max_bytes {
        store = store.with_max_bytes(bytes);
    }

    let first_domain = &domain_order[0];
    let mut first_domain_after_phase1 = 0.0f64;
    let mut phase_early_accs: BTreeMap<String, f64> = BTreeMap::new();

    for (phase_i, dom) in domain_order.iter().enumerate() {
        // Take up to 40 training examples per domain (spanning all 15 classes of that domain).
        let dom_train: Vec<&IntentExample> = bundle
            .train
            .iter()
            .filter(|e| !e.is_oos && e.domain.as_deref() == Some(dom.as_str()))
            .collect();
        // Interleave classes within domain so 10-shot per class fits cleanly.
        let mut by_label: BTreeMap<&str, Vec<&IntentExample>> = BTreeMap::new();
        for ex in dom_train {
            by_label.entry(ex.label.as_str()).or_default().push(ex);
        }
        let max_round = by_label.values().map(|v| v.len()).max().unwrap_or(0).min(8);
        for r in 0..max_round {
            for items in by_label.values() {
                if let Some(ex) = items.get(r) {
                    store.insert(LabeledExample::new(&ex.text, &ex.label));
                }
            }
        }

        if phase_i == 0 {
            let mut l0 = PrototypeLearner::new().with_min_similarity(0.0);
            l0.fit_fresh(&store.examples());
            let v0: Vec<&IntentExample> = bundle
                .validation
                .iter()
                .filter(|e| !e.is_oos && e.domain.as_deref() == Some(first_domain.as_str()))
                .collect();
            first_domain_after_phase1 = eval_prototype_subset(&l0, &v0).2;
        }
        let mut l_dom = PrototypeLearner::new().with_min_similarity(0.0);
        l_dom.fit_fresh(&store.examples());
        let v_cur: Vec<&IntentExample> = bundle
            .validation
            .iter()
            .filter(|e| !e.is_oos && e.domain.as_deref() == Some(dom.as_str()))
            .collect();
        phase_early_accs.insert(dom.clone(), eval_prototype_subset(&l_dom, &v_cur).2);
    }

    // Final evaluation across ALL 10 domains after all phases completed.
    let mut final_learner = PrototypeLearner::new().with_min_similarity(0.0);
    final_learner.fit_fresh(&store.examples());

    let val_id: Vec<&IntentExample> = bundle
        .validation
        .iter()
        .filter(|e| !e.is_oos && e.label != "oos")
        .collect();
    let (all_hits, all_tot, all_acc) = eval_prototype_subset(&final_learner, &val_id);

    let v_first: Vec<&IntentExample> = bundle
        .validation
        .iter()
        .filter(|e| !e.is_oos && e.domain.as_deref() == Some(first_domain.as_str()))
        .collect();
    let first_domain_final = eval_prototype_subset(&final_learner, &v_first).2;

    let distinct_labels_retained = store.labels().len();
    let mut forgetting_sum = 0.0f64;
    for dom in domain_order {
        let v_d: Vec<&IntentExample> = bundle
            .validation
            .iter()
            .filter(|e| !e.is_oos && e.domain.as_deref() == Some(dom.as_str()))
            .collect();
        let fin_a = eval_prototype_subset(&final_learner, &v_d).2;
        let init_a = phase_early_accs.get(dom).copied().unwrap_or(fin_a);
        forgetting_sum += (init_a - fin_a).max(0.0);
    }
    let avg_forgetting = forgetting_sum / domain_order.len().max(1) as f64;

    json!({
        "policy": format!("{policy:?}"),
        "capacity_limit": cap_entries,
        "max_bytes": max_bytes,
        "stored_examples": store.len(),
        "estimated_bytes": store.estimated_bytes(),
        "evictions": store.evictions(),
        "seen_total": store.seen(),
        "classes_retained_of_150": distinct_labels_retained,
        "overall_val_accuracy": all_acc,
        "overall_val_hits": all_hits,
        "overall_val_total": all_tot,
        "first_domain_initial_acc": first_domain_after_phase1,
        "first_domain_final_acc": first_domain_final,
        "first_domain_forgetting": (first_domain_after_phase1 - first_domain_final).max(0.0),
        "mean_domain_forgetting": avg_forgetting,
    })
}

fn run_retention_experiment(ds_store: &DatasetStore) -> Result<Value, Box<dyn std::error::Error>> {
    println!(
        "\n=== PART 1 (§18): Byte-Bounded & Class-Balanced Retention (CLINC150 10 Domains) ==="
    );
    let clinc = ds_store.load_dev_intent_bundle("clinc150")?;
    let b77 = ds_store.load_dev_intent_bundle("banking77")?;

    let mut domains: Vec<String> = clinc
        .train
        .iter()
        .filter_map(|e| if e.is_oos { None } else { e.domain.clone() })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let order_fwd = domains.clone();
    domains.reverse();
    let order_rev = domains;

    let policies = [
        EvictionPolicy::Fifo,
        EvictionPolicy::Lru,
        EvictionPolicy::Reservoir,
        EvictionPolicy::Diversity,
        EvictionPolicy::ClassBalancedReservoir,
    ];

    let mut clinc_results = Vec::new();
    for (order_name, order) in [("forward", &order_fwd), ("reverse", &order_rev)] {
        for &policy in &policies {
            // Budget = 450 items (~3/class out of 1,200 streamed!) and 64 KB byte cap.
            let res_count = eval_clinc_sequential_retention(&clinc, policy, 450, None, order);
            let res_bytes =
                eval_clinc_sequential_retention(&clinc, policy, 10_000, Some(64 * 1024), order);
            if order_name == "forward" {
                println!(
                    "  CLINC {order_name} [{:<22}] 450cap: classes={}/150 acc={:.1}% first_dom={:.1}%->{:.1}% | 64KB: stored={} ({}B) classes={}/150 acc={:.1}%",
                    format!("{policy:?}"),
                    res_count["classes_retained_of_150"].as_u64().unwrap(),
                    res_count["overall_val_accuracy"].as_f64().unwrap() * 100.0,
                    res_count["first_domain_initial_acc"].as_f64().unwrap() * 100.0,
                    res_count["first_domain_final_acc"].as_f64().unwrap() * 100.0,
                    res_bytes["stored_examples"].as_u64().unwrap(),
                    res_bytes["estimated_bytes"].as_u64().unwrap(),
                    res_bytes["classes_retained_of_150"].as_u64().unwrap(),
                    res_bytes["overall_val_accuracy"].as_f64().unwrap() * 100.0,
                );
            }
            clinc_results.push(json!({
                "order": order_name,
                "count_budget_450": res_count,
                "byte_budget_64kb": res_bytes,
            }));
        }
    }

    // Banking77 single-domain streaming retention (cap = 308 ~ 4/class out of 2,310 streamed).
    let (b_stream, _) = b77.sample_balanced_train(11, 30);
    let mut b77_res = Vec::new();
    let val_b77: Vec<&IntentExample> = b77.validation.iter().collect();
    for &policy in &policies {
        let mut bs = BoundedExampleStore::new(308, policy).with_min_per_label_floor(2);
        for ex in &b_stream {
            bs.insert(LabeledExample::new(&ex.text, &ex.label));
        }
        let mut learner = PrototypeLearner::new().with_min_similarity(0.0);
        learner.fit_fresh(&bs.examples());
        let (_, _, acc) = eval_prototype_subset(&learner, &val_b77);
        println!(
            "  Banking77 stream 2310->308 [{:<22}] classes={}/77 val_acc={:.1}% bytes={}",
            format!("{policy:?}"),
            bs.labels().len(),
            acc * 100.0,
            bs.estimated_bytes()
        );
        b77_res.push(json!({
            "policy": format!("{policy:?}"),
            "stored": bs.len(),
            "estimated_bytes": bs.estimated_bytes(),
            "classes_retained_of_77": bs.labels().len(),
            "val_accuracy": acc,
        }));
    }

    Ok(json!({
        "experiment": "v5_byte_bounded_retention",
        "clinc150_10domain_sequential": clinc_results,
        "banking77_stream_retention": b77_res,
    }))
}

fn run_masking_ablation(ds_store: &DatasetStore) -> Result<Value, Box<dyn std::error::Error>> {
    println!("\n=== PART 2 (§19): Causal Entity Masking Ablation ===");
    let b77 = ds_store.load_dev_intent_bundle("banking77")?;
    let clinc = ds_store.load_dev_intent_bundle("clinc150")?;

    let modes = [
        ("none_raw_pre_masking", FeatureMaskMode::NoneRaw),
        ("full_mask_v4_default", FeatureMaskMode::FullMask),
        ("selective_mask", FeatureMaskMode::SelectiveMask),
        ("dual_channel", FeatureMaskMode::DualChannel),
    ];

    let mut bench_reports = serde_json::Map::new();
    for (ds_name, bundle) in [("banking77", &b77), ("clinc150", &clinc)] {
        let train_in: Vec<LabeledExample> = bundle
            .train
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos")
            .map(|e| LabeledExample::new(&e.text, &e.label))
            .collect();
        let val_in: Vec<&IntentExample> = bundle
            .validation
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos")
            .collect();

        let mut mode_rows = Vec::new();
        for (m_name, mode) in modes {
            let mut proto = PrototypeLearner::new()
                .with_min_similarity(0.0)
                .with_mask_mode(mode);
            proto.fit_fresh(&train_in);
            let (_, _, proto_acc) = eval_prototype_subset(&proto, &val_in);

            // Also test SparseLinearClassifier word+char with text transform matching each masking mode!
            let tr_transformed: Vec<String> = train_in
                .iter()
                .map(|e| match mode {
                    FeatureMaskMode::NoneRaw => e.text.clone(),
                    FeatureMaskMode::FullMask => mask_entities(&e.text),
                    FeatureMaskMode::SelectiveMask => mask_entities_selective(&e.text),
                    FeatureMaskMode::DualChannel => {
                        format!("{} {}", mask_entities(&e.text), e.text)
                    }
                })
                .collect();
            let tr_refs: Vec<&str> = tr_transformed.iter().map(String::as_str).collect();
            let tr_lbls: Vec<&str> = train_in.iter().map(|e| e.label.as_str()).collect();
            let linear = SparseLinearClassifier::fit(
                &tr_refs,
                &tr_lbls,
                SparseFeatureConfig::word_and_char_student(),
                &LinearTrainConfig {
                    c_reg: 4.0,
                    epochs: 40,
                    learning_rate: 0.10,
                    batch_size: 128,
                    seed: 11,
                },
            );
            let mut lin_hits = 0usize;
            for ex in &val_in {
                let q = match mode {
                    FeatureMaskMode::NoneRaw => ex.text.clone(),
                    FeatureMaskMode::FullMask => mask_entities(&ex.text),
                    FeatureMaskMode::SelectiveMask => mask_entities_selective(&ex.text),
                    FeatureMaskMode::DualChannel => {
                        format!("{} {}", mask_entities(&ex.text), ex.text)
                    }
                };
                if linear.predict(&q).label == ex.label {
                    lin_hits += 1;
                }
            }
            let lin_acc = lin_hits as f64 / val_in.len().max(1) as f64;
            println!(
                "  {ds_name:<9} [{m_name:<21}]: ProtoAcc={:.1}% | SparseLinAcc={:.1}%",
                proto_acc * 100.0,
                lin_acc * 100.0
            );
            mode_rows.push(json!({
                "mode": m_name,
                "prototype_val_acc": proto_acc,
                "sparse_linear_val_acc": lin_acc,
            }));
        }
        bench_reports.insert(ds_name.to_string(), Value::Array(mode_rows));
    }

    // Controlled paired tests:
    // (a) Entity-irrelevant swap (person/order/date changes must NOT flip intent!)
    // (b) Financial/numeric amount threshold (entity masking loses literal numbers!)
    // (c) Authorization / actor identity check (security boundary MUST inspect raw `tokenize`, never masked!)
    let irrelevant_train = vec![
        LabeledExample::new("Alice asked about order ORD-1001 damaged box", "damaged"),
        LabeledExample::new("Bob asked about order ORD-2002 missing item", "missing"),
    ];
    let irrelevant_tests = [
        ("Carol asked about order ORD-9999 damaged box", "damaged"),
        ("Dave asked about order ORD-8888 missing item", "missing"),
        ("Bob asked about order ORD-1001 damaged box", "damaged"),
        ("Alice asked about order ORD-2002 missing item", "missing"),
    ];
    let financial_train = vec![
        LabeledExample::new(
            "transfer amount R$ 15000 exceeds daily limit",
            "high_value_review",
        ),
        LabeledExample::new(
            "transfer amount R$ 50 within standard limit",
            "standard_transfer",
        ),
    ];
    let financial_tests = [
        (
            "transfer amount R$ 25000 exceeds daily limit",
            "high_value_review",
        ),
        (
            "transfer amount R$ 15000 daily limit check",
            "high_value_review",
        ),
        (
            "transfer amount R$ 40 within standard limit",
            "standard_transfer",
        ),
    ];

    let mut paired_cases = Vec::new();
    for (m_name, mode) in modes {
        let mut p_irr = PrototypeLearner::new()
            .with_min_similarity(0.0)
            .with_mask_mode(mode);
        p_irr.fit_fresh(&irrelevant_train);
        let irr_hits = irrelevant_tests
            .iter()
            .filter(|(q, exp)| p_irr.predict(q).label == *exp)
            .count();

        let mut p_fin = PrototypeLearner::new()
            .with_min_similarity(0.0)
            .with_mask_mode(mode);
        p_fin.fit_fresh(&financial_train);
        let fin_hits = financial_tests
            .iter()
            .filter(|(q, exp)| p_fin.predict(q).label == *exp)
            .count();

        // Authorization invariant: raw `tokenize` keeps actor `"alice"` distinct from `"bob"`,
        // whereas `mask_entities` collapses both capitalized names to `"ent"`.
        let masked_alice = mask_entities("Approve Alice for wire transfer");
        let masked_bob = mask_entities("Approve Bob for wire transfer");
        let raw_alice = tokenize("Approve Alice for wire transfer");
        let raw_bob = tokenize("Approve Bob for wire transfer");

        paired_cases.push(json!({
            "mode": m_name,
            "entity_irrelevant_accuracy": irr_hits as f64 / irrelevant_tests.len() as f64,
            "financial_value_accuracy": fin_hits as f64 / financial_tests.len() as f64,
            "security_raw_tokens_distinguish_actor": raw_alice != raw_bob,
            "masked_collapses_actor": masked_alice == masked_bob,
        }));
    }

    Ok(json!({
        "experiment": "v5_entity_masking_causal_ablation",
        "external_datasets": bench_reports,
        "paired_causal_probes": paired_cases,
    }))
}

fn write_json(path: &str, v: &Value) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(p) = Path::new(path).parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(v)?)?;
    println!("wrote {path}");
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ds_store = DatasetStore::from_env();
    let retention = run_retention_experiment(&ds_store)?;
    write_json("data/audit/v5/v5-retention.json", &retention)?;
    let masking = run_masking_ablation(&ds_store)?;
    write_json("data/audit/v5/v5-masking-ablation.json", &masking)?;
    Ok(())
}
