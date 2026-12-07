//! Bounded process-level HTTP diagnostics.
//!
//! Cardinality is fixed: status classes, three rejection reasons, and fifteen
//! latency buckets. No route, tenant, actor or input value is ever a label, so
//! the diagnostic surface cannot grow with traffic. Percentiles are derived from
//! bucket upper bounds, which is why they are reported as approximate.

use serde_json::{json, Value};
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

const BOUNDS_US: [u64; 15] = [
    100,
    250,
    500,
    1_000,
    2_500,
    5_000,
    10_000,
    25_000,
    50_000,
    100_000,
    250_000,
    500_000,
    1_000_000,
    5_000_000,
    u64::MAX,
];

pub struct HttpMetrics {
    requests: AtomicU64,
    informational: AtomicU64,
    success: AtomicU64,
    redirect: AtomicU64,
    client_error: AtomicU64,
    server_error: AtomicU64,
    rate_limited: AtomicU64,
    overloaded: AtomicU64,
    timed_out: AtomicU64,
    total_micros: AtomicU64,
    buckets: [AtomicU64; 15],
    cpu: parking_lot::Mutex<CpuJobCounts>,
}

#[derive(Clone, Default, serde::Serialize)]
struct CpuJobCounts {
    submitted: u64,
    queued: u64,
    running: u64,
    completed: u64,
    cancelled_before_start: u64,
    panicked: u64,
    #[serde(skip)]
    peak_queued: u64,
    #[serde(skip)]
    peak_running: u64,
    #[serde(skip)]
    queue_wait: CpuTiming,
    #[serde(skip)]
    cancelled_queue_residence: CpuTiming,
    #[serde(skip)]
    execution: CpuTiming,
}

#[derive(Clone, Default)]
struct CpuTiming {
    total_us: u64,
    buckets: [u64; 15],
}

impl CpuTiming {
    fn observe(&mut self, since: Instant) {
        let us = u64::try_from(since.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.total_us = self.total_us.saturating_add(us);
        let bucket = BOUNDS_US
            .iter()
            .position(|bound| us <= *bound)
            .unwrap_or(BOUNDS_US.len() - 1);
        self.buckets[bucket] += 1;
    }

    fn snapshot(&self) -> Value {
        let count: u64 = self.buckets.iter().sum();
        json!({"samples": count, "mean": self.total_us.checked_div(count),
            "p50": percentile(&self.buckets, count, 0.50), "p95": percentile(&self.buckets, count, 0.95),
            "p99": percentile(&self.buckets, count, 0.99), "approximate": true,
            "bucket_upper_bounds_us": BOUNDS_US, "bucket_counts": self.buckets})
    }
}

/// Owns accounting even when Tokio drops an aborted queued closure.
pub(crate) struct CpuJob {
    metrics: std::sync::Arc<HttpMetrics>,
    submitted_at: Instant,
    started_at: Option<Instant>,
}

impl CpuJob {
    pub(crate) fn start(&mut self) {
        let mut counts = self.metrics.cpu.lock();
        counts.queued -= 1;
        counts.running += 1;
        counts.peak_running = counts.peak_running.max(counts.running);
        counts.queue_wait.observe(self.submitted_at);
        self.started_at = Some(Instant::now());
    }
}

impl Drop for CpuJob {
    fn drop(&mut self) {
        let mut counts = self.metrics.cpu.lock();
        if let Some(started_at) = self.started_at {
            counts.running -= 1;
            counts.execution.observe(started_at);
            if std::thread::panicking() {
                counts.panicked += 1;
            } else {
                counts.completed += 1;
            }
        } else {
            counts.queued -= 1;
            counts.cancelled_before_start += 1;
            counts.cancelled_queue_residence.observe(self.submitted_at);
        }
    }
}

impl Default for HttpMetrics {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpMetrics {
    pub fn new() -> Self {
        Self {
            requests: AtomicU64::new(0),
            informational: AtomicU64::new(0),
            success: AtomicU64::new(0),
            redirect: AtomicU64::new(0),
            client_error: AtomicU64::new(0),
            server_error: AtomicU64::new(0),
            rate_limited: AtomicU64::new(0),
            overloaded: AtomicU64::new(0),
            timed_out: AtomicU64::new(0),
            total_micros: AtomicU64::new(0),
            buckets: std::array::from_fn(|_| AtomicU64::new(0)),
            cpu: parking_lot::Mutex::new(CpuJobCounts::default()),
        }
    }

