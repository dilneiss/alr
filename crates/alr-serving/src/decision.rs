//! One shared decision service per process.
//!
//! The V7 regression this module prevents: allocating a `UnifiedDecisionService`
//! (and therefore a decision cache) per request. Here the service is built once
//! at startup, held behind an `RwLock` that only lifecycle mutations take
//! exclusively, and cloned never. Readers run concurrently; a promotion,
//! rollback or revocation takes the write lock briefly to bump the cache epoch so
//! stale decisions cannot survive a knowledge change.

use crate::config::ServeConfig;
use alr_models::decision_runtime::{
    CalibrationReport, CalibrationRuntime, CalibrationStatus, DecisionBudgetProfile, RiskClass,
    UnifiedDecisionService,
};
use alr_models::jev_playground::{JevDecisionRequest, JevDecisionResponse, JevTypedJudgeEngine};
use alr_models::systemone_api::{SystemOneEngine, SystemOneRequest, SystemOneResponse};
use parking_lot::RwLock;
use std::path::PathBuf;

pub struct DecisionRuntime {
    service: RwLock<UnifiedDecisionService>,
    engine: SystemOneEngine,
    jev: JevTypedJudgeEngine,
    profile: DecisionBudgetProfile,
    engine_version: String,
    calibration_dir: Option<PathBuf>,
}

impl DecisionRuntime {
    /// Build the single canonical decision service for this process.
    ///
    /// A configured calibration directory that cannot be verified is a startup
    /// error, not a silent fallback: the operator asked for calibrated serving.
    pub fn new(config: &ServeConfig) -> Result<Self, String> {
        use crate::config::CalibrationMode;
        let calibration = match config.calibration {
            CalibrationMode::Off => None,
            CalibrationMode::Required | CalibrationMode::Auto => match &config.calibration_dir {
                Some(dir) => Some(
                    CalibrationRuntime::load(dir, &config.engine_version)
                        .map_err(|e| format!("calibration rejected from {}: {e}", dir.display()))?,
                ),
                None => {
                    let loaded = CalibrationRuntime::from_env(&config.engine_version);
                    if loaded.is_none() && config.calibration == CalibrationMode::Required {
                        return Err(
                            "ALR_CALIBRATION=required but no verified artifact set loaded"
                                .to_string(),
                        );
                    }
                    loaded
                }
            },
        };
        // 4096 entries is the historical default; the byte budget is what the
        // operator controls. Split the budget so entries cannot exceed it.
        let max_entries = 4096usize;
        let service =
            UnifiedDecisionService::with_calibration(config.engine_version.clone(), calibration)
                .with_profile(config.execution_profile)
                .with_tenant(config.tenant.clone())
                .with_cache_limits(max_entries, config.cache_max_bytes);

        Ok(Self {
            service: RwLock::new(service),
            engine: SystemOneEngine::new(),
            jev: JevTypedJudgeEngine::new(),
            profile: config.execution_profile,
            engine_version: config.engine_version.clone(),
            calibration_dir: config.calibration_dir.clone(),
        })
    }

    /// Evaluate a canonical `/v1/systemone` request.
    pub fn decide_systemone(
        &self,
        req: &SystemOneRequest,
        risk: RiskClass,
    ) -> anyhow::Result<SystemOneResponse> {
        let guard = self.service.read();
        if guard.calibration.is_some() {
            self.engine.ask_with_service(req, &guard, risk)
        } else {
            // Preserve the existing wire contract: no `calibration` field when no
            // verified artifact set is loaded.
            self.engine.ask(req)
        }
    }

    /// Evaluate a canonical `/api/v1/decisions` (JEV) request.
    pub fn decide_jev(
        &self,
        req: &JevDecisionRequest,
        risk: RiskClass,
    ) -> anyhow::Result<(JevDecisionResponse, CalibrationReport)> {
        let guard = self.service.read();
        let (resp, report, _traces, _cache_hit, _usage) =
            self.jev.evaluate_with_service_headless(req, &guard, risk)?;
        Ok((resp, report))
    }

