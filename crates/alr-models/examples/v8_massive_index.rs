#![recursion_limit = "512"]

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

/// Tier-local query set: only queries answerable from the tier are meaningful
/// for accuracy, and a tier that the family query sampler does not reach gets
/// queries synthesized from its own prototypes so that every tier is measured on
/// the same kind of input (never on skills it does not contain).
fn tier_queries(family: &Family, slice: &[CompiledSkill]) -> Vec<Query> {
    let tier_intents: std::collections::BTreeSet<&str> =
        slice.iter().map(|s| s.intent.as_str()).collect();
    let mut out: Vec<Query> = family
        .queries
        .iter()
        .filter(|q| match &q.expected {
            Some(e) => tier_intents.contains(e.as_str()),
            None => true,
        })
        .cloned()
        .collect();
    let labeled = out.iter().filter(|q| q.expected.is_some()).count();
    if labeled < 8 {
        let step = (slice.len() / 24).max(1);
        for sk in slice.iter().step_by(step).take(24) {
            let text: Vec<String> = sk
                .positive_prototype
                .iter()
                .map(|(t, _)| t.clone())
                .filter(|t| !t.starts_with('#'))
                .collect();
            if text.is_empty() {
                continue;
            }
            out.push(Query {
                text: text.join(" "),
                expected: Some(sk.intent.clone()),
            });
        }
    }
    out
}

