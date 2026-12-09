//! Bounded, source-preserving hierarchical retrieval for long evidence.
//!
//! A window is a retrieval unit, never an assertion. Polarity, applicability,
//! correction and subject scope must be checked against the complete record.
//! All ranges are UTF-8 byte ranges in the original sanitized source. The
//! encoder budget is checked with the actual artifact tokenizer.
use crate::{
    cache_policy::DecisionCacheEpoch,
    semantic_compiler::SemanticCompilerModel,
    semantic_v95::{EncodedTextV95, SemanticV95Spec},
    simd::dot_f32,
};
use std::{ops::Range, sync::Arc};

pub const MAX_DOCUMENT_BYTES: usize = 64 * 1024;
pub const MAX_DOCUMENT_WINDOWS: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInventory {
    pub ranges: Vec<Range<usize>>,
    /// False when a bounded budget prevented exhaustive source coverage.
    pub complete: bool,
}

/// Build overlapping windows on original word boundaries. Preserve every
/// non-whitespace byte in at least one window when complete. A single word
/// that cannot fit is reported as incomplete rather than silently truncated.
pub fn build_windows(text: &str, budget: usize, count: impl Fn(&str) -> usize) -> WindowInventory {
    let incomplete = || WindowInventory {
        ranges: Vec::new(),
        complete: false,
    };
    if text.len() > MAX_DOCUMENT_BYTES || budget < 4 {
        return incomplete();
    }
    let mut words = Vec::new();
    let mut begin = None;
    for (i, ch) in text.char_indices() {
        if ch.is_whitespace() {
            if let Some(start) = begin.take() {
                words.push(start..i);
            }
        } else if begin.is_none() {
            begin = Some(i);
        }
    }
    if let Some(start) = begin {
        words.push(start..text.len());
    }
    if words.is_empty() {
        return WindowInventory {
            ranges: Vec::new(),
            complete: true,
        };
    }
    let mut ranges = Vec::new();
    let mut start = 0;
    while start < words.len() {
        if ranges.len() == MAX_DOCUMENT_WINDOWS {
            return WindowInventory {
                ranges,
                complete: false,
            };
        }
        let span = |end: usize| words[start].start..words[end - 1].end;
        let fits = |end: usize| count(&text[span(end)]) <= budget;
        if !fits(start + 1) {
            return WindowInventory {
                ranges,
                complete: false,
            };
        }
        // Bound tokenizer work by the nominal number of pieces rather than
        // binary-searching the entire remaining document for every window.
        let mut lo = start + 1;
        let mut hi = (start + budget).min(words.len());
        while lo < hi {
            let mid = lo + (hi - lo).div_ceil(2);
            if fits(mid) {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let mut end = lo;
        // Prefer a nearby sentence boundary, but never let punctuation or a
        // short first sentence shrink the window to an unhelpful fragment.
        if end < words.len() {
            if let Some(boundary) = ((start + (end - start).div_ceil(2))..end)
                .rev()
                .find(|&i| text[words[i].clone()].ends_with(['.', '!', '?']))
            {
                end = boundary + 1;
            }
        }
        let range = span(end);
        if count(&text[range.clone()]) > budget {
            return WindowInventory {
                ranges,
                complete: false,
            };
        }
        ranges.push(range);
        if end == words.len() {
            break;
        }
        let overlap = ((end - start) / 4).max(1);
        start = (end.saturating_sub(overlap)).max(start + 1);
    }
    WindowInventory {
        ranges,
        complete: true,
    }
}

#[derive(Debug)]
pub struct DocumentWindow {
    pub range: Range<usize>,
    pub encoded: Arc<EncodedTextV95>,
}

pub struct DocumentIndex {
    pub windows: Vec<DocumentWindow>,
    pub complete: bool,
}

#[derive(Debug, Clone)]
pub struct WindowMatch {
    pub index: usize,
    pub retrieval: f64,
    /// Entailment, neutral, contradiction. This is a model relation estimate,
    /// not an independently verified citation polarity.
    pub relation: [f64; 3],
}

impl DocumentIndex {
    pub fn encode(
        model: &SemanticCompilerModel,
        spec: &SemanticV95Spec,
        epoch: Option<&DecisionCacheEpoch>,
        source: &str,
    ) -> Self {
        let inventory = build_windows(source, spec.max_seq_len.saturating_sub(2), |s| {
            spec.tokenize_raw_pieces(s).len()
        });
        let windows = inventory
            .ranges
            .into_iter()
            .map(|range| DocumentWindow {
                encoded: spec.encode_text_cached_scoped(model, epoch, &source[range.clone()]),
                range,
            })
            .collect();
        Self {
            windows,
            complete: inventory.complete,
        }
    }

    /// Two-stage retrieval: inexpensive document-window cosine shortlist,
    /// followed by directional token coverage and pair relation inference.
    /// Do not turn a selected window into proof or discard contradiction
    /// checks against the entire original source.
    pub fn retrieve(
        &self,
        spec: &SemanticV95Spec,
        claim: &EncodedTextV95,
        k: usize,
    ) -> Vec<WindowMatch> {
        let mut rank: Vec<_> = self
            .windows
            .iter()
            .enumerate()
            .map(|(i, w)| (i, f64::from(dot_f32(&w.encoded.sent_vec, &claim.sent_vec))))
            .collect();
        rank.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        rank.truncate(k.saturating_mul(3).min(MAX_DOCUMENT_WINDOWS));
        let mut out: Vec<_> = rank
            .into_iter()
            .map(|(index, cos)| {
                let w = &self.windows[index].encoded;
                let (_, claim_coverage) = spec.maxsim_pair(w, claim);
                WindowMatch {
                    index,
                    retrieval: 0.5 * cos + 0.5 * claim_coverage,
                    relation: spec.factual_relation_probs(w, claim),
                }
            })
            .collect();
        out.sort_by(|a, b| {
            b.retrieval
                .total_cmp(&a.retrieval)
                .then_with(|| a.index.cmp(&b.index))
        });
        out.truncate(k);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_cover_utf8_source_without_truncation() {
        let source="A pressão está estável. O reservatório tem vinte litros.\nThe valve is closed. A válvula está fechada.";
        let count = |s: &str| s.split_whitespace().count();
        let inv = build_windows(source, 6, count);
        assert!(inv.complete && inv.ranges.len() > 1);
        for r in &inv.ranges {
            assert!(source.is_char_boundary(r.start) && source.is_char_boundary(r.end));
            assert!(count(&source[r.clone()]) <= 6);
        }
        for (i, c) in source.char_indices() {
            if !c.is_whitespace() {
                assert!(inv.ranges.iter().any(|r| r.contains(&i)));
            }
        }
    }
    #[test]
    fn window_budget_exhaustion_is_explicit() {
        assert!(!build_windows("oversized", 4, |_| 10).complete);
        assert!(!build_windows(&"a ".repeat(5000), 4, |s| s.split_whitespace().count()).complete);
        assert!(!build_windows(&"a".repeat(MAX_DOCUMENT_BYTES + 1), 64, |_| 1).complete);
    }
}