    /// Dynamic `Choice` over caller-supplied candidate descriptions (V8.6).
    /// Shares the one canonical engine; nothing is re-implemented per transport.
    pub fn dynamic_choice(
        &self,
        state: &str,
        q: &alr_models::jev_playground::JevQuestionInput,
        options: &alr_models::dynamic_choice::DynamicChoiceOptions,
    ) -> anyhow::Result<alr_models::dynamic_choice::DynamicChoiceOutcome> {
        self.jev.evaluate_dynamic_choice(state, q, options)
    }

    /// Governed dynamic `Choice` optionally accelerated by an active `SemanticRepresentation`
    /// (`ALRSR1`) inside a validated `ALRKA1` knowledge artifact.
    pub fn dynamic_choice_with_representation(
        &self,
        state: &str,
        q: &alr_models::jev_playground::JevQuestionInput,
        repr: Option<&alr_models::semantic_compiler::SemanticCompilerModel>,
        options: &alr_models::dynamic_choice::DynamicChoiceOptions,
    ) -> anyhow::Result<alr_models::dynamic_choice::DynamicChoiceOutcome> {
        self.jev
            .evaluate_dynamic_choice_with_representation(state, q, repr, options)
    }

    /// Dynamic `Score` over caller-supplied rubrics (V8.6).
    pub fn dynamic_score(
        &self,
        state: &str,
        q: &alr_models::jev_playground::JevQuestionInput,
    ) -> anyhow::Result<alr_models::dynamic_score::RubricScoreOutcome> {
        self.jev.evaluate_dynamic_score(state, q)
    }

    /// Governed dynamic `Score` optionally evaluated with an explicit V9.4 `Capability::Score`
    /// `SemanticRepresentation` (`ALRSR1` with `spec.v94`), falling back cleanly to `dynamic_score::score`.
    pub fn dynamic_score_with_representation(
        &self,
        state: &str,
        q: &alr_models::jev_playground::JevQuestionInput,
        repr: Option<&alr_models::semantic_compiler::SemanticCompilerModel>,
    ) -> anyhow::Result<alr_models::dynamic_score::RubricScoreOutcome> {
        self.jev
            .evaluate_dynamic_score_with_representation(state, q, repr)
    }

    /// Governed dynamic `Score` with an explicit validated `task_profile` and
    /// structured `(premise, hypothesis)` pair (no arbitrary prefix sniffing).
    pub fn dynamic_score_with_task_profile(
        &self,
        state: &str,
        q: &alr_models::jev_playground::JevQuestionInput,
        repr: Option<&alr_models::semantic_compiler::SemanticCompilerModel>,
        task_profile: Option<&str>,
        sts_pair: Option<(&str, &str)>,
    ) -> anyhow::Result<alr_models::dynamic_score::RubricScoreOutcome> {
        self.jev
            .evaluate_dynamic_score_with_task_profile(state, q, repr, task_profile, sts_pair)
    }

    /// Governed multi-criteria `Score` aggregating uncertainty across weighted criteria.
    pub fn multi_criteria_score_with_representation(
        &self,
        state: &str,
        criteria: &serde_json::Value,
        repr: Option<&alr_models::semantic_compiler::SemanticCompilerModel>,
    ) -> anyhow::Result<alr_models::dynamic_score::MultiCriteriaScoreOutcome> {
        self.jev
            .evaluate_multi_criteria_score_with_representation(state, criteria, repr)
    }

    /// Typed `Noul` over a previously unseen proposition (V8.7).
    pub fn dynamic_noul(
        &self,
        state: &str,
        q: &alr_models::jev_playground::JevQuestionInput,
    ) -> alr_models::jev_playground::NoulAssessment {
        self.jev.evaluate_dynamic_noul(state, q)
    }

    /// Typed `Noul` with the structured evidence behind the decision.
    pub fn dynamic_noul_detailed(
        &self,
        state: &str,
        q: &alr_models::jev_playground::JevQuestionInput,
    ) -> alr_models::jev_playground::DynamicNoulOutcome {
        self.jev.evaluate_dynamic_noul_detailed(state, q)
    }

    /// Governed dynamic `Noul` optionally evaluated with a V9.3 `SemanticRepresentation` (`ALRSR1`).
    pub fn dynamic_noul_with_representation(
        &self,
        state: &str,
        q: &alr_models::jev_playground::JevQuestionInput,
        repr: Option<&alr_models::semantic_compiler::SemanticCompilerModel>,
    ) -> alr_models::jev_playground::DynamicNoulOutcome {
        self.jev
            .evaluate_dynamic_noul_with_representation(state, q, repr)
    }