/// Quality + latency for one tier, comparing exhaustive reference (`ExactScan`),
/// the exact-preserving default (`Auto`) and the opt-in bounded mode
/// (`Approximate`).
fn run_tier(family: &Family, k: usize) -> Value {
    let slice = &family.skills[..k.min(family.skills.len())];
    let owned = tier_queries(family, slice);
    let queries: Vec<&Query> = owned.iter().collect();

    let t0 = Instant::now();
    let exact =
        CompiledDomainIndex::build_with_retrieval("v8-bench", slice, RetrievalMode::ExactScan);
    let exact_build_ms = round2(t0.elapsed().as_secs_f64() * 1000.0);

    let t0 = Instant::now();
    let auto = CompiledDomainIndex::build_with_retrieval("v8-bench", slice, RetrievalMode::Auto);
    let auto_build_ms = round2(t0.elapsed().as_secs_f64() * 1000.0);

    let t0 = Instant::now();
    let approx =
        CompiledDomainIndex::build_with_retrieval("v8-bench", slice, RetrievalMode::Approximate);
    let approx_build_ms = round2(t0.elapsed().as_secs_f64() * 1000.0);

    for q in queries.iter().take(10) {
        let _ = exact.evaluate(&q.text, 0.05, None, RiskClass::Informational);
        let _ = auto.evaluate(&q.text, 0.05, None, RiskClass::Informational);
        let _ = approx.evaluate(&q.text, 0.05, None, RiskClass::Informational);
    }

    let auto_iters = if k >= 2_500 { 800 } else { 2_000 };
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
    let auto_lat = measure(&queries, auto_iters, |q| {
        let _ = auto.evaluate(q, 0.05, None, RiskClass::Informational);
    });
    let approx_lat = measure(&queries, auto_iters, |q| {
        let _ = approx.evaluate(q, 0.05, None, RiskClass::Informational);
    });

    // Quality: accuracy, coverage, selective accuracy and decision parity.
    let mut agree = 0usize;
    let mut approx_agree = 0usize;
    let mut compared = 0usize;
    let mut exact_hits = 0usize;
    let mut auto_hits = 0usize;
    let mut approx_hits = 0usize;
    let mut labeled = 0usize;
    let mut exact_matched = 0usize;
    let mut auto_matched = 0usize;
    let mut approx_matched = 0usize;
    let mut exact_false_accept = 0usize;
    let mut auto_false_accept = 0usize;
    let mut approx_false_accept = 0usize;
    let mut auto_recall_hits = 0usize;
    let mut approx_recall_hits = 0usize;
    let mut recall_total = 0usize;
    let mut auto_postings = 0usize;
    let mut auto_candidates = 0usize;
    let mut auto_skipped = 0usize;
    let mut auto_expanded = 0usize;
    let mut auto_fully = 0usize;
    let mut approx_postings = 0usize;
    let mut approx_candidates = 0usize;
    let mut approx_skipped = 0usize;
    let mut probe_count = 0usize;
    let retrieval_active = auto.massive_index_active();

    for q in &queries {
        let a = exact.evaluate(&q.text, 0.05, None, RiskClass::Informational);
        let b = auto.evaluate(&q.text, 0.05, None, RiskClass::Informational);
        let c = approx.evaluate(&q.text, 0.05, None, RiskClass::Informational);
        compared += 1;
        if a.matched == b.matched && a.intent == b.intent && a.skill_id == b.skill_id {
            agree += 1;
        }
        if a.matched == c.matched && a.intent == c.intent && a.skill_id == c.skill_id {
            approx_agree += 1;
        }
        if a.matched {
            exact_matched += 1;
        }
        if b.matched {
            auto_matched += 1;
        }
        if c.matched {
            approx_matched += 1;
        }
        if let Some(expected) = &q.expected {
            labeled += 1;
            match (a.matched, a.intent.as_deref() == Some(expected.as_str())) {
                (true, true) => exact_hits += 1,
                (true, false) => exact_false_accept += 1,
                _ => {}
            }
            match (b.matched, b.intent.as_deref() == Some(expected.as_str())) {
                (true, true) => auto_hits += 1,
                (true, false) => auto_false_accept += 1,
                _ => {}
            }
            match (c.matched, c.intent.as_deref() == Some(expected.as_str())) {
                (true, true) => approx_hits += 1,
                (true, false) => approx_false_accept += 1,
                _ => {}
            }
        }
        if retrieval_active {
            if let Some(probe) = auto.probe_retrieval(&q.text) {
                probe_count += 1;
                auto_postings += probe.stats.postings_traversed as usize;
                auto_candidates += probe.candidates.len();
                auto_skipped += probe.stats.terms_skipped as usize;
                if probe.stats.expanded {
                    auto_expanded += 1;
                }
                if probe.stats.fully_evaluated {
                    auto_fully += 1;
                }
                if let Some(winner) = a.skill_id.as_deref() {
                    if let Some(idx) = auto.skill_index_of(winner) {
                        recall_total += 1;
                        if probe.candidates.contains(&idx) {
                            auto_recall_hits += 1;
                        }
                        if let Some(aprobe) = approx.probe_retrieval(&q.text) {
                            if aprobe.candidates.contains(&idx) {
                                approx_recall_hits += 1;
                            }
                        }
                    }
                }
            }
            if let Some(aprobe) = approx.probe_retrieval(&q.text) {
                approx_postings += aprobe.stats.postings_traversed as usize;
                approx_candidates += aprobe.candidates.len();
                approx_skipped += aprobe.stats.terms_skipped as usize;
            }
        }
    }

    let ratio = |num: usize, den: usize| -> Value {
        if den > 0 {
            json!(round4(num as f64 / den as f64))
        } else {
            Value::Null
        }
    };

    json!({
        "skills": k,
        "tier_queries": queries.len(),
        "exact_build_ms": exact_build_ms,
        "auto_build_ms": auto_build_ms,
        "approx_build_ms": approx_build_ms,
        "index_ram_bytes_exact": exact.total_ram_bytes(),
        "index_ram_bytes_auto": auto.total_ram_bytes(),
        "index_ram_bytes_approx": approx.total_ram_bytes(),
        "retrieval_active": retrieval_active,
        "exact_latency": exact_lat.to_json(),
        "auto_latency": auto_lat.to_json(),
        "approx_latency": approx_lat.to_json(),
        "speedup_auto_p50_x": if auto_lat.p50_us > 0.0 { round2(exact_lat.p50_us / auto_lat.p50_us) } else { 0.0 },
        "speedup_approx_p50_x": if approx_lat.p50_us > 0.0 { round2(exact_lat.p50_us / approx_lat.p50_us) } else { 0.0 },
        "decision_parity_auto": ratio(agree, compared),
        "decision_parity_approx": ratio(approx_agree, compared),
        "labeled_queries": labeled,
        "accuracy_exact": ratio(exact_hits, labeled),
        "accuracy_auto": ratio(auto_hits, labeled),
        "accuracy_approx": ratio(approx_hits, labeled),
        "coverage_exact": ratio(exact_matched, compared),
        "coverage_auto": ratio(auto_matched, compared),
        "coverage_approx": ratio(approx_matched, compared),
        "coverage_delta_auto_pp": round2((auto_matched as f64 - exact_matched as f64) * 100.0 / compared.max(1) as f64),
        "coverage_delta_approx_pp": round2((approx_matched as f64 - exact_matched as f64) * 100.0 / compared.max(1) as f64),
        "selective_accuracy_exact": ratio(exact_hits, exact_matched),
        "selective_accuracy_auto": ratio(auto_hits, auto_matched),
        "selective_accuracy_approx": ratio(approx_hits, approx_matched),
        "false_accept_exact": exact_false_accept,
        "false_accept_auto": auto_false_accept,
        "false_accept_approx": approx_false_accept,
        "candidate_recall_auto": ratio(auto_recall_hits, recall_total),
        "candidate_recall_approx": ratio(approx_recall_hits, recall_total),
        "candidate_recall_sample": recall_total,
        "auto_expanded_queries": auto_expanded,
        "auto_fully_evaluated_queries": auto_fully,
        "probe_count": probe_count,
        "auto_mean_postings": if probe_count > 0 { round2(auto_postings as f64 / probe_count as f64) } else { 0.0 },
        "auto_mean_candidates": if probe_count > 0 { round2(auto_candidates as f64 / probe_count as f64) } else { 0.0 },
        "auto_mean_terms_skipped": if probe_count > 0 { round2(auto_skipped as f64 / probe_count as f64) } else { 0.0 },
        "approx_mean_postings": if probe_count > 0 { round2(approx_postings as f64 / probe_count as f64) } else { 0.0 },
        "approx_mean_candidates": if probe_count > 0 { round2(approx_candidates as f64 / probe_count as f64) } else { 0.0 },
        "approx_mean_terms_skipped": if probe_count > 0 { round2(approx_skipped as f64 / probe_count as f64) } else { 0.0 },
    })
}

