//! V8 Track C: Massive Skill Index V2 evaluation.
//!
//! Compares the exhaustive V7 scan (`RetrievalMode::ExactScan`) with the V8
//! two-stage index (`RetrievalMode::Auto` -> `massive_retrieval_v2`) on four
//! clearly separated workload families:
//!
//! * `real_intents`        - real Banking77 + CLINC150 dev classes (quality gate)
//! * `synthetic_unique`    - one distinct code token per skill (rare-token queries)
//! * `synthetic_shared`    - skills drawn from a small shared vocabulary (high fanout)
//! * `synthetic_all_shared`- every skill has the identical prototype (worst case)
//!
//! Reports p50/p95/p99, throughput, build time, index RAM, candidate recall,
//! decision parity and the retrieval stage diagnostics.
//!
//! Run from the repository root:
//! ```text
//! cargo run -p alr-models --release --example v8_massive_index -- --out data/audit/v8/v8-massive-index.json
//! ```

use alr_models::compiled_store::{
    CompiledDomainIndex, RetrievalMode, COMPETING_EVIDENCE_LIMIT, MASSIVE_INDEX_MIN_SKILLS,
};
use alr_models::compression_v2::process_peak_rss_bytes;
use alr_models::decision_runtime::RiskClass;
use alr_models::external_datasets::DatasetStore;
use alr_models::knowledge::{
    CompiledSkill, KnowledgeCompiler, KnowledgeProposal, DEFAULT_ALLOWLISTED_CAPABILITIES,
};
use alr_models::learner::LabeledExample;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

const SEED: u64 = 0x9E37_79B9_7F4A_7C15;

// ---------------------------------------------------------------------------
// Deterministic PRNG (xorshift64*), so synthetic families are reproducible.
// ---------------------------------------------------------------------------
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.max(1))
    }
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

/// Alphabetic-only code so the production masking pipeline keeps it as a token.
fn alpha_code(i: usize) -> String {
    let mut n = i;
    let mut s = String::from("zq");
    for _ in 0..4 {
        s.push((b'a' + (n % 26) as u8) as char);
        n /= 26;
    }
    s
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Alphabetic-only vocabulary word (masking turns digit-bearing words into `ent`).
fn alpha_word(i: usize) -> String {
    let mut n = i;
    let mut s = String::from("te");
    for _ in 0..3 {
        s.push((b'a' + (n % 26) as u8) as char);
        n /= 26;
    }
    s
}

fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

// ---------------------------------------------------------------------------
// Latency sampling
// ---------------------------------------------------------------------------
struct Latency {
    count: usize,
    p50_us: f64,
    p95_us: f64,
    p99_us: f64,
    mean_us: f64,
    max_us: f64,
    req_per_sec: f64,
}

impl Latency {
    fn empty() -> Self {
        Self {
            count: 0,
            p50_us: 0.0,
            p95_us: 0.0,
            p99_us: 0.0,
            mean_us: 0.0,
            max_us: 0.0,
            req_per_sec: 0.0,
        }
    }

    fn from_samples(mut samples: Vec<u128>, wall_secs: f64) -> Self {
        if samples.is_empty() {
            return Self::empty();
        }
        samples.sort_unstable();
        let n = samples.len();
        let pct = |num: usize, den: usize| samples[(n - 1) * num / den] as f64 / 1_000.0;
        let mean = samples.iter().sum::<u128>() as f64 / n as f64 / 1_000.0;
        Self {
            count: n,
            p50_us: round2(pct(50, 100)),
            p95_us: round2(pct(95, 100)),
            p99_us: round2(pct(99, 100)),
            mean_us: round2(mean),
            max_us: round2(samples[n - 1] as f64 / 1_000.0),
            req_per_sec: round2(if wall_secs > 0.0 {
                n as f64 / wall_secs
            } else {
                0.0
            }),
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "count": self.count,
            "p50_us": self.p50_us,
            "p95_us": self.p95_us,
            "p99_us": self.p99_us,
            "mean_us": self.mean_us,
            "max_us": self.max_us,
            "req_per_sec": self.req_per_sec,
        })
    }
}

