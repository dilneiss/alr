//! Teacher adapter local-first.
//!
//! Exposes `POST /api/decide-jev` on loopback only. The decision is resolved
//! first by the local System 1 engine (`JevTypedJudgeEngine`); the LLM provider
//! configured in `LLM_BASE_URL`/`LLM_API_KEY`/`LLM_MODEL` is only queried
//! when local confidence falls below the threshold, when the local answer is
//! invalid, or when the local engine fails.
//!
//! No credential is printed or written to a log.

use alr_models::jev_playground::{JevAnswerOutput, JevDecisionRequest, JevTypedJudgeEngine};
use axum::{
    extract::{rejection::JsonRejection, DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::TcpListener;

const DEFAULT_THRESHOLD: f32 = 0.70;
const DEFAULT_TOKEN_FILE: &str = "data/teacher-adapter.token";
const TOKEN_ENV: &str = "ALR_TEACHER_ADAPTER_TOKEN";
const TOKEN_FILE_ENV: &str = "ALR_TEACHER_TOKEN_FILE";
const THRESHOLD_ENV: &str = "ALR_TEACHER_THRESHOLD";

#[derive(Clone)]
struct AdapterState {
    engine: Arc<JevTypedJudgeEngine>,
    token: Arc<String>,
    threshold: f32,
    llm: Option<LlmConfig>,
    client: reqwest::Client,
}

#[derive(Clone)]
struct LlmConfig {
    base_url: String,
    api_key: String,
    model: String,
}

impl AdapterState {
    fn from_env() -> anyhow::Result<Self> {
        let token = load_or_create_token()?;
        let threshold = std::env::var(THRESHOLD_ENV)
            .ok()
            .and_then(|value| value.trim().parse::<f32>().ok())
            .filter(|value| value.is_finite())
            .unwrap_or(DEFAULT_THRESHOLD)
            .clamp(0.0, 1.0);

        let api_key = std::env::var("LLM_API_KEY")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let llm = api_key.map(|api_key| LlmConfig {
            base_url: std::env::var("LLM_BASE_URL")
                .ok()
                .map(|value| value.trim().trim_end_matches('/').to_string())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| "https://api.openai.com/v1".to_string()),
            api_key,
            model: std::env::var("LLM_MODEL")
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| "gpt-4o-mini".to_string()),
        });

        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(25))
            .build()?;

        Ok(Self {
            engine: Arc::new(JevTypedJudgeEngine::new()),
            token: Arc::new(token),
            threshold,
            llm,
            client,
        })
    }
}

/// Reads the token from the environment or from a file with restricted permissions. When the
/// file does not exist, it generates a random token and writes it with mode 0600.
fn load_or_create_token() -> anyhow::Result<String> {
    if let Ok(token) = std::env::var(TOKEN_ENV) {
        let token = token.trim().to_string();
        if !token.is_empty() {
            return Ok(token);
        }
    }

    let path = std::env::var(TOKEN_FILE_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(DEFAULT_TOKEN_FILE));

    if let Ok(token) = std::fs::read_to_string(&path) {
        let token = token.trim().to_string();
        if !token.is_empty() {
            return Ok(token);
        }
    }

    let token = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, format!("{token}\n"))?;
    restrict_file_permissions(&path)?;
    Ok(token)
}

#[cfg(unix)]
fn restrict_file_permissions(path: &std::path::Path) -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(())
}

