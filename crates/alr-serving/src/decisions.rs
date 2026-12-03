//! Canonical ALR Decisions serving adapter (`POST /v1/decisions` and MCP `alr.decisions.evaluate`).
//!
//! Bridges [`alr_models::decisions::evaluate_decisions`] cleanly into [`AppState`],
//! inheriting tenant isolation, artifact quarantine guards, continual adapter
//! revocation checks, single-generation snapshot consistency, and optional verified calibration.

use crate::artifacts::ArtifactError;
use crate::server::AppState;
use alr_models::decisions::{
    evaluate_decisions, validate_decisions_request, DecisionsEvalContext, DecisionsRequest,
    DecisionsResponse,
};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

#[derive(Debug)]
pub enum DecisionsServiceError {
    Invalid(String),
    PayloadTooLarge(String),
    Forbidden(String),
    Conflict(String),
    Quarantined(String),
    Internal(String),
}

impl From<ArtifactError> for DecisionsServiceError {
    fn from(err: ArtifactError) -> Self {
        match err {
            ArtifactError::Invalid(m) | ArtifactError::NotFound(m) => Self::Invalid(m),
            ArtifactError::Governance(m) => Self::Forbidden(m),
            ArtifactError::Conflict(m) => Self::Conflict(m),
            ArtifactError::Quarantined(m) => Self::Quarantined(m),
            ArtifactError::Io(m) => Self::Internal(m),
        }
    }
}

impl DecisionsServiceError {
    pub fn status_code(&self) -> StatusCode {
        match self {
            Self::Invalid(_) => StatusCode::BAD_REQUEST,
            Self::PayloadTooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            Self::Forbidden(_) => StatusCode::FORBIDDEN,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::Quarantined(_) => StatusCode::LOCKED,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Invalid(m)
            | Self::PayloadTooLarge(m)
            | Self::Forbidden(m)
            | Self::Conflict(m)
            | Self::Quarantined(m)
            | Self::Internal(m) => m,
        }
    }
}

impl IntoResponse for DecisionsServiceError {
    fn into_response(self) -> Response {
        let code = self.status_code();
        (
            code,
            Json(json!({
                "error": self.message(),
                "status": code.as_u16(),
            })),
        )
            .into_response()
    }
}

impl AppState {
    /// Evaluate a single or batched [`DecisionsRequest`] under [`AppState`] consistency and governance.
    pub fn evaluate_decisions_scoped(
        &self,
        req: &DecisionsRequest,
    ) -> Result<DecisionsResponse, DecisionsServiceError> {
        validate_decisions_request(req).map_err(|e| {
            let msg = e.to_string();
            if msg.contains("bytes limit") || msg.contains("exceeds limit") {
                DecisionsServiceError::PayloadTooLarge(msg)
            } else {
                DecisionsServiceError::Invalid(msg)
            }
        })?;

        let risk = self
            .decision
            .parse_risk(req.risk_class.as_deref())
            .map_err(DecisionsServiceError::Invalid)?;

        let strong = req
            .consistency
            .as_deref()
            .is_some_and(|c| c.eq_ignore_ascii_case("strong"));
        let domain = req
            .domain
            .as_deref()
            .unwrap_or(&self.config.learning.domain);

        self.artifacts
            .evaluate_batch_with_consistency(strong, |repr, art_gen| {
                let mut continual_bank = None;
                let mut snap_cgen = self.learning.continual_semantic().store_generation();

                if let Some(model) = repr {
                    let enc_dig = alr_models::continual_semantic::encoder_digest_of(model);
                    if let Some((bank, cgen)) = self
                        .learning
                        .continual_semantic()
                        .active_bank_snapshot(domain, &enc_dig)
                    {
                        if let Some(reason) = self.artifacts.revocation().check_continual_revoked(
                            Some(&bank.adapter_id),
                            Some(&bank.bank_sha256),
                        ) {
                            return Err(ArtifactError::Conflict(reason));
                        }
                        continual_bank = Some(bank);
                        snap_cgen = cgen;
                    }
                }

                let svc_guard = self.decision.service();
                let ctx = DecisionsEvalContext {
                    semantic_model: repr,
                    continual_store: Some(self.learning.continual_semantic()),
                    continual_bank: continual_bank.as_ref(),
                    decision_service: Some(&*svc_guard),
                    risk_class: risk,
                    artifact_generation: art_gen,
                    continual_generation: snap_cgen,
                    model_name: self.decision.engine_version(),
                };
                let resp = evaluate_decisions(req, &ctx)
                    .map_err(|e| ArtifactError::Invalid(e.to_string()))?;

                if strong && self.learning.continual_semantic().store_generation() != snap_cgen {
                    return Err(ArtifactError::Conflict(format!(
                        "continual semantic generation changed from {} to {} during strong-consistency decision batch",
                        snap_cgen,
                        self.learning.continual_semantic().store_generation()
                    )));
                }
                Ok(resp)
            })
            .map_err(DecisionsServiceError::from)
    }
}
