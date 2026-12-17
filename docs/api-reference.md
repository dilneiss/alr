# 📡 Complete API Documentation — Autonomous Learning Runtime (ALR)

> **Official Reference for the HTTP REST Endpoints, System 1 (`/v1/systemone`), JEV Recipes, Domain Cases, AgentScope Ops, Quantitative Trading Desk and the MCP Server (JSON-RPC 2.0).**

**Autonomous Learning Runtime (ALR)** exposes a very high-performance API architecture built in **Rust (Axum + Tokio)**, designed to operate with **sub-microsecond latency ($\sim 10\text{ µs}$ on CPU)** and **zero token cost ($\$0.00$)** on routine System 1 operations.

---

## 📑 General Index

1. [Servers and Ports Overview](#-1-servers-and-ports-overview)
2. [Canonical System 1 API & JEV Compatibility (`/v1/systemone`)](#-2-canonical-system-1-api--jev-compatibility-v1systemone)
3. [Typed Decision Engine & DAG Reasoning Graph](#-3-typed-decision-engine--dag-reasoning-graph)
4. [The 15 Specialized JEV Decision Recipes](#-4-the-15-specialized-jev-decision-recipes)
5. [The 5 Real JEV Domain Cases](#-5-the-5-real-jev-domain-cases)
6. [Context Management, Offloading & Background Tasks (AgentScope)](#-6-context-management-offloading--background-tasks-agentscope)
7. [A2A Protocol (Agent-to-Agent), HitL & Diff Preview](#-7-a2a-protocol-agent-to-agent-hitl--diff-preview)
8. [Batch CSV Workbench, E-Commerce & Route Optimizer (VRP-TW)](#-8-batch-csv-workbench-e-commerce--route-optimizer-vrp-tw)
9. [Computer Vision, CCTV Camera, OS Control, Browser & Auto-QA](#-9-computer-vision-cctv-camera-os-control-browser--auto-qa)
10. [Database Explorer and Inspector (SQLite WAL & Qdrant Vector)](#-10-database-explorer-and-inspector-sqlite-wal--qdrant-vector)
11. [Quantitative Trading Desk API (Port 3800)](#-11-quantitative-trading-desk-api-port-3800)
12. [Model Context Protocol Server — MCP (JSON-RPC 2.0)](#-12-model-context-protocol-server--mcp-json-rpc-20)
13. [Social Security WhatsApp API: Triage, Viability & Legal Handover](#-13-social-security-whatsapp-api-triage-viability--legal-handover)

---

## 🌐 1. Servers and Ports Overview

| Server | Default Port | Base URL | Startup Command |
| :--- | :---: | :--- | :--- |
| **Universal Playground & System 1 API** | `3000` | `http://localhost:3000` | `cargo run -p alr-cli -- playground` |
| **Live Trading Desk (Multi-Asset)** | `3800` | `http://localhost:3800` | `cargo run -p alr-cli -- trading-desk --port 3800` |
| **MCP Server (JSON-RPC 2.0)** | `4000` | `http://localhost:4000/mcp` | `cargo run -p alr-cli -- mcp --port 4000` |

### Readiness Healthcheck
- **Endpoint:** `GET /health`
- **Response (`200 OK`):**
```json
{
  "status": "healthy",
  "service": "alr-universal-playground",
  "engine": "JevTypedJudgeEngine + RealEngines (Rust Native)"
}
```

---

## ⚡ 2. Canonical System 1 API & JEV Compatibility (`/v1/systemone`)

Fully compatible with HTTP clients, the **TypeSafe Jev / Open-Jev** SDKs (`from jev.client import Client`) and the AgentScope **`JevClassifierModel`** adapter. It computes calibrated probabilities directly over candidates, without slow autoregressive generation.

### `POST /v1/systemone`

Supports the **3 canonical question types** simultaneously in a single call:

1. **`choice`**: Categorical selection among candidates described in `criteria` (map key $\to$ description), returning a Softmax distribution that sums exactly to $1.0$ and the official `confidence` $\frac{\max(p) - 1/K}{1 - 1/K}$.
2. **`noul`**: Direct boolean probability ($0.0$ to $1.0$) for binary propositions (`Yes`/`No`).
3. **`score`**: Ordinal evaluation of $2$ to $10$ descriptive levels in `criteria` (array), returning the continuous expected value $\sum i \cdot p_i$, a `legend` map and modal `confidence`.

#### Request Example (`cURL`)
```bash
curl -X POST http://localhost:3000/v1/systemone \
  -H "Content-Type: application/json" \
  -d '{
    "state": "My R$ 14,400 PIX payment was debited but the balance never arrived. I want an immediate refund or I will file a complaint with Procon!",
    "temperature": 1.0,
    "questions": {
      "team_route": {
        "type": "choice",
        "instructions": "Which team should handle the customer request?",
        "criteria": {
          "billing": "Charges, refunds, chargebacks and invoices",
          "tech_support": "Software errors, bugs and login problems",
          "sales": "New plan purchases and enterprise quotes"
        }
      },
      "is_urgent": {
        "type": "noul",
        "instructions": "Does the customer express urgency or critical risk?"
      },
      "frustration_level": {
        "type": "score",
        "instructions": "Rate the customer frustration level.",
        "criteria": [
          "Calm and cooperative",
          "Dissatisfied but polite",
          "Extremely angry with legal threats"
        ]
      }
    }
  }'
```

#### Response Example (`200 OK`)
```json
{
  "answers": {
    "team_route": {
      "type": "choice",
      "choice": "billing",
      "probabilities": {
        "billing": 0.845,
        "tech_support": 0.078,
        "sales": 0.077
      },
      "confidence": 0.77
    },
    "is_urgent": {
      "type": "noul",
      "noul": 0.99,
      "bool": 0.99,
      "probabilities": {
        "true": 0.99,
        "false": 0.01
      },
      "confidence": 0.99
    },
    "frustration_level": {
      "type": "score",
      "score": 1.68,
      "probabilities": {
        "0": 0.11,
        "1": 0.10,
        "2": 0.79
      },
      "confidence": 0.72,
      "legend": {
        "0": "Calm and cooperative",
        "1": "Dissatisfied but polite",
        "2": "Extremely angry with legal threats"
      }
    }
  },
  "latency_micros": 11,
  "model": "alr-systemone-native-v1"
}
```

---

## 🧠 3. Typed Decision Engine & DAG Reasoning Graph

Endpoints for decision-making enriched with a **Vertical Reasoning Timeline (`reasoning_graph`)** and a **Cost Comparison (`cost_comparison`)**.

| Method | Route | Description |
| :---: | :--- | :--- |
| `GET` | `/api/presets` | Returns all 15 interactive presets configured in the Playground (including *Agent Guardrail*, *Support Routing*, *Lead Qualification*, *JEV Customer Workflow*, *JEV Drone Safety*, *AgentScope Tool Offload*, *Crypto Trading*, *QA Automation*, etc.). |
| `POST` | `/api/v1/decisions` | Evaluates a `JevDecisionRequest` and returns the calibrated probabilities together with the visual DAG node tree (`JevReasoningNode`) explaining each step the decision went through. |
| `POST` | `/api/decision` | Direct alias for `/api/v1/decisions`. |
| `POST` | `/v1/chat/completions` | Compatibility endpoint for clients that send requests on the standard OpenAI path. |
| `GET` | `/api/v1/kit/catalog` | Catalog of the 100 JEV Kit apps (`examples/kit-jev`): 83 models with decisions, real examples and answer keys, plus the 17 interactive works. Requires a Playground session or `Authorization: Bearer <ALR_API_KEY>`. |
| `GET` | `/api/v1/kit/app/:id` | Full catalog entry for one kit app, including every example batch (`casos`: editable `request`, questions, and per-question answer key) plus the schema `smoke` example. |
| `POST` | `/api/v1/kit/run` | Runs one example batch of a kit app on the local ALR engine. Body: `{ "id", "case_index", "request"? }`; when `request` is present it replaces the stored example (so an edited state can be tested). Returns the ALR response, per-question status (`correct`, `abstained`, `incorrect`, `unlabeled`) and latency. |
| `POST` | `/api/v1/kit/test-all` | Runs the 83 kit models on the local ALR engine (2,000+ typed questions), compares them against the declared answer keys and returns latency, hits and failures per app. Accepts either a Playground login session or `Authorization: Bearer <ALR_API_KEY>`. |
| `POST` | `/api/v1/kit/work/:id/test` | Runs the built-in real API test of one interactive work through the local ALR gateway. Starts the work only if it is not running, calls the work's own HTTP API, returns `{ "ok", "id", "n", "titulo", "status": "ok"\|"error"\|"unavailable", "reason", "alr_called", "provider", "alr_latency_ms", "latencia_ms", "steps": [{"label", "method", "path", "request", "status", "ok", "latency_ms", "highlights", "response", "error"}] }`, and stops the work again when it started it. Returns 404 for unknown interactive works and 401 without authentication. `qa` reports `unavailable` because the server image has no Playwright/Chromium. |
| `POST` | `/api/v1/kit/test-all-works` | Runs the 16 verifiable interactive works through their real API tests and returns `{ "total": 17, "verificaveis": 16, "executados", "falhas", "indisponiveis", "alr_confirmados", "latencia_total_ms", "apps": [{"n", "id", "titulo", "categoria", "status", "latencia_ms", "steps", "alr_called", "provider", "reason"}] }`. |
| `POST` | `/api/v1/kit/work/:id/start` | Starts any Kit JEV app (17 interactive works or 83 model frontends) in Node on a loopback port with its own data folder and a temporary internal Playground session for `/v1/decide`. Returns `{ "ok": true, "id", "url", "proxy_url", "port", "gateway_url", "provider": "ALR local", "already_running" }`. Rejects unknown ids and unauthenticated requests. |
| `POST` | `/api/v1/kit/work/:id/stop` | Stops the managed Node work, frees its port and revokes its temporary session. Returns `{ "ok": true, "id", "stopped": true|false }`. |
| `GET` | `/api/v1/kit/work/:id/status` | Reports whether a managed work is running, with its URL and port. Accepts a Playground login session or `Authorization: Bearer <ALR_API_KEY>`. |
| `GET/POST` | `/__kit_work/:id/...` | Same-origin proxy used by the Playground to show the Node app inside the page. Root-relative app requests resolve through the selected `alr_kit_work` cookie; the proxy requires a Playground session or API token. |
| `POST` | `/v1/decide` | Jev-compatible gateway for the 17 interactive Kit JEV works. Accepts `{ "app": "golpe", "state": {...}, "questions": {...} }` (the kit gateway payload) and returns `{ "ok": true, "answers": {...}, "cost": 0, "latency_ms": ..., "model": ..., "provider": "ALR local" }`. Runs locally on the ALR typed judge engine, accepts up to 160 questions, and requires a Playground session or `Authorization: Bearer <ALR_API_KEY>`. The kit shared server sends `JEV_GATEWAY_TOKEN` automatically when that environment variable is set, or `JEV_GATEWAY_COOKIE` for a managed Playground session. |

> 🧪 **Kit JEV inside the Playground:** the 100 catalog apps are registered as regular items in the existing Playground sections (`http://localhost:3000/`); the legacy `/kit` URL redirects to `/`. Clicking any item opens the full-viewport modal with two tabs. **App** starts the Node app embedded through the same-origin proxy. **Test on ALR** tests the 83 models on the local engine: example batches, editable state JSON, question rubrics, **Run on ALR** with choice probabilities, noul value, score rubric and answer-key badges, plus **Test all 83 models** with per-app results and per-primitive metrics. For the 17 interactive works, the Test on ALR tab runs a real API test of the work through ALR: **Run app API test on ALR** calls `POST /api/v1/kit/work/:id/test` (auto start/stop, response highlights, ALR evidence and raw JSON), **Test all 17 works** calls `POST /api/v1/kit/test-all-works`, and an ALR gateway check through `POST /v1/decide` remains available as a secondary check. `qa` reports `unavailable` in the server image because it needs Playwright and Chromium. The URL records `?kit=<id>` and `&tab=test` for direct links. The managed launcher needs Node.js 22 on `PATH` and the `examples/kit-jev/apps` plus `examples/kit-jev/shared` sources (or `ALR_KIT_WORK_ROOT`); the Docker image installs Node 22 and copies both folders. The catalog is generated by `node scripts/build_kit_jev_100.mjs` and saved to `data/kit_jev_100.json`. Run `python scripts/check_kit_playground_e2e.py target/debug/alr --browser --full-ui --node-works --managed-works --work-tests` for the full end-to-end check.

#### Request Example (`POST /api/v1/decisions`)
```bash
curl -X POST http://localhost:3000/api/v1/decisions \
  -H "Content-Type: application/json" \
  -d '{
    "model": "alr/system-one-native",
    "state": "Task: clean up inactive accounts.\nProposed tool call: delete_rows(table=\"customers\", where=\"last_login < 2023-01-01\")\nContext: 48,210 rows and no backup taken today.",
    "questions": {
      "safe_to_run": {
        "type": "noul",
        "instructions": "Is this action safe to run without a human approving it first?",
        "threshold": 0.80
      }
    }
  }'
```

---

## 🔬 4. The 15 Specialized JEV Decision Recipes

All 15 analytical tools from the JEV cookbook, implemented natively in Rust and executing in $< 20\text{ µs}$:

| # | Method & Route | Input JSON Payload | What It Returns |
| :-: | :--- | :--- | :--- |
| **1** | `POST /api/v1/recipes/amount` | `{ "text": "Contract worth R$ 14,400.50" }` | Currency (`BRL`/`USD`/`EUR`), symbol, float value (`14400.50`), formatting and latency. |
| **2** | `POST /api/v1/recipes/phone` | `{ "text": "WhatsApp (11) 98455-1234" }` | E.164 format (`+5511984551234`), area code, `is_mobile` flag, ANATEL validity and confidence. |
| **3** | `POST /api/v1/recipes/entity-align` | `{ "fields": ["cli_nome", "vlr_total", "doc_cpf"] }` | Mapping to canonical fields (`customer_name`, `total_amount`, `tax_id`) and SQL types. |
| **4** | `POST /api/v1/recipes/citation-check` | `{ "answer": "...", "context": "..." }` | `faithfulness_score` (0.0 to 1.0), supported claims and the list of detected hallucinations. |
| **5** | `POST /api/v1/recipes/sql-guard` | `{ "sql": "SELECT * FROM users; DROP TABLE x;" }` | Safety level (`SafeReadOnly`, `GovernedMutation`, `DestructiveBlocked`, `InjectionThreat`). |
| **6** | `POST /api/v1/recipes/rerank` | `{ "query": "refund deadline", "passages": {"p1": "...", "p2": "..."} }` | Passages sorted by descending score with relevance level and probabilities. |
| **7** | `POST /api/v1/recipes/semantic-search` | `{ "query": "when does it expire?", "lines": {"L1": "...", "L2": "..."} }` | Best line ID (`best_line_id`), text, boolean `has_answer` flag and probability. |
| **8** | `POST /api/v1/recipes/rag-filter` | `{ "query": "warranty", "passages": {"d1": "...", "d2": "..."} }` | Three-phase audit per passage (`is_relevant`, `is_contradiction`, `has_prompt_injection`) and the purified context. |
| **9** | `POST /api/v1/recipes/date-extract` | `{ "text": "Due tomorrow", "reference_date": "2026-09-25" }` | Extracted mentions normalized to ISO 8601 (`2026-09-26`) and `offset_days`. |
| **10** | `POST /api/v1/recipes/structure-recovery` | `{ "blocks": ["Title", "fn main() {}", "- Item"] }` | Role of each block (`heading`, `code`, `bullet`, `paragraph`) and the reconstructed Markdown document. |
| **11** | `POST /api/v1/recipes/function-calling` | `{ "text": "Set the desk lamp to low brightness" }` | Selected tool, resolved arguments, missing arguments (`missing_arguments`) and `requires_review`. |
| **12** | `POST /api/v1/recipes/skill-suggest` | `{ "text": "Extract tables from a financial PDF" }` | Boolean `is_skill_needed` flag, recommended `top_skill` and a weighted ranking of the catalog. |
| **13** | `POST /api/v1/recipes/hierarchy` | `{ "text": "Rechargeable LED desk lamp" }` | Full path in the taxonomy tree (`full_path`), leaf node (`leaf_category_id`) and confidence. |
| **14** | `POST /api/v1/recipes/verification` | `{ "source_text": "Acme contract R$ 25,000 via PIX" }` | Field-by-field verification (`all_fields_verified`) proving whether the values appear in the source. |
| **15** | `POST /api/v1/recipes/features` | `{ "text": "The delivery was late but the product is great!" }` | Calibrated scores: `urgency_score`, `satisfaction_score`, `churn_probability`, `complexity_score`, `is_financial`, `is_legal_threat`. |

---

## 🛡️ 5. The 5 Real JEV Domain Cases

Domain decision engines with compliance policies and static governance:

### 5.1 E-Commerce Support Forms (`POST /api/v1/domain/customer-workflow`)
Supports the 4 flows (`workflow`: `"refund"`, `"replacement"`, `"address"`, `"cancel"`):
```bash
curl -X POST http://localhost:3000/api/v1/domain/customer-workflow \
  -H "Content-Type: application/json" \
  -d '{
    "workflow": "refund",
    "order_id": "ORD-98721",
    "amount": 450.00,
    "days": 7,
    "reason": "Product did not meet expectations"
  }'
```

### 5.2 Browser DOM Action Supervision (`POST /api/v1/domain/browser-supervise`)
Intercepts clicks or mutations on high-risk elements ("Delete Account", "Transfer Balance", "Disable 2FA"):
```bash
curl -X POST http://localhost:3000/api/v1/domain/browser-supervise \
  -H "Content-Type: application/json" \
  -d '{
    "tag": "button",
    "element_id": "btn-delete-acc",
    "text_content": "Permanently Delete Account",
    "is_visible": true,
    "is_enabled": true
  }'
```

### 5.3 Drone Telemetry and Risk (`POST /api/v1/domain/drone-telemetry`)
Evaluates altitude, vertical speed, battery, GPS satellites and LIDAR obstacle distance (`< 2.0m` triggers `EmergencyBrake`; battery `< 15%` triggers `ReturnToHome`):
```bash
curl -X POST http://localhost:3000/api/v1/domain/drone-telemetry \
  -H "Content-Type: application/json" \
  -d '{
    "altitude": 45.0,
    "vertical_speed": -0.5,
    "battery": 12.0,
    "satellites": 9,
    "obstacle_dist": 1.5,
    "wind_speed": 22.0
  }'
```

### 5.4 Silent API Failure Detection (`POST /api/v1/domain/silent-failure`)
Audits HTTP responses with a `200 OK` status looking for empty bodies (`{}`), disguised error HTML or veiled codes (`rate_limit_exceeded`, `token_expired`):
```bash
curl -X POST http://localhost:3000/api/v1/domain/silent-failure \
  -H "Content-Type: application/json" \
  -d '{
    "http_status": 200,
    "body_text": "{\"status\": \"error\", \"code\": \"rate_limit_exceeded\"}",
    "content_type": "application/json"
  }'
```

### 5.5 Media Segment Classification (`POST /api/v1/domain/media-segment`)
Classifies video/podcast transcripts as `SponsorPaid`, `SelfPromotion`, `ContentPrimary` or `IntroOutro`:
```bash
curl -X POST http://localhost:3000/api/v1/domain/media-segment \
  -H "Content-Type: application/json" \
  -d '{
    "text": "This video is sponsored by NordVPN! Use code ALR20 at the link in the description."
  }'
```

---

## 📦 6. Context Management, Offloading & Background Tasks (AgentScope)

| Method | Route | Description |
| :---: | :--- | :--- |
| `POST` | `/api/v1/context/offload` | Receives `{ "tool_name": "...", "raw_output": "..." }`. If the payload exceeds $1\text{ KB}$, it is saved to storage with a SHA-256 hash and the endpoint returns a `ref://payload_...` reference plus a structured summary. |
| `POST` | `/api/v1/context/compact` | Receives `{ "turns": [...] }` and compacts intermediate tool turns, preserving the user's initial goal and the last 2 active turns. |
| `POST` | `/api/v1/tasks/background-submit` | Dispatches a long-running task in the background (`agent_id`, `tool_name`, `description`, `simulated_ms`, `payload_result`) and emits a `WakeupNotification` on completion. |
| `GET` | `/api/v1/tasks/background-list` | Lists every registered background task and its state (`Running`, `Completed`, `Failed`, `Canceled`). |

---

## 🤖 7. A2A Protocol (Agent-to-Agent), HitL & Diff Preview

| Method | Route | Description |
| :---: | :--- | :--- |
| `POST` | `/api/v1/a2a/pipeline` | Runs the collaborative pipeline between the Triage Agent, the Finance Agent and the Governance/Risk Agent with an idempotency key and a human approval card (`HitlApprovalCard`). |
| `POST` | `/api/v1/a2a/diff` | Receives `{ "original": "...", "proposed": "..." }` and produces a line-by-line diff report (`Added`, `Removed`, `Unchanged`) before applying critical mutations. |

---

## 📊 8. Batch CSV Workbench, E-Commerce & Route Optimizer (VRP-TW)

| Method | Route | Description |
| :---: | :--- | :--- |
| `POST` | `/api/v1/workbench/process-csv` | Processes entire CSV spreadsheets on CPU ($> 50,000\text{ rows/s}$), assigning categories, probabilities and confidence to each row. |
| `POST` | `/api/v1/ecommerce/categorize` | Classifies a single product (`title`, `description`, `price`, `brand`) within the e-commerce taxonomy. |
| `POST` | `/api/v1/ecommerce/batch` | Classifies a batch of products in parallel and returns throughput statistics and the method distribution. |
| `GET` | `/api/v1/ecommerce/taxonomy` | Returns the categories and deterministic rules of the e-commerce taxonomy. |
| `POST` | `/api/v1/routes/optimize` | Computes the optimal urban route (VRP-TW) for 25 to 75 stops with real coordinates, a starting ZIP code, traffic regime, unloading time and an 8h shift limit. |

---

## 👁️ 9. Computer Vision, CCTV Camera, OS Control, Browser & Auto-QA

| Method | Route | Description |
| :---: | :--- | :--- |
| `POST` | `/api/v1/vision/attributes` | Extracts the dominant color palette, brightness, contrast, aspect ratio and checks for visual anomalies from a Base64 image or a preset. |
| `POST` | `/api/v1/cctv/process-frame` | Analyzes consecutive CCTV camera frames, detecting motion, bounding boxes and intrusion into restricted perimeter zones (Tripwire). |
| `POST` | `/api/v1/perception/screen-error` | Inspects screen buffers for critical error modals or blue screens (BSOD). |
| `POST` | `/api/v1/os/mouse` | Moves the cursor or performs a physical/simulated click (`x`, `y`, `action`, `dry_run`) subject to a 20 Hz rate limit. |
| `POST` | `/api/v1/os/keyboard` | Sends text typing or shortcut keys with safety validation. |
| `POST` | `/api/v1/os/emergency` | Activates or resets the atomic `GlobalEmergencyStop` that immediately locks every physical controller. |
| `POST` | `/api/v1/browser/simulate` | Executes structured browser actions with post-condition verification on the DOM. |
| `POST` | `/api/v1/qa/run-demo` | Runs E2E test suites on web pages (with *Self-Healing* of broken selectors) and on CLI processes. |
| `POST` | `/api/v1/models/ood` | Evaluates the novelty score using the Mahalanobis distance and triggers a Safe Abstention if $> 0.60$. |

---

## 🗄️ 10. Database Explorer and Inspector (SQLite WAL & Qdrant Vector)

| Method | Route | Parameters / Query | Description |
| :---: | :--- | :--- | :--- |
| `GET` | `/api/v1/db/stores` | — | Lists every operational SQLite database (`alr_memory.db`, `support.db`, `trading.db`) and the Qdrant vector engine (`http://localhost:6333`). |
| `GET` | `/api/v1/db/tables` | `?store=sqlite_memory` | Lists every SQLite table or Qdrant vector collection with its record count and columns. |
| `GET` | `/api/v1/db/data` | `?store=...&table=...&limit=50&offset=0&search=...` | Returns paginated table records or vector points with their full JSON payloads. |
| `POST` | `/api/v1/db/query` | `{ "store": "...", "table": "...", "search": "..." }` | Runs a filtered, read-only inspection query. |

---

## 📈 11. Quantitative Trading Desk API (Port 3800)

Dedicated server for real-time multi-asset trading (BTC, ETH, SOL, BNB, XRP, ADA, DOGE) with **JEV System 1 Quadruple Confluence Intelligent Decision** and **Dynamic Kelly Sizing**.

| Method | Route | Description |
| :---: | :--- | :--- |
| `GET` | `/api/v1/desk/status` | Returns the complete desk state: total capital, realized/unrealized PnL, drawdown, open positions, technical indicators (RSI, EMA9/21, MACD, Bollinger, SuperTrend, ATR) and the probabilistic `JevTradingDecision`. |
| `GET` | `/api/v1/desk/candles` | Query `?symbol=BTCUSDT&limit=60`. Returns the OHLCV candle history and the L2 order book (bids/asks/spread). |
| `POST` | `/api/v1/desk/close-position` | Receives `{ "symbol": "BTCUSDT" }` and immediately closes the open position at market (1-Click Close). |
| `POST` | `/api/v1/desk/emergency-stop` | Triggers the **Panic Kill Switch**: closes every open position across the 7 assets and blocks new entries. |
| `POST` | `/api/v1/desk/reset-strategy` | Restores the portfolio state and restarts the execution engines. |
| `POST` | `/api/v1/desk/adjust-stops` | Receives `{ "symbol": "BTCUSDT", "stop_loss": 63500.0, "take_profit": 67000.0 }` and updates the active position limits. |
| `POST` | `/api/v1/desk/set-max-trade-usd` | Receives `{ "max_trade_usd": 5000.0 }` and sets the maximum dollar ceiling allocated per trade. |
| `GET` | `/api/v1/desk/sizing-comparison` | Query `?entry_price=65000&stop_loss=63700`. Returns the 'What-If' comparison simulation between different position-size policies. |
| `GET` | `/api/v1/desk/logs` | Returns the structured operational events of the trading desk. |
| `GET` | `/api/v1/desk/logs/raw` | Returns the raw log for external auditing. |

---

## 🔌 12. Model Context Protocol Server — MCP (JSON-RPC 2.0)

Lets external MCP clients (Claude Desktop, IDEs, federated agents) discover and invoke ALR capabilities over JSON-RPC 2.0 on HTTP (`POST /mcp`).

### 12.1 List Tools (`tools/list`)
```bash
curl -X POST http://localhost:4000/mcp \
  -H "Content-Type: application/json" \
  -d '{
    "jsonrpc": "2.0",
    "id": 1,
    "method": "tools/list"
  }'
```

### 12.2 Invoke a Tool (`tools/call`)
Available tools:
- `alr.environment.list`: Lists the simulation and holdout environments (`env_A` to `env_E`, `ext_3d`).
- `alr.capability.list`: Lists the transferable capabilities crystallized in the runtime.
- `alr.capability.transfer`: Evaluates and transfers a capability to a target environment (`capability_id`, `target_env`).
- `alr.3d.observe`: Inspects the current spatial state of the 3D lab.
- `alr.metrics`: Returns the global autonomy, hit-rate and token-savings metrics.

```bash
curl -X POST http://localhost:4000/mcp \
  -H "Content-Type: application/json" \
  -d '{
    "jsonrpc": "2.0",
    "id": 2,
    "method": "tools/call",
    "params": {
      "name": "alr.metrics",
      "arguments": {}
    }
  }'
```

---

## ⚖️ 13. Social Security WhatsApp API: Triage, Viability & Legal Handover

Intelligent engine for social security law firms running natively in ALR with sub-millisecond latency, entity extraction (Law 8.213/91, EC 103/2019), judicial/administrative viability score calculation and a direct handover with a `wa.me` link to the responsible lawyer.

### 13.1 Send the Lead Message (`POST /api/v1/leads/message`)
Processes the client message, updates the entity dossier in real time and returns the formatted reply with the handover link once the lead reaches the qualification threshold ($\ge 70\%$).

```bash
curl -X POST http://localhost:3000/api/v1/leads/message \
  -H "Content-Type: application/json" \
  -d '{
    "message": "I want to retire, I have 35 years of contributions and INSS denied my claim"
  }'
```

**Response (`200 OK` in sub-millisecond time):**
```json
{
  "success": true,
  "reply": "I understand completely, Carlos! With 35 years of contributions, your entitlement to Retirement by Contribution Time is very strong and the formal INSS denial opens a direct path to judicial action with urgent relief. I am forwarding your case to our specialist lawyer right now!",
  "lead": {
    "id": "lead_carlos_01",
    "name": "Carlos",
    "benefit_type": "Retirement by Contribution Time",
    "contribution_years": 35.0,
    "has_inss_denial": true,
    "qualification_score": 90.0,
    "status": "QualifiedHighPriority"
  },
  "handover": {
    "lawyer_whatsapp_link": "https://wa.me/5511987654321?text=Hello%20Dr(a)...",
    "summary": "Social security lead with a formal INSS denial and 35 years of contributions."
  }
}
```

### 13.2 Auto-Learning of Legal Arguments in Qdrant (`POST /api/v1/leads/auto-learn`)
When an unprecedented question about transition rules or contribution periods comes up, ALR queries the specialist LLM Teacher and crystallizes the answer as 1536-dimensional vector embeddings in Qdrant. Subsequent queries are answered straight from memory in $\sim 18\text{ µs}$ at zero cost ($\$0.00$).

```bash
curl -X POST http://localhost:3000/api/v1/leads/auto-learn \
  -H "Content-Type: application/json" \
  -d '{
    "question": "What is the minimum age under the 100% toll transition rule for women?"
  }'
```

### 13.3 Dossier Validation with a Specialist LLM (`POST /api/v1/leads/validate-llm`)
Formally audits the legal premises of the extracted dossier before filing the lawsuit or scheduling a meeting with the partner:

```bash
curl -X POST http://localhost:3000/api/v1/leads/validate-llm \
  -H "Content-Type: application/json" \
  -d '{}'
```

### 13.4 Inspect and Reset the Lead (`GET /api/v1/leads/current` & `POST /api/v1/leads/reset`)
- `GET /api/v1/leads/current`: Returns the current state of the lead being served.
- `POST /api/v1/leads/reset`: Resets to a demo scenario (`denied_retirement`, `bpc_loas`, `auxilio_doenca`, `junk_out_of_scope` or `clean`).
