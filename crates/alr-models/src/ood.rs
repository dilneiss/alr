use alr_core::State;
use alr_execution::emergency::{EmergencyStopReason, GlobalEmergencyStop};
use serde::{Deserialize, Serialize};

/// Report evaluating state novelty, distribution shift, and safe abstention status
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SafeAbstentionReport {
    pub should_abstain: bool,
    pub confidence: f32,
    pub normalized_distance: f32,
    pub is_extreme_novelty: bool,
    pub reason: String,
    pub action_allowed: bool,
    pub escalation_target: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DistributionShiftDetector {
    pub reference_centroid: Vec<f32>,
    pub max_in_distribution_radius: f32,
    pub ood_threshold: f32,
}
impl DistributionShiftDetector {
    pub fn new(centroid: Vec<f32>, max_radius: f32, ood_threshold: f32) -> Self {
        Self {
            reference_centroid: centroid,
            // Do not silently repair a non-finite or non-positive calibration
            // radius into an apparently valid policy.
            max_in_distribution_radius: if max_radius.is_finite() && max_radius > 0.0 {
                max_radius.max(0.1)
            } else {
                0.0
            },
            ood_threshold: if (0.0..=1.0).contains(&ood_threshold) {
                ood_threshold
            } else {
                -1.0
            },
        }
    }

    /// Computes normalized Euclidean distance to reference training distribution centroid
    pub fn evaluate_ood(&self, state: &State) -> (f32, bool) {
        if state.features.len() != self.reference_centroid.len()
            || state.features.is_empty()
            || !self.max_in_distribution_radius.is_finite()
            || self.max_in_distribution_radius <= 0.0
            || !self.ood_threshold.is_finite()
            || !(0.0..=1.0).contains(&self.ood_threshold)
            || state.features.iter().any(|v| !v.is_finite())
            || self.reference_centroid.iter().any(|v| !v.is_finite())
        {
            // Unknown dimensions, invalid calibration and non-finite input
            // must never look like a confident in-distribution observation.
            return (1.0, true);
        }

        // Accumulate in f64 so valid but large f32 vectors cannot overflow
        // into NaN/Inf before the distance is normalized.
        let dist_sq: f64 = state
            .features
            .iter()
            .zip(&self.reference_centroid)
            .map(|(a, b)| {
                let delta = f64::from(*a) - f64::from(*b);
                delta * delta
            })
            .sum();

        let l2_dist = dist_sq.sqrt();
        let normalized_dist =
            (l2_dist / f64::from(self.max_in_distribution_radius)).clamp(0.0, 1.0) as f32;
        let is_ood = normalized_dist >= self.ood_threshold;

        (normalized_dist, is_ood)
    }

    /// Computes similarity of a state to the reference distribution in [0.0, 1.0]
    pub fn evaluate_similarity(&self, state: &State) -> f32 {
        let (dist, _) = self.evaluate_ood(state);
        (1.0 - dist).clamp(0.0, 1.0)
    }

    /// Evaluates vector similarity directly (for visual embeddings or raw feature vectors)
    pub fn evaluate_vector_similarity(&self, features: &[f32]) -> f32 {
        let state = State::new(features.to_vec(), serde_json::Value::Null);
        self.evaluate_similarity(&state)
    }

    /// Evaluates whether extreme novelty requires safe abstention
    pub fn evaluate_safe_abstention(&self, state: &State) -> SafeAbstentionReport {
        let (normalized_dist, is_ood) = self.evaluate_ood(state);
        let similarity = (1.0 - normalized_dist).clamp(0.0, 1.0);
        let is_extreme_novelty = similarity < 0.50;

        // Once the calibrated distance threshold marks a state OOD, do not
        // silently allow execution merely because its similarity happens to
        // exceed a second, unrelated comparison with the same threshold.
        let should_abstain = is_extreme_novelty || is_ood;
        let action_allowed = !should_abstain;

        let (reason, escalation_target) = if is_extreme_novelty {
            (
                format!(
                    "Extreme novelty detected! State similarity ({:.3}) is below 0.50 threshold. Safe abstention engaged to prevent blind actions.",
                    similarity
                ),
                "HumanSupervisor".to_string(),
            )
        } else if is_ood {
            (
                format!(
                    "Moderate distribution shift detected (normalized distance {:.3} >= threshold {:.3}). Escalating to LLM Teacher Oracle.",
                    normalized_dist, self.ood_threshold
                ),
                "LLMTeacherOracle".to_string(),
            )
        } else {
            (
                format!(
                    "In-distribution state with confidence {:.3}. Routine execution allowed.",
                    similarity
                ),
                "None".to_string(),
            )
        };

        SafeAbstentionReport {
            should_abstain,
            confidence: similarity,
            normalized_distance: normalized_dist,
            is_extreme_novelty,
            reason,
            action_allowed,
            escalation_target,
        }
    }

    /// Evaluates state and halts physical actions immediately via GlobalEmergencyStop if extreme novelty is detected
    pub fn evaluate_and_enforce_safety(&self, state: &State) -> SafeAbstentionReport {
        let report = self.evaluate_safe_abstention(state);
        if report.is_extreme_novelty {
            GlobalEmergencyStop::trigger_with_reason(EmergencyStopReason::OutofDistribution(
                report.reason.clone(),
            ));
        }
        report
    }

    /// Evaluates visual frame embedding and halts physical actions if extreme novelty is detected
    pub fn evaluate_visual_frame_safety(&self, visual_features: &[f32]) -> SafeAbstentionReport {
        let state = State::new(visual_features.to_vec(), serde_json::Value::Null);
        self.evaluate_and_enforce_safety(&state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(features: Vec<f32>) -> State {
        State::new(features, serde_json::Value::Null)
    }

    #[test]
    fn moderate_ood_abstains_even_with_a_low_distance_threshold() {
        let detector = DistributionShiftDetector::new(vec![0.0], 1.0, 0.2);
        let report = detector.evaluate_safe_abstention(&state(vec![0.3]));
        assert!(detector.evaluate_ood(&state(vec![0.3])).1);
        assert!(!report.is_extreme_novelty);
        assert!(report.should_abstain);
        assert!(!report.action_allowed);
        assert_eq!(report.escalation_target, "LLMTeacherOracle");

        let accepted = detector.evaluate_safe_abstention(&state(vec![0.1]));
        assert!(!detector.evaluate_ood(&state(vec![0.1])).1);
        assert!(!accepted.should_abstain);
        assert!(accepted.action_allowed);
    }

    #[test]
    fn invalid_vectors_and_thresholds_fail_closed() {
        let detector = DistributionShiftDetector::new(vec![0.0], 1.0, 0.5);
        for features in [
            vec![],
            vec![0.0, 0.0],
            vec![f32::NAN],
            vec![f32::INFINITY],
            vec![f32::NEG_INFINITY],
        ] {
            let report = detector.evaluate_safe_abstention(&state(features));
            assert!(report.should_abstain);
            assert!(!report.action_allowed);
            assert_eq!(report.normalized_distance, 1.0);
        }

        for threshold in [f32::NAN, f32::INFINITY, -0.1, 1.1] {
            let detector = DistributionShiftDetector::new(vec![0.0], 1.0, threshold);
            assert!(
                detector
                    .evaluate_safe_abstention(&state(vec![0.0]))
                    .should_abstain
            );
        }
        let invalid_centroid = DistributionShiftDetector::new(vec![f32::NAN], 1.0, 0.5);
        assert!(
            invalid_centroid
                .evaluate_safe_abstention(&state(vec![0.0]))
                .should_abstain
        );
        for radius in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            let detector = DistributionShiftDetector::new(vec![0.0], radius, 0.5);
            assert!(
                detector
                    .evaluate_safe_abstention(&state(vec![0.0]))
                    .should_abstain
            );
        }
    }

    #[test]
    fn large_finite_features_saturate_to_extreme_novelty() {
        let detector = DistributionShiftDetector::new(vec![0.0], 1.0, 0.7);
        let report = detector.evaluate_safe_abstention(&state(vec![f32::MAX]));
        assert_eq!(report.normalized_distance, 1.0);
        assert!(report.is_extreme_novelty);
        assert!(report.should_abstain);
    }

    #[test]
    fn extreme_novelty_abstains_below_a_permissive_ood_threshold() {
        let detector = DistributionShiftDetector::new(vec![0.0], 1.0, 0.9);
        let report = detector.evaluate_safe_abstention(&state(vec![0.6]));
        assert!(!detector.evaluate_ood(&state(vec![0.6])).1);
        assert!(report.is_extreme_novelty);
        assert!(report.should_abstain);
        assert!(!report.action_allowed);
    }
}