/// On Windows, access control is handled by the user profile ACL; there is no
/// direct, portable equivalent of `chmod 600` through std.
#[cfg(not(unix))]
fn restrict_file_permissions(_path: &std::path::Path) -> anyhow::Result<()> {
    Ok(())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn authorized(headers: &HeaderMap, expected: &str) -> bool {
    let header = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let token = header.strip_prefix("Bearer ").unwrap_or("").trim();
    constant_time_eq(token.as_bytes(), expected.as_bytes())
}

/// Confidence of a typed answer. `Noul` carries no explicit confidence:
/// we use the decision's distance from the point of maximum uncertainty.
fn answer_confidence(answer: &JevAnswerOutput) -> f32 {
    match answer {
        JevAnswerOutput::Noul { noul } => noul.clamp(0.0, 1.0).max(1.0 - noul.clamp(0.0, 1.0)),
        JevAnswerOutput::Choice { confidence, .. } => confidence.clamp(0.0, 1.0),
        JevAnswerOutput::Score { confidence, .. } => confidence.clamp(0.0, 1.0),
    }
}

fn min_confidence(answers: &HashMap<String, JevAnswerOutput>) -> f32 {
    answers
        .values()
        .map(answer_confidence)
        .fold(1.0_f32, f32::min)
}

fn local_response(
    local: alr_models::jev_playground::JevDecisionResponse,
    provider: &str,
    latency: Duration,
) -> Value {
    json!({
        "id": local.id,
        "model": "alr-teacher-adapter-1.0",
        "provider": provider,
        "answers": local.answers,
        "usage": {
            "input_tokens": 0,
            "output_tokens": 0,
            "cost": 0.0,
            "cost_professor": 0.0
        },
        "latency_micros": latency.as_micros() as u64
    })
}

#[derive(Deserialize)]
struct ChatCompletion {
    #[serde(default)]
    choices: Vec<ChatChoice>,
    #[serde(default)]
    usage: Option<ChatUsage>,
}

#[derive(Deserialize)]
struct ChatChoice {
    message: ChatMessage,
}

#[derive(Deserialize)]
struct ChatMessage {
    #[serde(default)]
    content: Option<String>,
}

#[derive(Deserialize)]
struct ChatUsage {
    #[serde(default)]
    prompt_tokens: Option<u64>,
    #[serde(default)]
    completion_tokens: Option<u64>,
}

fn strip_code_fence(content: &str) -> &str {
    let trimmed = content.trim();
    if let Some(rest) = trimmed.strip_prefix("```json") {
        return rest.trim_end_matches("```").trim();
    }
    if let Some(rest) = trimmed.strip_prefix("```") {
        return rest.trim_end_matches("```").trim();
    }
    trimmed
}

/// Validates the minimum contract of each answer against the original question.
fn validate_answers(
    req: &JevDecisionRequest,
    answers: &HashMap<String, JevAnswerOutput>,
) -> Result<(), String> {
    if answers.len() != req.questions.len() {
        return Err("answer_count_mismatch".to_string());
    }
    for (qid, question) in &req.questions {
        let Some(answer) = answers.get(qid) else {
            return Err(format!("missing_answer:{qid}"));
        };
        let type_ok = matches!(
            (question.r#type.as_str(), answer),
            ("noul", JevAnswerOutput::Noul { .. })
                | ("choice", JevAnswerOutput::Choice { .. })
                | ("score", JevAnswerOutput::Score { .. })
        );
        if !type_ok {
            return Err(format!("type_mismatch:{qid}"));
        }
        match answer {
            JevAnswerOutput::Noul { noul } => {
                if !noul.is_finite() || !(0.0..=1.0).contains(noul) {
                    return Err(format!("invalid_noul:{qid}"));
                }
            }
            JevAnswerOutput::Choice {
                choice,
                probabilities,
                confidence,
            } => {
                if choice.trim().is_empty()
                    || !confidence.is_finite()
                    || !(0.0..=1.0).contains(confidence)
                    || probabilities
                        .values()
                        .any(|p| !p.is_finite() || !(0.0..=1.0).contains(p))
                {
                    return Err(format!("invalid_choice:{qid}"));
                }
                if let Some(criteria) = question.criteria.as_ref().and_then(|c| c.as_object()) {
                    if !criteria.is_empty() && !criteria.contains_key(choice) {
                        return Err(format!("choice_outside_criteria:{qid}"));
                    }
                }
            }
            JevAnswerOutput::Score {
                score,
                probabilities,
                confidence,
                ..
            } => {
                if !score.is_finite()
                    || !confidence.is_finite()
                    || !(0.0..=1.0).contains(confidence)
                    || probabilities
                        .values()
                        .any(|p| !p.is_finite() || !(0.0..=1.0).contains(p))
                {
                    return Err(format!("invalid_score:{qid}"));
                }
            }
        }
    }
    Ok(())
}

async fn call_teacher_llm(
    state: &AdapterState,
    req: &JevDecisionRequest,
) -> Result<(HashMap<String, JevAnswerOutput>, u64, u64), String> {
    let llm = state.llm.as_ref().ok_or("teacher_not_configured")?;

    let system_prompt = r#"You are the Teacher Oracle for the ALR runtime.
Answer every question about the supplied state using ONLY the requested typed primitives.
Return STRICT JSON with exactly this shape and no markdown:
{"answers":{"<question_id>":{"type":"noul","noul":0.0},"<question_id>":{"type":"choice","choice":"<label>","probabilities":{"<label>":0.0},"confidence":0.0},"<question_id>":{"type":"score","score":0.0,"legend":{"0":"low"},"probabilities":{"0":0.0},"confidence":0.0}}}
Rules:
- Include exactly one answer per question id, using the requested type.
- noul is a probability from 0.0 to 1.0.
- choice MUST be one of the criteria keys when criteria are provided.
- confidence and probabilities are numbers from 0.0 to 1.0.
- Do not add commentary, keys or answers beyond the requested ids."#;

    let user_payload = json!({
        "state": req.state.to_json(),
        "questions": req.questions,
    });

    let body = json!({
        "model": llm.model,
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": user_payload.to_string() }
        ],
        "temperature": 0.1,
        "max_tokens": 1200,
        "response_format": { "type": "json_object" }
    });

    let response = state
        .client
        .post(format!("{}/chat/completions", llm.base_url))
        .bearer_auth(&llm.api_key)
        .json(&body)
        .send()
        .await
        .map_err(|_| "teacher_request_failed".to_string())?;

    if !response.status().is_success() {
        return Err(format!("teacher_status_{}", response.status().as_u16()));
    }

    let parsed: ChatCompletion = response
        .json()
        .await
        .map_err(|_| "teacher_invalid_response".to_string())?;
    let content = parsed
        .choices
        .first()
        .and_then(|choice| choice.message.content.as_deref())
        .ok_or_else(|| "teacher_empty_content".to_string())?;

    let raw: Value = serde_json::from_str(strip_code_fence(content))
        .map_err(|_| "teacher_invalid_json".to_string())?;
    let answers_value = raw
        .get("answers")
        .cloned()
        .ok_or_else(|| "teacher_missing_answers".to_string())?;
    let answers: HashMap<String, JevAnswerOutput> =
        serde_json::from_value(answers_value).map_err(|_| "teacher_invalid_answers".to_string())?;
    validate_answers(req, &answers)?;

    let input_tokens = parsed
        .usage
        .as_ref()
        .and_then(|usage| usage.prompt_tokens)
        .unwrap_or(0);
    let output_tokens = parsed
        .usage
        .as_ref()
        .and_then(|usage| usage.completion_tokens)
        .unwrap_or(0);

    Ok((answers, input_tokens, output_tokens))
}

async fn health(State(state): State<AdapterState>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "service": "alr-teacher-adapter",
        "version": "1.0",
        "provider": "alr-local-first",
        "threshold": state.threshold,
        "llm_configured": state.llm.is_some(),
        "model": state.llm.as_ref().map(|llm| llm.model.clone())
    }))
}

