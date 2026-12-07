//! Research-only unified relation model; no production authorization.
use crate::research_quantized_head::{HeadError, QuantizedHead};
use crate::research_relation_features::{
    normalize_relation_text_into, SelectivePolicy, StructuralScaler, STRUCTURAL_DIM,
};
pub use crate::research_relation_lexical::LookupProfile;
use crate::research_relation_lexical::{
    LexicalFeatures, LexicalScratch, PreparedLexicalText, VocabularyStorage,
};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::Instant;

const MAGIC: &[u8; 8] = b"ALRREL01";
const HEADER: usize = 8 + 4 * 36;
const LIMITS: [usize; 4] = [1024, 2 * 1024 * 1024, 4 * 1024 * 1024, 65536];
const MAX_BYTES: usize = HEADER + LIMITS[0] + LIMITS[1] + LIMITS[2] + LIMITS[3];

/// Research batch limits, independent of serialized model size.
pub const MAX_BATCH_ROWS: usize = 256;
pub const MAX_BATCH_TEXT_BYTES: usize = 1024 * 1024;
pub const MAX_BATCH_WORKERS: usize = 16;
const CACHE_TEXT_LIMIT: usize = 2048;
const CACHE_PAYLOAD_LIMIT: usize = 1024 * 1024;
// Limit unadmitted prepared vectors, independently of worker count.
const CACHE_PREPARE_WAVE: usize = 32;

struct CachedText {
    normalized: Box<str>,
    lexical: PreparedLexicalText,
}

impl CachedText {
    fn prepare(
        model: &RelationBundle,
        text: &str,
        normalized: &mut String,
        scratch: &mut LexicalScratch,
    ) -> Result<Self, HeadError> {
        normalize_relation_text_into(text, normalized)?;
        Ok(Self {
            normalized: normalized.as_str().into(),
            lexical: model.vocabulary.prepare_text(normalized, scratch),
        })
    }

    fn payload_bytes(&self, raw: &str) -> usize {
        raw.len() + self.normalized.len() + self.lexical.payload_bytes()
    }
}

#[derive(Default)]
struct BatchTextCache {
    entries: HashMap<Box<str>, CachedText>,
    payload_bytes: usize,
}

impl BatchTextCache {
    fn admit(
        &mut self,
        raw: &str,
        count: usize,
        prepared: CachedText,
        budget: usize,
        metrics: Option<&mut RelationBatchMetrics>,
    ) {
        let bytes = prepared.payload_bytes(raw);
        if bytes > budget - self.payload_bytes {
            return;
        }
        self.payload_bytes += bytes;
        if let Some(m) = metrics {
            m.cache_entries += 1;
            m.cached_occurrences += count;
        }
        self.entries.insert(raw.into(), prepared);
    }
    #[cfg(test)]
    fn build(model: &RelationBundle, rows: &[(&str, &str)]) -> Result<Self, HeadError> {
        Self::build_with_budget(model, rows, CACHE_PAYLOAD_LIMIT)
    }

    #[cfg(test)]
    fn build_with_budget(
        model: &RelationBundle,
        rows: &[(&str, &str)],
        budget: usize,
    ) -> Result<Self, HeadError> {
        Self::build_inner(model, rows, budget, None)
    }

    fn build_inner(
        model: &RelationBundle,
        rows: &[(&str, &str)],
        budget: usize,
        mut metrics: Option<&mut RelationBatchMetrics>,
    ) -> Result<Self, HeadError> {
        let start = metrics.as_ref().map(|_| Instant::now());
        // A fresh cache for this batch and this exact immutable model only.
        let mut counts = HashMap::new();
        for text in rows.iter().flat_map(|&(a, b)| [a, b]) {
            if text.len() <= CACHE_TEXT_LIMIT {
                *counts.entry(text).or_insert(0_usize) += 1;
            }
        }
        if let Some(m) = metrics.as_deref_mut() {
            m.cache_count_ns = start.expect("profiled").elapsed().as_nanos();
        }
        let start = metrics.as_ref().map(|_| Instant::now());
        let mut cache = Self::default();
        let mut scratch = LexicalScratch::default();
        let mut normalized = String::new();
        // First occurrence order, independent of randomized hash iteration.
        for text in rows.iter().flat_map(|&(a, b)| [a, b]) {
            let count = counts.remove(text).unwrap_or(0);
            if count < 2 {
                continue;
            }
            if let Some(m) = metrics.as_deref_mut() {
                m.cache_candidates += 1;
            }
            let prepared = CachedText::prepare(model, text, &mut normalized, &mut scratch)?;
            cache.admit(text, count, prepared, budget, metrics.as_deref_mut());
        }
        if let Some(m) = metrics {
            m.cache_prepare_ns = start.expect("profiled").elapsed().as_nanos();
            m.cache_payload_bytes = cache.payload_bytes;
        }
        Ok(cache)
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    scaler: StructuralScaler,
    policy: SelectivePolicy,
}

pub struct RelationBundle {
    structural: QuantizedHead,
    lexical: QuantizedHead,
    vocabulary: LexicalFeatures,
    config: Config,
}

/// Independent working storage for a single caller or worker.
#[derive(Default)]
pub struct RelationScratch {
    lexical: LexicalScratch,
    premise: String,
    hypothesis: String,
}

#[derive(Default)]
struct BatchWorker {
    scratch: RelationScratch,
    predictions: Vec<RelationPrediction>,
}

/// Caller-owned working storage for parallel batches. Retains at most sixteen
/// worker buffers across calls, including when a later call uses fewer workers.
/// Not a thread pool and not a secure-memory zeroization facility.
#[derive(Default)]
pub struct RelationBatchScratch {
    workers: Vec<BatchWorker>,
}

fn validate_batch(rows: &[(&str, &str)]) -> Result<(), HeadError> {
    if !(1..=MAX_BATCH_ROWS).contains(&rows.len()) {
        return Err(HeadError::Invalid("relation batch row limit"));
    }
    let mut remaining = MAX_BATCH_TEXT_BYTES;
    for &(premise, hypothesis) in rows {
        remaining = remaining
            .checked_sub(premise.len())
            .and_then(|n| n.checked_sub(hypothesis.len()))
            .ok_or(HeadError::Invalid("relation batch text limit"))?;
    }
    Ok(())
}

#[derive(Debug, serde::Serialize, PartialEq)]
pub struct RelationPrediction {
    pub structural_probability: f64,
    pub lexical_probability: f64,
    pub decision: Option<u8>,
}

// Retain at most one aggregate batch budget across all sixteen workers.
// Larger temporary allocations are released when their job completes.
const POOL_RETAINED_TEXT_BYTES: usize = MAX_BATCH_TEXT_BYTES / MAX_BATCH_WORKERS;

#[derive(Default)]
struct PoolJob {
    text: String,
    ends: Vec<(usize, usize)>,
    output: Vec<RelationPrediction>,
    cache: Option<Arc<BatchTextCache>>,
    profile: bool,
    worker_compute_ns: u128,
    prepare_only: bool,
    prepared: Vec<CachedText>,
}

impl PoolJob {
    fn prepare(&mut self, rows: &[(&str, &str)]) {
        self.text.clear();
        self.ends.clear();
        self.output.clear();
        self.prepare_only = false;
        self.prepared.clear();
        self.text
            .reserve(rows.iter().map(|(a, b)| a.len() + b.len()).sum());
        self.ends.reserve(rows.len());
        for &(a, b) in rows {
            self.text.push_str(a);
            let middle = self.text.len();
            self.text.push_str(b);
            self.ends.push((middle, self.text.len()));
        }
    }

    fn predict(
        &mut self,
        model: &RelationBundle,
        scratch: &mut RelationScratch,
    ) -> Result<(), HeadError> {
        self.output.clear();
        self.output.reserve(self.ends.len());
        let mut start = 0;
        for &(middle, end) in &self.ends {
            // Boundaries originate only from complete UTF-8 strings.
            self.output.push(model.predict_with_cache(
                &self.text[start..middle],
                &self.text[middle..end],
                scratch,
                self.cache.as_deref(),
            )?);
            start = end;
        }
        Ok(())
    }

    fn prepare_features(
        &mut self,
        model: &RelationBundle,
        scratch: &mut RelationScratch,
    ) -> Result<(), HeadError> {
        self.prepared.clear();
        self.prepared.reserve(self.ends.len());
        let mut start = 0;
        for &(middle, end) in &self.ends {
            self.prepared.push(CachedText::prepare(
                model,
                &self.text[start..middle],
                &mut scratch.premise,
                &mut scratch.lexical,
            )?);
            start = end;
        }
        Ok(())
    }