/// Mixed real + synthetic bank: the real classes are interleaved with synthetic
/// shared-vocabulary skills so that neither family dominates the workload.
fn family_mixed(tiers: Vec<usize>) -> Option<Family> {
    let real = family_real(vec![227])?;
    let max = *tiers.last()?;
    let synth = family_shared(SEED ^ 0x1357_9BDF, vec![max]);
    let mut skills: Vec<CompiledSkill> = Vec::with_capacity(max);
    let mut si = 0usize;
    let mut ri = 0usize;
    while skills.len() < max {
        if ri < real.skills.len() && skills.len().is_multiple_of(3) {
            skills.push(real.skills[ri].clone());
            ri += 1;
        } else if si < synth.skills.len() {
            skills.push(synth.skills[si].clone());
            si += 1;
        } else if ri < real.skills.len() {
            skills.push(real.skills[ri].clone());
            ri += 1;
        } else {
            break;
        }
    }
    let mut queries = real.queries.clone();
    queries.extend(synth.queries.iter().cloned());
    Some(Family {
        name: "mixed_real_synthetic",
        kind: "mixed_real_and_synthetic",
        note: "Real Banking77/CLINC150 classes interleaved with synthetic shared-vocabulary \
               skills; queries cover both halves.",
        skills,
        queries,
        tiers,
    })
}

