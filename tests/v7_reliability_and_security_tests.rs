//! V7 P4: Fault-Tolerance, Read-Only/Corrupt Storage Drills, Deterministic Property Fuzzing,
//! Secret Redaction, and HTTP/MCP Negative Resilience Tests.

use alr_agent::{AgentLoop, SupportDatabase};
use alr_cli::http_security::HttpSecurityConfig;
use alr_cli::playground_server::JevPlaygroundServer;
use alr_connectors::{ApprovalGateway, EventStore, SecretRedactor, TaskQueue};
use alr_llm::MockLlmTeacher;
use alr_mcp::server::{McpContext, McpServer};
use alr_memory::SqliteMemoryStore;
use alr_models::classifiers::{LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier};
use alr_models::compiled_store::{validate_safe_id, CompiledDomainIndex, CompiledSkillStore};
use alr_models::compression_v2::{CompressedSparseV2, CompressionV2Spec, QuantModeV2};
use alr_models::continuous_learning::ConcurrentSkillRegistry;
use alr_models::decision_runtime::{CalibrationRuntime, RiskClass};
use alr_models::intent_representation::extract_intent_representation;
use alr_models::jev_playground::{
    JevAnswerOutput, JevDecisionRequest, JevQuestionInput, JevState, JevTypedJudgeEngine,
};
use alr_models::knowledge::{
    KnowledgeCompiler, KnowledgeProposal, DEFAULT_ALLOWLISTED_CAPABILITIES,
};
use alr_models::learner::LabeledExample;
use alr_models::ModelRegistry;
use alr_transfer::{CapabilityRegistry, SkillTransferEngine};
use alr_world::{Alr3DLab, LabScenario};
use parking_lot::RwLock;
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Mutex;

struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn gen_utf8_adversarial(&mut self, max_bytes: usize) -> String {
        const FRAGS: &[&str] = &[
            "cancel",
            "transfer",
            "do not",
            "não",
            "refund",
            "rather than",
            "instead of",
            "\"\"",
            "«target span»",
            "💳",
            "🦀",
            "🔥",
            "<script>alert(1)</script>",
            "' OR 1=1 --",
            "\x00",
            "\n\t",
            "...",
            "R$ 1.250,90",
            "café açúcar ação",
            "ORD-98721",
        ];
        let parts = ((self.next_u64() % 18) + 1) as usize;
        let mut out = String::new();
        for _ in 0..parts {
            let frag = FRAGS[(self.next_u64() as usize) % FRAGS.len()];
            if out.len() + frag.len() + 1 > max_bytes {
                break;
            }
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(frag);
        }
        out
    }
}