    fn release_input(&mut self) {
        self.cache = None;
        self.prepare_only = false;
        self.text.clear();
        self.ends.clear();
        if self.text.capacity() > POOL_RETAINED_TEXT_BYTES {
            self.text = String::new();
        }
    }
}

type PoolReply = (Result<(), HeadError>, PoolJob);

struct PoolWorker {
    sender: Option<mpsc::SyncSender<PoolJob>>,
    receiver: mpsc::Receiver<PoolReply>,
    handle: Option<JoinHandle<()>>,
    job: PoolJob,
}

/// Longest estimated job first. The estimate is a cheap byte-length proxy,
/// not a claim that text length predicts all lexical inference costs.
fn balanced_assignment(rows: &[(&str, &str)], workers: usize) -> Vec<Vec<usize>> {
    let workers = workers.min(rows.len());
    let mut ranked = rows
        .iter()
        .enumerate()
        .map(|(i, (a, b))| (i, 1 + a.len() + b.len()))
        .collect::<Vec<_>>();
    ranked.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut loads = vec![0usize; workers];
    let mut groups = vec![Vec::new(); workers];
    for (index, cost) in ranked {
        let worker = (0..workers)
            .min_by_key(|&i| (loads[i], i))
            .expect("validated batch and pool");
        loads[worker] += cost;
        groups[worker].push(index);
    }
    groups.iter_mut().for_each(|g| g.sort_unstable());
    groups
}

/// Conservative experimental policy, fixed before further timing. Only the
/// four-worker configuration has consistent evidence on clustered workloads.
/// The peak must exceed a lower bound on any assignment by at least 25%.
/// Integer arithmetic avoids rounding-dependent scheduling decisions.
fn should_balance(rows: &[(&str, &str)], workers: usize) -> bool {
    if workers != 4 || rows.len() < 32 {
        return false;
    }
    let chunk_size = rows.len().div_ceil(workers);
    let mut total = 0;
    let mut peak = 0;
    let mut largest = 0;
    for chunk in rows.chunks(chunk_size) {
        let mut load = 0;
        for (a, b) in chunk {
            let cost = 1 + a.len() + b.len();
            load += cost;
            largest = largest.max(cost);
        }
        total += load;
        peak = peak.max(load);
    }
    let lower_bound = largest.max(total.div_ceil(workers));
    peak * 4 >= lower_bound * 5
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PoolScheduling {
    Contiguous,
    Balanced,
    Adaptive,
}

/// Experimental persistent worker pool. One mutable caller, one bounded batch
/// in flight, immutable shared model. Each job uses a reusable UTF-8 arena.
/// Input lengths are cleared after execution; capacity may retain old bytes.
/// This is not secure memory isolation.
pub struct RelationBatchPool {
    workers: Vec<PoolWorker>,
    healthy: bool,
    cache_model: Option<Arc<RelationBundle>>,
    parallel_cache: bool,
    scheduling: PoolScheduling,
}

/// Opt-in diagnostics for one successful pool batch. Caller phases are
/// sequential wall intervals; worker durations overlap each other and dispatch.
/// The payload and occurrence counts are exact admissions, not timing estimates.
#[derive(Debug, Default, serde::Serialize)]
pub struct RelationBatchMetrics {
    pub rows: usize,
    pub active_workers: usize,
    /// Present only for the adaptive strategy; legacy report schema is unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adaptive_balanced: Option<bool>,
    pub cache_candidates: usize,
    pub cache_entries: usize,
    pub cached_occurrences: usize,
    pub cache_payload_bytes: usize,
    pub validate_ns: u128,
    pub cache_count_ns: u128,
    pub cache_prepare_ns: u128,
    pub dispatch_ns: u128,
    pub collect_ns: u128,
    pub assemble_ns: u128,
    pub worker_compute_sum_ns: u128,
    pub worker_compute_max_ns: u128,
    pub total_ns: u128,
}

impl RelationBatchPool {
    pub fn new(model: Arc<RelationBundle>, workers: usize) -> Result<Self, HeadError> {
        Self::new_inner(model, workers, false)
    }

    /// Opt-in batch-local shared text features; no cross-batch cache.
    pub fn new_with_shared_features(
        model: Arc<RelationBundle>,
        workers: usize,
    ) -> Result<Self, HeadError> {
        Self::new_inner(model, workers, true)
    }

    /// Experimental two-phase pool: prepare repeated text features on the same
    /// persistent workers, then admit in first occurrence order and infer.
    pub fn new_with_parallel_features(
        model: Arc<RelationBundle>,
        workers: usize,
    ) -> Result<Self, HeadError> {
        let mut pool = Self::new_inner(model, workers, true)?;
        pool.parallel_cache = true;
        Ok(pool)
    }

    /// Experimental uncached pool with per-batch length-weighted assignment.
    /// Results retain input order; workers still use persistent local scratch.
    pub fn new_balanced(model: Arc<RelationBundle>, workers: usize) -> Result<Self, HeadError> {
        let mut pool = Self::new_inner(model, workers, false)?;
        pool.scheduling = PoolScheduling::Balanced;
        Ok(pool)
    }

    /// Experimental conservative scheduling; no learned state or cache.
    pub fn new_adaptive(model: Arc<RelationBundle>, workers: usize) -> Result<Self, HeadError> {
        let mut pool = Self::new_inner(model, workers, false)?;
        pool.scheduling = PoolScheduling::Adaptive;
        Ok(pool)
    }

    fn new_inner(
        model: Arc<RelationBundle>,
        workers: usize,
        shared_features: bool,
    ) -> Result<Self, HeadError> {
        if !(1..=MAX_BATCH_WORKERS).contains(&workers) {
            return Err(HeadError::Invalid("relation pool worker limit"));
        }
        let mut pool = Self {
            workers: Vec::with_capacity(workers),
            healthy: true,
            cache_model: shared_features.then(|| Arc::clone(&model)),
            parallel_cache: false,
            scheduling: PoolScheduling::Contiguous,
        };
        for _ in 0..workers {
            let (sender, jobs) = mpsc::sync_channel::<PoolJob>(1);
            let (replies, receiver) = mpsc::sync_channel::<PoolReply>(1);
            let model = Arc::clone(&model);
            let handle = thread::Builder::new().spawn(move || {
                let mut scratch = RelationScratch::default();
                while let Ok(mut job) = jobs.recv() {
                    let start = job.profile.then(Instant::now);
                    let result = if job.prepare_only {
                        job.prepare_features(&model, &mut scratch)
                    } else {
                        job.predict(&model, &mut scratch)
                    };
                    job.worker_compute_ns = start.map_or(0, |s| s.elapsed().as_nanos());
                    job.release_input();
                    if result.is_err() {
                        job.output.clear();
                        job.prepared.clear();
                    }
                    if replies.send((result, job)).is_err() {
                        break;
                    }
                }
            })?;
            pool.workers.push(PoolWorker {
                sender: Some(sender),
                receiver,
                handle: Some(handle),
                job: PoolJob::default(),
            });
        }
        Ok(pool)
    }

    pub fn worker_count(&self) -> usize {
        self.workers.len()
    }

    fn build_parallel_cache(
        &mut self,
        rows: &[(&str, &str)],
        budget: usize,
        mut metrics: Option<&mut RelationBatchMetrics>,
    ) -> Result<BatchTextCache, HeadError> {
        let start = metrics.as_ref().map(|_| Instant::now());
        let mut counts = HashMap::new();
        for text in rows.iter().flat_map(|&(a, b)| [a, b]) {
            if text.len() <= CACHE_TEXT_LIMIT {
                *counts.entry(text).or_insert(0_usize) += 1;
            }
        }
        let candidates = rows
            .iter()
            .flat_map(|&(a, b)| [a, b])
            .filter_map(|text| {
                let count = counts.remove(text).unwrap_or(0);
                (count >= 2).then_some((text, count))
            })
            .collect::<Vec<_>>();
        if let Some(m) = metrics.as_deref_mut() {
            m.cache_count_ns = start.expect("profiled").elapsed().as_nanos();
            m.cache_candidates = candidates.len();
        }
        let start = metrics.as_ref().map(|_| Instant::now());
        let mut cache = BatchTextCache::default();
        for wave in candidates.chunks(CACHE_PREPARE_WAVE) {
            let chunk_size = wave.len().div_ceil(self.workers.len());
            let mut dispatched = 0;
            let mut failure = None;
            for (chunk, worker) in wave.chunks(chunk_size).zip(&mut self.workers) {
                let mut job = std::mem::take(&mut worker.job);
                let pairs = chunk
                    .iter()
                    .map(|&(text, _)| (text, ""))
                    .collect::<Vec<_>>();
                job.prepare(&pairs);
                job.prepare_only = true;
                job.profile = false;
                if let Err(error) = worker.sender.as_ref().expect("live pool").send(job) {
                    worker.job = error.0;
                    worker.job.release_input();
                    self.healthy = false;
                    failure = Some(HeadError::Invalid("relation preparation dispatch failed"));
                    break;
                }
                dispatched += 1;
            }
            // Drain even after a failed send or invalid candidate.
            for worker in &mut self.workers[..dispatched] {
                match worker.receiver.recv() {
                    Ok((result, job)) => {
                        worker.job = job;
                        if let Err(error) = result {
                            if failure.is_none() {
                                failure = Some(error);
                            }
                        }
                    }
                    Err(_) => {
                        self.healthy = false;
                        if failure.is_none() {
                            failure = Some(HeadError::Invalid(
                                "relation preparation worker disconnected",
                            ));
                        }
                    }
                }
            }
            if failure.is_none()
                && (dispatched != wave.len().div_ceil(chunk_size)
                    || wave
                        .chunks(chunk_size)
                        .zip(&self.workers[..dispatched])
                        .any(|(chunk, worker)| chunk.len() != worker.job.prepared.len()))
            {
                self.healthy = false;
                failure = Some(HeadError::Invalid("incomplete relation preparation wave"));
            }
            if let Some(error) = failure {
                for worker in &mut self.workers {
                    worker.job.release_input();
                    worker.job.prepared.clear();
                }
                return Err(error);
            }
            for (chunk, worker) in wave.chunks(chunk_size).zip(&mut self.workers[..dispatched]) {
                for (&(raw, count), prepared) in chunk.iter().zip(worker.job.prepared.drain(..)) {
                    cache.admit(raw, count, prepared, budget, metrics.as_deref_mut());
                }
            }
        }
        if let Some(m) = metrics {
            m.cache_prepare_ns = start.expect("profiled").elapsed().as_nanos();
            m.cache_payload_bytes = cache.payload_bytes;
        }
        Ok(cache)
    }

    /// Preserve order and publish only complete successful batches. Ordinary
    /// input errors are recoverable; a disconnected worker poisons this pool.
    pub fn predict_batch_into(
        &mut self,
        rows: &[(&str, &str)],
        output: &mut Vec<RelationPrediction>,
    ) -> Result<(), HeadError> {
        self.predict_inner(rows, output, None)
    }

    /// Measure phases without enabling instrumentation in ordinary pool calls.
    /// No metrics are returned for a failed batch.
    pub fn predict_batch_profiled_into(
        &mut self,
        rows: &[(&str, &str)],
        output: &mut Vec<RelationPrediction>,
    ) -> Result<RelationBatchMetrics, HeadError> {
        let mut metrics = RelationBatchMetrics::default();
        self.predict_inner(rows, output, Some(&mut metrics))?;
        Ok(metrics)
    }

    fn predict_inner(
        &mut self,
        rows: &[(&str, &str)],
        output: &mut Vec<RelationPrediction>,
        mut metrics: Option<&mut RelationBatchMetrics>,
    ) -> Result<(), HeadError> {
        let total = metrics.as_ref().map(|_| Instant::now());
        output.clear();
        if !self.healthy {
            return Err(HeadError::Invalid("relation pool unavailable"));
        }
        validate_batch(rows)?;
        if let Some(m) = metrics.as_deref_mut() {
            m.rows = rows.len();
            m.validate_ns = total.expect("profiled").elapsed().as_nanos();
        }
        let cache = if self.parallel_cache {
            Some(Arc::new(self.build_parallel_cache(
                rows,
                CACHE_PAYLOAD_LIMIT,
                metrics.as_deref_mut(),
            )?))
        } else {
            self.cache_model
                .as_ref()
                .map(|model| {
                    BatchTextCache::build_inner(
                        model,
                        rows,
                        CACHE_PAYLOAD_LIMIT,
                        metrics.as_deref_mut(),
                    )
                    .map(Arc::new)
                })
                .transpose()?
        };
        let start = metrics.as_ref().map(|_| Instant::now());
        let chunk_size = rows.len().div_ceil(self.workers.len());
        let balance = match self.scheduling {
            PoolScheduling::Contiguous => false,
            PoolScheduling::Balanced => true,
            PoolScheduling::Adaptive => {
                let selected = should_balance(rows, self.workers.len());
                if let Some(m) = metrics.as_deref_mut() {
                    m.adaptive_balanced = Some(selected);
                }
                selected
            }
        };
        let assignment = balance.then(|| balanced_assignment(rows, self.workers.len()));
        let active = assignment
            .as_ref()
            .map_or(rows.len().div_ceil(chunk_size), Vec::len);
        let mut dispatched = 0;
        let mut failure = None;
        for (i, worker) in self.workers[..active].iter_mut().enumerate() {
            let mut job = std::mem::take(&mut worker.job);
            if let Some(groups) = &assignment {
                let chunk = groups[i]
                    .iter()
                    .map(|&index| rows[index])
                    .collect::<Vec<_>>();
                job.prepare(&chunk);
            } else {
                let offset = i * chunk_size;
                job.prepare(&rows[offset..(offset + chunk_size).min(rows.len())]);
            }
            job.cache = cache.as_ref().map(Arc::clone);
            job.profile = metrics.is_some();
            if let Err(error) = worker.sender.as_ref().expect("live pool").send(job) {
                worker.job = error.0;
                worker.job.release_input();
                worker.job.output.clear();
                self.healthy = false;
                failure = Some(HeadError::Invalid("relation pool dispatch failed"));
                break;
            }
            dispatched += 1;
        }
        if let Some(m) = metrics.as_deref_mut() {
            m.active_workers = dispatched;
            m.dispatch_ns = start.expect("profiled").elapsed().as_nanos();
        }
        let start = metrics.as_ref().map(|_| Instant::now());
        // Drain every dispatched job before returning, even if another failed.
        for worker in &mut self.workers[..dispatched] {
            match worker.receiver.recv() {
                Ok((result, job)) => {
                    if let Some(m) = metrics.as_deref_mut() {
                        m.worker_compute_sum_ns += job.worker_compute_ns;
                        m.worker_compute_max_ns =
                            m.worker_compute_max_ns.max(job.worker_compute_ns);
                    }
                    worker.job = job;
                    if let Err(error) = result {
                        if failure.is_none() {
                            failure = Some(error);
                        }
                    }
                }
                Err(_) => {
                    self.healthy = false;
                    if failure.is_none() {
                        failure = Some(HeadError::Invalid("relation pool worker disconnected"));
                    }
                }
            }
        }
        if let Some(m) = metrics.as_deref_mut() {
            m.collect_ns = start.expect("profiled").elapsed().as_nanos();
        }
        let start = metrics.as_ref().map(|_| Instant::now());
        if failure.is_none()
            && (dispatched != active
                || self.workers[..dispatched].iter().enumerate().any(|(i, w)| {
                    let expected = assignment.as_ref().map_or_else(
                        || chunk_size.min(rows.len() - i * chunk_size),
                        |groups| groups[i].len(),
                    );
                    w.job.output.len() != expected
                }))
        {
            self.healthy = false;
            failure = Some(HeadError::Invalid("incomplete relation pool batch"));
        }
        if let Some(error) = failure {
            for worker in &mut self.workers {
                worker.job.release_input();
                worker.job.output.clear();
            }
            return Err(error);
        }
        output.reserve(rows.len());
        if let Some(groups) = assignment {
            // Every index appears exactly once by construction. No placeholders
            // are observable: all reply lengths were checked before publication.
            output.resize_with(rows.len(), || RelationPrediction {
                structural_probability: 0.,
                lexical_probability: 0.,
                decision: None,
            });
            for (indices, worker) in groups.into_iter().zip(&mut self.workers[..dispatched]) {
                for (index, prediction) in indices.into_iter().zip(worker.job.output.drain(..)) {
                    output[index] = prediction;
                }
            }
        } else {
            for worker in &mut self.workers[..dispatched] {
                output.append(&mut worker.job.output);
            }
        }
        // Include dropping the final shared-cache reference in assembly cost.
        drop(cache);
        if let Some(m) = metrics {
            m.assemble_ns = start.expect("profiled").elapsed().as_nanos();
            m.total_ns = total.expect("profiled").elapsed().as_nanos();
        }
        Ok(())
    }
}

impl Drop for RelationBatchPool {
    fn drop(&mut self) {
        for worker in &mut self.workers {
            worker.sender.take();
        }
        for worker in &mut self.workers {
            if let Some(handle) = worker.handle.take() {
                let _ = handle.join();
            }
        }
    }
}

impl RelationBundle {
    pub fn vocabulary_storage(&self) -> [VocabularyStorage; 2] {
        self.vocabulary.storage()
    }

    /// Load one bounded snapshot using an external, trusted SHA-256 pin.
    pub fn load(reader: impl Read, expected: [u8; 32]) -> Result<Self, HeadError> {
        Self::load_with_profile(reader, expected, LookupProfile::default())
    }

    /// Select an explicit experimental lookup strategy without changing the bundle.
    pub fn load_with_profile(
        reader: impl Read,
        expected: [u8; 32],
        profile: LookupProfile,
    ) -> Result<Self, HeadError> {
        let mut bytes = Vec::new();
        reader
            .take((MAX_BYTES + 1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MAX_BYTES {
            return Err(HeadError::Invalid("relation bundle size limit"));
        }
        if <[u8; 32]>::from(Sha256::digest(&bytes)) != expected {
            return Err(HeadError::Digest);
        }
        Self::parse_with_profile(&bytes, profile)
    }

    #[cfg(test)]
    fn parse(bytes: &[u8]) -> Result<Self, HeadError> {
        Self::parse_with_profile(bytes, LookupProfile::default())
    }

    fn parse_with_profile(bytes: &[u8], profile: LookupProfile) -> Result<Self, HeadError> {
        if bytes.len() < HEADER || &bytes[..8] != MAGIC {
            return Err(HeadError::Invalid("relation bundle header"));
        }
        let mut sections = Vec::with_capacity(4);
        let mut remaining = &bytes[HEADER..];
        for (i, limit) in LIMITS.into_iter().enumerate() {
            let start = 8 + i * 36;
            let len =
                u32::from_le_bytes(bytes[start..start + 4].try_into().expect("header checked"))
                    as usize;
            let digest: [u8; 32] = bytes[start + 4..start + 36]
                .try_into()
                .expect("header checked");
            if len == 0 || len > limit {
                return Err(HeadError::Invalid("relation bundle section length"));
            }
            let (section, rest) = remaining
                .split_at_checked(len)
                .ok_or(HeadError::Invalid("truncated relation bundle"))?;
            if <[u8; 32]>::from(Sha256::digest(section)) != digest {
                return Err(HeadError::Digest);
            }
            sections.push((section, digest));
            remaining = rest;
        }
        if !remaining.is_empty() {
            return Err(HeadError::Invalid("trailing relation bundle bytes"));
        }
        let structural = QuantizedHead::load(sections[0].0, sections[0].1)?;
        let lexical = QuantizedHead::load(sections[1].0, sections[1].1)?;
        let vocabulary = LexicalFeatures::load_with_profile(sections[2].0, sections[2].1, profile)?;
        let config: Config = serde_json::from_slice(sections[3].0)
            .map_err(|_| HeadError::Invalid("relation bundle config"))?;
        if structural.coefficient_count() != STRUCTURAL_DIM
            || lexical.coefficient_count() != vocabulary.coefficient_count()
        {
            return Err(HeadError::Invalid("relation bundle dimensions"));
        }
        // Reject invalid configuration before serving even a single request.
        config.scaler.transform([0.; STRUCTURAL_DIM])?;
        config.policy.decide(0.5, 0.5)?;
        Ok(Self {
            structural,
            lexical,
            vocabulary,
            config,
        })
    }

    /// Inference on scoped raw text. An error is not a binary negative label.
    pub fn predict(
        &self,
        premise: &str,
        hypothesis: &str,
    ) -> Result<RelationPrediction, HeadError> {
        self.predict_with_scratch(premise, hypothesis, &mut RelationScratch::default())
    }

    /// Reuse normalization and feature buffers without sharing mutable state across workers.
    pub fn predict_with_scratch(
        &self,
        premise: &str,
        hypothesis: &str,
        scratch: &mut RelationScratch,
    ) -> Result<RelationPrediction, HeadError> {
        self.predict_with_cache(premise, hypothesis, scratch, None)
    }

    fn predict_with_cache(
        &self,
        premise: &str,
        hypothesis: &str,
        scratch: &mut RelationScratch,
        cache: Option<&BatchTextCache>,
    ) -> Result<RelationPrediction, HeadError> {
        let a = cache.and_then(|c| c.entries.get(premise));
        let b = cache.and_then(|c| c.entries.get(hypothesis));
        if a.is_none() {
            normalize_relation_text_into(premise, &mut scratch.premise)?;
        }
        if b.is_none() {
            normalize_relation_text_into(hypothesis, &mut scratch.hypothesis)?;
        }
        let (s, l) = self.vocabulary.features_with_prepared(
            a.map_or(scratch.premise.as_str(), |v| v.normalized.as_ref()),
            b.map_or(scratch.hypothesis.as_str(), |v| v.normalized.as_ref()),
            &self.config.scaler,
            &mut scratch.lexical,
            a.map(|v| &v.lexical),
            b.map(|v| &v.lexical),
        )?;
        let p = self.structural.probability(&s)?;
        let q = self.lexical.probability(l)?;
        Ok(RelationPrediction {
            structural_probability: p,
            lexical_probability: q,
            decision: self.config.policy.decide(p, q)?,
        })
    }

    /// Ordered, bounded batch inference using caller-owned reusable buffers.
    /// On any error the output is empty, never a partial batch or a negative
    /// decision. Scratch and output capacity may remain allocated; this is
    /// not a secure-memory isolation facility.
    pub fn predict_batch_into(
        &self,
        rows: &[(&str, &str)],
        scratch: &mut RelationScratch,
        output: &mut Vec<RelationPrediction>,
    ) -> Result<(), HeadError> {
        output.clear();
        validate_batch(rows)?;
        output.reserve(rows.len());
        for &(premise, hypothesis) in rows {
            match self.predict_with_scratch(premise, hypothesis, scratch) {
                Ok(prediction) => output.push(prediction),
                Err(error) => {
                    output.clear();
                    return Err(error);
                }
            }
        }
        Ok(())
    }

    /// Parallel, ordered batch inference. At most `workers` scoped threads
    /// share this immutable model. All started workers are joined before any
    /// output is exposed, including after spawn errors and worker failures.
    /// A single effective worker executes directly without spawning a thread.
    pub fn predict_batch_parallel_into(
        &self,
        rows: &[(&str, &str)],
        workers: usize,
        scratch: &mut RelationBatchScratch,
        output: &mut Vec<RelationPrediction>,
    ) -> Result<(), HeadError> {
        output.clear();
        if !(1..=MAX_BATCH_WORKERS).contains(&workers) {
            return Err(HeadError::Invalid("relation batch worker limit"));
        }
        validate_batch(rows)?;
        let chunk_size = rows.len().div_ceil(workers);
        let active = rows.len().div_ceil(chunk_size);
        if scratch.workers.len() < active {
            scratch.workers.resize_with(active, BatchWorker::default);
        }
        let states = &mut scratch.workers[..active];
        if active == 1 {
            return self.predict_batch_into(rows, &mut states[0].scratch, output);
        }
        let result = std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(active);
            let mut failure = None;
            for (chunk, state) in rows.chunks(chunk_size).zip(states.iter_mut()) {
                match std::thread::Builder::new().spawn_scoped(scope, move || {
                    self.predict_batch_into(chunk, &mut state.scratch, &mut state.predictions)
                }) {
                    Ok(handle) => handles.push(handle),
                    Err(error) => {
                        failure = Some(HeadError::Io(error));
                        break;
                    }
                }
            }
            for handle in handles {
                let error = match handle.join() {
                    Ok(Ok(())) => None,
                    Ok(Err(error)) => Some(error),
                    Err(_) => Some(HeadError::Invalid("relation batch worker panicked")),
                };
                if failure.is_none() {
                    failure = error;
                }
            }
            failure.map_or(Ok(()), Err)
        });
        if let Err(error) = result {
            for state in states {
                state.predictions.clear();
            }
            return Err(error);
        }
        if states
            .iter()
            .map(|state| state.predictions.len())
            .sum::<usize>()
            != rows.len()
        {
            for state in states {
                state.predictions.clear();
            }
            return Err(HeadError::Invalid("incomplete parallel relation batch"));
        }
        output.reserve(rows.len());
        for state in states {
            output.append(&mut state.predictions);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(n: u32) -> Vec<u8> {
        let mut b = b"ALRQCF01".to_vec();
        for v in [8_u32, n, 256] {
            b.extend(v.to_le_bytes());
        }
        b.extend(0.0_f64.to_le_bytes());
        b.extend(1.0_f32.to_le_bytes());
        b.extend(vec![0; n as usize]);
        b
    }
    fn vocab() -> Vec<u8> {
        let mut b = b"ALRTFI01".to_vec();
        for term in ["aa", "aaa"] {
            b.extend(1_u32.to_le_bytes());
            b.extend((term.len() as u16).to_le_bytes());
            b.extend(1.0_f64.to_le_bytes());
            b.extend(term.as_bytes());
        }
        b
    }
    fn config() -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({"scaler":{"mean":vec![0.;13],"scale":vec![1.;13]},"policy":{"weight":1.,"guard":0.,"positive":0.9,"negative":0.9}})).unwrap()
    }
    fn pack(parts: [Vec<u8>; 4]) -> Vec<u8> {
        let mut b = MAGIC.to_vec();
        for p in &parts {
            b.extend((p.len() as u32).to_le_bytes());
            b.extend(Sha256::digest(p));
        }
        for p in parts {
            b.extend(p);
        }
        b
    }
    fn fixture() -> Vec<u8> {
        pack([head(13), head(23), vocab(), config()])
    }

    #[test]
    fn loads_and_predicts_scoped_raw_text() {
        let b = fixture();
        let model = RelationBundle::load(b.as_slice(), Sha256::digest(&b).into()).unwrap();
        let p = model.predict(" AA\t", "aaa").unwrap();
        assert_eq!(
            p,
            RelationPrediction {
                structural_probability: 0.5,
                lexical_probability: 0.5,
                decision: None
            }
        );
        assert!(model.predict("😀", "aaa").is_err());
    }

    #[test]
    fn explicit_profiles_preserve_bundle_validation() {
        let b = fixture();
        let digest = Sha256::digest(&b).into();
        let expected = RelationBundle::load(b.as_slice(), digest)
            .unwrap()
            .predict(" AA\t", "aaa")
            .unwrap();
        for profile in [
            LookupProfile::Compact,
            LookupProfile::ShortHash,
            LookupProfile::Performance,
        ] {
            let model = RelationBundle::load_with_profile(b.as_slice(), digest, profile).unwrap();
            assert_eq!(model.predict(" AA\t", "aaa").unwrap(), expected);
            assert!(model.predict("", "aaa").is_err());
            assert!(RelationBundle::load_with_profile(b.as_slice(), [0; 32], profile).is_err());
        }
    }

    #[test]
    fn batch_matches_individual_predictions_for_every_profile() {
        let b = fixture();
        let digest = Sha256::digest(&b).into();
        let pairs = [
            ("AA\t", "aaa"),
            ("não há café", "café"),
            ("...", "aa"),
            ("AA\t", "aaa"),
        ];
        for profile in [
            LookupProfile::Compact,
            LookupProfile::ShortHash,
            LookupProfile::Performance,
        ] {
            let model = RelationBundle::load_with_profile(b.as_slice(), digest, profile).unwrap();
            let expected = pairs
                .iter()
                .map(|&(a, b)| model.predict(a, b).unwrap())
                .collect::<Vec<_>>();
            let mut scratch = RelationScratch::default();
            let mut output = Vec::new();
            model
                .predict_batch_into(&pairs, &mut scratch, &mut output)
                .unwrap();
            assert_eq!(output, expected);
            let capacity = output.capacity();
            model
                .predict_batch_into(&pairs[..1], &mut scratch, &mut output)
                .unwrap();
            assert_eq!(output, &expected[..1]);
            assert_eq!(output.capacity(), capacity);
        }
    }

    #[test]
    fn batch_rejects_partial_results_and_recovers_after_errors() {
        let b = fixture();
        let model = RelationBundle::load(b.as_slice(), Sha256::digest(&b).into()).unwrap();
        let mut scratch = RelationScratch::default();
        let mut output = Vec::new();
        let valid = [("aa", "aaa")];
        let long = "a".repeat(16 * 1024 + 1);
        let oversized = "a".repeat(MAX_BATCH_TEXT_BYTES / 2 + 1);
        let too_many = vec![("aa", "aaa"); MAX_BATCH_ROWS + 1];
        let too_large = [(oversized.as_str(), oversized.as_str())];
        let late_invalid = [("aa", "aaa"), ("", "aaa")];
        let late_long = [("aa", "aaa"), (long.as_str(), "aaa")];
        for bad in [&[][..], &too_many, &too_large, &late_invalid, &late_long] {
            model
                .predict_batch_into(&valid, &mut scratch, &mut output)
                .unwrap();
            assert!(model
                .predict_batch_into(bad, &mut scratch, &mut output)
                .is_err());
            assert!(output.is_empty());
        }
        let max_rows = vec![("aa", "aaa"); MAX_BATCH_ROWS];
        model
            .predict_batch_into(&max_rows, &mut scratch, &mut output)
            .unwrap();
        assert_eq!(output.len(), MAX_BATCH_ROWS);
        model
            .predict_batch_into(&valid, &mut scratch, &mut output)
            .unwrap();
        assert_eq!(output, vec![model.predict("aa", "aaa").unwrap()]);
    }

    #[test]
    fn parallel_batches_preserve_order_and_reuse_bounded_workers() {
        let mut h = head(13);
        h[32] = 2; // nonzero first structural coefficient makes order observable
        let b = pack([h, head(23), vocab(), config()]);
        let digest = Sha256::digest(&b).into();
        let pairs = [
            ("aa", "aa"),
            ("aa", "zz"),
            ("a b", "b c"),
            ("aa", "aaa"),
            ("aa aa", "aa"),
        ];
        for profile in [
            LookupProfile::Compact,
            LookupProfile::ShortHash,
            LookupProfile::Performance,
        ] {
            let model = RelationBundle::load_with_profile(b.as_slice(), digest, profile).unwrap();
            let expected = pairs
                .iter()
                .map(|&(a, b)| model.predict(a, b).unwrap())
                .collect::<Vec<_>>();
            assert_ne!(expected[0], expected[1]);
            let mut scratch = RelationBatchScratch::default();
            let mut output = Vec::new();
            for workers in [1, 2, 3, 4, 8, 16, 1] {
                model
                    .predict_batch_parallel_into(&pairs, workers, &mut scratch, &mut output)
                    .unwrap();
                assert_eq!(output, expected);
                assert!(scratch.workers.len() <= pairs.len());
                assert!(scratch.workers.iter().all(|w| w.predictions.is_empty()));
            }
        }
    }

    #[test]
    fn parallel_batch_errors_clear_output_and_allow_recovery() {
        let b = fixture();
        let model = RelationBundle::load(b.as_slice(), Sha256::digest(&b).into()).unwrap();
        let mut scratch = RelationBatchScratch::default();
        let mut output = Vec::new();
        let valid = vec![("aa", "aaa"); MAX_BATCH_ROWS];
        let mut invalid = valid.clone();
        invalid[255].0 = "";
        let excessive = vec![("aa", "aa"); MAX_BATCH_ROWS + 1];
        let huge = "a".repeat(MAX_BATCH_TEXT_BYTES / 2 + 1);
        let over_bytes = [(huge.as_str(), huge.as_str())];
        for (rows, workers) in [
            (&invalid[..], 16),
            (&valid[..], 0),
            (&valid[..], 17),
            (&[][..], 4),
            (&excessive[..], 4),
            (&over_bytes[..], 4),
        ] {
            model
                .predict_batch_parallel_into(&valid, 4, &mut scratch, &mut output)
                .unwrap();
            assert_eq!(output.len(), MAX_BATCH_ROWS);
            assert!(model
                .predict_batch_parallel_into(rows, workers, &mut scratch, &mut output)
                .is_err());
            assert!(output.is_empty());
            assert!(scratch.workers.iter().all(|w| w.predictions.is_empty()));
        }
        model
            .predict_batch_parallel_into(&valid[..1], 16, &mut scratch, &mut output)
            .unwrap();
        assert_eq!(output, vec![model.predict("aa", "aaa").unwrap()]);
    }

    #[test]
    fn persistent_pool_preserves_order_across_batches_and_recovers() {
        let mut h = head(13);
        h[32] = 2;
        let b = pack([h, head(23), vocab(), config()]);
        let digest = Sha256::digest(&b).into();
        let pairs = [
            ("aa", "aa"),
            ("aa", "zz"),
            ("a b", "b c"),
            ("aa", "aaa"),
            ("aa aa", "aa"),
        ];
        for profile in [
            LookupProfile::Compact,
            LookupProfile::ShortHash,
            LookupProfile::Performance,
        ] {
            let model =
                Arc::new(RelationBundle::load_with_profile(b.as_slice(), digest, profile).unwrap());
            let expected = pairs
                .iter()
                .map(|&(a, b)| model.predict(a, b).unwrap())
                .collect::<Vec<_>>();
            assert_ne!(expected[0], expected[1]);
            for workers in [1, 4, 16] {
                let mut pool = RelationBatchPool::new(Arc::clone(&model), workers).unwrap();
                let ids = pool
                    .workers
                    .iter()
                    .map(|w| w.handle.as_ref().unwrap().thread().id())
                    .collect::<Vec<_>>();
                let mut out = Vec::new();
                for _ in 0..3 {
                    pool.predict_batch_into(&pairs, &mut out).unwrap();
                    assert_eq!(out, expected);
                    pool.predict_batch_into(&pairs[..1], &mut out).unwrap();
                    assert_eq!(out, &expected[..1]);
                    assert!(pool
                        .predict_batch_into(&[("aa", "aa"), ("", "aa")], &mut out)
                        .is_err());
                    assert!(out.is_empty());
                    assert!(pool.workers.iter().all(|w| w.job.output.is_empty()
                        && w.job.text.is_empty()
                        && w.job.ends.is_empty()));
                }
                assert_eq!(pool.worker_count(), workers);
                assert_eq!(
                    ids,
                    pool.workers
                        .iter()
                        .map(|w| w.handle.as_ref().unwrap().thread().id())
                        .collect::<Vec<_>>()
                );
            }
            assert_eq!(Arc::strong_count(&model), 1);
        }
    }

    #[test]
    fn balanced_assignment_is_complete_deterministic_and_reduces_clustered_skew() {
        let long = "aa ".repeat(200);
        let rows = [
            (long.as_str(), "aa"),
            (long.as_str(), "aa"),
            (long.as_str(), "aa"),
            (long.as_str(), "aa"),
            ("aa", "aa"),
            ("aa", "aa"),
            ("aa", "aa"),
            ("aa", "aa"),
        ];
        let groups = balanced_assignment(&rows, 4);
        assert_eq!(groups, balanced_assignment(&rows, 4));
        let mut indices = groups.iter().flatten().copied().collect::<Vec<_>>();
        indices.sort_unstable();
        assert_eq!(indices, (0..rows.len()).collect::<Vec<_>>());
        let cost = |i: usize| 1 + rows[i].0.len() + rows[i].1.len();
        let balanced = groups
            .iter()
            .map(|g| g.iter().copied().map(cost).sum::<usize>())
            .max()
            .unwrap();
        let contiguous = (0..rows.len())
            .collect::<Vec<_>>()
            .chunks(2)
            .map(|g| g.iter().copied().map(cost).sum::<usize>())
            .max()
            .unwrap();
        assert!(balanced < contiguous);
        for n in 1..=MAX_BATCH_ROWS {
            let equal = vec![("aa", "aaa"); n];
            for workers in 1..=MAX_BATCH_WORKERS {
                let groups = balanced_assignment(&equal, workers);
                assert_eq!(groups.len(), n.min(workers));
                assert!(groups
                    .iter()
                    .all(|g| !g.is_empty() && g.windows(2).all(|w| w[0] < w[1])));
                let mut all = groups.into_iter().flatten().collect::<Vec<_>>();
                all.sort_unstable();
                assert_eq!(all, (0..n).collect::<Vec<_>>());
            }
        }
    }

    #[test]
    fn adaptive_policy_respects_skew_size_worker_and_indivisible_cost_bounds() {
        let long = "aa ".repeat(200);
        let mut clustered = vec![("aa", "aa"); 64];
        clustered[..16].fill((long.as_str(), "aa"));
        assert!(should_balance(&clustered, 4));
        for workers in [1, 2, 3, 8, 16] {
            assert!(!should_balance(&clustered, workers));
        }
        assert!(!should_balance(&clustered[..31], 4));
        let mut uniform = vec![("aa", "aa"); 64];
        assert!(!should_balance(&uniform, 4));
        uniform[0] = (long.as_str(), "aa");
        assert!(!should_balance(&uniform, 4));
        let mut interleaved = vec![("aa", "aa"); 64];
        for i in (0..64).step_by(4) {
            interleaved[i] = (long.as_str(), "aa");
        }
        assert!(!should_balance(&interleaved, 4));
        // Exact inclusive boundary: peak 55, lower bound 44.
        let mut boundary = vec![("aa", "aa"); 32];
        boundary[..8].fill(("aaaa", "aa"));
        boundary[0] = ("aaa", "aa");
        assert!(should_balance(&boundary, 4));
        boundary[1] = ("aaa", "aa");
        assert!(!should_balance(&boundary, 4));
    }

    #[test]
    fn adaptive_pool_switches_per_batch_without_changing_predictions() {
        let b = fixture();
        let digest = Sha256::digest(&b).into();
        let long = "aa aaa ".repeat(200);
        let mut rows = vec![("aa", "aaa"); 64];
        rows[..16].fill((long.as_str(), "aa"));
        for profile in [
            LookupProfile::Compact,
            LookupProfile::ShortHash,
            LookupProfile::Performance,
        ] {
            let model =
                Arc::new(RelationBundle::load_with_profile(b.as_slice(), digest, profile).unwrap());
            let expected = rows
                .iter()
                .map(|&(a, b)| model.predict(a, b).unwrap())
                .collect::<Vec<_>>();
            let mut pool = RelationBatchPool::new_adaptive(Arc::clone(&model), 4).unwrap();
            let mut out = Vec::new();
            for _ in 0..3 {
                let m = pool.predict_batch_profiled_into(&rows, &mut out).unwrap();
                assert_eq!(m.adaptive_balanced, Some(true));
                assert_eq!(out, expected);
                let m = pool
                    .predict_batch_profiled_into(&rows[16..], &mut out)
                    .unwrap();
                assert_eq!(m.adaptive_balanced, Some(false));
                assert_eq!(out, &expected[16..]);
                let mut invalid = rows.clone();
                invalid[63] = ("", "");
                assert!(pool.predict_batch_into(&invalid, &mut out).is_err());
                assert!(out.is_empty());
            }
            pool.predict_batch_into(&rows, &mut out).unwrap();
            assert_eq!(out, expected);
            let mut normal = RelationBatchPool::new(Arc::clone(&model), 4).unwrap();
            let m = normal.predict_batch_profiled_into(&rows, &mut out).unwrap();
            assert_eq!(m.adaptive_balanced, None);
            assert!(serde_json::to_value(m)
                .unwrap()
                .get("adaptive_balanced")
                .is_none());
        }
    }

    #[test]
    fn balanced_pool_preserves_order_and_recovers_or_fails_closed() {
        let b = fixture();
        let digest = Sha256::digest(&b).into();
        let long = "aa aaa ".repeat(200);
        let rows = [
            ("aa", "aaa"),
            (long.as_str(), "aa"),
            ("aaa", "aa"),
            ("ação", "aa"),
            ("aa", long.as_str()),
            ("aa", "unique"),
            ("unique", "aa"),
        ];
        for profile in [
            LookupProfile::Compact,
            LookupProfile::ShortHash,
            LookupProfile::Performance,
        ] {
            let model =
                Arc::new(RelationBundle::load_with_profile(b.as_slice(), digest, profile).unwrap());
            let expected = rows
                .iter()
                .map(|&(a, b)| model.predict(a, b).unwrap())
                .collect::<Vec<_>>();
            for workers in [1, 4, 16] {
                let mut pool =
                    RelationBatchPool::new_balanced(Arc::clone(&model), workers).unwrap();
                let mut output = Vec::new();
                for n in [rows.len(), 1, 5, rows.len()] {
                    let m = pool
                        .predict_batch_profiled_into(&rows[..n], &mut output)
                        .unwrap();
                    assert_eq!(output, &expected[..n]);
                    assert_eq!(m.active_workers, n.min(workers));
                    assert_eq!(m.cache_entries, 0);
                    assert!(pool
                        .predict_batch_into(&[("aa", "aaa"), ("", "")], &mut output)
                        .is_err());
                    assert!(output.is_empty());
                }
                pool.predict_batch_into(&rows, &mut output).unwrap();
                assert_eq!(output, expected);
                let (sender, receiver) = mpsc::sync_channel(1);
                drop(receiver);
                pool.workers[0].sender.replace(sender);
                pool.workers[0].handle.take().unwrap().join().unwrap();
                assert!(pool.predict_batch_into(&rows, &mut output).is_err());
                assert!(output.is_empty() && !pool.healthy);
                assert!(pool.predict_batch_into(&rows[..1], &mut output).is_err());
            }
            assert_eq!(Arc::strong_count(&model), 1);
        }
    }

    #[test]
    fn persistent_pool_limits_and_disconnected_worker_fail_closed() {
        let b = fixture();
        let model =
            Arc::new(RelationBundle::load(b.as_slice(), Sha256::digest(&b).into()).unwrap());
        for n in [0, 17] {
            assert!(RelationBatchPool::new(Arc::clone(&model), n).is_err());
        }
        let mut pool = RelationBatchPool::new(Arc::clone(&model), 4).unwrap();
        let mut out = Vec::new();
        let valid = vec![("aa", "aaa"); MAX_BATCH_ROWS];
        let huge = "a".repeat(MAX_BATCH_TEXT_BYTES / 2 + 1);
        for bad in [
            &[][..],
            &vec![("aa", "aa"); MAX_BATCH_ROWS + 1],
            &[(huge.as_str(), huge.as_str())],
        ] {
            pool.predict_batch_into(&valid, &mut out).unwrap();
            assert!(pool.predict_batch_into(bad, &mut out).is_err());
            assert!(out.is_empty());
        }
        // Force a disconnected second worker after the first can accept work.
        let (dead_sender, dead_receiver) = mpsc::sync_channel(1);
        drop(dead_receiver);
        pool.workers[1].sender.replace(dead_sender);
        pool.workers[1].handle.take().unwrap().join().unwrap();
        assert!(pool.predict_batch_into(&valid, &mut out).is_err());
        assert!(out.is_empty());
        assert!(!pool.healthy);
        assert!(pool.predict_batch_into(&valid[..1], &mut out).is_err());
        drop(pool);
        assert_eq!(Arc::strong_count(&model), 1);
    }

    #[test]
    fn packed_pool_job_reuses_buffers_and_releases_large_arenas() {
        let mut job = PoolJob::default();
        let pairs = [("não há café", "café"), ("ação", "ação"), ("", "aa")];
        job.prepare(&pairs);
        let mut start = 0;
        for (&(middle, end), &(a, b)) in job.ends.iter().zip(&pairs) {
            assert_eq!((&job.text[start..middle], &job.text[middle..end]), (a, b));
            start = end;
        }
        let ptr = job.text.as_ptr();
        let capacity = job.text.capacity();
        let offsets_capacity = job.ends.capacity();
        job.release_input();
        assert!(job.text.is_empty() && job.ends.is_empty());
        job.prepare(&[("á", "b")]);
        assert_eq!(job.text, "áb");
        assert_eq!(job.ends, vec![(2, 3)]);
        assert_eq!(job.text.as_ptr(), ptr);
        assert_eq!(job.text.capacity(), capacity);
        assert_eq!(job.ends.capacity(), offsets_capacity);
        let large = "a".repeat(16 * 1024);
        let rows = vec![(large.as_str(), large.as_str()); 3];
        validate_batch(&rows).unwrap();
        job.prepare(&rows);
        assert!(job.text.capacity() > POOL_RETAINED_TEXT_BYTES);
        job.release_input();
        assert_eq!(job.text.capacity(), 0);
        assert!(job.ends.is_empty());
    }

    #[test]
    fn persistent_pool_retains_only_bounded_cleared_input_arenas() {
        let b = fixture();
        let model =
            Arc::new(RelationBundle::load(b.as_slice(), Sha256::digest(&b).into()).unwrap());
        let mut pool = RelationBatchPool::new(Arc::clone(&model), 4).unwrap();
        let mut out = Vec::new();
        let rows = [
            ("ação", "não"),
            ("café", "aa"),
            ("aa", "aaa"),
            ("aaa", "aa"),
        ];
        let expected = rows
            .iter()
            .map(|&(a, b)| model.predict(a, b).unwrap())
            .collect::<Vec<_>>();
        pool.predict_batch_into(&rows, &mut out).unwrap();
        assert_eq!(out, expected);
        let allocations = pool
            .workers
            .iter()
            .map(|w| {
                (
                    w.job.text.as_ptr(),
                    w.job.text.capacity(),
                    w.job.ends.capacity(),
                )
            })
            .collect::<Vec<_>>();
        pool.predict_batch_into(&rows, &mut out).unwrap();
        assert_eq!(out, expected);
        for (worker, allocation) in pool.workers.iter().zip(allocations) {
            assert_eq!(
                (
                    worker.job.text.as_ptr(),
                    worker.job.text.capacity(),
                    worker.job.ends.capacity()
                ),
                allocation
            );
        }
        let invalid = [("aa", "aaa"), ("", "aa"), ("aa", "aa"), ("aa", "aa")];
        assert!(pool.predict_batch_into(&invalid, &mut out).is_err());
        assert!(out.is_empty());
        assert!(pool
            .workers
            .iter()
            .all(|w| w.job.text.is_empty() && w.job.ends.is_empty() && w.job.output.is_empty()));
        assert!(
            pool.workers
                .iter()
                .map(|w| w.job.text.capacity())
                .sum::<usize>()
                <= MAX_BATCH_TEXT_BYTES
        );
        pool.predict_batch_into(&rows, &mut out).unwrap();
        assert_eq!(out, expected);
    }

    #[test]
    fn shared_text_cache_is_exact_bounded_and_role_independent() {
        let b = fixture();
        let model = RelationBundle::load(b.as_slice(), Sha256::digest(&b).into()).unwrap();
        let long = "a".repeat(CACHE_TEXT_LIMIT + 1);
        let pairs = [
            ("aa aa", "aa"),
            ("aa", "aa aa"),
            ("AA AA", "aa"),
            ("unique", "aa"),
            (long.as_str(), long.as_str()),
        ];
        let cache = BatchTextCache::build(&model, &pairs).unwrap();
        assert_eq!(cache.entries.len(), 2);
        assert!(cache.entries.contains_key("aa aa") && cache.entries.contains_key("aa"));
        assert!(!cache.entries.contains_key("AA AA") && !cache.entries.contains_key(long.as_str()));
        assert!(cache.payload_bytes > 0 && cache.payload_bytes <= CACHE_PAYLOAD_LIMIT);
        let mut scratch = RelationScratch::default();
        for &(a, b) in &pairs {
            let expected = model.predict(a, b).unwrap();
            assert_eq!(
                model
                    .predict_with_cache(a, b, &mut scratch, Some(&cache))
                    .unwrap(),
                expected
            );
        }
        let empty = BatchTextCache::build_with_budget(&model, &pairs, 0).unwrap();
        assert!(empty.entries.is_empty());
        assert_eq!(empty.payload_bytes, 0);
        for &(a, b) in &pairs {
            assert_eq!(
                model
                    .predict_with_cache(a, b, &mut scratch, Some(&empty))
                    .unwrap(),
                model.predict(a, b).unwrap()
            );
        }
        assert!(BatchTextCache::build(&model, &[("", "")]).is_err());
    }

    #[test]
    fn profiled_pool_reconciles_phases_cache_counts_and_predictions() {
        let b = fixture();
        let model =
            Arc::new(RelationBundle::load(b.as_slice(), Sha256::digest(&b).into()).unwrap());
        let rows = [
            ("aa", "aaa"),
            ("aaa", "aa"),
            ("aa", "unique"),
            ("ação", "aa"),
        ];
        let expected = rows
            .iter()
            .map(|&(a, b)| model.predict(a, b).unwrap())
            .collect::<Vec<_>>();
        for shared in [false, true] {
            let mut pool = RelationBatchPool::new_inner(Arc::clone(&model), 3, shared).unwrap();
            let mut out = Vec::new();
            let m = pool.predict_batch_profiled_into(&rows, &mut out).unwrap();
            assert_eq!(out, expected);
            assert_eq!(m.rows, 4);
            assert_eq!(m.active_workers, 2);
            assert!(
                m.validate_ns
                    + m.cache_count_ns
                    + m.cache_prepare_ns
                    + m.dispatch_ns
                    + m.collect_ns
                    + m.assemble_ns
                    <= m.total_ns
            );
            assert!(
                m.worker_compute_max_ns <= m.total_ns
                    && m.worker_compute_max_ns <= m.worker_compute_sum_ns
            );
            assert!(m.worker_compute_sum_ns <= m.worker_compute_max_ns * m.active_workers as u128);
            if shared {
                assert_eq!(
                    (m.cache_candidates, m.cache_entries, m.cached_occurrences),
                    (2, 2, 6)
                );
                assert!(m.cache_payload_bytes > 0 && m.cache_payload_bytes <= CACHE_PAYLOAD_LIMIT);
            } else {
                assert_eq!(
                    (
                        m.cache_candidates,
                        m.cache_entries,
                        m.cached_occurrences,
                        m.cache_payload_bytes
                    ),
                    (0, 0, 0, 0)
                );
                assert_eq!(m.cache_count_ns + m.cache_prepare_ns, 0);
            }
            assert!(pool
                .predict_batch_profiled_into(&[("aa", "aa"), ("", "")], &mut out)
                .is_err());
            assert!(out.is_empty());
            pool.predict_batch_into(&rows, &mut out).unwrap();
            assert_eq!(out, expected);
            assert!(pool.workers.iter().all(|w| w.job.worker_compute_ns == 0));
        }
    }

    #[test]
    fn parallel_preparation_preserves_admission_order_across_waves_and_budgets() {
        let b = fixture();
        let model =
            Arc::new(RelationBundle::load(b.as_slice(), Sha256::digest(&b).into()).unwrap());
        let texts = (0..70).map(|i| format!("aa aaa {i}")).collect::<Vec<_>>();
        let rows = texts
            .iter()
            .map(|t| (t.as_str(), t.as_str()))
            .collect::<Vec<_>>();
        for budget in [0, 350, CACHE_PAYLOAD_LIMIT] {
            let expected = BatchTextCache::build_with_budget(&model, &rows, budget).unwrap();
            for workers in [1, 4, 16] {
                let mut pool =
                    RelationBatchPool::new_with_parallel_features(Arc::clone(&model), workers)
                        .unwrap();
                let mut metrics = RelationBatchMetrics::default();
                let actual = pool
                    .build_parallel_cache(&rows, budget, Some(&mut metrics))
                    .unwrap();
                assert_eq!(actual.payload_bytes, expected.payload_bytes);
                assert_eq!(actual.entries.len(), expected.entries.len());
                assert_eq!(metrics.cache_candidates, 70);
                assert_eq!(metrics.cache_entries, expected.entries.len());
                assert_eq!(metrics.cached_occurrences, expected.entries.len() * 2);
                for key in expected.entries.keys() {
                    assert!(actual.entries.contains_key(key));
                }
                let mut scratch = RelationScratch::default();
                for &(a, b) in &rows {
                    assert_eq!(
                        model
                            .predict_with_cache(a, b, &mut scratch, Some(&actual))
                            .unwrap(),
                        model.predict(a, b).unwrap()
                    );
                }
                assert!(pool.workers.iter().all(|w| w.job.prepared.is_empty()
                    && w.job.cache.is_none()
                    && w.job.text.is_empty()));
            }
        }
    }

    #[test]
    fn prepared_pool_reuses_threads_and_recovers_or_poison_on_disconnect() {
        let b = fixture();
        let model =
            Arc::new(RelationBundle::load(b.as_slice(), Sha256::digest(&b).into()).unwrap());
        let rows = [
            ("aa", "aaa"),
            ("aaa", "aa"),
            ("aa", "unique"),
            ("unique", "aaa"),
        ];
        let expected = rows
            .iter()
            .map(|&(a, b)| model.predict(a, b).unwrap())
            .collect::<Vec<_>>();
        let mut pool =
            RelationBatchPool::new_with_parallel_features(Arc::clone(&model), 4).unwrap();
        let ids = pool
            .workers
            .iter()
            .map(|w| w.handle.as_ref().unwrap().thread().id())
            .collect::<Vec<_>>();
        let mut out = Vec::new();
        for _ in 0..3 {
            let metrics = pool.predict_batch_profiled_into(&rows, &mut out).unwrap();
            assert_eq!(out, expected);
            assert_eq!((metrics.cache_entries, metrics.cached_occurrences), (3, 8));
            assert!(pool
                .predict_batch_into(&[("aa", "aa"), ("", "")], &mut out)
                .is_err());
            assert!(out.is_empty());
            assert!(pool
                .workers
                .iter()
                .all(|w| w.job.prepared.is_empty() && w.job.cache.is_none()));
            pool.predict_batch_into(&rows[..1], &mut out).unwrap();
            assert_eq!(out, &expected[..1]);
        }
        assert_eq!(
            ids,
            pool.workers
                .iter()
                .map(|w| w.handle.as_ref().unwrap().thread().id())
                .collect::<Vec<_>>()
        );
        let (dead_sender, dead_receiver) = mpsc::sync_channel(1);
        drop(dead_receiver);
        pool.workers[1].sender.replace(dead_sender);
        pool.workers[1].handle.take().unwrap().join().unwrap();
        assert!(pool.predict_batch_into(&rows, &mut out).is_err());
        assert!(out.is_empty());
        assert!(!pool.healthy);
        assert!(pool
            .workers
            .iter()
            .all(|w| w.job.prepared.is_empty() && w.job.cache.is_none()));
        assert!(pool.predict_batch_into(&rows[..1], &mut out).is_err());
        drop(pool);
        assert_eq!(Arc::strong_count(&model), 1);
    }

    #[test]
    fn shared_pool_preserves_exact_predictions_and_discards_cache() {
        let mut h = head(13);
        h[32] = 2;
        let mut lexical = head(23);
        lexical[32] = 3;
        let b = pack([h, lexical, vocab(), config()]);
        let digest = Sha256::digest(&b).into();
        let rows = [
            ("aa aa", "aa"),
            ("aa", "aa aa"),
            ("aa aa", "zz"),
            ("zz", "aa aa"),
            ("AA\tAA", "aa"),
            ("aa", "unique"),
        ];
        for profile in [
            LookupProfile::Compact,
            LookupProfile::ShortHash,
            LookupProfile::Performance,
        ] {
            let model =
                Arc::new(RelationBundle::load_with_profile(b.as_slice(), digest, profile).unwrap());
            let expected = rows
                .iter()
                .map(|&(a, b)| model.predict(a, b).unwrap())
                .collect::<Vec<_>>();
            for workers in [1, 4, 16] {
                let mut pool =
                    RelationBatchPool::new_with_shared_features(Arc::clone(&model), workers)
                        .unwrap();
                let mut out = Vec::new();
                pool.predict_batch_into(&rows, &mut out).unwrap();
                assert_eq!(out, expected);
                assert!(pool.workers.iter().all(|w| w.job.cache.is_none()));
                for invalid in [[("aa", "aa"), ("", "")], [("aa", "aa"), ("", "aa")]] {
                    assert!(pool.predict_batch_into(&invalid, &mut out).is_err());
                    assert!(out.is_empty());
                    assert!(pool.workers.iter().all(|w| w.job.cache.is_none()));
                }
                pool.predict_batch_into(&rows[..1], &mut out).unwrap();
                assert_eq!(out, &expected[..1]);
                pool.predict_batch_into(&rows, &mut out).unwrap();
                assert_eq!(out, expected);
            }
            assert_eq!(Arc::strong_count(&model), 1);
        }
    }
    #[test]
    fn rejects_corrupt_envelope_and_sections() {
        let b = fixture();
        for n in 0..b.len() {
            assert!(RelationBundle::parse(&b[..n]).is_err());
        }
        let mut extra = b.clone();
        extra.push(0);
        assert!(RelationBundle::parse(&extra).is_err());
        let mut corrupt = b.clone();
        corrupt[HEADER] ^= 1;
        assert!(matches!(
            RelationBundle::parse(&corrupt),
            Err(HeadError::Digest)
        ));
        let mut huge = b.clone();
        huge[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(RelationBundle::parse(&huge).is_err());
        assert!(matches!(
            RelationBundle::load(b.as_slice(), [0; 32]),
            Err(HeadError::Digest)
        ));
    }
    #[test]
    fn rejects_mismatched_dimensions_and_invalid_configuration() {
        assert!(RelationBundle::parse(&pack([head(13), head(24), vocab(), config()])).is_err());
        let mut c: serde_json::Value = serde_json::from_slice(&config()).unwrap();
        c["scaler"]["scale"][0] = serde_json::json!(0);
        assert!(RelationBundle::parse(&pack([
            head(13),
            head(23),
            vocab(),
            serde_json::to_vec(&c).unwrap()
        ]))
        .is_err());
        c["scaler"]["scale"][0] = serde_json::json!(1);
        c["policy"]["weight"] = serde_json::json!(2);
        assert!(RelationBundle::parse(&pack([
            head(13),
            head(23),
            vocab(),
            serde_json::to_vec(&c).unwrap()
        ]))
        .is_err());
    }
}
