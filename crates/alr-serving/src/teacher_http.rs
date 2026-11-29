//! External OpenAI-compatible teacher (`teacher-http` feature).
//!
//! This adapter is never enabled implicitly: it needs an explicit base URL, an
//! API key, a model name and `ALR_TEACHER_ALLOW_EXTERNAL=true`. The response is
//! parsed as a strict JSON object; a label outside the offered candidates, an
//! out-of-range confidence or a non-JSON reply is rejected, not repaired.
//!
//! It is compiled out of the minimal build, so the offline runtime keeps no HTTP
//! client, no TLS stack and no model provider.

use alr_models::teacher::{
    DecisionKind, KnowledgeTeacher, SupervisionSource, TeacherCapabilities, TeacherError,
    TeacherEvidence, TeacherIdentity, TeacherProposal, TeacherRequest,
};
use serde_json::{json, Value};
use std::io::Read;
use std::time::{Duration, Instant};

/// A teacher reply is one small JSON object. Anything larger is not a valid
/// reply and is refused instead of being buffered into process memory.
const MAX_TEACHER_RESPONSE_BYTES: u64 = 1024 * 1024;

/// External teacher over `POST {base}/chat/completions`.
pub struct OpenAiCompatibleTeacher {
    identity: TeacherIdentity,
    base_url: String,
    model: String,
    api_key: String,
    timeout: Duration,
    client: reqwest::blocking::Client,
}

impl OpenAiCompatibleTeacher {
    pub fn from_env() -> Result<Self, String> {
        let base_url = std::env::var("ALR_TEACHER_BASE_URL")
            .ok()
            .map(|value| value.trim().trim_end_matches('/').to_string())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "ALR_TEACHER_BASE_URL is required".to_string())?;
        if !base_url.starts_with("https://") && !base_url.starts_with("http://127.0.0.1") {
            return Err(
                "ALR_TEACHER_BASE_URL must use https (plain http is allowed for loopback only)"
                    .to_string(),
            );
        }
        let api_key = std::env::var("ALR_TEACHER_API_KEY")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "ALR_TEACHER_API_KEY is required".to_string())?;
        let model = std::env::var("ALR_TEACHER_MODEL")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "ALR_TEACHER_MODEL is required".to_string())?;
        let revision = std::env::var("ALR_TEACHER_REVISION")
            .ok()
            .unwrap_or_else(|| "api".to_string());
        let timeout_ms = std::env::var("ALR_TEACHER_TIMEOUT_MS")
            .ok()
            .and_then(|value| value.trim().parse::<u64>().ok())
            .unwrap_or(5_000);
        let configuration = format!(
            "base={base_url} model={model} temperature=0 response_format=json_object contract=v{}",
            alr_models::teacher::TEACHER_CONTRACT_VERSION
        );
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_millis(timeout_ms))
            // A redirect could move the request to a host the operator never
            // authorized (including metadata endpoints). The configured base URL is
            // the only destination this adapter will contact.
            .redirect(reqwest::redirect::Policy::none())
            // Environment proxies would also defeat the destination policy.
            .no_proxy()
            .build()
            .map_err(|error| format!("cannot build teacher HTTP client: {error}"))?;
        Ok(Self {
            identity: TeacherIdentity::new("openai_compatible", &model, &revision, &configuration),
            base_url,
            model,
            api_key,
            timeout: Duration::from_millis(timeout_ms),
            client,
        })
    }

    fn prompt(request: &TeacherRequest) -> (String, String) {
        let candidates = if request.candidates.is_empty() {
            "no candidate list was supplied; propose the most plausible intent label".to_string()
        } else {
            format!(
                "choose exactly one label from this list: {}",
                request.candidates.join(", ")
            )
        };
        let system = "You are a supervised intent teacher. Reply with one JSON object only: \
             {\"label\": string|null, \"confidence\": number|null, \"uncertainty\": number|null, \
             \"ranking\": [{\"label\": string, \"score\": number}]}. Use null when the input \
             belongs to no known intent. Never invent a label outside the offered candidates. \
             Do not include prose."
            .to_string();
        let user = format!("{candidates}\n\ninput: {}", request.text);
        (system, user)
    }
}