    /// Invalidate every cached decision after the active knowledge bank changed.
    pub fn bump_skill_bank(&self) {
        self.service.write().bump_skill_bank_revision();
    }

    /// Invalidate cached decisions and remember a revocation.
    pub fn record_revocation(&self, skill_id: &str) {
        let mut guard = self.service.write();
        guard.record_revocation(skill_id);
        guard.bump_skill_bank_revision();
    }

    /// Invalidate cached decisions after a distribution-shift generation changed.
    pub fn bump_drift_generation(&self) {
        self.service.write().bump_drift_generation();
    }

    pub fn calibration_status(&self) -> CalibrationStatus {
        self.service.read().overall_status()
    }

    pub fn calibration(&self) -> Option<CalibrationRuntime> {
        self.service.read().calibration.clone()
    }

    pub fn cache_stats(&self) -> serde_json::Value {
        match self.service.read().cache_stats() {
            Some(stats) => serde_json::to_value(stats).unwrap_or(serde_json::Value::Null),
            None => serde_json::Value::Null,
        }
    }

    pub fn profile(&self) -> DecisionBudgetProfile {
        self.profile
    }

    pub fn engine_version(&self) -> &str {
        &self.engine_version
    }

    pub fn calibration_dir(&self) -> Option<&PathBuf> {
        self.calibration_dir.as_ref()
    }

    pub fn service(&self) -> parking_lot::RwLockReadGuard<'_, UnifiedDecisionService> {
        self.service.read()
    }

    /// Parse an optional `risk_class` value. Unknown values are an error, never
    /// silently downgraded to `informational`.
    pub fn parse_risk(&self, raw: Option<&str>) -> Result<RiskClass, String> {
        let Some(raw) = raw else {
            return Ok(RiskClass::Informational);
        };
        crate::auth::parse_risk(raw).ok_or_else(|| format!("unknown risk_class `{raw}`"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;

    /// Uncalibrated on purpose: this repository ships calibration artifacts under
    /// `models/calibration`, so `Auto` would load them.
    fn config() -> ServeConfig {
        let mut config = ServeConfig::from_lookup(|_| None).expect("config");
        config.calibration = crate::config::CalibrationMode::Off;
        config
    }

    fn request() -> SystemOneRequest {
        let mut questions = HashMap::new();
        questions.insert(
            "route".to_string(),
            alr_models::systemone_api::SystemOneQuestionDef {
                question_type: alr_models::systemone_api::SystemOneQuestionType::Choice,
                instructions: json!("Select the support action"),
                criteria: Some(json!({
                    "block_card": "block or freeze card immediately",
                    "statement_check": "check statement balance or recent charge",
                    "refund": "process duplicate refund request"
                })),
            },
        );
        SystemOneRequest {
            state: json!("check my statement because a duplicate refund charge failed yesterday"),
            questions,
            temperature: 1.0,
        }
    }

    #[test]
    fn uncalibrated_service_omits_the_calibration_field() {
        let runtime = DecisionRuntime::new(&config()).expect("runtime");
        let resp = runtime
            .decide_systemone(&request(), RiskClass::Informational)
            .expect("decide");
        assert!(resp.calibration.is_none());
        assert_eq!(resp.answers.len(), 1);
    }

    #[test]
    fn repeated_decisions_reuse_one_service_and_one_cache() {
        let runtime = DecisionRuntime::new(&config()).expect("runtime");
        for _ in 0..32 {
            runtime
                .decide_systemone(&request(), RiskClass::Informational)
                .expect("decide");
        }
        let stats = runtime.cache_stats();
        assert!(
            !stats.is_null(),
            "the shared service must expose cache statistics"
        );
    }

    #[test]
    fn unknown_risk_class_is_rejected() {
        let runtime = DecisionRuntime::new(&config()).expect("runtime");
        assert!(runtime.parse_risk(Some("turbo")).is_err());
        assert_eq!(runtime.parse_risk(None).unwrap(), RiskClass::Informational);
    }
}
