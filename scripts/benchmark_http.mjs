#!/usr/bin/env node
/**
 * Reproducible HTTP benchmark for the ALR /v1/systemone endpoint.
 *
 * Usage:
 *   node scripts/benchmark_http.mjs --url http://127.0.0.1:3000/v1/systemone \
 *     --token "$ALR_API_KEY" --requests 10000 --concurrency 50 --warmup 1000
 *
 * Requires only Node.js 18+ (global fetch). No external dependencies.
 */

const args = new Map();
for (let i = 2; i < process.argv.length; i += 2) {
  const key = process.argv[i];
  const value = process.argv[i + 1];
  if (!key.startsWith('--') || value === undefined) {
    console.error(`Invalid argument: ${key}`);
    process.exit(2);
  }
  args.set(key.slice(2), value);
}

const url = args.get('url') ?? 'http://127.0.0.1:3000/v1/systemone';
const token = args.get('token');
const total = Number(args.get('requests') ?? 10000);
const concurrency = Number(args.get('concurrency') ?? 50);
const warmup = Number(args.get('warmup') ?? 1000);
const jsonPath = args.get('json');

if (!Number.isInteger(total) || total <= 0) throw new Error('--requests must be a positive integer');
if (!Number.isInteger(concurrency) || concurrency <= 0) throw new Error('--concurrency must be a positive integer');
if (!Number.isInteger(warmup) || warmup < 0) throw new Error('--warmup must be a non-negative integer');

const payload = {
  state:
    'Support ticket: my card was charged twice for the same order and the customer is asking for a refund today.',
  questions: {
    urgent: {
      type: 'noul',
      instructions: 'Does the customer express urgency or a risk of escalation?',
    },
    department: {
      type: 'choice',
      instructions: 'Which department owns this ticket?',
      criteria: {
        finance: 'Payment, refund, chargeback or billing issues',
        technical_support: 'Bugs, login failures or crashes',
        sales: 'New plans, pricing or contract questions',
      },
    },
    severity: {
      type: 'score',
      instructions: 'Ticket severity from 0 (low) to 3 (critical)',
      criteria: ['Low', 'Medium', 'High', 'Critical'],
    },
  },
};

const headers = { 'Content-Type': 'application/json' };
if (token) headers.Authorization = `Bearer ${token}`;
const body = JSON.stringify(payload);

function percentile(sorted, p) {
  if (sorted.length === 0) return 0;
  const index = Math.min(sorted.length - 1, Math.ceil((p / 100) * sorted.length) - 1);
  return sorted[Math.max(0, index)];
}

function stats(values) {
  if (values.length === 0) return { count: 0, mean: 0, p50: 0, p95: 0, p99: 0, min: 0, max: 0 };
  const sorted = [...values].sort((a, b) => a - b);
  const sum = sorted.reduce((acc, value) => acc + value, 0);
  return {
    count: sorted.length,
    mean: sum / sorted.length,
    p50: percentile(sorted, 50),
    p95: percentile(sorted, 95),
    p99: percentile(sorted, 99),
    min: sorted[0],
    max: sorted[sorted.length - 1],
  };
}

async function oneRequest() {
  const started = performance.now();
  let status = 0;
  let engineMicros = null;
  try {
    const response = await fetch(url, { method: 'POST', headers, body });
    status = response.status;
    const data = await response.json();
    if (typeof data?.latency_micros === 'number') engineMicros = data.latency_micros;
    if (!response.ok) {
      throw new Error(`HTTP ${status}: ${JSON.stringify(data).slice(0, 200)}`);
    }
  } finally {
    const elapsedMs = performance.now() - started;
    return { elapsedMs, status, engineMicros };
  }
}

async function run(count) {
  const httpMs = [];
  const engineUs = [];
  const statuses = new Map();
  let next = 0;
  let failed = 0;

  async function worker() {
    while (true) {
      const index = next++;
      if (index >= count) return;
      try {
        const result = await oneRequest();
        httpMs.push(result.elapsedMs);
        if (result.engineMicros !== null) engineUs.push(result.engineMicros);
        statuses.set(result.status, (statuses.get(result.status) ?? 0) + 1);
      } catch {
        failed += 1;
        statuses.set(0, (statuses.get(0) ?? 0) + 1);
      }
    }
  }

  const started = performance.now();
  await Promise.all(Array.from({ length: Math.min(concurrency, count) }, () => worker()));
  const wallMs = performance.now() - started;

  return {
    http: stats(httpMs),
    engine: stats(engineUs),
    wall_ms: wallMs,
    requests_per_second: count / (wallMs / 1000),
    failed,
    statuses: Object.fromEntries([...statuses.entries()].sort((a, b) => a[0] - b[0])),
  };
}

console.log(`Warming up: ${warmup} requests (concurrency ${concurrency})`);
if (warmup > 0) await run(warmup);
console.log(`Measuring: ${total} requests (concurrency ${concurrency})`);
const result = await run(total);

const report = {
  url,
  requests: total,
  concurrency,
  warmup,
  node: process.version,
  measured_at: new Date().toISOString(),
  ...result,
};

console.log('\nHTTP end-to-end (localhost)');
console.log(`  requests: ${result.http.count}, failed: ${result.failed}`);
console.log(`  throughput: ${result.requests_per_second.toFixed(1)} req/s`);
console.log(`  mean: ${result.http.mean.toFixed(2)} ms`);
console.log(`  p50: ${result.http.p50.toFixed(2)} ms | p95: ${result.http.p95.toFixed(2)} ms | p99: ${result.http.p99.toFixed(2)} ms`);
console.log(`  status: ${JSON.stringify(result.statuses)}`);
console.log('\nEngine time reported by the API (latency_micros)');
console.log(`  p50: ${result.engine.p50.toFixed(1)} µs | p95: ${result.engine.p95.toFixed(1)} µs | p99: ${result.engine.p99.toFixed(1)} µs`);

if (jsonPath) {
  const { writeFile } = await import('node:fs/promises');
  await writeFile(jsonPath, `${JSON.stringify(report, null, 2)}\n`);
  console.log(`\nJSON written to ${jsonPath}`);
}