// ---------------------------------------------------------------------------
// Workloads
// ---------------------------------------------------------------------------
#[derive(Clone)]
struct Query {
    text: String,
    expected: Option<String>,
}

struct Family {
    name: &'static str,
    kind: &'static str,
    note: &'static str,
    skills: Vec<CompiledSkill>,
    queries: Vec<Query>,
    tiers: Vec<usize>,
}

fn prototype_skill(
    skill_id: &str,
    intent: &str,
    tokens: &[String],
    negatives: &[Vec<String>],
    threshold: f32,
) -> CompiledSkill {
    let pos: Vec<(String, f32)> = tokens.iter().map(|t| (t.clone(), 1.0f32)).collect();
    let neg_map: BTreeMap<String, Vec<(String, f32)>> = negatives
        .iter()
        .enumerate()
        .map(|(i, toks)| {
            (
                format!("neg-{i}"),
                toks.iter().map(|t| (t.clone(), 1.0f32)).collect(),
            )
        })
        .collect();
    serde_json::from_value(json!({
        "schema": 1,
        "skill_id": skill_id,
        "tenant_id": "v8-bench",
        "intent": intent,
        "domain": "v8-bench",
        "version": 1,
        "artifact_type": "compiled_skill",
        "positive_prototype": pos,
        "negative_prototypes": neg_map,
        "decision_threshold": threshold,
        "risk_policy": "advisory",
        "lifecycle_state": "active",
        "validation": {
            "min_accuracy": 0.0,
            "accuracy": 1.0,
            "positives_passed": 1,
            "positives_total": 1,
            "negatives_passed": 1,
            "negatives_total": 1
        },
        "provenance": "v8-massive-index-bench:synthetic",
        "required_capabilities": [],
        "model_dependencies": [],
        "calibration_artifact": null,
        "revoked": false,
        "revocation_state": "none"
    }))
    .expect("synthetic compiled skill must deserialize")
}

/// Prototype token set produced by the same lexical pipeline the query uses
/// (entity masking + truncated-token prefix features), so synthetic prototypes
/// are comparable to queries instead of being lexical subsets.
fn tokens_of(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let masked = alr_models::learner::mask_entities(text);
    for tok in alr_models::learner::tokenize(&masked) {
        if tok.chars().count() >= 6 {
            let end = tok
                .char_indices()
                .nth(5)
                .map(|(i, _)| i)
                .unwrap_or(tok.len());
            let prefixed = format!("#{}", &tok[..end]);
            if !out.contains(&prefixed) {
                out.push(prefixed);
            }
        }
        if !out.contains(&tok) {
            out.push(tok);
        }
    }
    out
}

fn family_unique(seed: u64, tiers: Vec<usize>) -> Family {
    let mut rng = Rng::new(seed);
    let verbs = [
        "authorize",
        "reconcile",
        "audit",
        "expedite",
        "suspend",
        "escalate",
        "archive",
    ];
    let objects = [
        "ledger", "manifest", "schedule", "voucher", "rebate", "mandate", "escrow",
    ];
    let max = *tiers.last().unwrap();
    let mut skills = Vec::with_capacity(max);
    let mut queries = Vec::new();
    for i in 0..max {
        let intent = format!("unique_{i:06}");
        let code = alpha_code(i);
        let verb = *rng.pick(&verbs);
        let object = *rng.pick(&objects);
        let text = format!("please {verb} the {object} ticket {code} immediately");
        let tokens = tokens_of(&text);
        skills.push(prototype_skill(
            &format!("sk-u-{i:06}"),
            &intent,
            &tokens,
            &[],
            0.08,
        ));
        if i % (max / 64).max(1) == 0 {
            queries.push(Query {
                text,
                expected: Some(intent),
            });
        }
    }
    Family {
        name: "synthetic_unique",
        kind: "controlled_synthetic_unique_token",
        note: "Each skill owns a rare code token; queries are template + code. Favorable for retrieval.",
        skills,
        queries,
        tiers,
    }
}