    pub(crate) fn submit_cpu(self: &std::sync::Arc<Self>) -> CpuJob {
        let mut counts = self.cpu.lock();
        counts.submitted += 1;
        counts.queued += 1;
        counts.peak_queued = counts.peak_queued.max(counts.queued);
        CpuJob {
            metrics: self.clone(),
            submitted_at: Instant::now(),
            started_at: None,
        }
    }

    pub fn observe(&self, status: u16, micros: u64) {
        self.requests.fetch_add(1, Ordering::Relaxed);
        match status / 100 {
            1 => self.informational.fetch_add(1, Ordering::Relaxed),
            2 => self.success.fetch_add(1, Ordering::Relaxed),
            3 => self.redirect.fetch_add(1, Ordering::Relaxed),
            4 => self.client_error.fetch_add(1, Ordering::Relaxed),
            5 => self.server_error.fetch_add(1, Ordering::Relaxed),
            _ => 0,
        };
        self.total_micros.fetch_add(micros, Ordering::Relaxed);
        let index = BOUNDS_US
            .iter()
            .position(|bound| micros <= *bound)
            .unwrap_or(BOUNDS_US.len() - 1);
        self.buckets[index].fetch_add(1, Ordering::Relaxed);
    }

    pub fn reject_rate_limit(&self) {
        self.rate_limited.fetch_add(1, Ordering::Relaxed);
    }