fn tmp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let p = std::env::temp_dir().join(format!("alr-v7-p4-{tag}-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn make_mcp_ctx() -> McpContext {
    let store = SqliteMemoryStore::open(":memory:").unwrap();
    let mock_llm = Arc::new(MockLlmTeacher::new());
    let agent = Arc::new(Mutex::new(AgentLoop::new(
        store.clone(),
        mock_llm,
        0.80,
        0.50,
    )));
    McpContext {
        store,
        agent,
        support_db: SupportDatabase::new(),
        approval_gateway: ApprovalGateway::new(),
        task_queue: TaskQueue::new(),
        event_store: EventStore::new(),
        model_registry: ModelRegistry::new(),
        lab: Arc::new(RwLock::new(Alr3DLab::new(LabScenario::TargetAcquisition))),
        capability_registry: Arc::new(CapabilityRegistry::new()),
        transfer_engine: Arc::new(SkillTransferEngine::new()),
    }
}

#[test]
fn read_only_and_disk_failure_preserve_active_registry_and_fail_cleanly() {
    let dir = tmp_dir("readonly-drill");
    let store = CompiledSkillStore::new(&dir);
    let compiler = KnowledgeCompiler::default();

    let mut prop = KnowledgeProposal::from_examples(
        "sk-wire",
        "cancel_transfer",
        "banking",
        vec![
            LabeledExample::new("cancel wire transfer immediately", "cancel_transfer"),
            LabeledExample::new("stop pending transfer order", "cancel_transfer"),
            LabeledExample::new("check monthly account statement", "statement_check"),
        ],
    );
    prop.tenant_id = "t-ro".into();
    prop.positive_checks = vec!["cancel pending wire transfer".into()];
    prop.negative_checks = vec!["check monthly statement".into()];

    let v1 = store
        .compile_and_save(&compiler, &prop, DEFAULT_ALLOWLISTED_CAPABILITIES)
        .unwrap();
    store.activate("t-ro", "sk-wire", v1.version).unwrap();

    let reg = ConcurrentSkillRegistry::open(store.clone(), "t-ro", "banking").unwrap();
    let pre = reg.evaluate(
        "please cancel pending wire transfer",
        0.02,
        None,
        RiskClass::Financial,
    );
    assert!(pre.matched);
    assert_eq!(pre.intent.as_deref(), Some("cancel_transfer"));

    // Simulate OS write/rename failure on next version save & lifecycle update:
    // 1. Place an occupied directory where `v2.json` would be renamed.
    let skill_dir = dir
        .join("tenants")
        .join("t-ro")
        .join("skills")
        .join("sk-wire");
    std::fs::create_dir_all(skill_dir.join("v2.json")).unwrap();
    // 2. Mark lifecycle.json read-only.
    let lc_path = skill_dir.join("lifecycle.json");
    let mut perms = std::fs::metadata(&lc_path).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&lc_path, perms).unwrap();

    let write_res = store.compile_and_save(&compiler, &prop, DEFAULT_ALLOWLISTED_CAPABILITIES);
    assert!(
        write_res.is_err(),
        "colliding/read-only persistence target must return Err without panicking"
    );

    // Ensure no orphan `.part` files remain after write failure.
    let orphan_parts: Vec<_> = std::fs::read_dir(&skill_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".part."))
        .collect();
    assert!(
        orphan_parts.is_empty(),
        "failed atomic write must clean up .part temporary files"
    );

    // Active snapshot in ConcurrentSkillRegistry must remain healthy and unaffected.
    let post = reg.evaluate(
        "please cancel pending wire transfer",
        0.02,
        None,
        RiskClass::Financial,
    );
    assert!(post.matched);
    assert_eq!(post.intent.as_deref(), Some("cancel_transfer"));

    // Restore permissions cleanly before deleting temp dir.
    let mut reset_perms = std::fs::metadata(&lc_path).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    reset_perms.set_readonly(false);
    let _ = std::fs::set_permissions(&lc_path, reset_perms);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn alrcs2_tamper_truncation_and_random_fuzz_all_rejected() {
    let clf = SparseLinearClassifier::fit(
        &[
            "cancel transfer order",
            "stop wire payment",
            "refund duplicate charge",
            "reverse double billing",
            "check statement balance",
        ],
        &[
            "cancel_transfer",
            "cancel_transfer",
            "refund_charge",
            "refund_charge",
            "statement_check",
        ],
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig::default(),
    );

    for mode in [QuantModeV2::DenseRowInt8, QuantModeV2::DenseRowInt4] {
        let model = CompressedSparseV2::from_sparse_linear(
            &clf,
            &CompressionV2Spec {
                quant_mode: mode,
                vocab_keep_fraction: 1.0,
                max_nnz_per_feature: usize::MAX,
                row_rel_prune: 0.0,
                weight_abs_prune: 0.0,
            },
        );
        let bytes = model.to_binary_bytes().unwrap();
        assert!(CompressedSparseV2::from_binary_bytes(&bytes).is_ok());

        // Truncations at header & trailer boundaries must fail cleanly without panics.
        for trunc in (0..bytes.len().min(64)).chain(bytes.len().saturating_sub(36)..bytes.len()) {
            assert!(
                CompressedSparseV2::from_binary_bytes(&bytes[..trunc]).is_err(),
                "truncated ALRCS2 prefix len={trunc} must fail"
            );
        }

        // Trailing extra byte breaks SHA-256 framing.
        let mut extended = bytes.clone();
        extended.push(0xAA);
        assert!(CompressedSparseV2::from_binary_bytes(&extended).is_err());

        // Single-bit flips spaced evenly across the entire payload & trailer.
        let step = (bytes.len() / 24).max(1);
        for pos in (0..bytes.len()).step_by(step) {
            let mut mutated = bytes.clone();
            mutated[pos] ^= 0x55;
            assert!(
                CompressedSparseV2::from_binary_bytes(&mutated).is_err(),
                "bit-flip at offset {pos} must fail SHA-256/header check"
            );
        }
    }

    // 150 deterministic PRNG fuzz buffers including forged magic headers
    let mut rng = SplitMix64(0xDEAD_BEEF_CAFE_7777);
    for case in 0..150 {
        let len = (rng.next_u64() % 512) as usize;
        let mut buf = vec![0u8; len];
        for b in &mut buf {
            *b = (rng.next_u64() & 0xFF) as u8;
        }
        if case % 3 == 0 && len >= 8 {
            buf[0..6].copy_from_slice(b"ALRCS2");
            buf[6] = 3;
            buf[7] = 0;
        }
        let _ = CompressedSparseV2::from_binary_bytes(&buf);
    }
}