fn family_shared(seed: u64, tiers: Vec<usize>) -> Family {
    let mut rng = Rng::new(seed);
    let vocab: Vec<String> = (0..160).map(alpha_word).collect();
    let max = *tiers.last().unwrap();
    let mut skills = Vec::with_capacity(max);
    for i in 0..max {
        let mut tokens: Vec<String> = Vec::new();
        while tokens.len() < 6 {
            let t = rng.pick(&vocab).clone();
            if !tokens.contains(&t) {
                tokens.push(t);
            }
        }
        let intent = format!("shared_{i:06}");
        let next = (i + 1) % max;
        let mut neg_tokens: Vec<String> = Vec::new();
        while neg_tokens.len() < 4 {
            let t = rng.pick(&vocab).clone();
            if !tokens.contains(&t) && !neg_tokens.contains(&t) {
                neg_tokens.push(t);
            }
        }
        let _ = next;
        skills.push(prototype_skill(
            &format!("sk-s-{i:06}"),
            &intent,
            &tokens,
            &[neg_tokens],
            0.1,
        ));
    }
    let mut queries = Vec::new();
    for i in 0..48usize {
        let skill = &skills[(i * 7919) % max];
        let toks: Vec<String> = skill
            .positive_prototype
            .iter()
            .map(|t| t.0.clone())
            .collect();
        queries.push(Query {
            text: toks.join(" "),
            expected: Some(skill.intent.clone()),
        });
    }
    for _ in 0..24usize {
        let mut toks: Vec<String> = Vec::new();
        while toks.len() < 8 {
            let t = rng.pick(&vocab).clone();
            if !toks.contains(&t) {
                toks.push(t);
            }
        }
        queries.push(Query {
            text: toks.join(" "),
            expected: None,
        });
    }
    Family {
        name: "synthetic_shared",
        kind: "controlled_synthetic_shared_vocabulary",
        note:
            "Uniform term weights over a 160-word vocabulary; posting fanout is uniform and high.",
        skills,
        queries,
        tiers,
    }
}

fn family_all_shared(tiers: Vec<usize>) -> Family {
    let max = *tiers.last().unwrap();
    let base = tokens_of("shared template phrase for every single skill in this bank");
    let mut skills = Vec::with_capacity(max);
    for i in 0..max {
        skills.push(prototype_skill(
            &format!("sk-a-{i:06}"),
            &format!("allshared_{i:06}"),
            &base,
            &[],
            0.08,
        ));
    }
    let queries = vec![Query {
        text: "shared template phrase for every single skill in this bank".to_string(),
        expected: None,
    }];
    Family {
        name: "synthetic_all_shared",
        kind: "artificial_worst_case_all_shared",
        note: "Every skill has the identical prototype, so no term is selective: retrieval must fall back to a full scan.",
        skills,
        queries,
        tiers,
    }
}