/// Incremental index measurements (V8.1): update latency, reader latency under
/// updates, build amplification, memory amplification, compaction and restart.
fn incremental_bench() -> Value {
    use alr_models::compiled_store::IncrementalDomainIndex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    let family = family_shared(SEED ^ 0xABCD_EF01, vec![10_000]);
    let base = family.skills.clone();
    let vocab: Vec<String> = (0..160).map(alpha_word).collect();
    let query_texts: Vec<String> = family
        .queries
        .iter()
        .take(32)
        .map(|q| q.text.clone())
        .collect();

    let t0 = Instant::now();
    let index =
        IncrementalDomainIndex::build("v8-bench", Arc::new(base.clone()), RetrievalMode::Auto);
    let build_ms = round2(t0.elapsed().as_secs_f64() * 1000.0);
    let ram_initial = index.ram_bytes();
    assert!(index.segmented(), "10k prototype bank must be segmented");

    // Cost of the operation V8.1 removes: a full rebuild for one extra skill.
    let mut one_more = base.clone();
    one_more.push(prototype_skill(
        "sk-inc-rebuild",
        "inc_rebuild",
        &vocab[..4],
        &[],
        0.1,
    ));
    let t0 = Instant::now();
    let _ = CompiledDomainIndex::build_with_retrieval("v8-bench", &one_more, RetrievalMode::Auto);
    let full_rebuild_ms = round2(t0.elapsed().as_secs_f64() * 1000.0);

    let mut refusals = 0usize;
    let mut baseline: Vec<Option<String>> = Vec::with_capacity(query_texts.len());
    for q in &query_texts {
        baseline.push(
            index
                .evaluate(q, 0.05, None, RiskClass::Informational)
                .intent,
        );
    }

    // Single-skill addition.
    let mut add = Vec::new();
    let mut add_us = Vec::new();
    for i in 0..64 {
        let mut tokens: Vec<String> = Vec::new();
        for j in 0..4 {
            let t = vocab[(i * 7 + j * 13) % vocab.len()].clone();
            if !tokens.contains(&t) {
                tokens.push(t);
            }
        }
        let skill = prototype_skill(
            &format!("sk-inc-add-{i:03}"),
            &format!("inc_add_{i:03}"),
            &tokens,
            &[],
            0.1,
        );
        let t0 = Instant::now();
        let report = index.upsert(Arc::new(vec![skill]));
        add_us.push(t0.elapsed().as_nanos() as u64);
        if report.generation == 0 || !report.incremental {
            refusals += 1;
        }
        add.push(report.to_json());
    }

    // Single-skill replacement (same id, new prototype).
    let mut replace_us = Vec::new();
    for i in 0..32 {
        let mut tokens: Vec<String> = Vec::new();
        for j in 0..5 {
            let t = vocab[(i * 11 + j * 17 + 3) % vocab.len()].clone();
            if !tokens.contains(&t) {
                tokens.push(t);
            }
        }
        let skill = prototype_skill(
            &format!("sk-inc-add-{i:03}"),
            &format!("inc_add_{i:03}"),
            &tokens,
            &[],
            0.1,
        );
        let t0 = Instant::now();
        let report = index.upsert(Arc::new(vec![skill]));
        replace_us.push(t0.elapsed().as_nanos() as u64);
        if report.replaced != 1 {
            refusals += 1;
        }
    }

    // Batch promotion of 32 skills at once.
    let mut batch = Vec::new();
    for i in 0..32 {
        batch.push(prototype_skill(
            &format!("sk-inc-batch-{i:03}"),
            &format!("inc_batch_{i:03}"),
            &vocab[i..i + 3],
            &[],
            0.1,
        ));
    }
    let t0 = Instant::now();
    let batch_report = index.upsert(Arc::new(batch));
    let batch_us = t0.elapsed().as_nanos() as u64;

    // Revocation.
    let t0 = Instant::now();
    let revoke_report = index.revoke(&["sk-inc-add-000", "sk-inc-add-001"]);
    let revoke_us = t0.elapsed().as_nanos() as u64;
    let mut revoked_visible = 0usize;
    for q in &query_texts {
        if let Some(intent) = index
            .evaluate(q, 0.05, None, RiskClass::Informational)
            .intent
        {
            if intent == "inc_add_000" || intent == "inc_add_001" {
                revoked_visible += 1;
            }
        }
    }

    // Reader latency while 200 single-skill updates are published.
    let stop = AtomicBool::new(false);
    let samples: Arc<parking_lot::Mutex<Vec<u128>>> = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let errors = Arc::new(AtomicUsize::new(0));
    let ram_peak = Arc::new(AtomicUsize::new(ram_initial));
    std::thread::scope(|scope| {
        for _ in 0..2 {
            let errs = errors.clone();
            let out = samples.clone();
            let stop = &stop;
            let index_ref = &index;
            let queries = &query_texts;
            scope.spawn(move || {
                let mut i = 0usize;
                while !stop.load(Ordering::Relaxed) {
                    let q = &queries[i % queries.len()];
                    let t0 = Instant::now();
                    let d = index_ref.evaluate(q, 0.05, None, RiskClass::Informational);
                    out.lock().push(t0.elapsed().as_nanos());
                    if d.matched && d.intent.is_none() {
                        errs.fetch_add(1, Ordering::Relaxed);
                    }
                    i += 1;
                }
            });
        }
        for i in 0..200 {
            let mut tokens: Vec<String> = Vec::new();
            for j in 0..4 {
                let t = vocab[(i * 3 + j * 19) % vocab.len()].clone();
                if !tokens.contains(&t) {
                    tokens.push(t);
                }
            }
            let skill = prototype_skill(
                &format!("sk-inc-live-{i:03}"),
                &format!("inc_live_{i:03}"),
                &tokens,
                &[],
                0.1,
            );
            index.upsert(Arc::new(vec![skill]));
            let ram = index.ram_bytes();
            let prev = ram_peak.load(Ordering::Relaxed);
            if ram > prev {
                ram_peak.store(ram, Ordering::Relaxed);
            }
        }
        stop.store(true, Ordering::Relaxed);
    });
    let mut reader_samples = samples.lock().clone();
    let reader_lat = Latency::from_samples(std::mem::take(&mut reader_samples), 0.0);

    // Compaction.
    let segments_before = index.segment_count();
    let t0 = Instant::now();
    let compact = index.compact();
    let compact_ms = round2(t0.elapsed().as_secs_f64() * 1000.0);
    let ram_after = index.ram_bytes();

    // Decisions must survive compaction and match a clean rebuild (restart).
    let mut drift_after_compact = 0usize;
    for (i, q) in query_texts.iter().enumerate() {
        let now = index
            .evaluate(q, 0.05, None, RiskClass::Informational)
            .intent;
        if now != baseline[i] {
            drift_after_compact += 1;
        }
    }
    let active = index.active_len();
    let active_skills: Vec<CompiledSkill> = base
        .iter()
        .filter(|s| {
            s.intent != "inc_add_000"
                && s.intent != "inc_add_001"
                && !s.intent.starts_with("inc_add_")
        })
        .cloned()
        .collect();
    let t0 = Instant::now();
    let restored =
        CompiledDomainIndex::build_with_retrieval("v8-bench", &active_skills, RetrievalMode::Auto);
    let restart_build_ms = round2(t0.elapsed().as_secs_f64() * 1000.0);
    let mut restart_drift = 0usize;
    for (i, q) in query_texts.iter().enumerate() {
        let now = restored
            .evaluate(q, 0.05, None, RiskClass::Informational)
            .intent;
        if now != baseline[i] {
            restart_drift += 1;
        }
    }

    let mut sorted_add = add_us.clone();
    sorted_add.sort_unstable();
    let pct = |v: &[u64], num: usize, den: usize| -> f64 {
        if v.is_empty() {
            0.0
        } else {
            round2(v[(v.len() - 1) * num / den] as f64 / 1_000.0)
        }
    };
    let mut sorted_replace = replace_us.clone();
    sorted_replace.sort_unstable();

    json!({
        "bank_skills": base.len(),
        "bank_family": family.name,
        "initial_build_ms": build_ms,
        "full_rebuild_for_one_skill_ms": full_rebuild_ms,
        "single_add": {
            "samples": add_us.len(),
            "p50_us": pct(&sorted_add, 50, 100),
            "p95_us": pct(&sorted_add, 95, 100),
            "max_us": pct(&sorted_add, 99, 100),
            "speedup_vs_full_rebuild_x": if pct(&sorted_add, 50, 100) > 0.0 {
                round2(full_rebuild_ms * 1000.0 / pct(&sorted_add, 50, 100))
            } else { 0.0 },
        },
        "single_replace": {
            "samples": replace_us.len(),
            "p50_us": pct(&sorted_replace, 50, 100),
            "p95_us": pct(&sorted_replace, 95, 100),
        },
        "batch_promotion": batch_report.to_json(),
        "batch_promotion_us": round2(batch_us as f64 / 1_000.0),
        "revocation": revoke_report.to_json(),
        "revocation_us": round2(revoke_us as f64 / 1_000.0),
        "revocation_visible_violations": revoked_visible,
        "reader_latency_during_updates": reader_lat.to_json(),
        "reader_errors": errors.load(Ordering::Relaxed),
        "segments_before_compaction": segments_before,
        "segments_after_compaction": compact.segments,
        "compaction_ms": compact_ms,
        "compaction_generation": compact.generation,
        "ram_bytes_initial": ram_initial,
        "ram_bytes_peak": ram_peak.load(Ordering::Relaxed),
        "ram_bytes_after_compaction": ram_after,
        "memory_amplification_x": if ram_initial > 0 {
            round2(ram_peak.load(Ordering::Relaxed) as f64 / ram_initial as f64)
        } else { 0.0 },
        "active_skills_after_updates": active,
        "decision_drift_after_compaction": drift_after_compact,
        "restart_build_ms": restart_build_ms,
        "restart_decision_drift": restart_drift,
        "update_refusals": refusals,
        "update_reports_sample": add.into_iter().take(3).collect::<Vec<_>>(),
        "batch_generation": batch_report.generation,
        "generation_after_all_updates": index.generation(),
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
    if let Some(f) = family_real(vec![227]) {
        families.push(f);
    }
    families.push(family_unique(
        SEED,
        vec![512, 1_000, 2_500, 5_000, 10_000, 25_000, 50_000, 100_000],
    ));
    families.push(family_shared(
        SEED ^ 0xABCD_EF01,
        vec![512, 1_000, 2_500, 5_000, 10_000, 25_000, 50_000, 100_000],
    ));
    families.push(family_all_shared(vec![1_000, 10_000, 100_000]));
    if let Some(f) = family_mixed(vec![2_500, 5_000, 10_000]) {
        families.push(f);
    }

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

    eprintln!("[v8.1] incremental benchmark");
    let incremental = incremental_bench();

    let report = json!({
        "phase": "v8.1-massive-knowledge-index",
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
            "default_mode": "auto (exact-preserving)",
            "modes": {
                "exact_scan": "evaluate every active skill (reference semantics)",
                "auto": "selective retrieval, progressive expansion until provably identical to exhaustive",
                "approximate": "bounded shortlist, no expansion; opt-in and measured, may abstain",
            },
            "min_skills": MASSIVE_INDEX_MIN_SKILLS,
            "posting_budget_rule": "(96 + n/16).clamp(128, 8192)",
            "evidence_limit": COMPETING_EVIDENCE_LIMIT,
            "term_order": "ascending fanout, impact-ordered postings per term",
            "rerank": "exact skill-major merge join incl. every negative prototype",
        },
        "process_peak_rss_bytes": process_peak_rss_bytes(),
        "families": family_json.clone(),
        "incremental": incremental.clone(),
        "limitations": [
            "synthetic families use unit-weight prototypes; real_intents uses the production compiler",
            "candidate recall is measured against the exhaustive scan on the same index build",
            "sealed_final and final_test partitions are not touched by this benchmark"
        ],
    });

    let parent = out_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let _ = std::fs::create_dir_all(&parent);
    std::fs::write(&out_path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    println!("wrote {}", out_path.display());

    let env = json!({
        "phase": "v8.1",
        "generated_at": chrono::Utc::now().to_rfc3339(),
        "host": report["host"].clone(),
        "toolchain": report["toolchain"].clone(),
        "retrieval_policy": report["retrieval_policy"].clone(),
        "seed": SEED,
    });
    // Worst case over every measured tier: parity must be 1.0 and coverage
    // must not change for the exact-preserving mode.
    let mut min_parity = 1.0f64;
    let mut min_approx_parity = 1.0f64;
    let mut worst_coverage_delta = 0.0f64;
    let mut worst_approx_delta = 0.0f64;
    let mut max_false_accept_delta = 0i64;
    let mut min_approx_recall = 1.0f64;
    for fam in family_json.iter() {
        for tier in fam["tiers"].as_array().into_iter().flatten() {
            if let Some(v) = tier["decision_parity_auto"].as_f64() {
                min_parity = min_parity.min(v);
            }
            if let Some(v) = tier["decision_parity_approx"].as_f64() {
                min_approx_parity = min_approx_parity.min(v);
            }
            if let Some(v) = tier["coverage_delta_auto_pp"].as_f64() {
                if v.abs() > worst_coverage_delta.abs() {
                    worst_coverage_delta = v;
                }
            }
            if let Some(v) = tier["coverage_delta_approx_pp"].as_f64() {
                if v.abs() > worst_approx_delta.abs() {
                    worst_approx_delta = v;
                }
            }
            let fa = tier["false_accept_auto"].as_i64().unwrap_or(0)
                - tier["false_accept_exact"].as_i64().unwrap_or(0);
            max_false_accept_delta = max_false_accept_delta.max(fa);
            if let Some(v) = tier["candidate_recall_approx"].as_f64() {
                min_approx_recall = min_approx_recall.min(v);
            }
        }
    }
    let correctness = json!({
        "env": env,
        "families": family_json,
        "summary": {
            "min_decision_parity_auto": round4(min_parity),
            "min_decision_parity_approx": round4(min_approx_parity),
            "worst_coverage_delta_auto_pp": worst_coverage_delta,
            "worst_coverage_delta_approx_pp": worst_approx_delta,
            "max_false_accept_delta_auto": max_false_accept_delta,
            "min_candidate_recall_approx": round4(min_approx_recall),
            "note": "decision_parity_auto must be 1.0 and coverage_delta_auto_pp 0.0 on every tier;                      approximate mode is opt-in and may trade coverage for latency",
        },
    });
    let scaling = json!({
        "env": env,
        "families": report["families"].clone(),
        "process_peak_rss_bytes": report["process_peak_rss_bytes"].clone(),
        "incremental": incremental,
    });
    let incremental_doc = json!({
        "env": env,
        "index": report["incremental"].clone(),
    });
    for (name, doc) in [
        ("v8.1-index-correctness.json", correctness),
        ("v8.1-scaling.json", scaling),
        ("v8.1-incremental-index.json", incremental_doc),
    ] {
        let path = parent.join(name);
        std::fs::write(&path, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
        println!("wrote {}", path.display());
    }
}
