//! V8.6 governance corrections (SEC-V86-1, SEC-V86-2, SEC-V86-3).
//!
//! Every case below drives the real REST and MCP transports of `alr-serve`.
//! Nothing asserts against an internal helper the transport does not call: the
//! question is what an authenticated caller can actually do over HTTP.
//!
//! Cases:
//! * validator impersonation through the proposal body;
//! * a validator identity without the `validate` permission;
//! * a validator belonging to another tenant;
//! * fabricated human supervision;
//! * unauthorized evaluation-dataset registration;
//! * candidate self-approval;
//! * replay of validation under an incompatible policy;
//! * legitimate automated evaluation attributed to a service identity;
//! * legitimate independent human validation;
//! * MCP management surface.

use alr_models::learning::{LearningStore, ObservationInput, Partition, RetentionPolicy};
use alr_models::teacher::SupervisionSource;
use alr_serving::server::AppState;
use alr_serving::ServeConfig;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const KEY_PROPOSER: &str = "v86-key-proposer-000000000001";
const KEY_REVIEWER: &str = "v86-key-reviewer-000000000002";
const KEY_PUBLISHER: &str = "v86-key-publisher-00000000003";
const KEY_EVALUATOR: &str = "v86-key-evaluator-00000000004";
const KEY_ADMIN: &str = "v86-key-admin-000000000000005";
const KEY_NOPERM: &str = "v86-key-noperm-000000000000006";

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "alr-v86-gov-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn principals() -> Value {
    json!([
        {
            "actor": "proposer",
            "tenant": "tenant_a",
            "api_key": KEY_PROPOSER,
            "permissions": ["infer", "propose", "learn"]
        },
        {
            "actor": "reviewer",
            "tenant": "tenant_a",
            "api_key": KEY_REVIEWER,
            "permissions": ["infer", "learn", "validate"]
        },
        {
            "actor": "publisher",
            "tenant": "tenant_a",
            "api_key": KEY_PUBLISHER,
            "permissions": ["infer", "promote"]
        },
        {
            "actor": "evaluator",
            "tenant": "tenant_a",
            "api_key": KEY_EVALUATOR,
            "permissions": ["infer", "validate"],
            "automated": true
        },
        {
            "actor": "admin",
            "tenant": "tenant_a",
            "api_key": KEY_ADMIN,
            "permissions": ["infer", "admin"]
        },
        {
            "actor": "noperm",
            "tenant": "tenant_a",
            "api_key": KEY_NOPERM,
            "permissions": ["infer"],
            "automated": true
        }
    ])
}

/// Six intent families with disjoint train/validation templates, so the compiled
/// candidate has something real to classify and the operating point can accept.
fn seed_store(store: &LearningStore) {
    let families: [(&str, [&str; 3], [&str; 2]); 6] = [
        (
            "duplicate_charge",
            [
                "i was charged twice for my order",
                "my card shows two charges for the same purchase",
                "the payment went through two times",
            ],
            [
                "a double charge appeared on my statement",
                "you billed me twice for one basket",
            ],
        ),
        (
            "refund_missing",
            [
                "my refund never arrived",
                "the money was not returned to my account",
                "i am still waiting for the refund",
            ],
            [
                "no refund has appeared after the return",
                "where did my reimbursement go",
            ],
        ),
        (
            "card_blocked",
            [
                "my card was blocked by the bank",
                "the card is frozen and i cannot pay",
                "my debit card stopped working",
            ],
            [
                "the bank froze my plastic",
                "my card cannot be used anymore",
            ],
        ),
        (
            "login_failure",
            [
                "i cannot log in to the app",
                "the password reset link does not work",
                "my account sign in keeps failing",
            ],
            [
                "the login screen rejects my password",
                "i am locked out of my account",
            ],
        ),
        (
            "transfer_delayed",
            [
                "my transfer is taking too long",
                "the wire transfer has not arrived",
                "the payment to my recipient is late",
            ],
            [
                "the money i sent is still pending",
                "my outgoing payment is delayed",
            ],
        ),
        (
            "limit_change",
            [
                "i want to raise my spending limit",
                "please increase the transfer limit",
                "how do i change my daily limit",
            ],
            [
                "can my card limit be increased",
                "i need a higher withdrawal limit",
            ],
        ),
    ];

    for (label, train, validation) in families {
        for index in 0..120 {
            let text = format!("{} number {index}", train[index % train.len()]);
            let outcome = store
                .observe(ObservationInput {
                    text: &text,
                    domain: "governance",
                    local_intent: None,
                    local_confidence: 0.0,
                    candidates: Vec::new(),
                    partition: Some(Partition::Train),
                    provenance: SupervisionSource::UnverifiedObservation,
                })
                .expect("observe train");
            store
                .record_feedback(
                    &outcome.observation_id,
                    label,
                    SupervisionSource::HumanVerified,
                    "reviewer",
                )
                .expect("train label");
        }
        for index in 0..24 {
            let text = format!("{} reference {index}", validation[index % validation.len()]);
            let outcome = store
                .observe(ObservationInput {
                    text: &text,
                    domain: "governance",
                    local_intent: None,
                    local_confidence: 0.0,
                    candidates: Vec::new(),
                    partition: Some(Partition::Validation),
                    provenance: SupervisionSource::UnverifiedObservation,
                })
                .expect("observe validation");
            store
                .record_feedback(
                    &outcome.observation_id,
                    label,
                    SupervisionSource::HumanVerified,
                    "reviewer",
                )
                .expect("validation label");
        }
    }
}