    pub fn reject_overload(&self) {
        self.overloaded.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_timeout(&self) {
        self.timed_out.fetch_add(1, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> Value {
        let requests = self.requests.load(Ordering::Relaxed);
        let counts: Vec<u64> = self
            .buckets
            .iter()
            .map(|bucket| bucket.load(Ordering::Relaxed))
            .collect();
        let total: u64 = counts.iter().sum();
        let total_micros = self.total_micros.load(Ordering::Relaxed);
        // One coherent CPU snapshot, without holding the lock while encoding JSON.
        let cpu = self.cpu.lock().clone();
        json!({
            "requests": requests,
            "by_status_class": {
                "1xx": self.informational.load(Ordering::Relaxed),
                "2xx": self.success.load(Ordering::Relaxed),
                "3xx": self.redirect.load(Ordering::Relaxed),
                "4xx": self.client_error.load(Ordering::Relaxed),
                "5xx": self.server_error.load(Ordering::Relaxed),
            },
            "rejected": {
                "rate_limit": self.rate_limited.load(Ordering::Relaxed),
                "overload": self.overloaded.load(Ordering::Relaxed),
                "timeout": self.timed_out.load(Ordering::Relaxed),
            },
            "cpu_jobs": &cpu,
            "cpu_timing": {
                "peak_queued": cpu.peak_queued,
                "peak_running": cpu.peak_running,
                "queue_wait_us": cpu.queue_wait.snapshot(),
                "cancelled_queue_residence_us": cpu.cancelled_queue_residence.snapshot(),
                "execution_us": cpu.execution.snapshot(),
            },
            "latency_us": {
                "mean": total_micros.checked_div(requests).map_or(Value::Null, |mean| json!(mean)),
                "p50": percentile(&counts, total, 0.50),
                "p95": percentile(&counts, total, 0.95),
                "p99": percentile(&counts, total, 0.99),
                "approximate": true,
                "bucket_upper_bounds_us": BOUNDS_US,
                "bucket_counts": counts,
            },
            "cardinality": "fixed: status classes, HTTP/CPU latency buckets and CPU job counters",
        })
    }
}

fn percentile(counts: &[u64], total: u64, quantile: f64) -> Value {
    if total == 0 {
        return Value::Null;
    }
    let target = (total as f64 * quantile).ceil() as u64;
    let mut seen = 0u64;
    for (index, count) in counts.iter().enumerate() {
        seen += *count;
        if seen >= target {
            let bound = BOUNDS_US[index];
            return if bound == u64::MAX {
                json!(">5000000")
            } else {
                json!(bound)
            };
        }
    }
    Value::Null
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buckets_and_status_classes_are_bounded() {
        let metrics = HttpMetrics::new();
        metrics.observe(200, 120);
        metrics.observe(200, 300);
        metrics.observe(400, 9_000);
        metrics.observe(503, 40_000);
        metrics.reject_overload();
        let snapshot = metrics.snapshot();
        assert_eq!(snapshot["requests"], 4);
        assert_eq!(snapshot["by_status_class"]["2xx"], 2);
        assert_eq!(snapshot["by_status_class"]["4xx"], 1);
        assert_eq!(snapshot["rejected"]["overload"], 1);
        // 49_420 us across four samples: the median falls in the 500 us bucket.
        assert_eq!(snapshot["latency_us"]["p50"], 500);
        assert_eq!(snapshot["latency_us"]["mean"], 49_420 / 4);
    }

    #[test]
    fn empty_metrics_report_null_percentiles() {
        let metrics = HttpMetrics::new();
        assert_eq!(metrics.snapshot()["latency_us"]["p50"], Value::Null);
    }

    #[test]
    fn c83_cpu_timing_separates_started_cancelled_and_running_jobs() {
        use std::{sync::Arc, time::Duration};
        let metrics = Arc::new(HttpMetrics::new());
        assert_eq!(
            metrics.snapshot()["cpu_timing"]["queue_wait_us"]["p95"],
            Value::Null
        );
        let mut a = metrics.submit_cpu();
        let mut b = metrics.submit_cpu();
        let cancelled = metrics.submit_cpu();
        a.submitted_at = Instant::now() - Duration::from_millis(10);
        a.start();
        b.start();
        let active = metrics.snapshot();
        assert_eq!(active["cpu_timing"]["peak_queued"], 3);
        assert_eq!(active["cpu_timing"]["peak_running"], 2);
        assert_eq!(active["cpu_timing"]["queue_wait_us"]["samples"], 2);
        assert_eq!(active["cpu_timing"]["execution_us"]["samples"], 0);
        assert!(
            active["cpu_timing"]["queue_wait_us"]["p95"]
                .as_u64()
                .unwrap_or(u64::MAX)
                >= 10_000
        );
        drop(cancelled);
        drop(a);
        drop(b);
        let done = metrics.snapshot();
        assert_eq!(done["cpu_jobs"]["completed"], 2);
        assert_eq!(done["cpu_jobs"]["cancelled_before_start"], 1);
        assert_eq!(done["cpu_timing"]["queue_wait_us"]["samples"], 2);
        assert_eq!(done["cpu_timing"]["execution_us"]["samples"], 2);
        assert_eq!(
            done["cpu_timing"]["cancelled_queue_residence_us"]["samples"],
            1
        );
        for key in [
            "queue_wait_us",
            "execution_us",
            "cancelled_queue_residence_us",
        ] {
            let h = &done["cpu_timing"][key];
            let counts = h["bucket_counts"].as_array().unwrap();
            assert_eq!(counts.len(), BOUNDS_US.len());
            assert_eq!(
                counts.iter().map(|n| n.as_u64().unwrap()).sum::<u64>(),
                h["samples"].as_u64().unwrap()
            );
        }
    }
}
