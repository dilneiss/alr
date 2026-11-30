# JEV Compatibility, Positioning and FAQ

How ALR relates to JEV/TypeSafe AI, what the drop-in API covers, the typed primitives,
the official skill and frequently asked questions.

## How ALR Relates to JEV / TypeSafe AI

JEV (TypeSafe AI) popularized a useful idea: code owns the workflow and the model supplies
typed decisions (`Choice`, `Noul`, `Score`) with probabilities. ALR adopts that interface and
runs the decision engine locally on CPU.

ALR is an independent open-source project. It is **not affiliated with, endorsed by or
certified by TypeSafe AI**, and it is **not a byte-for-byte semantic replica** of JEV Cloud.

### What is wire-compatible

- `POST /v1/systemone` accepts `state`, `questions`, `criteria`, `type`, `instructions` and `temperature`.
- Responses contain `answers` with `choice`, `noul`, `score`, `probabilities` and `confidence`,
  plus `latency_micros` and `model`.
- Bearer authentication and the three primitive names are preserved.
- Clients that only depend on the wire shape can usually switch by changing the base URL.
  Strict schema validators, prompts tuned to JEV semantics and production accuracy thresholds
  must be tested before migration.

### What differs

- ALR's local engine uses deterministic heuristics and calibration rather than JEV's hosted model;
  semantically different answers are expected.
- ALR returns extra fields (`probabilities`, `confidence`, `legend`, `latency_micros`, `model`).
  Tolerant clients ignore them; strict decoders may not.
- ALR adds local endpoints, a Playground, tools, memory and agent loops that JEV Cloud does not provide.
- API authentication defaults to open/local mode when `ALR_API_KEY` is unset.
- The 20 cookbook patterns and 15 recipes are local implementations inspired by public patterns,
  not a guarantee of identical output.

## Kit-JEV results

The repository ships a local run of the 100-app Kit-JEV catalog (`examples/kit-jev`).
Measured on 2026-11-27 with the release build:

| Check | Result |
| :--- | ---: |
| Apps in catalog | 100 (17 interactive works + 83 decision models) |
| Models executed on ALR | **83 / 83** |
| Runtime failures | **0** |
| Typed questions executed | **2,053** |
| Declared answer-key checks | **1,431** |
| Correct | **511** |
| Abstained (`Noul` = 0.5) | **527** |
| Incorrect | **393** |
| Coverage | **63.2%** |
| Accuracy on decided answers | **56.5%** |
| Raw agreement (abstention counted as non-match) | **35.7%** |

This is **agreement with the answer key bundled in the kit**, not a parity score against JEV Cloud.
It shows where the local engine already agrees and where a rule, retrieval context or teacher is
still needed. A `Noul` probability of exactly 0.5 is treated as abstention, not as “yes”; the previous
`702 (49.1%)` figure counted it as true and was affected by non-deterministic `Choice` tie-breaking.
Reproduce it with:

```bash
# Verifies 83/83 models and the minimum question/key thresholds
cargo test -p alr-cli --test kit_jev_100_tests

# Returns the exact counts above as JSON (requires a running Playground)
curl -sS -X POST http://localhost:3000/api/v1/kit/test-all \
  -H "Authorization: Bearer $ALR_API_KEY"
```

### Where Laya / Laya-CoreML fits in