fn family_real(tiers: Vec<usize>) -> Option<Family> {
    let store = DatasetStore::from_env();
    let b77 = store.load_dev_intent_bundle("banking77").ok()?;
    let clinc = store.load_dev_intent_bundle("clinc150").ok()?;
    let compiler = KnowledgeCompiler::default();

    struct Class {
        label: String,
        proto: Vec<String>,
        neg: Vec<String>,
        val: Vec<String>,
    }
    let mut classes: Vec<Class> = Vec::new();
    for (prefix, bundle) in [("b77", &b77), ("clinc", &clinc)] {
        let mut dev: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for ex in &bundle.train {
            if ex.is_oos || ex.label == "oos" {
                continue;
            }
            dev.entry(ex.label.clone())
                .or_default()
                .push(ex.text.clone());
        }
        let mut val: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for ex in &bundle.validation {
            if ex.is_oos || ex.label == "oos" {
                continue;
            }
            val.entry(ex.label.clone())
                .or_default()
                .push(ex.text.clone());
        }
        let mut labels: Vec<&String> = dev.keys().collect();
        labels.sort();
        let snapshot: Vec<(String, Vec<String>)> = labels
            .iter()
            .map(|l| ((*l).clone(), dev[*l].clone()))
            .collect();
        for (idx, (label, texts)) in snapshot.iter().enumerate() {
            if texts.len() < 3 {
                continue;
            }
            let mut proto: Vec<String> = texts.iter().take(4).cloned().collect();
            proto.extend(
                snapshot[(idx + 1) % snapshot.len()]
                    .1
                    .iter()
                    .take(1)
                    .cloned(),
            );
            let neg = snapshot[(idx + 1) % snapshot.len()]
                .1
                .iter()
                .take(2)
                .cloned()
                .collect();
            let vals = val.get(label).cloned().unwrap_or_default();
            classes.push(Class {
                label: format!("{prefix}_{label}"),
                proto,
                neg,
                val: vals.into_iter().take(20).collect(),
            });
        }
    }

    let mut skills: Vec<CompiledSkill> = Vec::new();
    let mut queries: Vec<Query> = Vec::new();
    for (i, class) in classes.iter().enumerate() {
        let intent = class.label.clone();
        let skill_id = format!("sk-r-{i:04}");
        let mut examples: Vec<LabeledExample> = class
            .proto
            .iter()
            .map(|t| LabeledExample::new(t.clone(), intent.clone()))
            .collect();
        for neg in &class.neg {
            examples.push(LabeledExample::new(neg.clone(), "other".to_string()));
        }
        let mut proposal =
            KnowledgeProposal::from_examples(&skill_id, &intent, "v8-bench", examples);
        proposal.positive_checks = class.proto.iter().take(2).cloned().collect();
        proposal.negative_checks = class.neg.iter().take(1).cloned().collect();
        proposal.required_capabilities = vec!["classify_intent".into()];
        let Ok(mut compiled) = compiler.compile(&proposal) else {
            continue;
        };
        compiled.lifecycle_state = "active".into();
        compiled.revoked = false;
        let _ = DEFAULT_ALLOWLISTED_CAPABILITIES;
        for text in &class.val {
            queries.push(Query {
                text: text.clone(),
                expected: Some(intent.clone()),
            });
        }
        skills.push(compiled);
    }
    if skills.len() < 25 || queries.is_empty() {
        return None;
    }
    Some(Family {
        name: "real_intents",
        kind: "real_dataset_classes",
        note:
            "Real Banking77 + CLINC150 dev classes compiled by the production knowledge compiler.",
        skills,
        queries,
        tiers,
    })
}

// ---------------------------------------------------------------------------
// Tier measurement
// ---------------------------------------------------------------------------
fn measure<F>(queries: &[&Query], iters: usize, mut f: F) -> Latency
where
    F: FnMut(&str),
{
    let start = Instant::now();
    let mut samples: Vec<u128> = Vec::with_capacity(iters);
    for i in 0..iters {
        let q = queries[i % queries.len()].text.as_str();
        let t0 = Instant::now();
        f(q);
        samples.push(t0.elapsed().as_nanos());
    }
    Latency::from_samples(samples, start.elapsed().as_secs_f64())
}