/// Seeding is the expensive part of this fixture (every observation is persisted
/// through the real store). Build it once per test binary and copy the resulting
/// state into each harness, so six governance cases stay affordable.
fn template_root() -> &'static PathBuf {
    static TEMPLATE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    TEMPLATE.get_or_init(|| {
        let dir = temp_dir("template");
        let retention = RetentionPolicy {
            persist_raw_text: true,
            ..Default::default()
        };
        let store = LearningStore::open(&dir, "tenant_a", retention).expect("template store");
        seed_store(&store);
        dir
    })
}

fn copy_tree(from: &PathBuf, to: &PathBuf) {
    std::fs::create_dir_all(to).expect("copy dir");
    for entry in std::fs::read_dir(from).expect("read dir") {
        let entry = entry.expect("dir entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("file type").is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).expect("copy file");
        }
    }
}

fn background_corpus(dir: &Path) -> PathBuf {
    let mut lines = Vec::new();
    let templates = [
        "the weather in lisbon is warm today",
        "book me a flight to tokyo next week",
        "who won the football match last night",
        "tell me a joke about penguins",
        "how tall is mount everest",
        "play some jazz music in the kitchen",
        "order a pizza with extra cheese",
        "what is the capital of peru",
        "recommend a novel about sailors",
        "how do i bake sourdough bread",
        "translate this poem into french",
        "what time does the museum open",
        "find a recipe for mushroom soup",
        "how many moons does jupiter have",
        "summarise the history of bicycles",
        "what is the boiling point of water",
    ];
    for index in 0..128 {
        lines.push(format!(
            "{} variant {index}",
            templates[index % templates.len()]
        ));
    }
    let path = dir.join("background.txt");
    std::fs::write(&path, lines.join("\n")).expect("background");
    path
}

struct Harness {
    addr: std::net::SocketAddr,
    client: reqwest::Client,
    _dir: PathBuf,
    _handle: tokio::task::JoinHandle<()>,
}