[Laya](https://github.com/mizorewww/laya-coreml) also explores typed decisions, but it targets
Apple Silicon (Core ML / ANE). ALR targets portable CPU execution on Windows, Linux (x86_64 and
ARM64) and macOS, and adds hybrid memory, a governed learning loop and tool automation.

## 🔄 Drop-in Replacement: Swap JEV for ALR in 10 Seconds

If your application only depends on the wire shape of `/v1/systemone`, start by changing the base URL and verify your accuracy thresholds before production:

```diff
- const JEV_API_URL = "https://api.typesafe.ai/v1/systemone";
+ const JEV_API_URL = "http://localhost:3000/v1/systemone";
```

### 1. cURL Call
```bash
curl -X POST http://localhost:3000/v1/systemone \
  -H "Content-Type: application/json" \
  -d '{
    "state": "Ticket: My R$ 1,500 PIX was debited but the balance never arrived in the app!",
    "questions": {
      "department": {
        "type": "choice",
        "instructions": "Which team should receive this ticket?",
        "criteria": {
          "finance": "Payment, PIX, refund or billing issues",
          "technical_support": "Application errors, bugs or crashes",
          "sales": "Contract questions and new plans"
        }
      },
      "urgent": {
        "type": "noul",
        "instructions": "Does the customer show critical urgency or risk of Procon?"
      }
    }
  }'
```

### 2. Python Call (Drop-in with the JEV SDK or `requests`)
```python
import requests

# Replace the JEV URL with the local ALR running on port 3000:
ALR_ENDPOINT = "http://localhost:3000/v1/systemone"

payload = {
    "state": "The customer said: I loved the proposal, but R$ 5,000 is outside my budget right now.",
    "questions": {
        "has_objection": {
            "type": "noul",
            "instructions": "Is the customer raising any objection or resistance?"
        },
        "objection_type": {
            "type": "choice",
            "instructions": "What is the main category of the objection?",
            "criteria": {
                "price_too_high": "Says the price is high or there is no budget",
                "no_time": "Says there is no time right now",
                "ask_partner": "Needs to talk to a partner or the board",
                "none": "No objections"
            }
        }
    }
}

response = requests.post(ALR_ENDPOINT, json=payload).json()
print("Has objection (P):", response["answers"]["has_objection"]["noul"])
print("Objection type:", response["answers"]["objection_type"]["choice"])
print(f"Latency: {response['latency_micros']} µs | Cost: $0.00")
```

### 3. TypeScript / Node.js Call
```typescript
const response = await fetch("http://localhost:3000/v1/systemone", {
  method: "POST",
  headers: { "Content-Type": "application/json" },
  body: JSON.stringify({
    state: "WhatsApp lead: How much is the annual plan for 5 users?",
    questions: {
      intent: {
        type: "choice",
        instructions: "Main intent of the lead",
        criteria: {
          ask_price: "Wants to know prices, pricing table or payment options",
          book_call: "Wants to schedule a demo or meeting",
          support: "Already a customer and needs technical help"
        }
      }
    }
  })
});

const result = await response.json();
console.log("Intent:", result.answers.intent.choice); // "ask_price"
console.log(`Decision in ${result.latency_micros} µs at zero cost!`);
```

---

---

## 🧩 The 3 Primitives and the 20 JEV Cookbooks Native in ALR

ALR replicates the 3 fundamental JEV primitives with mathematical fidelity and extends them:

| Primitive | What It Returns | When to Use | Example in ALR |
| :--- | :--- | :--- | :--- |
| **`Choice`** | Winning candidate + Softmax distribution + `confidence` | When one exclusive option must be chosen among competing alternatives | Ticket routing, tool selection, purchase intent |
| **`Noul`** | Boolean probability $P(\text{yes})$ from $0.0$ to $1.0$ | For yes/no conditions (urgency, risk, trigger, fraud) | Threat detection, urgency checks, guardrails |
| **`Score`** | Continuous value weighted by level probabilities | For intensity on an ordered ordinal scale (0 to $N$) | Customer satisfaction, churn risk, priority |

Beyond the primitives, ALR ships the complete implementation of all **20 official TypeSafe JEV Cookbooks** plus the **Smart Home Demo** in Rust, Python, TypeScript and cURL:

| # | Official Cookbook | Primitive / Pattern | Full Guide & Code |
|---|---|---|---|
| 01 | **Consistency Noul** | `Noul` + Self-Consistency | [`docs/cookbooks-reference.md#01-consistency-noul`](cookbooks-reference.md#01-consistency-noul) |
| 02 | **Consistency Choice** | `Choice` + Moderation | [`docs/cookbooks-reference.md#02-consistency-choice`](cookbooks-reference.md#02-consistency-choice) |
| 03 | **Parallel Questions** | Heterogeneous Batching | [`docs/cookbooks-reference.md#03-parallel-questions`](cookbooks-reference.md#03-parallel-questions) |
| 04 | **Reranking** | `Score` + BM25 | [`docs/cookbooks-reference.md#04-reranking`](cookbooks-reference.md#04-reranking) |
| 05 | **Semantic Find** | `Choice` + `Noul` | [`docs/cookbooks-reference.md#05-semantic-find`](cookbooks-reference.md#05-semantic-find) |
| 06 | **Autoformat** | Structural `Choice` | [`docs/cookbooks-reference.md#06-autoformat`](cookbooks-reference.md#06-autoformat) |
| 07 | **Function Calling** | `Choice` + `Noul` | [`docs/cookbooks-reference.md#07-function-calling`](cookbooks-reference.md#07-function-calling) |
| 08 | **Skill Suggestion** | Turn-by-turn `Choice` | [`docs/cookbooks-reference.md#08-skill-suggestion`](cookbooks-reference.md#08-skill-suggestion) |
| 09 | **Entity Alignment** | `Score` + `Noul` | [`docs/cookbooks-reference.md#09-entity-alignment`](cookbooks-reference.md#09-entity-alignment) |
| 10 | **Classifying RAG Passages** | `Noul` + `Score` | [`docs/cookbooks-reference.md#10-classifying-rag-passages`](cookbooks-reference.md#10-classifying-rag-passages) |
| 11 | **Citation Check** | Fidelity `Noul` | [`docs/cookbooks-reference.md#11-citation-check`](cookbooks-reference.md#11-citation-check) |
| 12 | **LLM Guardrails** | Multi-threat `Noul` | [`docs/cookbooks-reference.md#12-llm-guardrails`](cookbooks-reference.md#12-llm-guardrails) |
| 13 | **SDE Cascade** | Two-stage cascade | [`docs/cookbooks-reference.md#13-sde-cascade`](cookbooks-reference.md#13-sde-cascade) |
| 14 | **Date Extraction** | `Choice` + normalization | [`docs/cookbooks-reference.md#14-date-extraction`](cookbooks-reference.md#14-date-extraction) |
| 15 | **Pre-parsed Value Extraction** | Span selection | [`docs/cookbooks-reference.md#15-pre-parsed-value-extraction`](cookbooks-reference.md#15-pre-parsed-value-extraction) |
| 16 | **Hierarchical Classification** | Tree beam search | [`docs/cookbooks-reference.md#16-hierarchical-classification`](cookbooks-reference.md#16-hierarchical-classification) |
| 17 | **Autoresearch Feature Discovery** | Composite `Score` | [`docs/cookbooks-reference.md#17-autoresearch-feature-discovery`](cookbooks-reference.md#17-autoresearch-feature-discovery) |
| 18 | **Classification Using Confidence** | Confidence gate | [`docs/cookbooks-reference.md#18-classification-using-confidence`](cookbooks-reference.md#18-classification-using-confidence) |
| 19 | **Speculative Fan-out** | Speculative questions | [`docs/cookbooks-reference.md#19-speculative-fan-out`](cookbooks-reference.md#19-speculative-fan-out) |
| 20 | **Intent Routing** | Multi-branch router | [`docs/cookbooks-reference.md#20-intent-routing`](cookbooks-reference.md#20-intent-routing) |
| 21 | **Smart Home Assistant Demo** | Home assistant | [`docs/cookbooks-reference.md#21-smart-home-assistant-demo`](cookbooks-reference.md#21-smart-home-assistant-demo) |

---

---

## 🧠 Official Skill: ALR System 1 (TypeSafe JEV Engine & Decision Primitives)

ALR ships the official **`alr-systemone`** skill ([`skills/alr-systemone/SKILL.md`](../skills/alr-systemone/SKILL.md)), which encapsulates the entire JEV / TypeSafe AI paradigm in an improved form, allowing autonomous agents and developers to use AI decisions as **native programming primitives**:

```
Code owns the workflow; the model supplies programmable common sense where ordinary code needs semantic understanding.
```

The primitives, the 20 Cookbooks and consumption examples are documented in a single source in this README — this index takes you straight to the content, with no repetition:

| Content | Where it is |
| :--- | :--- |
| **The 3 primitives** (`Choice`, `Noul`, `Score`) with usage table and links to the 20 Cookbooks | [🧩 The 3 Primitives and the 20 Cookbooks](#-the-3-primitives-and-the-20-jev-cookbooks-native-in-alr) |
| **Consumption via cURL, Python and TypeScript** (JEV drop-in) | [🔄 Drop-in Replacement](#-drop-in-replacement-swap-jev-for-alr-in-10-seconds) |
| **Integration with the official JEV SDK** (Python `Client`) | [🔑 Playground Password, API Token and JEV-Compatible Integration](installation.md#-2-playground-password-api-token-and-jev-compatible-integration) |
| **Complete Cookbooks** (code in 4 languages + Smart Home Demo) | [`docs/cookbooks-reference.md`](cookbooks-reference.md) |
| **Complete API reference** (`/v1/systemone`, recipes, domains, MCP) | [`docs/api-reference.md`](api-reference.md) |

> For AI agents: the official skill [`skills/alr-systemone/SKILL.md`](../skills/alr-systemone/SKILL.md) contains the design guide, the 15 recipes, the 5 domain cases and the primitive composition rules.

---

---

## ❓ FAQ: Migrating from JEV to ALR

### 1. Is ALR free to use?
ALR is free, open-source software licensed under the [MIT License](../LICENSE). Local decisions have no per-call or
per-token fee. You still pay for your hardware, electricity and operations, and any optional cloud
teacher is billed by its provider.

### 2. Is ALR compatible with JEV's input and output payloads (`/v1/systemone`)?
At the **wire-format level, mostly yes**. The endpoint accepts `state`, `questions`
(`type: "choice" | "noul" | "score"`, `instructions`, `criteria`) and `temperature`, and returns
`answers` with `choice`, `noul`, `score`, `confidence`, `probabilities`, plus `latency_micros` and
`model`. ALR returns extra fields and is not a semantic replica of JEV. Clients that only depend on
the wire shape can usually switch; strict decoders and accuracy thresholds should be tested.
Kit-JEV agreement is 56.5% on 904 decided answer-key checks, with 63.2% coverage (527 abstentions); see [Kit-JEV results](#kit-jev-results).

### 3. Do I need a dedicated graphics card (GPU / VRAM) to run ALR?
**No.** ALR is written in native Rust with CPU SIMD optimizations. It runs on ordinary x86_64 or
ARM64 CPUs. The internal rule/Q-table benchmark measured **2.0 µs p50** per decision; a full
local HTTP request to `/v1/systemone` was **0.35 ms p50** at concurrency 1 and **10.03 ms p50** at
concurrency 50. See [reproducible benchmarks](benchmarks.md).

### 4. How much faster is ALR than JEV?
No controlled comparison is published here. JEV Cloud adds network transmission and provider
inference to every call, while ALR evaluates structured decisions in-process. That architecture can
be much faster on a local path, but it is not a universal multiplier: compare ALR HTTP end-to-end
with JEV HTTP end-to-end, or ALR engine time with remote inference time. The measured local numbers
and commands are in [reproducible benchmarks](benchmarks.md).

### 5. What happens if I need to calibrate or teach ALR in a new domain?
ALR has native support for the **Teacher Oracle Bridge**. You can point `ALR_TEACHER_URL` to a
larger LLM. When an unseen question or one below the confidence threshold is received, the teacher
answers once; ALR validates the answer and can crystallize the result into local memory. **Repeated
validated cases can then run locally; novel or low-confidence cases still escalate.** There is no
guarantee that every future execution avoids the teacher.

### 6. How does ALR compare with Kit-JEV and Laya?
* **Kit-JEV**: ALR executes all 83 Kit-JEV decision models in the local catalog. The bundled test
  runs 2,053 typed questions and compares 1,431 declared answer-key checks: 511 correct, 527
  abstentions and 393 incorrect, i.e. 56.5% accuracy over 63.2% coverage. This is agreement with the
  kit's key, not parity with JEV Cloud. Run
  `cargo test -p alr-cli --test kit_jev_100_tests`.
* **Laya / Laya-CoreML**: Laya targets the Apple Silicon ecosystem (macOS with Neural Engine) and
  runs in Python. ALR targets portable CPU execution on Windows, Linux and macOS, with hybrid
  memory, a governed learning loop and tool automation.

### 7. Where can I find the documentation for all 20 JEV Cookbooks?
The complete guide with code examples in Python, TypeScript, cURL and Rust is available in
[`cookbooks-reference.md`](cookbooks-reference.md) and in the skill
[`skills/alr-systemone/SKILL.md`](../skills/alr-systemone/SKILL.md).

---