#[test]
fn intent_repr_compiled_index_and_jev_property_fuzz_hold_invariants() {
    let mut rng = SplitMix64(0x1234_5678_9ABC_DEF0);

    // Prepare CompiledDomainIndex with 3 active skills
    let dir = tmp_dir("fuzz-index");
    let store = CompiledSkillStore::new(&dir);
    let compiler = KnowledgeCompiler::default();
    for (sid, intent, exs) in [
        (
            "sk-cancel",
            "cancel_transfer",
            vec![
                LabeledExample::new("cancel pending transfer", "cancel_transfer"),
                LabeledExample::new("refund billing charge", "refund_charge"),
            ],
        ),
        (
            "sk-refund",
            "refund_charge",
            vec![
                LabeledExample::new("refund duplicate charge", "refund_charge"),
                LabeledExample::new("cancel pending transfer", "cancel_transfer"),
            ],
        ),
    ] {
        let mut prop = KnowledgeProposal::from_examples(sid, intent, "banking", exs);
        prop.tenant_id = "t-fuzz".into();
        prop.positive_checks = vec![intent.replace('_', " ")];
        prop.negative_checks = vec!["unrelated balance question".into()];
        let c = store
            .compile_and_save(&compiler, &prop, DEFAULT_ALLOWLISTED_CAPABILITIES)
            .unwrap();
        store.activate("t-fuzz", sid, c.version).unwrap();
    }
    let active = store.list_active_skills("t-fuzz", Some("banking")).unwrap();
    let index = CompiledDomainIndex::build("banking", &active);

    let jev = JevTypedJudgeEngine::new();
    let cal_none: Option<&CalibrationRuntime> = None;

    for i in 0..240 {
        let txt = match i {
            0 => String::new(),
            1 => "a".to_string(),
            2 => "x ".repeat(2048),
            _ => rng.gen_utf8_adversarial(512),
        };

        // 1. IntentRepresentation fuzz
        let repr = extract_intent_representation(&txt);
        assert!(
            repr.active_clause.len() <= txt.len() + 32
                || !txt.is_empty()
                || repr.active_clause.is_empty()
        );

        // 2. CompiledDomainIndex fuzz across high-risk classes
        for risk in [RiskClass::Financial, RiskClass::Irreversible] {
            let dec = index.evaluate(&txt, 0.05, cal_none, risk);
            assert!(dec.positive_score.is_finite());
            assert!(dec.negative_score.is_finite());
            assert!((0.0..=1.0 + 1e-6).contains(&dec.positive_score));
            assert!((0.0..=1.0 + 1e-6).contains(&dec.negative_score));
            if dec.matched {
                assert!(!dec.abstained);
            }
            if let Some(env) = dec.envelope {
                assert!(
                    !env.action_authorized,
                    "probabilistic decision must never authorize high-risk actions"
                );
            }
        }

        // 3. JevTypedJudgeEngine Choice/Noul/Score fuzz
        let mut qs = HashMap::new();
        qs.insert(
            "route".to_string(),
            JevQuestionInput {
                r#type: "choice".to_string(),
                instructions: Some("Pick queue".to_string()),
                proposition: None,
                criteria: Some(json!({
                    "cancel_transfer": "cancel wire transfer",
                    "refund_charge": "refund duplicate charge",
                    "other": "general inquiry"
                })),
                threshold: None,
            },
        );
        qs.insert(
            "negated".to_string(),
            JevQuestionInput {
                r#type: "noul".to_string(),
                instructions: Some("Did user ask to block card?".to_string()),
                proposition: None,
                criteria: None,
                threshold: None,
            },
        );
        qs.insert(
            "sev".to_string(),
            JevQuestionInput {
                r#type: "score".to_string(),
                instructions: Some("Severity".to_string()),
                proposition: None,
                criteria: Some(json!(["low", "medium", "urgent fraud"])),
                threshold: None,
            },
        );
        let jreq = JevDecisionRequest {
            model: "alr-systemone-native-v1".to_string(),
            state: if i % 4 == 0 {
                JevState::Objeto(json!({ "text": txt, "iter": i }))
            } else {
                JevState::Texto(txt)
            },
            questions: qs,
        };
        let resp = jev.evaluate_headless(&jreq).unwrap();
        for ans in resp.answers.values() {
            match ans {
                JevAnswerOutput::Choice {
                    probabilities,
                    confidence,
                    ..
                } => {
                    assert!(confidence.is_finite());
                    for p in probabilities.values() {
                        assert!(p.is_finite() && *p >= 0.0 && *p <= 1.01);
                    }
                }
                JevAnswerOutput::Noul { noul } => {
                    assert!(noul.is_finite() && *noul >= 0.0 && *noul <= 1.0);
                }
                JevAnswerOutput::Score {
                    score,
                    probabilities,
                    confidence,
                    ..
                } => {
                    assert!(score.is_finite() && confidence.is_finite());
                    for p in probabilities.values() {
                        assert!(p.is_finite() && *p >= 0.0 && *p <= 1.01);
                    }
                }
            }
        }
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn path_traversal_null_byte_and_secret_redaction_hold() {
    let long_id = "a".repeat(97);
    for bad in [
        "",
        ".",
        "..",
        "../evil",
        "..\\evil",
        "a/b",
        "a\\b",
        "tenant\0null",
        "bad id",
        "café",
        "t1;rm -rf /",
        "t1$HOME",
        long_id.as_str(),
    ] {
        assert!(
            validate_safe_id(bad, "tenant_id").is_err(),
            "unsafe id `{bad:?}` must be rejected"
        );
    }
    assert!(validate_safe_id("tenant_alpha-01", "tenant_id").is_ok());

    let leaky = "Authorization: Bearer super_secret_token_xyz api_key=sk_live_999111 password=hunter2 secret=top_secret CPF 123.456.789-00 card 4111-1111-1111-1111";
    let clean = SecretRedactor::redact_pii(leaky);
    assert!(!clean.contains("super_secret_token_xyz"));
    assert!(!clean.contains("sk_live_999111"));
    assert!(!clean.contains("hunter2"));
    assert!(!clean.contains("top_secret"));
    assert!(!clean.contains("123.456.789-00"));
    assert!(!clean.contains("4111-1111-1111-1111"));
}

#[tokio::test]
async fn http_and_mcp_malformed_inputs_and_oversize_return_4xx_without_crashing() {
    let dir = tmp_dir("http-fuzz");
    let cfg = HttpSecurityConfig {
        max_body_bytes: 4096,
        max_concurrent_requests: 64,
        rate_limit_rps: 0,
        request_timeout_ms: 2000,
    };
    // Hermetic: malformed-input semantics must not be masked by ambient credentials.
    std::env::remove_var("ALR_PLAYGROUND_PASSWORD");
    std::env::remove_var("ALR_API_KEY");
    let rest_app = JevPlaygroundServer::with_data_dir(0, &dir)
        .with_security_config(cfg)
        .create_router();
    let rest_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let rest_addr = rest_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(rest_listener, rest_app).await;
    });

    let mcp_app = McpServer::create_router(make_mcp_ctx());
    let mcp_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mcp_addr = mcp_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(mcp_listener, mcp_app).await;
    });

    let client = reqwest::Client::builder().no_proxy().build().unwrap();

    // 1. Malformed JSON on /v1/systemone and /mcp
    let r_bad_json = client
        .post(format!("http://{rest_addr}/v1/systemone"))
        .header("content-type", "application/json")
        .body("{not valid json")
        .send()
        .await
        .unwrap();
    assert!(r_bad_json.status().is_client_error());

    let r_empty_q = client
        .post(format!("http://{rest_addr}/v1/systemone"))
        .json(&json!({ "state": "hello", "questions": {} }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_empty_q.status().as_u16(), 400);

    // 2. Oversized payload on /v1/systemone -> 413
    let r_big = client
        .post(format!("http://{rest_addr}/v1/systemone"))
        .json(&json!({ "state": "z".repeat(8192), "questions": {} }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_big.status().as_u16(), 413);

    // 3. Unknown MCP JSON-RPC method -> clean JSON-RPC error -32601 (HTTP 200)
    let m_bad_method: serde_json::Value = client
        .post(format!("http://{mcp_addr}/mcp"))
        .json(&json!({ "jsonrpc": "2.0", "id": 9, "method": "nonexistent/method", "params": {} }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(m_bad_method["error"]["code"], -32601);

    // 4. Subsequent legitimate calls succeed after malformed traffic
    let ok_rest = client
        .post(format!("http://{rest_addr}/v1/systemone"))
        .json(&json!({
            "state": "Please refund duplicate charge",
            "questions": {
                "intent": {
                    "type": "choice",
                    "instructions": "Pick queue",
                    "criteria": { "refund": "refund duplicate charge", "other": "other" }
                }
            }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ok_rest.status().as_u16(), 200);

    let _ = std::fs::remove_dir_all(&dir);
}