impl KnowledgeTeacher for OpenAiCompatibleTeacher {
    fn identity(&self) -> TeacherIdentity {
        self.identity.clone()
    }

    fn capabilities(&self) -> TeacherCapabilities {
        TeacherCapabilities {
            kinds: [
                DecisionKind::Choice,
                DecisionKind::Noul,
                DecisionKind::UnknownIntent,
                DecisionKind::ExampleGeneration,
            ]
            .into_iter()
            .collect(),
            calibrated_confidence: false,
            local: false,
            max_batch: 1,
        }
    }

    fn evaluate(&self, request: &TeacherRequest) -> Result<TeacherEvidence, TeacherError> {
        request.validate()?;
        let (system, user) = Self::prompt(request);
        let body = json!({
            "model": self.model,
            "temperature": 0,
            "response_format": { "type": "json_object" },
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": user },
            ],
        });
        let started = Instant::now();
        let response = self
            .client
            .post(format!("{}/chat/completions", self.base_url))
            .bearer_auth(&self.api_key)
            .json(&body)
            .send()
            .map_err(|error| {
                if error.is_timeout() {
                    TeacherError::Timeout(self.timeout.as_millis() as u64)
                } else {
                    TeacherError::Transport(error.to_string())
                }
            })?;
        let status = response.status();
        if !status.is_success() {
            return Err(TeacherError::Unavailable(format!(
                "provider returned HTTP {status}"
            )));
        }
        if let Some(length) = response.content_length() {
            if length > MAX_TEACHER_RESPONSE_BYTES {
                return Err(TeacherError::InvalidResponse(format!(
                    "teacher reply declares {length} bytes; the limit is {MAX_TEACHER_RESPONSE_BYTES}"
                )));
            }
        }
        let mut raw = Vec::new();
        let mut body = response.take(MAX_TEACHER_RESPONSE_BYTES + 1);
        body.read_to_end(&mut raw).map_err(|error| {
            TeacherError::Transport(format!("cannot read teacher reply: {error}"))
        })?;
        if raw.len() as u64 > MAX_TEACHER_RESPONSE_BYTES {
            return Err(TeacherError::InvalidResponse(format!(
                "teacher reply exceeds {MAX_TEACHER_RESPONSE_BYTES} bytes"
            )));
        }
        let payload: Value = serde_json::from_slice(&raw)
            .map_err(|error| TeacherError::InvalidResponse(format!("non-JSON body: {error}")))?;
        let content = payload
            .get("choices")
            .and_then(|choices| choices.get(0))
            .and_then(|choice| choice.get("message"))
            .and_then(|message| message.get("content"))
            .and_then(|content| content.as_str())
            .ok_or_else(|| {
                TeacherError::InvalidResponse("reply has no choices[0].message.content".to_string())
            })?;
        let proposal = parse_reply(content, request)?;
        let evidence = TeacherEvidence::new(
            self.identity.clone(),
            request,
            proposal,
            false,
            SupervisionSource::RealTeacher,
            started.elapsed().as_micros() as u64,
            None,
        );
        evidence.validate()?;
        Ok(evidence)
    }
}