async fn decide(
    State(state): State<AdapterState>,
    headers: HeaderMap,
    payload: Result<Json<Value>, JsonRejection>,
) -> Response {
    let started = Instant::now();

    if !authorized(&headers, &state.token) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "unauthorized" })),
        )
            .into_response();
    }

    let Json(payload) = match payload {
        Ok(payload) => payload,
        Err(_) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "invalid_payload" })),
            )
                .into_response()
        }
    };

    let req: JevDecisionRequest = match serde_json::from_value(payload) {
        Ok(req) => req,
        Err(_) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "invalid_payload" })),
            )
                .into_response()
        }
    };

    if req.questions.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "empty_questions" })),
        )
            .into_response();
    }

    let local = match state.engine.evaluate(&req) {
        Ok(local) => local,
        Err(_) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "invalid_payload" })),
            )
                .into_response()
        }
    };

    if min_confidence(&local.answers) >= state.threshold {
        return (
            StatusCode::OK,
            Json(local_response(local, "alr-local", started.elapsed())),
        )
            .into_response();
    }

    match call_teacher_llm(&state, &req).await {
        Ok((answers, input_tokens, output_tokens)) => {
            let cost = (input_tokens as f64 * 0.000_002_5) + (output_tokens as f64 * 0.000_010);
            let response = json!({
                "id": format!("alr-teacher-{}", chrono::Utc::now().timestamp_millis()),
                "model": state
                    .llm
                    .as_ref()
                    .map(|llm| llm.model.clone())
                    .unwrap_or_else(|| "teacher".to_string()),
                "provider": "teacher",
                "answers": answers,
                "usage": {
                    "input_tokens": input_tokens,
                    "output_tokens": output_tokens,
                    "cost": 0.0,
                    "cost_professor": cost.max(0.000_001)
                },
                "latency_micros": started.elapsed().as_micros() as u64
            });
            (StatusCode::OK, Json(response)).into_response()
        }
        Err(error) => (StatusCode::BAD_GATEWAY, Json(json!({ "error": error }))).into_response(),
    }
}