fn run_tier(family: &Family, k: usize) -> Value {
    let slice = &family.skills[..k.min(family.skills.len())];
    let tier_intents: std::collections::BTreeSet<&str> =
        slice.iter().map(|s| s.intent.as_str()).collect();

    // Only queries answerable from this tier are meaningful for accuracy; the
    // unfiltered set would mostly ask about skills the tier does not contain.
    let mut queries: Vec<&Query> = family
        .queries
        .iter()
        .filter(|q| match &q.expected {
            Some(e) => tier_intents.contains(e.as_str()),
            None => true,
        })
        .collect();
    if queries.len() < 8 {
        queries = family.queries.iter().collect();
    }

    let t0 = Instant::now();
    let exact =
        CompiledDomainIndex::build_with_retrieval("v8-bench", slice, RetrievalMode::ExactScan);
    let exact_build_ms = round2(t0.elapsed().as_secs_f64() * 1000.0);

    let t0 = Instant::now();
    let massive = CompiledDomainIndex::build_with_retrieval("v8-bench", slice, RetrievalMode::Auto);
    let massive_build_ms = round2(t0.elapsed().as_secs_f64() * 1000.0);

    for q in queries.iter().take(10) {
        let _ = exact.evaluate(&q.text, 0.05, None, RiskClass::Informational);
        let _ = massive.evaluate(&q.text, 0.05, None, RiskClass::Informational);
    }

    let mass_iters = if k >= 2_500 { 800 } else { 2_000 };
    let exact_iters = if k >= 2_500 {
        4
    } else if k >= 500 {
        20
    } else {
        150
    };

    let exact_lat = measure(&queries, exact_iters, |q| {
        let _ = exact.evaluate(q, 0.05, None, RiskClass::Informational);
    });
    let mass_lat = measure(&queries, mass_iters, |q| {
        let _ = massive.evaluate(q, 0.05, None, RiskClass::Informational);
    });

    // Quality: accuracy, coverage, selective accuracy and decision parity.
    let mut agree = 0usize;
    let mut compared = 0usize;
    let mut exact_hits = 0usize;
    let mut mass_hits = 0usize;
    let mut labeled = 0usize;
    let mut exact_matched = 0usize;
    let mut mass_matched = 0usize;
    let mut exact_false_accept = 0usize;
    let mut mass_false_accept = 0usize;
    let mut recall_hits = 0usize;
    let mut recall_total = 0usize;
    let mut postings_sum = 0usize;
    let mut candidates_sum = 0usize;
    let mut skipped_sum = 0usize;
    let mut probe_count = 0usize;
    let retrieval_active = massive.massive_index_active();

    for q in &queries {
        let a = exact.evaluate(&q.text, 0.05, None, RiskClass::Informational);
        let b = massive.evaluate(&q.text, 0.05, None, RiskClass::Informational);
        compared += 1;
        if a.matched == b.matched && a.intent == b.intent && a.skill_id == b.skill_id {
            agree += 1;
        }
        if a.matched {
            exact_matched += 1;
        }
        if b.matched {
            mass_matched += 1;
        }
        if let Some(expected) = &q.expected {
            labeled += 1;
            match (a.matched, a.intent.as_deref() == Some(expected.as_str())) {
                (true, true) => exact_hits += 1,
                (true, false) => exact_false_accept += 1,
                _ => {}
            }
            match (b.matched, b.intent.as_deref() == Some(expected.as_str())) {
                (true, true) => mass_hits += 1,
                (true, false) => mass_false_accept += 1,
                _ => {}
            }
        }
        if retrieval_active {
            if let Some(probe) = massive.probe_retrieval(&q.text) {
                probe_count += 1;
                postings_sum += probe.stats.postings_traversed as usize;
                candidates_sum += probe.candidates.len();
                skipped_sum += probe.stats.terms_skipped as usize;
                if let Some(winner) = a.skill_id.as_deref() {
                    if let Some(idx) = massive.skill_index_of(winner) {
                        recall_total += 1;
                        if probe.candidates.contains(&idx) {
                            recall_hits += 1;
                        }
                    }
                }
            }
        }
    }

    json!({
        "skills": k,
        "tier_queries": queries.len(),
        "exact_build_ms": exact_build_ms,
        "massive_build_ms": massive_build_ms,
        "index_ram_bytes_exact": exact.total_ram_bytes(),
        "index_ram_bytes_massive": massive.total_ram_bytes(),
        "massive_active": retrieval_active,
        "exact_latency": exact_lat.to_json(),
        "massive_latency": mass_lat.to_json(),
        "speedup_p50_x": if mass_lat.p50_us > 0.0 {
            round2(exact_lat.p50_us / mass_lat.p50_us)
        } else {
            0.0
        },
        "decision_parity": if compared > 0 { round4(agree as f64 / compared as f64) } else { 0.0 },
        "labeled_queries": labeled,
        "accuracy_exact": if labeled > 0 { json!(round4(exact_hits as f64 / labeled as f64)) } else { Value::Null },
        "accuracy_massive": if labeled > 0 { json!(round4(mass_hits as f64 / labeled as f64)) } else { Value::Null },
        "coverage_exact": if compared > 0 { round4(exact_matched as f64 / compared as f64) } else { 0.0 },
        "coverage_massive": if compared > 0 { round4(mass_matched as f64 / compared as f64) } else { 0.0 },
        "selective_accuracy_exact": if exact_matched > 0 { json!(round4(exact_hits as f64 / exact_matched as f64)) } else { Value::Null },
        "selective_accuracy_massive": if mass_matched > 0 { json!(round4(mass_hits as f64 / mass_matched as f64)) } else { Value::Null },
        "false_accept_exact": exact_false_accept,
        "false_accept_massive": mass_false_accept,
        "candidate_recall": if recall_total > 0 { json!(round4(recall_hits as f64 / recall_total as f64)) } else { Value::Null },
        "candidate_recall_sample": recall_total,
        "mean_postings_traversed": if probe_count > 0 { round2(postings_sum as f64 / probe_count as f64) } else { 0.0 },
        "mean_candidates": if probe_count > 0 { round2(candidates_sum as f64 / probe_count as f64) } else { 0.0 },
        "mean_terms_skipped": if probe_count > 0 { round2(skipped_sum as f64 / probe_count as f64) } else { 0.0 },
    })
}

