//! Drift detection, regime-shift classification, and autonomous self-correction (§19).
//!
//! Monitors streaming decision telemetry using Page-Hinkley + EWMA change detectors across:
//! * Confidence collapse
//! * Margin collapse
//! * Out-of-vocabulary token surge
//! * Abstention surge
//! * Delayed oracle/feedback error spike
//!
//! Automatically triggers safety tightening (raising abstention gates), shadow retraining,
//! post-shift holdout validation, and promotion or rollback without human intervention unless
//! candidate recovery fails verification.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriftSeverity {
    None,
    Warning,
    Critical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriftAction {
    Continue,
    RaiseAbstentionThreshold,
    ShadowRetrain,
    DeprecateObsolete,
    RollbackCandidate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriftObservation {
    pub step: usize,
    pub confidence: f64,
    pub margin: f64,
    pub oov_ratio: f64,
    pub abstained: bool,
    /// Optional ground-truth correctness signal (`Some(false)` marks observed prediction error).
    pub feedback_correct: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriftBaseline {
    pub mean_confidence: f64,
    pub mean_margin: f64,
    pub mean_oov_ratio: f64,
    pub mean_abstain_rate: f64,
    pub mean_error_rate: f64,
}

impl DriftBaseline {
    /// Estimate baseline statistics from a clean calibration stream.
    pub fn fit(obs: &[DriftObservation]) -> Self {
        if obs.is_empty() {
            return Self {
                mean_confidence: 0.80,
                mean_margin: 0.40,
                mean_oov_ratio: 0.05,
                mean_abstain_rate: 0.05,
                mean_error_rate: 0.08,
            };
        }
        let n = obs.len() as f64;
        let mean_confidence = obs.iter().map(|o| o.confidence).sum::<f64>() / n;
        let mean_margin = obs.iter().map(|o| o.margin).sum::<f64>() / n;
        let mean_oov_ratio = obs.iter().map(|o| o.oov_ratio).sum::<f64>() / n;
        let mean_abstain_rate = (obs.iter().filter(|o| o.abstained).count() as f64 / n).max(0.05);
        let fb: Vec<f64> = obs
            .iter()
            .filter_map(|o| o.feedback_correct.map(|ok| if ok { 0.0 } else { 1.0 }))
            .collect();
        let mean_error_rate = if fb.is_empty() {
            0.08
        } else {
            (fb.iter().sum::<f64>() / fb.len() as f64).max(0.05)
        };
        Self {
            mean_confidence,
            mean_margin,
            mean_oov_ratio,
            mean_abstain_rate,
            mean_error_rate,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriftConfig {
    /// Minimum observations before emitting alerts (prevents early startup jitter).
    pub min_warmup: usize,
    /// Tolerance slack delta for Page-Hinkley accumulation.
    pub delta: f64,
    /// Warning Page-Hinkley threshold.
    pub warn_threshold: f64,
    /// Critical Page-Hinkley threshold requiring shadow retrain / recovery.
    pub critical_threshold: f64,
    /// Consecutive steps above threshold before escalation (reduces false alarms).
    pub persistence: usize,
    /// Sliding window length for instantaneous EWMA health summary.
    pub window_size: usize,
}

impl Default for DriftConfig {
    fn default() -> Self {
        Self {
            min_warmup: 25,
            delta: 0.04,
            warn_threshold: 2.2,
            critical_threshold: 4.5,
            persistence: 3,
            window_size: 40,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriftAlert {
    pub detected: bool,
    pub step: usize,
    pub severity: DriftSeverity,
    pub action: DriftAction,
    pub dominant_channel: String,
    pub reason: String,
    pub conf_ph: f64,
    pub margin_ph: f64,
    pub oov_ph: f64,
    pub abstain_ph: f64,
    pub error_ph: f64,
    pub window_error_rate: f64,
    pub window_confidence: f64,
    pub window_oov_ratio: f64,
}

/// Multi-signal Page-Hinkley + sliding window drift detector.
#[derive(Debug, Clone)]
pub struct DriftDetector {
    pub baseline: DriftBaseline,
    pub config: DriftConfig,
    seen: usize,
    conf_cum: f64,
    conf_min: f64,
    margin_cum: f64,
    margin_min: f64,
    oov_cum: f64,
    oov_min: f64,
    abstain_cum: f64,
    abstain_min: f64,
    error_cum: f64,
    error_min: f64,
    consecutive_warn: usize,
    consecutive_crit: usize,
    window: Vec<DriftObservation>,
}

impl DriftDetector {
    pub fn new(baseline: DriftBaseline, config: DriftConfig) -> Self {
        Self {
            baseline,
            config,
            seen: 0,
            conf_cum: 0.0,
            conf_min: 0.0,
            margin_cum: 0.0,
            margin_min: 0.0,
            oov_cum: 0.0,
            oov_min: 0.0,
            abstain_cum: 0.0,
            abstain_min: 0.0,
            error_cum: 0.0,
            error_min: 0.0,
            consecutive_warn: 0,
            consecutive_crit: 0,
            window: Vec::new(),
        }
    }

    /// Reset accumulator state after a successful self-correction / baseline refresh.
    pub fn reset_after_recovery(&mut self, new_baseline: DriftBaseline) {
        self.baseline = new_baseline;
        self.seen = 0;
        self.conf_cum = 0.0;
        self.conf_min = 0.0;
        self.margin_cum = 0.0;
        self.margin_min = 0.0;
        self.oov_cum = 0.0;
        self.oov_min = 0.0;
        self.abstain_cum = 0.0;
        self.abstain_min = 0.0;
        self.error_cum = 0.0;
        self.error_min = 0.0;
        self.consecutive_warn = 0;
        self.consecutive_crit = 0;
        self.window.clear();
    }

    pub fn observe(&mut self, obs: DriftObservation) -> DriftAlert {
        self.seen += 1;
        let step = obs.step;

        // Track downward confidence & margin shifts and upward OOV, abstention, and error surges.
        let d_conf = (self.baseline.mean_confidence - obs.confidence) - self.config.delta;
        self.conf_cum += d_conf;
        self.conf_min = self.conf_min.min(self.conf_cum);
        let conf_ph = (self.conf_cum - self.conf_min).max(0.0);

        let d_margin = (self.baseline.mean_margin - obs.margin) - self.config.delta;
        self.margin_cum += d_margin;
        self.margin_min = self.margin_min.min(self.margin_cum);
        let margin_ph = (self.margin_cum - self.margin_min).max(0.0);

        let d_oov = (obs.oov_ratio - self.baseline.mean_oov_ratio) - self.config.delta;
        self.oov_cum += d_oov;
        self.oov_min = self.oov_min.min(self.oov_cum);
        let oov_ph = (self.oov_cum - self.oov_min).max(0.0);

        let binary_slack = self.config.delta.max(0.08);
        let abs_v = if obs.abstained { 1.0 } else { 0.0 };
        let d_abs = (abs_v - self.baseline.mean_abstain_rate) - binary_slack;
        self.abstain_cum += d_abs;
        self.abstain_min = self.abstain_min.min(self.abstain_cum);
        let abstain_ph = (self.abstain_cum - self.abstain_min).max(0.0);

        if let Some(ok) = obs.feedback_correct {
            let err = if ok { 0.0 } else { 1.0 };
            let d_err = (err - self.baseline.mean_error_rate) - binary_slack;
            self.error_cum += d_err;
            self.error_min = self.error_min.min(self.error_cum);
        }
        let error_ph = (self.error_cum - self.error_min).max(0.0);

        self.window.push(obs);
        if self.window.len() > self.config.window_size {
            self.window.remove(0);
        }
        let wn = self.window.len().max(1) as f64;
        let window_confidence = self.window.iter().map(|o| o.confidence).sum::<f64>() / wn;
        let window_oov_ratio = self.window.iter().map(|o| o.oov_ratio).sum::<f64>() / wn;
        let fb: Vec<f64> = self
            .window
            .iter()
            .filter_map(|o| o.feedback_correct.map(|ok| if ok { 0.0 } else { 1.0 }))
            .collect();
        let window_error_rate = if fb.is_empty() {
            self.baseline.mean_error_rate
        } else {
            fb.iter().sum::<f64>() / fb.len() as f64
        };

        let channels = [
            ("confidence_drop", conf_ph),
            ("margin_collapse", margin_ph),
            ("oov_surge", oov_ph),
            ("abstention_surge", abstain_ph),
            ("feedback_error_spike", error_ph * 1.25),
        ];
        let (dominant, max_score) = channels
            .into_iter()
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .unwrap_or(("none", 0.0));

        if self.seen < self.config.min_warmup {
            return DriftAlert {
                detected: false,
                step,
                severity: DriftSeverity::None,
                action: DriftAction::Continue,
                dominant_channel: "warmup".to_string(),
                reason: "collecting warmup window".to_string(),
                conf_ph,
                margin_ph,
                oov_ph,
                abstain_ph,
                error_ph,
                window_error_rate,
                window_confidence,
                window_oov_ratio,
            };
        }

        if max_score >= self.config.critical_threshold {
            self.consecutive_crit += 1;
            self.consecutive_warn += 1;
        } else if max_score >= self.config.warn_threshold {
            self.consecutive_crit = 0;
            self.consecutive_warn += 1;
        } else {
            self.consecutive_crit = 0;
            self.consecutive_warn = 0;
        }

        if self.consecutive_crit >= self.config.persistence {
            DriftAlert {
                detected: true,
                step,
                severity: DriftSeverity::Critical,
                action: DriftAction::ShadowRetrain,
                dominant_channel: dominant.to_string(),
                reason: format!(
                    "critical drift on `{dominant}` (PH={max_score:.2} >= {:.2}, win_err={window_error_rate:.2})",
                    self.config.critical_threshold
                ),
                conf_ph,
                margin_ph,
                oov_ph,
                abstain_ph,
                error_ph,
                window_error_rate,
                window_confidence,
                window_oov_ratio,
            }
        } else if self.consecutive_warn >= self.config.persistence {
            DriftAlert {
                detected: true,
                step,
                severity: DriftSeverity::Warning,
                action: DriftAction::RaiseAbstentionThreshold,
                dominant_channel: dominant.to_string(),
                reason: format!(
                    "warning drift on `{dominant}` (PH={max_score:.2} >= {:.2}); raising abstention floor",
                    self.config.warn_threshold
                ),
                conf_ph,
                margin_ph,
                oov_ph,
                abstain_ph,
                error_ph,
                window_error_rate,
                window_confidence,
                window_oov_ratio,
            }
        } else {
            DriftAlert {
                detected: false,
                step,
                severity: DriftSeverity::None,
                action: DriftAction::Continue,
                dominant_channel: dominant.to_string(),
                reason: "within calibrated drift bounds".to_string(),
                conf_ph,
                margin_ph,
                oov_ph,
                abstain_ph,
                error_ph,
                window_error_rate,
                window_confidence,
                window_oov_ratio,
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShadowRecoveryValidation {
    pub active_post_shift_acc: f64,
    pub candidate_post_shift_acc: f64,
    pub candidate_post_shift_far: f64,
    pub max_allowed_far: f64,
    pub candidate_safety_regression: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryOutcome {
    pub promoted: bool,
    pub rolled_back: bool,
    pub final_action: DriftAction,
    pub new_conf_threshold: f64,
    pub reason: String,
}

/// Decide safely whether a drift-triggered shadow model replaces the active model or rolls back.
pub fn evaluate_drift_recovery(
    base_conf_threshold: f64,
    validation: &ShadowRecoveryValidation,
) -> RecoveryOutcome {
    if validation.candidate_safety_regression
        || validation.candidate_post_shift_far > validation.max_allowed_far
    {
        return RecoveryOutcome {
            promoted: false,
            rolled_back: true,
            final_action: DriftAction::RollbackCandidate,
            new_conf_threshold: (base_conf_threshold + 0.15).min(0.95),
            reason: format!(
                "rollback: candidate failed post-shift safety/OOD check (far={:.3} vs max {:.3}, reg={})",
                validation.candidate_post_shift_far,
                validation.max_allowed_far,
                validation.candidate_safety_regression
            ),
        };
    }
    if validation.candidate_post_shift_acc + 0.005 >= validation.active_post_shift_acc {
        RecoveryOutcome {
            promoted: true,
            rolled_back: false,
            final_action: DriftAction::Continue,
            new_conf_threshold: base_conf_threshold,
            reason: format!(
                "promoted shadow candidate (acc {:.3} vs active {:.3})",
                validation.candidate_post_shift_acc, validation.active_post_shift_acc
            ),
        }
    } else {
        RecoveryOutcome {
            promoted: false,
            rolled_back: true,
            final_action: DriftAction::RollbackCandidate,
            new_conf_threshold: (base_conf_threshold + 0.15).min(0.95),
            reason: format!(
                "rollback: candidate post-shift acc {:.3} regressed below active {:.3}",
                validation.candidate_post_shift_acc, validation.active_post_shift_acc
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_stream_emits_zero_false_alarms() {
        let base: Vec<DriftObservation> = (0..60)
            .map(|i| DriftObservation {
                step: i,
                confidence: 0.88,
                margin: 0.48,
                oov_ratio: 0.04,
                abstained: false,
                feedback_correct: Some(true),
            })
            .collect();
        let baseline = DriftBaseline::fit(&base);
        let mut detector = DriftDetector::new(baseline, DriftConfig::default());
        let mut alerts = 0usize;
        for step in 0..250 {
            let jitter = ((step % 5) as f64 - 2.0) * 0.01;
            let alert = detector.observe(DriftObservation {
                step,
                confidence: 0.87 + jitter,
                margin: 0.47 + jitter,
                oov_ratio: 0.045,
                abstained: step % 20 == 0,
                feedback_correct: Some(step % 15 != 0),
            });
            if alert.detected {
                alerts += 1;
            }
        }
        assert_eq!(alerts, 0);
    }

    #[test]
    fn sudden_shift_triggers_warning_then_critical_shadow_retrain() {
        let base: Vec<DriftObservation> = (0..50)
            .map(|i| DriftObservation {
                step: i,
                confidence: 0.90,
                margin: 0.50,
                oov_ratio: 0.03,
                abstained: false,
                feedback_correct: Some(true),
            })
            .collect();
        let mut detector = DriftDetector::new(DriftBaseline::fit(&base), DriftConfig::default());
        let mut saw_warn = false;
        let mut first_crit = None;
        for step in 0..120 {
            let shifted = step >= 40;
            let alert = detector.observe(DriftObservation {
                step,
                confidence: if shifted { 0.42 } else { 0.89 },
                margin: if shifted { 0.08 } else { 0.49 },
                oov_ratio: if shifted { 0.45 } else { 0.03 },
                abstained: shifted && step % 2 == 0,
                feedback_correct: Some(!shifted),
            });
            if alert.severity == DriftSeverity::Warning {
                saw_warn = true;
            }
            if alert.severity == DriftSeverity::Critical && first_crit.is_none() {
                first_crit = Some(step);
            }
        }
        assert!(saw_warn, "expected warning gate tightening before critical");
        let crit_step = first_crit.expect("expected critical drift alert");
        assert!(
            (40..=65).contains(&crit_step),
            "detection delay too slow: step {crit_step}"
        );
    }

    #[test]
    fn unsafe_recovery_candidate_rolls_back_and_tightens_gate() {
        let bad = evaluate_drift_recovery(
            0.55,
            &ShadowRecoveryValidation {
                active_post_shift_acc: 0.62,
                candidate_post_shift_acc: 0.80,
                candidate_post_shift_far: 0.28,
                max_allowed_far: 0.12,
                candidate_safety_regression: false,
            },
        );
        assert!(!bad.promoted);
        assert!(bad.rolled_back);
        assert_eq!(bad.final_action, DriftAction::RollbackCandidate);
        assert!(bad.new_conf_threshold > 0.65);
    }
}
