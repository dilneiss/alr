<div align="center">
  <img src="static/alr-logo.webp" width="144" alt="ALR logo" />
  <h1>ALR · Autonomous Learning Runtime</h1>
  <h3>Learn once. Decide locally.</h3>
  <p>Give your app a local decision engine for routing tickets, checking claims and scoring risk.<br />
  Run it on a CPU, inspect the evidence and reuse what your team has verified.</p>
  <p>
    <a href="https://github.com/dilneiss/alr/actions/workflows/ci.yml"><img alt="CI and release pipeline" src="https://github.com/dilneiss/alr/actions/workflows/ci.yml/badge.svg" /></a>
    <a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/badge/license-MIT-22863a" /></a>
    <a href="https://github.com/dilneiss/alr"><img alt="GitHub stars" src="https://img.shields.io/github/stars/dilneiss/alr?style=social" /></a>
  </p>
  <p><a href="#quick-start"><strong>Try it locally</strong></a> · <a href="#how-it-works">How it works</a> · <a href="#learning-lab">Learning Lab</a> · <a href="#integrations">Integrations</a> · <a href="docs/decisions/api-reference.md">API reference</a> · <a href="docs/wiki/README.md">Project wiki</a></p>
</div>

<p align="center">
  <a href="docs/playground.md"><img src="static/alr-playground-tour.gif" width="100%" alt="ALR Playground tour showing support routing, lead scoring, decisions with citations and local training in Learning Lab" /></a>
  <br />
  <strong>24 seconds in the Playground</strong> · <a href="docs/playground.md">Run it locally</a> · <a href="static/alr-playground-tour.gif">View full size</a>
</p>

## Quick start

**“I was charged twice.”** Which team should handle the ticket? Did both charges settle? How urgent is it?

Try all three questions and a refund threshold check in one request. The [sample ticket](examples/decisions/support_refund_escalation.json) includes a payment record and a refund policy. You can run it without an API key, GPU, model download or running server.

### 1. Install the CLI

Install [Git](https://git-scm.com/downloads) and [stable Rust with Cargo](https://rustup.rs/). On Windows, follow the Rust installer’s prompts for the C++ build tools.

```sh
git clone --depth 1 https://github.com/dilneiss/alr.git
cd alr
cargo install --locked --path crates/alr-cli --bin alr --no-default-features --debug
```

The first build downloads dependencies and can take a few minutes. This installs a development build for exploring the examples. Omit `--debug` for an optimized build.

### 2. Run your first decision

From the repository root, run this in PowerShell or a Unix shell.

```sh
alr decisions --input examples/decisions/support_refund_escalation.json
```

<details>
<summary>Shell can’t find the <code>alr</code> command?</summary>

Restart your terminal and check that Cargo’s bin directory is on your PATH (`$HOME/.cargo/bin` or `%USERPROFILE%\.cargo\bin`). You can also run the example directly from the repository.

```sh
cargo run --locked -p alr-cli --no-default-features --bin alr -- decisions --input examples/decisions/support_refund_escalation.json
```

</details>

### 3. Read the result

Look under `answers` in the JSON output. Here’s what the local CLI returned for this ticket.

| Question | Type | Result |
| --- | --- | --- |
| Which queue should handle this? | `Choice` | `transaction_charged_twice` |
| Did two payments settle for the same reference? | `Noul` | `TRUE` |
| Was the charge at most USD 500? | `Noul` | `UNKNOWN` · abstained |
| How urgent is it? | `Score` | `1.968` · level 2 on a 0–3 scale |

Open `answers.duplicate_settled.citations` to see the ledger entry. It lists two charges of USD 149 just 42 seconds apart.

**Why did the threshold check return `UNKNOWN`?** The engine recognized the duplicate but didn’t resolve the numeric comparison from that text. Keep the amount check in application code or send it to a reviewer. The response includes `action_authorized: false`. Your app controls whether a refund happens.

## How it works

1. **Provide the evidence.** Send a subject, such as a ticket or vendor, with records from your own systems. ALR checks for duplicate, expired and out-of-scope records.
2. **Ask named questions.** Choose among options with `Choice`, test a claim with `Noul`, or rate it on an ordered scale with `Score`. Up to 100 questions can share the same evidence in one request.
3. **Use the answer and its status.** Inspect citations, confidence and reasons for abstaining. A `Noul` answer can distinguish false, unknown and conflicting evidence.

**Try an expired certificate** to see why the status matters.

```sh
alr decisions --input examples/decisions/stale_compliance_certificate.json
```

The result is `UNKNOWN` with status `stale_evidence`. Your app can ask for a current certificate before making a decision.

Explore [Pix fraud triage in Portuguese](examples/decisions/pt_br_pix_fraud_triage.json), [incident severity](examples/decisions/cloud_sla_incident_severity.json) or [all sample requests](examples/decisions/). To try your own case, copy a sample and replace the subject, evidence and questions. Keep the evidence’s `subject_id` aligned with the subject’s `id`.

## Learning Lab

The CLI example evaluates one request. To teach ALR a recurring task, open the [Playground](docs/playground.md) and select **Learning Lab**.

Start with a baseline, add a reviewed example and train a candidate locally. Test it on cases it hasn’t seen, including inputs outside its training categories. Compare the results before promoting it for use by your application.

[Explore the learning demo](crates/alr-cli/examples/v6_flagship_demo.rs) · [Installation and credentials](docs/installation.md) · [Runtime operations](docs/operations.md)

## Integrations

| I want to… | Start here |
| --- | --- |
| Evaluate a JSON file in a script | [CLI examples](examples/decisions/) · `alr decisions --input <file>` |
| Call ALR from a backend | [HTTP API](docs/decisions/api-reference.md) · `POST /v1/decisions` · [OpenAPI](docs/decisions/openapi.yaml) |
| Give an agent a decision tool | [MCP](docs/decisions/README.md) · `alr.decisions.evaluate` |
| Connect an existing System One client | [Compatibility guide](docs/compatibility.md) · `POST /v1/systemone` |
| Deploy a headless server | [Production runtime](docs/production-runtime.md) · [Security](docs/decisions/security.md) |

**Client examples** · [Python](examples/integrations/python/client.py) · [TypeScript](examples/integrations/typescript/client.ts) · [PHP](examples/integrations/php/client.php) · [Rust](examples/integrations/rust/client.rs) · [curl](examples/integrations/curl/requests.sh)

## Reproducible benchmarks

The [recorded V6 learning demo](data/audit/v6/v6-flagship-demo.json) shows what changed after training. These figures apply to that small routing demo only.

| Stage | Recorded result |
| --- | --- |
| Cold start | Abstained on the unfamiliar input |
| Local training | 5.96 ms |
| After restart | 2 skills reloaded |
| Repeat request | Matched `card_fraud_freeze` · 64 µs median latency |
| Unrelated input | Rejected |

Start with the [benchmark guide](docs/benchmarks.md) and [evaluation reports](docs/reports/). For your own workload, measure accuracy alongside the share of questions ALR answers and review the cases it gets wrong with high confidence. The JEV endpoint supports the same request format. Compare both engines on the same held-out cases to assess accuracy.

## Help improve ALR

**Found ALR useful?** Click **Star** at the top of [this repository](https://github.com/dilneiss/alr) to help other developers discover it.

A small example that exposes a wrong answer is especially useful. [Open an issue](https://github.com/dilneiss/alr/issues/new) with a sanitized request, the expected answer and the actual output. Remove credentials and customer data first.

[MIT license](LICENSE) · [Dataset licenses](data/datasets/manifests/) · [Back to quick start](#quick-start)