impl Harness {
    async fn start(label: &str) -> Self {
        let dir = temp_dir(label);
        let background = background_corpus(&dir);
        let data_dir = dir.join("data");
        std::fs::create_dir_all(&data_dir).expect("data dir");
        let learning_root = dir.join("learning-root");
        copy_tree(template_root(), &learning_root);
        let learning_root_env = learning_root.display().to_string();
        let principals_path = dir.join("principals.json");
        std::fs::write(
            &principals_path,
            serde_json::to_vec_pretty(&principals()).expect("principals"),
        )
        .expect("principals file");
        let principals = principals_path.display().to_string();
        let background = background.display().to_string();
        let data_dir = data_dir.display().to_string();
        let config = ServeConfig::from_lookup(|key| match key {
            "ALR_PRINCIPALS" => Some(principals.clone()),
            "ALR_TENANT" => Some("tenant_a".to_string()),
            "ALR_DATA_DIR" => Some(data_dir.clone()),
            "ALR_LEARNING" => Some("on".to_string()),
            "ALR_LEARNING_DIR" => Some(learning_root_env.clone()),
            "ALR_LEARNING_DOMAIN" => Some("governance".to_string()),
            "ALR_LEARNING_BACKGROUND" => Some(background.clone()),
            "ALR_LEARNING_PERSIST_TEXT" => Some("true".to_string()),
            "ALR_LEARNING_INLINE" => Some("false".to_string()),
            "ALR_LEARNING_MIN_TRAIN_ROWS" => Some("40".to_string()),
            "ALR_LEARNING_MIN_VALIDATION_ROWS" => Some("30".to_string()),
            "ALR_LEARNING_TARGET_FAR" => Some("0.2".to_string()),
            "ALR_LEARNING_MIN_COVERAGE" => Some("0.3".to_string()),
            "ALR_ARTIFACT_MIN_ACCURACY" => Some("0.5".to_string()),
            "ALR_ARTIFACT_MAX_FAR" => Some("0.5".to_string()),
            "ALR_CASCADE" => Some("off".to_string()),
            _ => None,
        })
        .expect("config");
        let state = Arc::new(AppState::new(config).expect("state"));
        state.warm_up().expect("warm up");

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let addr = listener.local_addr().expect("addr");
        let app = alr_serving::rest::router(state);
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self {
            addr,
            client: reqwest::Client::new(),
            _dir: dir,
            _handle: handle,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }

    async fn post(&self, path: &str, key: &str, body: Value) -> (u16, Value) {
        let response = self
            .client
            .post(self.url(path))
            .header("x-api-key", key)
            .json(&body)
            .send()
            .await
            .expect("post");
        let status = response.status().as_u16();
        let value = response.json::<Value>().await.unwrap_or(Value::Null);
        (status, value)
    }

    async fn get(&self, path: &str, key: &str) -> (u16, Value) {
        let response = self
            .client
            .get(self.url(path))
            .header("x-api-key", key)
            .send()
            .await
            .expect("get");
        let status = response.status().as_u16();
        let value = response.json::<Value>().await.unwrap_or(Value::Null);
        (status, value)
    }
}

async fn build_candidate(harness: &Harness, body: Value) -> (u16, Value) {
    harness
        .post("/v1/learning/candidates", KEY_PROPOSER, body)
        .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn validator_impersonation_and_permission_checks_are_refused() {
    let harness = Harness::start("impersonation").await;

    // 1. A human validator named in the body would be attributed validation it
    //    never authenticated. Refused before any compilation happens.
    let (status, body) = build_candidate(&harness, json!({"validator": "reviewer"})).await;
    assert_eq!(status, 403, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("authenticate"),
        "{body}"
    );

    // 2. A configured service identity without `validate` cannot be borrowed.
    let (status, body) = build_candidate(&harness, json!({"validator": "noperm"})).await;
    assert_eq!(status, 403, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("`validate`"),
        "{body}"
    );

    // 3. A validator from another tenant cannot even be configured into this
    //    process, so cross-tenant selection has no live path. The route keeps its
    //    own tenant check as defence in depth.
    let foreign = temp_dir("foreign");
    let path = foreign.join("principals.json");
    std::fs::write(
        &path,
        serde_json::to_vec(&json!([{
            "actor": "foreign_evaluator",
            "tenant": "tenant_b",
            "api_key": "v86-key-foreign-00000000000007",
            "permissions": ["validate"],
            "automated": true
        }]))
        .expect("json"),
    )
    .expect("file");
    let foreign_path = path.display().to_string();
    let refused = ServeConfig::from_lookup(|key| match key {
        "ALR_PRINCIPALS" => Some(foreign_path.clone()),
        "ALR_TENANT" => Some("tenant_a".to_string()),
        _ => None,
    });
    let error = refused.expect_err("a foreign-tenant principal must be refused");
    assert!(
        format!("{error}").contains("tenant_b"),
        "unexpected error: {error}"
    );

    // 4. The proposer cannot be its own validator either.
    let (status, body) = build_candidate(&harness, json!({"validator": "proposer"})).await;
    assert_eq!(status, 403, "{body}");

    // 5. No candidate was created by any refused call.
    let (status, body) = harness.get("/v1/learning/candidates", KEY_PROPOSER).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body["candidates"].as_array().map(Vec::len).unwrap_or(1),
        0,
        "refused proposals must not create candidates: {body}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fabricated_human_supervision_is_refused() {
    let harness = Harness::start("supervision").await;
    let (status, observed) = harness
        .post(
            "/v1/learning/observe",
            KEY_PROPOSER,
            json!({"text": "my refund never arrived again", "local_confidence": 0.1}),
        )
        .await;
    assert_eq!(status, 200, "{observed}");
    let observation_id = observed["observation_id"].as_str().expect("id").to_string();

    // A `learn` credential cannot manufacture verified human supervision.
    let (status, body) = harness
        .post(
            "/v1/learning/feedback",
            KEY_PROPOSER,
            json!({
                "observation_id": observation_id,
                "label": "refund_missing",
                "source": "human_verified"
            }),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("validate"),
        "{body}"
    );

    // Teacher supervision without teacher evidence is also refused.
    let (status, body) = harness
        .post(
            "/v1/learning/feedback",
            KEY_PROPOSER,
            json!({
                "observation_id": observation_id,
                "label": "refund_missing",
                "source": "real_teacher"
            }),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("evidence"),
        "{body}"
    );

    // Operational labels are within a learning credential's authority and are
    // recorded as such, not upgraded to human verification.
    let (status, body) = harness
        .post(
            "/v1/learning/feedback",
            KEY_PROPOSER,
            json!({
                "observation_id": observation_id,
                "label": "refund_missing",
                "source": "trusted_operational"
            }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["source"], "trusted_operational");
    assert_eq!(body["supervision"]["authority"], "trusted_operational");
    assert_eq!(body["supervision"]["teacher_evidence_bound"], false);

    // A principal holding `validate` may record human verification.
    let (status, observed) = harness
        .post(
            "/v1/learning/observe",
            KEY_PROPOSER,
            json!({"text": "the card was blocked while travelling", "local_confidence": 0.1}),
        )
        .await;
    assert_eq!(status, 200, "{observed}");
    let second = observed["observation_id"].as_str().expect("id").to_string();
    let (status, body) = harness
        .post(
            "/v1/learning/feedback",
            KEY_REVIEWER,
            json!({"observation_id": second, "label": "card_blocked", "source": "human_verified"}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["source"], "human_verified");
    assert_eq!(body["supervision"]["actor_kind"], "human");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unauthorized_evaluation_dataset_registration_cannot_produce_accepted_evidence() {
    let harness = Harness::start("dataset").await;
    let (status, proposed) = build_candidate(&harness, json!({})).await;
    assert_eq!(status, 200, "{proposed}");
    assert_eq!(proposed["state"], "candidate");
    assert_eq!(
        proposed["validated"], false,
        "proposal alone must not validate: {proposed}"
    );
    let dataset_id = proposed["dataset_id"]
        .as_str()
        .expect("dataset")
        .to_string();
    assert_eq!(
        proposed["dataset_trust"], "self_declared",
        "a pipeline-registered dataset is not trusted evidence: {proposed}"
    );
    let candidate_id = proposed["candidate_id"].as_str().expect("candidate");

    // Validation runs, but trust in the dataset is missing, so nothing is accepted.
    let (status, body) = harness
        .post(
            "/v1/learning/validate",
            KEY_REVIEWER,
            json!({"candidate_id": candidate_id}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["validated"], false, "{body}");
    assert_eq!(body["dataset_trust"], "self_declared");
    assert!(
        body["reason"]
            .as_str()
            .unwrap_or_default()
            .contains("self-declared"),
        "{body}"
    );

    // The registrant cannot approve its own dataset, and a non-admin cannot either.
    let (status, body) = harness
        .post(
            "/v1/learning/datasets/approve",
            KEY_PROPOSER,
            json!({"dataset_id": dataset_id}),
        )
        .await;
    assert_eq!(status, 403, "{body}");
    let (status, body) = harness
        .post(
            "/v1/learning/datasets/approve",
            KEY_REVIEWER,
            json!({"dataset_id": dataset_id}),
        )
        .await;
    assert_eq!(status, 403, "{body}");

    // An independent operator approval makes the same measurement usable.
    let (status, body) = harness
        .post(
            "/v1/learning/datasets/approve",
            KEY_ADMIN,
            json!({"dataset_id": dataset_id}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["trust"], "operator_approved");

    let (status, body) = harness
        .post(
            "/v1/learning/validate",
            KEY_REVIEWER,
            json!({"candidate_id": candidate_id}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body["validated"], true,
        "independently approved evidence must be usable: {body}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn self_approval_and_validation_replay_are_refused() {
    let harness = Harness::start("selfapproval").await;
    let (status, proposed) = build_candidate(&harness, json!({})).await;
    assert_eq!(status, 200, "{proposed}");
    let dataset_id = proposed["dataset_id"]
        .as_str()
        .expect("dataset")
        .to_string();
    let candidate_id = proposed["candidate_id"]
        .as_str()
        .expect("candidate")
        .to_string();

    // Approve the dataset first so the validation outcome depends on governance,
    // not on missing trust.
    let (status, _) = harness
        .post(
            "/v1/learning/datasets/approve",
            KEY_ADMIN,
            json!({"dataset_id": dataset_id}),
        )
        .await;
    assert_eq!(status, 200);

    let (status, validated) = harness
        .post(
            "/v1/learning/validate",
            KEY_REVIEWER,
            json!({"candidate_id": candidate_id}),
        )
        .await;
    assert_eq!(status, 200, "{validated}");
    assert_eq!(validated["validated"], true, "{validated}");
    assert_eq!(validated["attribution"]["validator_kind"], "human");
    assert_eq!(validated["attribution"]["human_supervised"], true);

    // The validator cannot promote what it validated.
    let (status, body) = harness
        .post(
            "/v1/learning/promote",
            KEY_REVIEWER,
            json!({"candidate_id": candidate_id}),
        )
        .await;
    assert_eq!(status, 403, "{body}");

    // The proposer cannot promote either.
    let (status, body) = harness
        .post(
            "/v1/learning/promote",
            KEY_PROPOSER,
            json!({"candidate_id": candidate_id}),
        )
        .await;
    assert_eq!(status, 403, "{body}");

    // Replaying validation cannot replace accepted evidence under another policy.
    let (status, body) = harness
        .post(
            "/v1/learning/validate",
            KEY_EVALUATOR,
            json!({"candidate_id": candidate_id}),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("only an unvalidated candidate"),
        "{body}"
    );

    // A third principal holding `promote` completes the lifecycle.
    let (status, body) = harness
        .post(
            "/v1/learning/promote",
            KEY_PUBLISHER,
            json!({"candidate_id": candidate_id}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["state"], "active");
    assert_eq!(body["action_authorized"], false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn automated_evaluation_is_attributed_to_the_service_identity() {
    let harness = Harness::start("automated").await;
    let (status, proposed) = build_candidate(&harness, json!({})).await;
    assert_eq!(status, 200, "{proposed}");
    let dataset_id = proposed["dataset_id"]
        .as_str()
        .expect("dataset")
        .to_string();
    let candidate_id = proposed["candidate_id"]
        .as_str()
        .expect("candidate")
        .to_string();
    let (status, _) = harness
        .post(
            "/v1/learning/datasets/approve",
            KEY_ADMIN,
            json!({"dataset_id": dataset_id}),
        )
        .await;
    assert_eq!(status, 200);

    // The evaluator authenticates with its own credential; the request only names
    // the candidate, never a validator.
    let (status, advanced) = harness
        .post(
            "/v1/learning/validate",
            KEY_EVALUATOR,
            json!({"candidate_id": candidate_id}),
        )
        .await;
    assert_eq!(status, 200, "{advanced}");
    assert_eq!(advanced["validated"], true, "{advanced}");
    assert_eq!(advanced["attribution"]["validator"], "evaluator");
    assert_eq!(advanced["attribution"]["validator_kind"], "service");
    assert_eq!(
        advanced["attribution"]["attribution"],
        "automated_evaluation"
    );
    assert_eq!(advanced["attribution"]["human_supervised"], false);

    // A body-declared validator that differs from the authenticated identity is
    // refused instead of being silently substituted.
    let (status, proposed) = build_candidate(&harness, json!({})).await;
    assert_eq!(status, 200, "{proposed}");
    let second = proposed["candidate_id"].as_str().expect("candidate");
    let (status, body) = harness
        .post(
            "/v1/learning/validate",
            KEY_EVALUATOR,
            json!({"candidate_id": second, "validator": "reviewer"}),
        )
        .await;
    assert_eq!(status, 403, "{body}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_exposes_observation_but_no_management_write() {
    let harness = Harness::start("mcp").await;
    let list = harness
        .post(
            "/mcp",
            KEY_PROPOSER,
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
        )
        .await;
    assert_eq!(list.0, 200, "{:?}", list.1);
    let names: Vec<String> = list.1["result"]["tools"]
        .as_array()
        .map(|tools| {
            tools
                .iter()
                .filter_map(|tool| tool["name"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    assert!(names.iter().any(|name| name == "alr.learning.observe"));
    for forbidden in ["alr.learning.validate", "alr.learning.promote"] {
        assert!(
            !names.iter().any(|name| name == forbidden),
            "MCP must not expose {forbidden}: {names:?}"
        );
    }

    let call = harness
        .post(
            "/mcp",
            KEY_PROPOSER,
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {
                    "name": "alr.learning.observe",
                    "arguments": {
                        "text": "the app keeps rejecting my password",
                        "source": "human_verified"
                    }
                }
            }),
        )
        .await;
    assert_eq!(call.0, 200, "{:?}", call.1);
    let payload = &call.1["result"];
    assert_eq!(
        payload["recorded"], true,
        "observation itself is allowed: {payload}"
    );
    // MCP observation never records a label or a supervision source.
    assert!(payload.get("label").is_none(), "{payload}");
    assert!(payload.get("source").is_none(), "{payload}");
    assert!(payload.get("supervision").is_none(), "{payload}");
}