/// Strict parser for the teacher reply. Exposed for tests: a provider cannot buy
/// acceptance by returning a label outside the candidate list.
pub fn parse_reply(
    content: &str,
    request: &TeacherRequest,
) -> Result<TeacherProposal, TeacherError> {
    let trimmed = content.trim();
    let value: Value = match serde_json::from_str(trimmed) {
        Ok(value) => value,
        Err(error) => {
            // Tolerate a fenced reply, but never repair a malformed object.
            let start = trimmed.find('{').unwrap_or(0);
            let end = trimmed
                .rfind('}')
                .map(|index| index + 1)
                .unwrap_or(trimmed.len());
            serde_json::from_str(&trimmed[start..end]).map_err(|_| {
                TeacherError::InvalidResponse(format!("teacher reply is not JSON: {error}"))
            })?
        }
    };
    let label = value
        .get("label")
        .and_then(|value| value.as_str())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty() && !value.eq_ignore_ascii_case("null"));
    if let Some(label) = &label {
        if !request.candidates.is_empty() && !request.candidates.iter().any(|value| value == label)
        {
            return Err(TeacherError::InvalidResponse(format!(
                "teacher proposed `{label}`, which is not one of the offered candidates"
            )));
        }
    }
    let confidence = match value.get("confidence") {
        Some(Value::Null) | None => None,
        Some(raw) => {
            let confidence = raw.as_f64().ok_or_else(|| {
                TeacherError::InvalidConfidence("confidence is not a number".to_string())
            })?;
            if !(0.0..=1.0).contains(&confidence) {
                return Err(TeacherError::InvalidConfidence(format!(
                    "confidence {confidence} is outside 0..=1"
                )));
            }
            Some(confidence)
        }
    };
    let uncertainty = match value.get("uncertainty") {
        Some(Value::Null) | None => None,
        Some(raw) => {
            let uncertainty = raw.as_f64().ok_or_else(|| {
                TeacherError::InvalidConfidence("uncertainty is not a number".to_string())
            })?;
            if !(0.0..=1.0).contains(&uncertainty) {
                return Err(TeacherError::InvalidConfidence(format!(
                    "uncertainty {uncertainty} is outside 0..=1"
                )));
            }
            Some(uncertainty)
        }
    };
    let mut ranking: Vec<(String, f64)> = Vec::new();
    if let Some(items) = value.get("ranking").and_then(|value| value.as_array()) {
        for item in items {
            let label = item.get("label").and_then(|value| value.as_str());
            let score = item.get("score").and_then(|value| value.as_f64());
            if let (Some(label), Some(score)) = (label, score) {
                if score.is_finite() {
                    ranking.push((label.to_string(), score));
                }
            }
        }
        ranking.sort_by(|a, b| b.1.total_cmp(&a.1));
    }
    Ok(TeacherProposal {
        label,
        confidence,
        ranking,
        uncertainty,
        supporting_evidence: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> TeacherRequest {
        TeacherRequest::new(
            "t1",
            "banking",
            "my card was swallowed",
            &["card_swallowed".to_string(), "lost_card".to_string()],
            DecisionKind::Choice,
            true,
        )
    }

    #[test]
    fn parses_a_valid_object() {
        let proposal = parse_reply(
            "{\"label\":\"card_swallowed\",\"confidence\":0.82,\"uncertainty\":0.1,\"ranking\":[{\"label\":\"card_swallowed\",\"score\":2.1}]}",
            &request(),
        )
        .expect("proposal");
        assert_eq!(proposal.label.as_deref(), Some("card_swallowed"));
        assert_eq!(proposal.confidence, Some(0.82));
        assert_eq!(proposal.ranking.len(), 1);
    }

    #[test]
    fn rejects_a_label_outside_the_candidates() {
        let error = parse_reply("{\"label\":\"stolen_card\"}", &request()).unwrap_err();
        assert!(matches!(error, TeacherError::InvalidResponse(_)));
    }

    #[test]
    fn rejects_an_invalid_confidence_instead_of_clamping() {
        let error =
            parse_reply("{\"label\":\"lost_card\",\"confidence\":1.5}", &request()).unwrap_err();
        assert!(matches!(error, TeacherError::InvalidConfidence(_)));
    }

    #[test]
    fn accepts_a_null_label_as_abstention() {
        let proposal = parse_reply("{\"label\":null}", &request()).expect("abstention");
        assert!(proposal.label.is_none());
    }

    #[test]
    fn recovers_json_from_a_fenced_reply() {
        let proposal = parse_reply("```json\n{\"label\":\"lost_card\"}\n```", &request())
            .expect("fenced JSON");
        assert_eq!(proposal.label.as_deref(), Some("lost_card"));
    }
}