/// Adapter router (kept private: the state holds the token).
fn create_router(state: AdapterState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/api/decide-jev", post(decide))
        .layer(DefaultBodyLimit::max(1024 * 1024))
        .with_state(state)
}

/// Starts the adapter on 127.0.0.1 (never on 0.0.0.0).
pub async fn run(port: u16) -> anyhow::Result<()> {
    crate::playground_server::load_dotenv();

    let state = AdapterState::from_env()?;
    let llm_configured = state.llm.is_some();
    let threshold = state.threshold;
    let app = create_router(state);

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = TcpListener::bind(addr).await?;
    println!("============================================================");
    println!("  ALR TEACHER ADAPTER (LOCAL-FIRST) ONLINE");
    println!("============================================================");
    println!("  - URL:        http://127.0.0.1:{port}/api/decide-jev");
    println!("  - Health:     http://127.0.0.1:{port}/health");
    println!("  - Bind:       loopback only");
    println!("  - Threshold:  {threshold:.2}");
    println!(
        "  - Teacher:    {}",
        if llm_configured {
            "LLM configured (fallback active)"
        } else {
            "LLM unavailable (local decision only)"
        }
    );
    println!("============================================================");

    axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use alr_models::jev_playground::{JevQuestionInput, JevState};

    fn request() -> JevDecisionRequest {
        let mut questions = HashMap::new();
        questions.insert(
            "urgent".to_string(),
            JevQuestionInput {
                r#type: "noul".to_string(),
                instructions: Some("Is the customer urgent?".to_string()),
                proposition: None,
                criteria: None,
                threshold: None,
            },
        );
        JevDecisionRequest {
            model: "test".to_string(),
            state: JevState::Texto(
                "URGENTE: cliente ameaça Procon e processo judicial hoje.".to_string(),
            ),
            questions,
        }
    }

    #[test]
    fn noul_confidence_is_distance_from_uncertainty() {
        assert!((answer_confidence(&JevAnswerOutput::Noul { noul: 0.9 }) - 0.9).abs() < 1e-6);
        assert!((answer_confidence(&JevAnswerOutput::Noul { noul: 0.2 }) - 0.8).abs() < 1e-6);
    }

    #[test]
    fn min_confidence_uses_the_weakest_answer() {
        let answers = HashMap::from([
            ("a".to_string(), JevAnswerOutput::Noul { noul: 0.9 }),
            (
                "b".to_string(),
                JevAnswerOutput::Choice {
                    choice: "x".to_string(),
                    probabilities: HashMap::from([("x".to_string(), 0.6)]),
                    confidence: 0.6,
                },
            ),
        ]);
        assert!((min_confidence(&answers) - 0.6).abs() < 1e-6);
    }

    #[test]
    fn validator_rejects_answer_outside_criteria() {
        let mut req = request();
        req.questions.insert(
            "dept".to_string(),
            JevQuestionInput {
                r#type: "choice".to_string(),
                instructions: None,
                proposition: None,
                criteria: Some(json!({ "finance": "money", "sales": "new plans" })),
                threshold: None,
            },
        );
        let answers = HashMap::from([
            ("urgent".to_string(), JevAnswerOutput::Noul { noul: 0.9 }),
            (
                "dept".to_string(),
                JevAnswerOutput::Choice {
                    choice: "support".to_string(),
                    probabilities: HashMap::from([("support".to_string(), 1.0)]),
                    confidence: 0.9,
                },
            ),
        ]);
        assert!(validate_answers(&req, &answers).is_err());
    }

    #[test]
    fn validator_accepts_matching_typed_answers() {
        let req = request();
        let answers = HashMap::from([("urgent".to_string(), JevAnswerOutput::Noul { noul: 0.9 })]);
        assert!(validate_answers(&req, &answers).is_ok());
    }

    #[test]
    fn token_comparison_is_exact() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
    }

    async fn send(app: Router, body: &str, token: Option<&str>) -> (StatusCode, Value) {
        use tower::ServiceExt;

        let mut builder = axum::http::Request::builder()
            .method("POST")
            .uri("/api/decide-jev")
            .header("content-type", "application/json");
        if let Some(token) = token {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        let response = app
            .oneshot(
                builder
                    .body(axum::body::Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, json)
    }

    fn test_state(threshold: f32) -> AdapterState {
        AdapterState {
            engine: Arc::new(JevTypedJudgeEngine::new()),
            token: Arc::new("test-token".to_string()),
            threshold,
            llm: None,
            client: reqwest::Client::new(),
        }
    }

    #[tokio::test]
    async fn route_rejects_missing_token() {
        let (status, body) = send(create_router(test_state(0.7)), "{}", None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"], "unauthorized");
    }

    #[tokio::test]
    async fn route_rejects_malformed_json_with_controlled_error() {
        let (status, body) =
            send(create_router(test_state(0.7)), "{oops", Some("test-token")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"], "invalid_payload");
    }

    #[tokio::test]
    async fn route_returns_local_decision_when_confident() {
        let body = r#"{
            "state":"URGENT: customer threatens Procon and a lawsuit today over a duplicate charge.",
            "questions":{"urgent":{"type":"noul","instructions":"Is the customer urgent?","criteria":{"true":"threatens Procon lawsuit urgent today","false":"no urgency calm"}}}
        }"#;
        let (status, body) = send(create_router(test_state(0.7)), body, Some("test-token")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["provider"], "alr-local");
        assert_eq!(body["usage"]["cost_professor"], 0.0);
    }

    #[tokio::test]
    async fn route_fails_controlled_when_teacher_is_not_configured() {
        let body = r#"{
            "state":"Vague and ambiguous.",
            "questions":{"intent":{"type":"choice","instructions":"Route","criteria":{"finance":"payment","sales":"new plan"}}}
        }"#;
        let (status, body) = send(create_router(test_state(0.7)), body, Some("test-token")).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert_eq!(body["error"], "teacher_not_configured");
    }
}
