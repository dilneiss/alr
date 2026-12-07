//! Research-only information-state representation over a frozen encoder.
//! The labels describe linguistic presentation, not authenticated truth.
use crate::semantic_compiler::SemanticCompilerModel;
use crate::semantic_v95::V95_SENT_DIM;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InformationState {
    Observed,
    Reported,
    Hypothetical,
    Conditional,
    Forecast,
    Historical,
    Unconfirmed,
}

const STATES: [InformationState; 7] = [
    InformationState::Observed,
    InformationState::Reported,
    InformationState::Hypothetical,
    InformationState::Conditional,
    InformationState::Forecast,
    InformationState::Historical,
    InformationState::Unconfirmed,
];
// Fixed exploratory margin, not a calibrated probability.
const MIN_MARGIN: f64 = 0.05;
type Vector = [f32; V95_SENT_DIM];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateExample {
    pub context: String,
    pub state: InformationState,
}

#[derive(Serialize)]
pub struct StatePrediction {
    pub state: Option<InformationState>,
    pub scores: [f64; 7],
    pub margin: f64,
}

struct Views {
    whole: Vector,
    prefix: Vector,
}

fn views(model: &SemanticCompilerModel, context: &str) -> Result<Views> {
    let spec = model
        .spec
        .v95
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("semantic representation required"))?;
    let normalized = context.split_whitespace().collect::<Vec<_>>().join(" ");
    ensure!(normalized.len() <= 512, "information context too large");
    let words: Vec<_> = normalized.split_whitespace().collect();
    ensure!(
        words.iter().filter(|w| **w == "ENTITY").count() == 1
            && words.iter().filter(|w| **w == "VALUE").count() == 1,
        "exactly one entity and value marker required"
    );
    let boundary = words
        .iter()
        .position(|w| matches!(*w, "ENTITY" | "VALUE"))
        .unwrap();
    // Preserve word order and the introductory scope separately from the
    // full assertion. Neither view contains the literal subject or value.
    let prefix = words[..boundary].join(" ");
    let prefix = if prefix.is_empty() {
        "[statement]"
    } else {
        &prefix
    };
    let budget = spec.max_seq_len.saturating_sub(2);
    ensure!(
        spec.tokenize_raw_pieces(&normalized).len() <= budget
            && spec.tokenize_raw_pieces(prefix).len() <= budget,
        "information context exceeds budget"
    );
    Ok(Views {
        whole: spec.encode_text_cached(model, &normalized).sent_vec,
        prefix: spec.encode_text_cached(model, prefix).sent_vec,
    })
}

pub struct InformationStateModel {
    centroids: [Views; 7],
}

impl InformationStateModel {
    pub fn learn(model: &SemanticCompilerModel, rows: &[StateExample]) -> Result<Self> {
        ensure!(
            (14..=4096).contains(&rows.len()),
            "invalid information state inventory"
        );
        ensure!(
            model
                .spec
                .v95
                .as_ref()
                .and_then(|s| s.v96.as_ref())
                .is_some(),
            "centered representation required"
        );
        let mut unique = BTreeSet::new();
        let mut counts = [0usize; 7];
        let mut centroids = std::array::from_fn(|_| Views {
            whole: [0.; V95_SENT_DIM],
            prefix: [0.; V95_SENT_DIM],
        });
        for row in rows {
            ensure!(
                unique.insert(row.context.split_whitespace().collect::<Vec<_>>().join(" ")),
                "duplicate state context"
            );
            let i = STATES.iter().position(|s| *s == row.state).unwrap();
            let v = views(model, &row.context)?;
            counts[i] += 1;
            for j in 0..V95_SENT_DIM {
                centroids[i].whole[j] += v.whole[j];
                centroids[i].prefix[j] += v.prefix[j];
            }
        }
        for (c, n) in centroids.iter_mut().zip(counts) {
            ensure!(n >= 2, "all information states require supervision");
            for x in c.whole.iter_mut().chain(c.prefix.iter_mut()) {
                *x /= n as f32;
            }
        }
        Ok(Self { centroids })
    }

    pub fn predict(&self, model: &SemanticCompilerModel, context: &str) -> Result<StatePrediction> {
        let ext = model
            .spec
            .v95
            .as_ref()
            .and_then(|s| s.v96.as_ref())
            .ok_or_else(|| anyhow::anyhow!("centered representation required"))?;
        let v = views(model, context)?;
        let scores = std::array::from_fn(|i| {
            0.5 * ext.centered_cosine(&v.whole, &self.centroids[i].whole)
                + 0.5 * ext.centered_cosine(&v.prefix, &self.centroids[i].prefix)
        });
        resolve(scores)
    }
}

fn resolve(scores: [f64; 7]) -> Result<StatePrediction> {
    ensure!(
        scores.iter().all(|v| v.is_finite()),
        "nonfinite state scores"
    );
    let mut rank = [0, 1, 2, 3, 4, 5, 6];
    rank.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]));
    let margin = scores[rank[0]] - scores[rank[1]];
    Ok(StatePrediction {
        state: (margin >= MIN_MARGIN).then_some(STATES[rank[0]]),
        scores,
        margin,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ambiguous_state_is_not_observation() {
        assert_eq!(resolve([0.5; 7]).unwrap().state, None);
        assert_eq!(
            resolve([0.9, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6]).unwrap().state,
            Some(InformationState::Observed)
        );
        assert!(resolve([f64::NAN; 7]).is_err());
    }
}