fn main() {
    let mut out_path = PathBuf::from("data/audit/v8/v8-massive-index.json");
    let args: Vec<String> = std::env::args().collect();
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--out" && i + 1 < args.len() {
            out_path = PathBuf::from(&args[i + 1]);
            i += 2;
        } else {
            i += 1;
        }
    }

    let mut families: Vec<Family> = Vec::new();
    if let Some(f) = family_real(vec![7, 25, 100, 200, 227]) {
        families.push(f);
    }
    families.push(family_unique(
        SEED,
        vec![100, 500, 1_000, 2_500, 5_000, 10_000, 25_000, 100_000],
    ));
    families.push(family_shared(
        SEED ^ 0xABCD_EF01,
        vec![100, 500, 1_000, 2_500, 5_000, 10_000, 25_000, 100_000],
    ));
    families.push(family_all_shared(vec![1_000, 10_000, 100_000]));

    let mut family_json = Vec::new();
    for family in &families {
        let mut tiers = Vec::new();
        for &k in &family.tiers {
            if k > family.skills.len() {
                continue;
            }
            eprintln!(
                "[v8] family={} tier={} skills={}",
                family.name,
                k,
                family.skills.len().min(k)
            );
            tiers.push(run_tier(family, k));
        }
        family_json.push(json!({
            "name": family.name,
            "kind": family.kind,
            "note": family.note,
            "available_skills": family.skills.len(),
            "queries": family.queries.len(),
            "tiers": tiers,
        }));
    }

    let report = json!({
        "phase": "v8-p2-massive-knowledge-index",
        "generated_at": chrono::Utc::now().to_rfc3339(),
        "toolchain": {
            "profile": "release",
            "rustc": option_env!("RUSTC_VERSION").unwrap_or("1.98.1"),
        },
        "host": {
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "cpu_count": std::thread::available_parallelism().map(|v| v.get()).unwrap_or(0),
        },
        "retrieval_policy": {
            "mode": "auto",
            "min_skills": MASSIVE_INDEX_MIN_SKILLS,
            "posting_budget_rule": "(96 + n/16).clamp(128, 8192)",
            "evidence_limit": COMPETING_EVIDENCE_LIMIT,
            "term_order": "ascending fanout, impact-ordered postings per term",
            "rerank": "exact skill-major merge join incl. every negative prototype",
        },
        "process_peak_rss_bytes": process_peak_rss_bytes(),
        "families": family_json,
        "limitations": [
            "synthetic families use unit-weight prototypes; real_intents uses the production compiler",
            "candidate recall is measured against the exhaustive scan on the same index build",
            "sealed_final and final_test partitions are not touched by this benchmark"
        ],
    });

    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&out_path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    println!("wrote {}", out_path.display());
}
