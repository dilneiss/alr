<div align="center">
  <img src="static/alr-logo.webp" alt="Autonomous Learning Runtime (ALR) Logo" width="180" />
  <h1>Autonomous Learning Runtime (ALR)</h1>
  <h3>⚡ The Free, Local and Open Source Alternative to JEV / TypeSafe AI</h3>
  <p><strong>Native typed-decision engine (System 1) in Rust: <code>Choice</code>, <code>Noul</code> and <code>Score</code> with 100% local CPU, microsecond latency (~12 µs), $0.00 token cost and drop-in compatibility with the <code>/v1/systemone</code> API</strong></p>
</div>

[![JEV Alternative](https://img.shields.io/badge/JEV%20Alternative-100%25%20Free%20%26%20Open%20Source-brightgreen.svg)]()
[![Cost](https://img.shields.io/badge/Cost-%240.00%20Zero%20Tokens-success.svg)]()
[![Latency](https://img.shields.io/badge/Latency-12%20%C2%B5s%20%28Local%20CPU%29-blueviolet.svg)]()
[![Drop-in API](https://img.shields.io/badge/API-%2Fv1%2Fsystemone%20%28JEV%20Drop--in%29-00d2ff.svg)](docs/api-reference.md)
[![JEV Cookbooks](https://img.shields.io/badge/JEV%20Cookbooks-20%2F20%20Native-orange.svg)](docs/cookbooks-reference.md)
[![Hardware](https://img.shields.io/badge/Hardware-100%25%20CPU%20%28No%20GPU%29-ff69b4.svg)]()
[![Linux ARM64](https://img.shields.io/badge/Linux%20ARM64-Fully%20Compatible%20%7C%20NEON-success.svg)]()
[![Rust](https://img.shields.io/badge/Rust-1.80%2B%20%7C%201.98.1-blue.svg)](https://www.rust-lang.org)
[![License](https://img.shields.io/badge/License-MIT%2FApache--2.0-green.svg)](LICENSE)
[![Tests](https://img.shields.io/badge/Tests-523%2F523%20Passing%20%28103%20Suites%29-brightgreen.svg)]()
[![Autonomy Rate](https://img.shields.io/badge/Local%20Autonomy-98.8%25-orange.svg)]()
[![Loop Evasion](https://img.shields.io/badge/Loop%20Evasion-Active-brightgreen.svg)](docs/training-new-tasks.md)
[![Release Status](https://img.shields.io/badge/Release%20Certification-Certified%20with%20Limitations-yellow.svg)](docs/final-certification-report.md)
[![Docker Qdrant](https://img.shields.io/badge/Qdrant-v1.12.1-red.svg)](https://qdrant.tech)
[![API Documentation](https://img.shields.io/badge/API%20Reference-%2Fv1%2Fsystemone%20%7C%20REST%20%7C%20MCP-00d2ff.svg)](docs/api-reference.md)

> 💡 **Looking for a free, local-first alternative to JEV Cloud (TypeSafe AI / System 1)?**  
> **ALR (Autonomous Learning Runtime)** is a typed-decision engine that runs on your own CPU, removing per-token charges for local decisions ($0.00) and avoiding a network round-trip for them. Engine time is microseconds; a full local HTTP request is milliseconds (see the reproducible benchmarks below). It implements the canonical `/v1/systemone` protocol, supports the 3 fundamental primitives (`Choice`, `Noul`, `Score`), all **20 official JEV Cookbooks**, and ships an **interactive Playground**. Cloud LLM teachers are optional and, when configured, are billed by their provider.
>
> **"The LLM can teach the agent, but it does not need to control the agent permanently."**
> *A local-first runtime for autonomous learning, typed decisions, hybrid memory, planning, tools and skill reuse.*

<p align="center">
  <img src="static/playground-demo.gif" alt="ALR Playground demo: decision console, recipes, games, database explorer and route optimizer" width="900">
  <br/>
  <sub><b>ALR Playground</b> — typed decisions, games, databases and route optimization in one local UI.</sub>
</p>

---

## ⚡ Quick Start: Bring the API Up in One Command


> 🔑 **The ALR API behaves exactly like the JEV API (`/v1/systemone`):**
> It consumes the same input schema (`state`, `questions`, `criteria`), provides the same typed primitives (`Choice`, `Noul`, `Score`) with calibrated probabilities, and accepts the same authentication header. **Just create your authentication token (optional via `ALR_API_KEY`), point the base URL to `http://localhost:3000` and the integration is ready!**

### 🚀 1. Start the ALR API in One Command

```bash
# Option A: Via Docker Compose (Multi-Arch x86_64 and ARM64 / Raspberry Pi / Graviton out of the box):
docker compose up -d

# Option B: Native Cargo (Windows, Linux, macOS):
cargo run --release -p alr-cli -- playground --port 3000

# Option C: Automated script on Linux & Linux ARM (installs tools, builds and asks [s/N] before enabling systemd autostart):
bash scripts/install-linux.sh
```
**Qdrant (vector semantic memory) — part of the full ALR stack:**
```bash
docker compose up -d qdrant            # or docker compose up -d --build to start ALR + Qdrant
curl -fsS http://localhost:6333/readyz # must return: healthz check passed
export QDRANT_URL=http://localhost:6333
```

*The API will be immediately available at `http://localhost:3000/v1/systemone`. The Playground UI at `http://localhost:3000` requires the `.env` password (login screen); if `ALR_PLAYGROUND_PASSWORD` is missing, the server generates a random password at boot and prints it once in the terminal.*

---

### 🔑 2. Playground Password, API Token and JEV-Compatible Integration

ALR loads credentials from the `.env` file at the repository root (already ignored by Git). No secret is hardcoded in code or documentation — generate your own:

```bash
# Generate a random Playground password and a random API token
printf 'ALR_PLAYGROUND_PASSWORD=%s\nALR_API_KEY=%s\n' \
  "$(openssl rand -hex 24)" "$(openssl rand -hex 32)" >> .env
```

* **Web Playground (password required):** open `http://localhost:3000/login` and enter `ALR_PLAYGROUND_PASSWORD`. Without this variable, the server generates a random password at boot and prints it in the terminal (set it in `.env` to keep the same password across restarts).
* **API clients:** the `Authorization: Bearer <ALR_API_KEY>` header unlocks both the API and the Playground without going through the login screen.
* **Open / Local Mode (API default):** if no key is defined in the environment, the API accepts requests with any token sent by the JEV SDK (or no token), allowing immediate integration and testing in development. The Web Playground remains protected by its password.
* **Protected Mode (Production):** to protect the API endpoint in production, set the `ALR_API_KEY` variable in `.env` (or in the environment):
  ```bash
  export ALR_API_KEY="<generated_random_token>"
  ```
  ALR automatically validates the `Authorization: Bearer <generated_random_token>` header, returning `401 Unauthorized` if the token is missing or incorrect.

#### Direct Integration with the Official JEV SDK (Python)
```python
from jev.client import Client

# Point the official JEV client directly to your local ALR runtime:
client = Client(
    api_key="<generated_random_token>",  # use the ALR_API_KEY generated in .env
    base_url="http://localhost:3000"
)

# Normal call with the 3 primitives at $0.00 cost and microsecond latency (~12 µs):
decision = client.decide(
    state="Customer: I would like to split the plan price into up to 6 credit card installments.",
    questions={
        "wants_installments": {
            "type": "noul",
            "instructions": "Is the customer asking for payment installments?"
        },
        "payment_method": {
            "type": "choice",
            "instructions": "Which payment method was chosen?",
            "criteria": {
                "card": "Credit card",
                "pix": "Pix",
                "bank_slip": "Bank slip"
            }
        }
    }
)

print("Wants installments (Noul P):", decision.answers["wants_installments"].noul)
print("Payment method (Choice):", decision.answers["payment_method"].choice)
```

---

### 🔄 3. Updating (Manual and Automatic)

Updating is idempotent: it preserves SQLite databases, `.env` and untracked files.

```bash
# Manual (Linux/macOS): sync, rebuild and restart the service
git pull origin main && cargo build --release -p alr-cli && systemctl --user restart alr

# Manual (Docker): rebuild the image and recreate the containers
git pull origin main && docker compose up -d --build
```

To automate (once a day at 04:00), use the ready-made prompts: [🔄 2. Update ALR Manually Now](#-2-update-alr-manually-now) and [⏰ 3. Configure Daily Auto-Update](#-3-configure-daily-auto-update-optional-once-a-day).

---
## 📊 Reproducible Benchmarks (Run Them Yourself)

These numbers were measured on the development host (Windows, release build) on 2026-11-27. They are a reproducibility baseline, not a universal guarantee: CPU, build profile and payload size change the result.

| What is measured | Command | Observed in this run |
| :--- | :--- | :--- |
| Internal typed-decision loop | `cargo run --release -p alr-cli -- benchmark-vlm --iterations 1000` | **2.1 µs** per local decision |
| `/v1/systemone` engine time (reported field) | `curl` + `latency_micros` | **11–26 µs** |
| Full HTTP request on localhost (JSON parsing, routing, auth, response) | 20 sequential `curl` requests to `/v1/systemone` | **p50 1.76 ms**, p95 1.99 ms |
| Vector retrieval (mock store, 384d, 30 docs) | `cargo run --release -p alr-cli -- qdrant-benchmark --dimensions 384 --mock` | Hit@1 **91.7%**, Hit@3 **100%**, MRR **0.944**, p50 **161 µs** |
| Contract and regression tests | `cargo test --workspace` | Run locally to see the current pass count |

> ⚠️ **Do not compare internal engine time with an HTTP round-trip.** The 2–26 µs numbers are in-process inference on the Rust engine. A real client request also pays JSON serialization, HTTP, authentication and OS scheduling: on localhost that was ~1.8 ms in the run above. When comparing with a cloud API, compare **ALR HTTP end-to-end** with **cloud HTTP end-to-end**, or **ALR engine time** with **remote model inference time** — never one with the other.

---

## 🧠 When You Still Need an LLM

The local System 1 engine is fast for **structured, repeated or well-specified decisions**. It is not a general reasoner and does not replace an LLM for open-ended work. An LLM (the Teacher Oracle) is still the right tool when:

- the intent, policy or entity is **new** (cold start) or the state is out of distribution;
- local confidence is **below the configured threshold**, or local candidates conflict;
- the task requires **multi-step planning, open-ended writing, code generation or broad world knowledge**;
- a new domain, language or UI needs an initial **semantic calibration**;
- a local rule exists but the incoming phrasing is genuinely ambiguous.

In the default local-only mode those cases return a best-effort local answer, a low-confidence result or an explicit escalation — they do **not** silently call a cloud provider. Cloud/teacher calls happen only when you configure `LLM_BASE_URL`/`LLM_API_KEY` (or `ALR_TEACHER_URL`) and the local confidence gate falls through.

---

## 🤖 Automated Installation: One Prompt (Optional Service and Auto-Update)

> ⚡ **Automated Installation (optional service and auto-update):**
> Copy the text block below and send it to your AI agent (**Oh My Pi, Claude Code, Cursor, Windsurf, Roo, etc.**). It will clone the repository, compile the release binary, start Docker + Qdrant, generate random credentials in `.env`, run a real test against `/v1/systemone`, and show the report. **Service autostart and daily auto-update are opt-in:** the agent must ask you first and must not enable them by default.

```text
You are the engineer responsible for installing ALR (Autonomous Learning Runtime) on this machine. First discover the environment and install the runtime: clone the repository, compile the optimized release binary, start Docker + Qdrant, generate a random Playground password and API token in .env, run a real typed-decision test (Choice, Noul, Score) through the API, and display a detailed final report with metrics. Steps 5 and 6 are OPTIONAL and require explicit user approval before changing system startup or scheduling updates.

Follow these 8 steps:

1. ENVIRONMENT DETECTION AND CLONE:
   - Identify the operating system (Windows, Linux or macOS) and the CPU architecture (x86_64 or ARM64/aarch64).
   - If you are already inside the ALR directory, use the current folder. Otherwise, clone https://github.com/dilneiss/alr.git and enter the folder.

2. DEPENDENCY CHECK AND RELEASE BUILD:
   - Check the required tools: git, curl, build-essential (gcc/clang) and the Rust compiler (rustc/cargo 1.80+). If Rust is missing, install it with `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y` and load the environment (`source "$HOME/.cargo/env"`).
   - On Linux ARM machines or low-memory devices (<= 4GB RAM), check for swap (create a temporary 2GB swapfile if missing) and build with `cargo build --release -p alr-cli -j 2`.
   - On standard / powerful machines: build with `cargo build --release -p alr-cli`.
   - Confirm the binary exists at `./target/release/alr` (or `./target/release/alr.exe` on Windows).

3. SERVICE INFRASTRUCTURE (DOCKER + QDRANT):
   - ALR uses local SQLite for state/audit and Qdrant (http://localhost:6333) for vector semantic memory. Start Qdrant before starting the service.
   - Check `docker --version` and `docker compose version`. On Linux, if missing, install Docker Engine + the Compose plugin from the official repository and enable the service (`sudo systemctl enable --now docker`); on macOS/Windows, install Docker Desktop and confirm the daemon is running (`docker info`).
   - From the repository root, run `docker compose up -d qdrant` (or `docker compose up -d --build` to start ALR + Qdrant together).
   - Wait for readiness with polling for up to 60s: `curl -fsS http://localhost:6333/readyz` must return `healthz check passed`. Confirm with `docker compose ps` that the container is `running`/`healthy`.
   - Set `QDRANT_URL=http://localhost:6333` in the ALR service environment and keep the `qdrant_storage` volume (vector persistence).
   - If the machine cannot run Docker, note in the report that Qdrant semantic memory will be unavailable; SQLite and the decision engine keep working.

4. RANDOM CREDENTIALS IN THE .env FILE (NOTHING HARDCODED):
   - Generate a random PASSWORD for the Web Playground and a random TOKEN for the API, unique to this machine: `openssl rand -hex 24` for the password and `openssl rand -hex 32` for the token (or `python3 -c "import secrets; print(secrets.token_urlsafe(32))"`). NEVER reuse example values from this documentation, NEVER write credentials into source code and NEVER commit the .env file (it is already in .gitignore).
   - Create/update the `.env` file at the repository root with the two lines:
     ALR_PLAYGROUND_PASSWORD=<generated_random_password>
     ALR_API_KEY=<generated_random_token>
   - The password protects the Playground web interface (login at http://localhost:3000/login); the token protects the `/v1/systemone` API via `Authorization: Bearer <ALR_API_KEY>`.
   - Never print the credential values in the final report; only confirm that the variables exist in .env.

5. OPTIONAL — SERVICE AUTOSTART (ASK THE USER FIRST):
   - Only do this step if the user explicitly authorizes it. If they do not, leave the service unconfigured and say so in the report.
   - Configure the ALR service to listen on port 3000 (`PORT=3000`), start automatically when the computer boots, and run with its working directory at the repository root (that is where the binary loads the `.env` file):
     * Linux (Ubuntu, Debian, Fedora, Arch, Raspberry Pi OS): Create the user systemd unit at `~/.config/systemd/user/alr.service` with `WorkingDirectory` at the repository root and `Environment=QDRANT_URL=http://localhost:6333`, reload (`systemctl --user daemon-reload`), enable it with `systemctl --user enable --now alr.service` and enable `loginctl enable-linger $USER` if available.
     * macOS: Create a LaunchAgent at `~/Library/LaunchAgents/com.alr.playground.plist` with `WorkingDirectory` at the repository root and `ProgramArguments` set to `playground --port 3000`, then load it with `launchctl load -w ~/Library/LaunchAgents/com.alr.playground.plist`.
     * Windows: Create a logon scheduled task via `schtasks /Create /TN "ALR_Playground" /TR "cmd /c cd /d <repository_root> && <full_path_to_alr.exe> playground --port 3000" /SC ONLOGON /F` and start the process immediately in the background.
   - Wait until port 3000 responds (poll `http://127.0.0.1:3000/` with a 15s timeout, expecting HTTP 200).

6. OPTIONAL — DAILY AUTO-UPDATE (ASK THE USER FIRST):
   - Only do this step if the user explicitly authorizes automatic updates. If they do not, skip it and say so in the report.
   - Configure an idempotent daily schedule (at 04:00 AM or on the first login of the day) to check for new git commits, apply updates, rebuild in release mode and restart the service:
     * Linux: Configure cron by running `(crontab -l 2>/dev/null; echo "0 4 * * * cd $(pwd) && git pull origin main && cargo build --release -p alr-cli && systemctl --user restart alr") | crontab -` (or create the systemd timer unit at `~/.config/systemd/user/alr-daily-update.timer`).
     * macOS: Create a LaunchAgent with a daily `StartCalendarInterval` at 04:00.
     * Windows: Register a daily Task Scheduler task via `schtasks /Create /TN "ALR_Daily_Update" /SC DAILY /ST 04:00 /TR "powershell -ExecutionPolicy Bypass -Command \"cd '<repository_path>'; git pull origin main; cargo build --release -p alr-cli\"" /F`.

7. REAL API TEST WITH THE 3 PRIMITIVES (CHOICE, NOUL, SCORE):
   - Confirm that the Playground requires the password: `curl -s -o /dev/null -w "%{http_code}" http://127.0.0.1:3000/` returns 200 with the login page, and that the API without a token returns 401.
   - Log in to the Playground and validate the session: `curl -s -c /tmp/alr-cookies.txt -X POST http://localhost:3000/api/auth/login -H "Content-Type: application/json" -d "{\"password\": \"$ALR_PLAYGROUND_PASSWORD\"}"` must return `{"success":true}`.
   - Send an HTTP POST request to `http://localhost:3000/v1/systemone` with the `Authorization: Bearer $ALR_API_KEY` header and a payload containing the 3 typed primitives:
     curl -s -X POST http://localhost:3000/v1/systemone \
       -H "Content-Type: application/json" \
       -H "Authorization: Bearer $ALR_API_KEY" \
       -d '{
         "state": "Support Ticket #9042: My R$ 3,850 Pix was debited but the balance never arrived in the app. Support is not answering and I will file a complaint with Procon today!",
         "questions": {
           "urgent": {
             "type": "noul",
             "instructions": "Does the customer express critical urgency or risk of litigation/Procon?"
           },
           "department": {
             "type": "choice",
             "instructions": "Which department owns this ticket?",
             "criteria": {
               "finance": "Payment, Pix, refund or billing issues",
               "technical_support": "App bugs, login or crashes",
               "sales": "New plans and sales"
             }
           },
           "severity": {
             "type": "score",
             "instructions": "Ticket severity level (0 to 3)",
             "criteria": ["Low", "Medium", "High", "Critical"]
           }
         }
       }'
   - Validate that the returned status is HTTP 200, confirm the `answers` structure and extract the `latency_micros`.

8. DISPLAY THE COMPLETE REPORT ON SCREEN:
   - Print the structured final summary with all data:
   ===================================================================
   🚀 ALR RUNTIME & JEV SYSTEM 1 ENGINE - DEPLOYMENT COMPLETE
   ===================================================================
   • Platform & CPU          : <detected OS> (<detected architecture>)
   • Binary Path             : <absolute path to the alr executable>
   • API Token               : ALR_API_KEY set in .env (value omitted)
   • Playground Password     : ALR_PLAYGROUND_PASSWORD set in .env (value omitted)
   • Service Status          : ACTIVE on port 3000 (or NOT CONFIGURED if not authorized)
   • Automatic Update        : NOT CONFIGURED unless explicitly authorized
   • Vector Memory           : Qdrant active at http://localhost:6333 (readyz OK)
   • Local JEV Endpoint      : http://localhost:3000/v1/systemone (and /api/v1/systemone)
   • Playground Web UI       : http://localhost:3000/login (password required)
   -------------------------------------------------------------------
   📊 REAL TYPED-DECISION TEST RESULT:
   • Request Status          : 200 OK (Bearer authentication validated)
   • Inference Latency       : <X> µs (< 0.5 ms on local CPU)
   • Decision Cost           : $0.00 (zero cloud tokens consumed)
   • Noul Answer (Urgent)    : <value> (P(yes): <X>%)
   • Choice Answer (Dept.)   : <value> (Softmax confidence: <X>%)
   • Score Answer (Severity) : <value> / 3.0
   -------------------------------------------------------------------
   🛠️ USEFUL COMMANDS:
   • Live logs               : journalctl --user -u alr.service -f (only if the optional service was enabled)
   • Stop / Restart          : systemctl --user restart alr.service (only if enabled)
   • cURL test               : curl -H "Authorization: Bearer $ALR_API_KEY" -X POST http://localhost:3000/v1/systemone ...
   • Playground login        : open http://localhost:3000/login and enter the password from .env
   ===================================================================
```

---

## 🏆 Why ALR Is the Best Alternative to JEV Cloud (and Laya-CoreML)

**JEV (TypeSafe AI)** introduced a revolutionary concept: instead of generating free-form text with slow LLMs and hoping the JSON comes out right, code should own the workflow (*Code owns the workflow*) and the AI should provide **typed decisions with calibrated probabilities** (`Choice`, `Noul`, `Score`).

However, **JEV operates exclusively as a closed cloud API (JEV Cloud)**, which creates critical bottlenecks for developers and companies:
1. **Per-Token Billing in Dollars:** Every decision consumes paid cloud API credits ($0.000016 to $0.0025 per request), making continuous agent loops or high-volume workloads financially prohibitive.
2. **Critical Dependency on Cloud Connectivity:** Because it is strictly cloud-based, if the internet fluctuates or the provider's infrastructure goes down, your business workflows stop completely.
3. **Mandatory Network Latency (200 ms to 2,000 ms):** Every decision must travel over the internet to remote servers, making agile real-time control, UI automation or robotics impractical.
4. **Data Exfiltration and Privacy:** Your sensitive data, customer conversations and internal application state must travel to third-party external servers.
5. **Stateless Architecture (No Tools or Memory):** JEV Cloud only returns probabilities as JSON — it does not execute local actions, has no persistent relational or vector memory, and does not automate real-world tasks.

### 📊 Direct Comparison: JEV Cloud (Cloud API) vs ALR (100% Local on Rust CPU)

| Architectural Dimension | JEV Cloud (TypeSafe AI Cloud API) | **ALR (Autonomous Learning Runtime)** | ALR Advantage |
| :--- | :--- | :--- | :--- |
| **Execution Model** | Closed Cloud API (cloud-only) | **100% Local on CPU (Native Rust)** | Runs directly on your machine with no external server |
| **Cost per Request** | Paid per token/call in dollars ($) | **$0.00 for local decisions (no per-token charge)** | No per-call billing; an optional cloud teacher is billed separately |
| **Decision Latency** | 200 ms to 2,000 ms (cloud API round-trip) | **12–400 µs engine time; ~1–2 ms local HTTP end-to-end** | Lower latency on the local path; compare end-to-end with end-to-end |
| **Connection Dependency** | Requires an internet connection | **Can run offline when no cloud teacher is configured** | Local decisions keep working during outages |
| **Data Privacy** | Data travels to cloud servers | **Local by default; data leaves only if you configure a cloud teacher** | Data residency depends on your deployment; ALR does not certify LGPD/GDPR/SOC2 |
| **Hardware Requirement** | None locally (remote processing) | **Any ordinary CPU (x86_64 or ARM64)** | Runs smoothly even on Raspberry Pi and laptops |
| **API Compatibility** | Canonical `/v1/systemone` protocol | **Drop-in compatible with `/v1/systemone`** | Immediate swap without changing code logic |
| **Supported Primitives** | `Choice`, `Noul`, `Score` | **`Choice`, `Noul`, `Score` + Brier Loss & Entropy** | Same typed interface with calibration metrics |
| **20 Official Cookbooks** | 20 cloud example guides | **20/20 implemented natively in Rust** | Ready to run locally with one command |
| **Cognitive Recipes** | A few closed options | **15 Recipes compiled in Rust** | Citations, SQL, schemas, currencies and phone numbers |
| **Software License** | Proprietary / Closed Source | **Permissive Open Source (MIT / Apache 2.0)** | No vendor lock-in: you own the runtime |
| **Operational Memory** | None (stateless) | **Hybrid Memory (SQLite WAL + Qdrant 1536d)** | Remembers procedures and resolved cases |
| **Agentic Execution** | None (classification only) | **Real Browser (CDP), OS Mouse/Keyboard, Connectors** | Closes the agentic loop with real-world actions |
| **Visual Interface** | Cloud web playground | **Dual-Sidebar Playground with Real Savings HUD** | Instant visualization with token savings |

### Where Laya / Laya-CoreML Fits In

[Laya](https://github.com/mizorewww/laya-coreml) also implements typed decisions, but it is **restricted to Apple Silicon** (Core ML / ANE) and to an isolated demo scope. ALR preserves the same mental model (`Choice`, `Noul`, `Score`) and adds universal portability, hybrid memory, a complete agentic loop and a native anti-loop shield. Three practical differences:

1. **Snake with a physical shield in microseconds** — ALR evaluates `Choice`/`Noul` in µs and applies a 45-tick `Tabu Search` plus a recency penalty, preventing the stagnation loop that freezes the Python demo.
2. **Customer support with clarification dialogue** — JEV Cloud returns `{"refund": {"noul": 0.98}}` and stops there; ALR detects that `order_id` is missing, **pauses the tools, asks the customer**, resumes the context and completes the task **without another LLM call**.
3. **No mandatory cloud or Apple Silicon dependency** — ALR can run local-only on Windows, Linux x86/ARM and macOS for $0.00; JEV Cloud requires internet and `laya-coreml` requires a Mac with an M-Series chip.

---

## 🔄 Drop-in Replacement: Swap JEV for ALR in 10 Seconds

If your application already uses JEV or consumes the `/v1/systemone` endpoint, you do not need to change your business logic. Just point the base endpoint to the local ALR:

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
| 01 | **Consistency Noul** | `Noul` + Self-Consistency | [`docs/cookbooks-reference.md#01-consistency-noul`](docs/cookbooks-reference.md#01-consistency-noul) |
| 02 | **Consistency Choice** | `Choice` + Moderation | [`docs/cookbooks-reference.md#02-consistency-choice`](docs/cookbooks-reference.md#02-consistency-choice) |
| 03 | **Parallel Questions** | Heterogeneous Batching | [`docs/cookbooks-reference.md#03-parallel-questions`](docs/cookbooks-reference.md#03-parallel-questions) |
| 04 | **Reranking** | `Score` + BM25 | [`docs/cookbooks-reference.md#04-reranking`](docs/cookbooks-reference.md#04-reranking) |
| 05 | **Semantic Find** | `Choice` + `Noul` | [`docs/cookbooks-reference.md#05-semantic-find`](docs/cookbooks-reference.md#05-semantic-find) |
| 06 | **Autoformat** | Structural `Choice` | [`docs/cookbooks-reference.md#06-autoformat`](docs/cookbooks-reference.md#06-autoformat) |
| 07 | **Function Calling** | `Choice` + `Noul` | [`docs/cookbooks-reference.md#07-function-calling`](docs/cookbooks-reference.md#07-function-calling) |
| 08 | **Skill Suggestion** | Turn-by-turn `Choice` | [`docs/cookbooks-reference.md#08-skill-suggestion`](docs/cookbooks-reference.md#08-skill-suggestion) |
| 09 | **Entity Alignment** | `Score` + `Noul` | [`docs/cookbooks-reference.md#09-entity-alignment`](docs/cookbooks-reference.md#09-entity-alignment) |
| 10 | **Classifying RAG Passages** | `Noul` + `Score` | [`docs/cookbooks-reference.md#10-classifying-rag-passages`](docs/cookbooks-reference.md#10-classifying-rag-passages) |
| 11 | **Citation Check** | Fidelity `Noul` | [`docs/cookbooks-reference.md#11-citation-check`](docs/cookbooks-reference.md#11-citation-check) |
| 12 | **LLM Guardrails** | Multi-threat `Noul` | [`docs/cookbooks-reference.md#12-llm-guardrails`](docs/cookbooks-reference.md#12-llm-guardrails) |
| 13 | **SDE Cascade** | Two-stage cascade | [`docs/cookbooks-reference.md#13-sde-cascade`](docs/cookbooks-reference.md#13-sde-cascade) |
| 14 | **Date Extraction** | `Choice` + normalization | [`docs/cookbooks-reference.md#14-date-extraction`](docs/cookbooks-reference.md#14-date-extraction) |
| 15 | **Pre-parsed Value Extraction** | Span selection | [`docs/cookbooks-reference.md#15-pre-parsed-value-extraction`](docs/cookbooks-reference.md#15-pre-parsed-value-extraction) |
| 16 | **Hierarchical Classification** | Tree beam search | [`docs/cookbooks-reference.md#16-hierarchical-classification`](docs/cookbooks-reference.md#16-hierarchical-classification) |
| 17 | **Autoresearch Feature Discovery** | Composite `Score` | [`docs/cookbooks-reference.md#17-autoresearch-feature-discovery`](docs/cookbooks-reference.md#17-autoresearch-feature-discovery) |
| 18 | **Classification Using Confidence** | Confidence gate | [`docs/cookbooks-reference.md#18-classification-using-confidence`](docs/cookbooks-reference.md#18-classification-using-confidence) |
| 19 | **Speculative Fan-out** | Speculative questions | [`docs/cookbooks-reference.md#19-speculative-fan-out`](docs/cookbooks-reference.md#19-speculative-fan-out) |
| 20 | **Intent Routing** | Multi-branch router | [`docs/cookbooks-reference.md#20-intent-routing`](docs/cookbooks-reference.md#20-intent-routing) |
| 21 | **Smart Home Assistant Demo** | Home assistant | [`docs/cookbooks-reference.md#21-smart-home-assistant-demo`](docs/cookbooks-reference.md#21-smart-home-assistant-demo) |

---

## 🤖 Ready-Made Prompts for AI Agents (Installation and Maintenance)

> **For users with AI agents (Oh My Pi, Claude Code, Cursor, Windsurf, Roo, etc.):**
> The **complete installation** prompt (clone → build → API key → 3-primitive test → report) is later in this README: [🤖 Automated Installation](#-automated-installation-one-prompt-optional-service-and-auto-update). Service autostart and daily updates are opt-in and require your approval.
>
> Below are only the complementary prompts — **ARM/Raspberry Pi**, **manual update** and **daily auto-update** — to avoid repetition.

### 🍓 1. Optimized Installation on Linux ARM / Raspberry Pi / AWS Graviton / Apple Silicon

Copy this prompt and send it to your agent on any Linux ARM machine:

```text
You are the engineer responsible for installing and optimizing ALR (Autonomous Learning Runtime) on this Linux ARM machine (ARM64 / aarch64 or armv7l), ensuring it uses ARM NEON vector acceleration and builds reliably without running out of RAM. Configuring autostart is optional and must be explicitly authorized by the user.
Execute all steps autonomously:
1. HARDWARE AND ARCHITECTURE DETECTION:
   - Identify the processor architecture by running `uname -m` (confirming aarch64, arm64 or armv7l).
   - Check total and available RAM with `free -m`.
   - If the machine has 4GB of RAM or less (such as Raspberry Pi 4/3 or basic cloud instances), check whether swap is active (`swapon --show`). If there is no swap of at least 2GB, create a temporary 2GB swapfile at /swapfile to avoid compiler Out-Of-Memory (OOM) during the workspace build.
2. INSTALL NATIVE BUILD TOOLS:
   - On Debian / Ubuntu / Raspberry Pi OS: `sudo apt-get update && sudo apt-get install -y build-essential curl git ca-certificates pkg-config`.
   - On Fedora / Amazon Linux Graviton: `sudo dnf groupinstall -y "Development Tools" && sudo dnf install -y curl git pkgconfig`.
   - On Arch Linux / Manjaro ARM: `sudo pacman -Syu --noconfirm base-devel curl git`.
3. RUST COMPILER:
   - If `cargo` is not installed, install it with: `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y`.
   - Load the environment with `source "$HOME/.cargo/env"`.
4. GET THE CODE AND BUILD WITH TUNED PARALLELISM:
   - If you are already in the ALR directory, use the current folder. Otherwise clone: `git clone https://github.com/dilneiss/alr.git && cd alr`.
   - On machines with 2GB to 4GB of RAM (e.g., Raspberry Pi), limit parallelism to avoid OOM: `cargo build --release -p alr-cli -j 2`.
   - On powerful ARM servers (AWS Graviton, Oracle Ampere A1, Mac with Linux): `cargo build --release -p alr-cli`.
5. GENERATE RANDOM CREDENTIALS IN THE .env FILE (NOTHING HARDCODED):
   - Generate a random Playground password (`openssl rand -hex 24`) and a random API token (`openssl rand -hex 32`). Never reuse example values and never commit the .env file (it is already in .gitignore).
   - Create/update the .env file at the repository root with `ALR_PLAYGROUND_PASSWORD=<generated_password>` and `ALR_API_KEY=<generated_token>`.
   - The Web Playground requires the password at http://localhost:3000/login; the API requires `Authorization: Bearer <ALR_API_KEY>`. Never print the credential values in the final report.
6. SERVICE INFRASTRUCTURE (DOCKER + QDRANT):
   - Check `docker --version` and `docker compose version`; if missing on Linux ARM, install Docker Engine + the Compose plugin from the official repository and enable the service.
   - From the repository root, run `docker compose up -d qdrant` and wait for `curl -fsS http://localhost:6333/readyz` to return `healthz check passed` (60s timeout). Confirm with `docker compose ps`.
   - Qdrant stores vector semantic memory in the `qdrant_storage` volume; set `QDRANT_URL=http://localhost:6333` in the ALR service. Without Docker, note that vector memory will be unavailable.
7. OPTIONAL — AUTOSTART (ONLY WITH USER AUTHORIZATION):
   - If the user explicitly authorizes autostart, create the user systemd unit at `~/.config/systemd/user/alr.service`:
     [Unit]
     Description=Autonomous Learning Runtime (ALR) - Playground & JEV System 1 Engine
     After=network.target

     [Service]
     Type=simple
     WorkingDirectory=$(pwd)
     ExecStart=$(pwd)/target/release/alr playground --port 3000
     Restart=always
     RestartSec=5
     Environment=PORT=3000
     Environment=RUST_LOG=info
     Environment=QDRANT_URL=http://localhost:6333

     [Install]
     WantedBy=default.target
   - Reload and enable the service: `systemctl --user daemon-reload && systemctl --user enable --now alr.service`.
   - Enable linger so the service keeps running without an active SSH session: `loginctl enable-linger $USER` (if available).
8. VALIDATION AND REPORT:
   - Confirm the infrastructure: `docker compose ps` shows Qdrant as `running/healthy` and `curl -fsS http://localhost:6333/readyz` returns `healthz check passed`.
   - Confirm the password gate: `curl -s -o /dev/null -w "%{http_code}" http://127.0.0.1:3000/` returns 200 with the login page, `/health` returns 200 and `/api/presets` without credentials returns 401.
   - Validate login: `curl -s -c /tmp/alr-cookies.txt -X POST http://127.0.0.1:3000/api/auth/login -H "Content-Type: application/json" -d "{\"password\": \"$ALR_PLAYGROUND_PASSWORD\"}"` must return `{"success":true}`.
   - If there is a desktop GUI (e.g., Raspberry Pi Desktop), open the browser: `xdg-open http://localhost:3000/login`.
   - Print to the terminal: confirmed ARM architecture, systemd service status, RAM consumption (RSS) and the Playground link (without exposing credentials).
```

### 🔄 2. Update ALR Manually Now
Copy this prompt and send it to your agent whenever you want to update on demand:

```text
You are the engineer responsible for updating the ALR installation on this machine to the latest version from the official repository.
Execute the following steps safely:
1. LOCATE THE REPOSITORY:
   - Find the directory where ALR is installed and enter it.
2. CLEANUP AND SAFE UPDATE POLICY:
   - Discard only tracked local changes with `git reset --hard HEAD`, exclusively inside the ALR repository folder.
   - NEVER run `git clean -fdx` or delete databases (.db / .sqlite), .env files or local user data.
   - Update with `git pull origin main`.
3. REBUILD AND RESTART THE SERVICE:
   - Rebuild the updated binary: `cargo build --release -p alr-cli`.
   - Restart the service or process that keeps the Playground alive (via `systemctl --user restart alr` on Linux, `launchctl` on macOS, or by restarting the task/process on Windows).
4. VALIDATION:
   - Test `http://127.0.0.1:3000/health` expecting HTTP 200 and `http://127.0.0.1:3000/api/presets` without credentials expecting HTTP 401 (password protection active).
   - Preserve the `.env` file with `ALR_PLAYGROUND_PASSWORD` and `ALR_API_KEY`; do not regenerate credentials during the update.
   - Print the new commit hash (`git rev-parse --short HEAD`), confirmation that the service is running, and that state/data tables were preserved.
```

### ⏰ 3. Configure Daily Auto-Update (Optional, Once a Day)

Use this prompt only if you want automatic updates; it changes your scheduler and restarts the service after rebuilds:

```text
You are the engineer responsible for configuring an idempotent daily ALR check-and-update routine on this machine.
Execute the configuration end to end:
1. DETECT AND CREATE THE DAILY SCRIPT:
   - Create a lightweight script at scripts/alr-daily-update (.sh extension on Linux/macOS or .ps1/.bat on Windows).
   - The script must:
     a) Run once a day at the specified time (e.g., 04:00 AM or on the first login of the day).
     b) Run `git fetch origin main` in the ALR directory.
     c) Compare `git rev-parse HEAD` with `git rev-parse @{u}`.
     d) If there are NO new commits: log date/time "ALR checked: already on the latest version" and exit without restarting anything.
     e) If there ARE new commits: apply `git reset --hard HEAD` (preserving untracked files, databases and configs), run `git pull origin main`, rebuild with `cargo build --release -p alr-cli`, restart the ALR service and log success.
     f) If the build fails: keep the previous binary active, log the error and alert without interrupting runtime execution.
2. NATIVE OPERATING SYSTEM SCHEDULING:
   - Linux (Ubuntu/Debian/Fedora): create a systemd timer unit (~/.config/systemd/user/alr-daily-update.timer and .service) configured with `OnCalendar=daily` and `Persistent=true`, enabling it with `systemctl --user enable --now alr-daily-update.timer`.
   - macOS: create a LaunchAgent (~/Library/LaunchAgents/com.alr.daily-update.plist) with a daily `StartCalendarInterval` and load it with `launchctl load`.
   - Windows: register a daily Task Scheduler task via `schtasks /Create /TN "ALR_Daily_Update" /SC DAILY /ST 04:00 /TR "powershell -ExecutionPolicy Bypass -File <script_path>" /F`.
3. REPORT:
   - Test a dry-run of the checker script.
   - Show where the daily routine logs are stored and provide the exact command to disable the schedule if the user wants to in the future.
```

---
> 📸 **Visual Demos, Cockpits & Screenshots:** The complete visual guide with high-resolution screenshots of the Dual-Sidebar Playground, Trading Cockpit, Database Explorer, 8-Game Arena, Route Optimizer and Tutorial Hub is in [`README_DEMOS.md#-guia-visual-do-playground-universal-do-alr`](README_DEMOS.md#-guia-visual-do-playground-universal-do-alr).

**Autonomous Learning Runtime (ALR)** is an autonomous agent runtime built from scratch in **Rust**. It demonstrates how a single cognitive core learns, validates, crystallizes, transfers, self-improves and coordinates local competencies across multiple domains:
1. **Discrete Dynamic Control (Snake)**
2. **Customer Support & Semantic Memory (Customer Support + Qdrant)**
3. **Real Web Automation (Browser Automation via Chromium CDP)**
4. **External Systems & Governance (REST Connectors, Webhooks, HMAC & Approval Gateway)**
5. **Local Specialized Models & Distillation (Real ONNX, Model Registry & OOD Abstention)**
6. **3D Embodied Autonomy (3D Lab, Hierarchical Planning, A* & Spatial Memory)**
7. **Universal Capability Transfer (Environment Abstraction, Zero-Shot and Few-Shot Generalization)**
8. **Autonomous Self-Improvement & Self-Healing (Failure Analysis, Hypotheses, Controlled A/B Sandbox, Anti-Reward Hacking Protection & Atomic Rollback)**
9. **Specialized Multiagent Coordination (Task Graph, Meta-Planner, Blackboard, Consensus & Team Skills)**
10. **Game Autonomy Engine (Tetris, Social Deduction Lab, Temporal Memory, Suspicion Model & External Adapters)**
11. **Adversarial Validation & Final Certification (12 Formal Acceptance Gates)**
12. **Chrome Dino Runner Autonomous Training and Execution (Offline Mode & Browser Computer Vision)**
13. **Omnichannel & WhatsApp Automation across 20 Market Niches (100% Local, Zero Token Cost & Dynamic Self-Learning)**
14. **SIMD Hardware Acceleration, WASM Sandboxing and Unified Web Cockpit (Latency < 1 µs and Formal Security)**
15. **Native Desktop OS Control & Adaptation to New Games (Keyboard and Mouse FFI for Windows/OS, Pong & Environment Adapter)**
16. **Safe Stop, Emergency Button & Novelty Abstention (ScreenErrorDetector, GlobalEmergencyStop & OOD)**
17. **New Autonomous Game Genres (Cards/Blackjack, Bomberman, 3D FPS & Ballistic Worms)**
18. **Real Speed Benchmark (ALR System 1 at 4.0 µs vs Cloud VLMs at 1.5s — 413,203x Speedup)**
19. **Autonomous Supervision & Auto-QA (Backlog Reading, Agent Dispatch, Test Execution and Feedback Loop)**
20. **Business & E-Commerce Automation (Product Categorization, Image Attributes on CPU and Email Triage)**
21. **Multidimensional Sentiment Analysis & Emotional Routing (Anger, Doubts, Urgency and Churn in < 10 µs)**
22. **Camera Surveillance & Desktop Notifications (CCTV on CPU < 1 ms, Tripwire and Windows Alerts)**
23. **Advanced Vector Memory in Qdrant (384d/1536d Embeddings, Sparse BM25, int8 Quantization and Hybrid RRF Search)**
24. **JEV Marketing Ops, SEO and Ad Optimization Suite (9 Native Tasks in Rust, $0.00 and Microsecond Latency)**
25. **Quantitative Trading, Crypto and Stock Robot (CryptoTraderEngine, Local Indicators, Inviolable Stop-Loss, Exchange Simulation and Trailing Stop)**
26. **Official Bybit Testnet V5 Connector (HMAC-SHA256 Signature, Order Book, Virtual Balance and Order Dispatch)**
27. **Official Binance Spot Testnet Connector (HMAC-SHA256 Signature, Ticker/Book, Virtual Balance, Klines and Order Dispatch)**
28. **Native JEV System 1 Engine & Canonical `/v1/systemone` API (Choice/Noul/Score Typed Decisions, 0 Tokens, 12 µs Latency and 80,000+ Decisions/s)**
29. **15 Specialized JEV Decision Recipes (Semantic Rerank, Line Search, RAG & Injection Filter, ISO Dates, Markdown Reconstruction, Function Calling, Skill Suggestion, Hierarchical Taxonomy, Field Verification and Feature Extraction)**
30. **5 Real JEV Domain Cases (4 Customer Support Forms, DOM Browser Action Supervision, Drone Telemetry & Risk, Silent API Failure Detection and Media Segment Classification)**
31. **Advanced AgentScope Context Management (Tool Result Offloader with SHA-256 for large outputs and Semantic Context Compactor)**
32. **Background Execution with Wakeup Dispatcher (BackgroundTaskManager with Asynchronous Wakeup Notification for Autonomous Resumption)**
33. **Urban Route Optimizer with Time Windows (VRP-TW, Dynamic Traffic and 50 Stops)**
34. **Multiagent A2A Protocol, Human-in-the-Loop Approval Cards and Real-Time Diff Viewer**

## ⚡ 3-Minute Quickstart: From Zero to an Operational Agent

Want to see the runtime working on your machine right now? In 3 simple steps you install, configure and start your first agent in autonomous execution with **0 tokens consumed and microsecond latency**:

```bash
# 1. Clone the repository
git clone https://github.com/dilneiss/alr.git
cd alr

# 2. Run the Automated Quickstart (Install -> Configure -> Train -> Execute)
cargo run -p alr-cli -- quickstart
```

### 📚 Guided Tutorials & Interactive Visual Interfaces

| Resource | Type | Description | How to Access / Run |
| :--- | :---: | :--- | :--- |
| [`docs/quickstart-3-minutos.md`](docs/quickstart-3-minutos.md) | 📄 Document | 180s step-by-step tutorial: Install $\to$ Configure $\to$ Train | Read directly on GitHub / Markdown |
| [`docs/api-reference.md`](docs/api-reference.md) | 📡 API Reference | Complete documentation of all REST endpoints, `/v1/systemone`, 15 Recipes, Domains, Trading Desk and MCP | Read directly or in the **📡 API Docs** tab of the Playground (`http://localhost:3000`) |
| [`docs/cookbooks-reference.md`](docs/cookbooks-reference.md) | 📖 Cookbooks | Exhaustive guide to the 20 official TypeSafe JEV Cookbooks + Smart Home Demo adapted for ALR System 1 | Read directly on GitHub / Markdown |
| [`static/install_and_usage.html`](static/install_and_usage.html) | 🖥️ Interactive Web | Visual installation guide with OS selector (Win/Linux/Mac) and CLI simulator | `cargo run -p alr-cli -- install-guide` |
| [`static/showcase.html`](static/showcase.html) | 🌟 Web Showcase | Complete animated demo: cognitive cycle, 20 niches, games and ROI calculator | `cargo run -p alr-cli -- showcase` |
| [`static/whatsapp_support.html`](static/whatsapp_support.html) | 📱 WhatsApp Desk | Omnichannel hub across 20 niches with live chat and dynamic self-learning | `cargo run -p alr-cli -- whatsapp` |
| [`static/alr_cockpit.html`](static/alr_cockpit.html) | 📊 Web Cockpit | High-performance observability panel: SIMD, WASM sandbox and telemetry | `cargo run -p alr-cli -- cockpit` |
| [`ALR Official Playground`](http://localhost:3000) | ⚗️ Interactive Web | Main Hub for Testing and Typed Decisions (PT-BR/EN selector, Timeline & HUD) | `cargo run -p alr-cli -- playground` |
| [`extensions/alr-voz/`](extensions/alr-voz/README.md) | 🎙️ Chrome Extension | ALR Voice: real-time browser control by voice connected to ALR System 1 | Load in Chrome (`chrome://extensions`) |
| [`Sales Call Copilot`](README_COPILOTO.md) | 💼 Web Copilot | Real-time copilot for Google Meet with instant objection handling via ALR System 1 | `node server.js` (`http://localhost:3001`) |
| [`skills/alr-systemone/SKILL.md`](skills/alr-systemone/SKILL.md) | 🧠 Official Skill | System 1 Typed Decision Engine (Choice, Noul, Score) on local CPU at $0.00 cost | Primitives for agents in Oh My Pi, Claude Code and the JEV SDK |

### ⚗️ Universal Playground & Web Cockpit

ALR ships an **interactive Universal Playground** on port `3000` (`cargo run -p alr-cli -- playground --port 3000`), combining typed decisions in sub-milliseconds, calibrated probability visualization with a DAG Timeline, a Canvas game arena, a SQLite/Qdrant database explorer and token savings telemetry ($0.00 vs $0.0025 Cloud LLM). The UI is available in **Portuguese and English** through the **PT | EN selector at the top right** (or `?lang=en`); the choice is stored in the browser.

The Playground also exposes the **JEV Kit 100** at `http://localhost:3000/kit`: the 100 kit apps (`examples/kit-jev`) with the 83 decision models built by the kit's own `lib/decidir.mjs` and executed on the local ALR engine, including the 42 models with a declared answer key. Run `node scripts/build_kit_jev_100.mjs` to regenerate the catalog after changing the kit.

> 📖 **Complete Playground Visual Guide:** To see the Canvas-style Dual-Sidebar layout, high-resolution screenshots, details of the 6 operational modules and the responsive UX architecture, see the [Official Demo Catalog (README_DEMOS.md#-guia-visual-do-playground-universal-do-alr)](README_DEMOS.md#-guia-visual-do-playground-universal-do-alr).

```bash
# Start the Universal Playground locally (default port 3000)
cargo run -p alr-cli -- playground --port 3000

# Validate the automated Playground tests in the terminal
cargo run -p alr-cli -- playground-test

# Test the 83 JEV Kit 100 models on the ALR engine (2 dedicated tests)
cargo test -p alr-cli --test kit_jev_100_tests
```
---

## 📑 Table of Contents

- [⚡ Quick Start](#-quick-start-bring-the-api-up-in-one-command)
- [📊 Reproducible Benchmarks](#-reproducible-benchmarks-run-them-yourself)
- [🧠 When You Still Need an LLM](#-when-you-still-need-an-llm)
- [🤖 Automated Installation (optional service/update)](#-automated-installation-one-prompt-optional-service-and-auto-update)
- [🏆 Comparison: ALR vs JEV Cloud](#-why-alr-is-the-best-alternative-to-jev-cloud-and-laya-coreml)
- [🔄 Drop-in Replacement](#-drop-in-replacement-swap-jev-for-alr-in-10-seconds)
- [🧩 The 3 Primitives and the 20 Cookbooks](#-the-3-primitives-and-the-20-jev-cookbooks-native-in-alr)
- [🤖 Prompts for agents (ARM and maintenance)](#-ready-made-prompts-for-ai-agents-installation-and-maintenance)
- [⚡ 3-Minute Quickstart & Playground](#-3-minute-quickstart-from-zero-to-an-operational-agent)
- [🎯 What Is the Project?](#-what-is-the-project)
- [🗺️ Architecture Mind Maps](#-architecture-mind-maps--operational-flows)
- [🔬 Central Premise](#-central-premise)
- [🧱 Architectural Principles](#-architectural-principles)
- [⚙️ What Does the System Do?](#-what-does-the-system-do)
- [💼 Use Cases & Demonstrations](#-use-case-catalog--practical-demonstrations)
- [🔄 Loop Detector & Evasion](#-universal-loop-detector--evasion)
- [🎓 Training New Tasks](#-training-new-tasks-guide--cli)
- [🧠 Qdrant + Integrated LLM](#-why-do-we-use-qdrant-and-an-integrated-llm-architecture-use-cases-and-hands-on-test)
- [🚦 8-Level Decision Hierarchy](#-strict-8-level-decision-hierarchy)
- [📦 Cargo Workspace (22 Crates)](#-complete-cargo-workspace-structure-22-crates)
- [🔧 Prerequisites, Hardware and Build](#-prerequisites-hardware-and-manual-build)
- [💻 Essential CLI Commands](#-how-to-use-essential-cli-commands)
- [🔌 MCP Integration](#-mcp-integration-with-opencode)
- [📊 Metrics by Evidence Level](#-real-metrics-by-evidence-level)
- [🛡️ The 12 Acceptance Gates](#-the-12-formal-acceptance-gates)
- [⚖️ Certification Verdict](#-official-certification-verdict)
- [🚫 What ALR Is NOT](#-what-alr-is-not)
- [⚠️ Known Limitations](#-known-limitations-honestly-stated)
- [🎮 Anti-Cheat Policy](#-game-interaction-policy-anti-cheat)
- [🔐 Security and Governance](#-security-and-governance)
- [📚 Documentation Index](#-technical-documentation-index--knowledge-hub)
- [🧠 Official Skill](#-official-skill-alr-system-1-typesafe-jev-engine--decision-primitives)
- [❓ FAQ](#-faq-migrating-from-jev-to-alr-faq--discovery-guide)
- [🔍 SEO Terms](#-search-and-indexing-terms-seo--metadata)
- [📜 License](#-license)
---

## 🎯 What Is the Project?

**Autonomous Learning Runtime (ALR)** is a Rust software infrastructure designed for autonomous agents that learn from experience.

Unlike traditional frameworks that operate by sending prompts to remote models for every micro-action, ALR uses the large language model (LLM) primarily at the beginning of learning (cold start) or in situations of extreme novelty. Approved decisions and plans are crystallized into **local rules, reinforcement tables, governed procedures and local neural models**, allowing subsequent executions to run with **zero network calls**, **microsecond** latency and total resilience to connection failures.

```text
Novel Situation / Low Confidence
              │
              ▼
      LLM Teacher Oracle
              │ (Structured Proposal)
              ▼
       Rule Sandbox
              │ (Syntactic and Semantic Validation)
              ▼
     Active Skill / Q-Table
              │ (SQLite / Model Registry)
              ▼
        Local Execution  ◄───────────────────────────┐
              │                                      │ (Subsequent Executions)
              ▼                                      │ 0 LLM Calls
        Action and Input                             │ Native Speed (µs)
              │                                      │
              ▼                                      │
   Post-Condition Verification ──────────────────────┘
```

---

## 🗺️ Architecture Mind Maps & Operational Flows

### 1. ALR Feature Mind Map (Global Systemic View)

```mermaid
mindmap
  root((ALR Runtime))
    Perception and Input
      RawImage Computer Vision
      Chromium CDP Web Browser
      3D Lab Spatial Camera
      HMAC Webhook Events
      Snake and Tetris Grid Sensors
    Hybrid Memory
      SQLite WAL
        Transitions s a r s'
        Decision Audit
        Task Checkpoints
        Tabular Q-Tables
      Qdrant Vector
        Multi-Tenant Isolation
        Documents and Policies
        Resolved Historical Cases
      Temporal and Spatial Memory
        A* Grid and Moving Obstacles
        Probabilistic Suspicion
        Tabu Search 45 Ticks
    Decision and Reasoning
      System 1 Typed Decisions
        Weighted Softmax Choice
        Calibrated Boolean Noul
        Ordinal Score and Brier Loss
      System 2 Planning and LLM
        TaskGraph Orchestrator
        LLM Teacher Cold Start
        Human Risk ApprovalGateway
        Clarification Dialogue
    Security and Governance
      TrustBoundaryEnforcer
      RedTeamAuditor Prompt Injection
      RiskEngine and Inviolable Ceiling
      Laya Cycle Safety Shield
      OOD Drift Detector
    Self-Improvement
      RootCauseAnalyzer
      HypothesisEngine
      A/B Test Sandbox
      Anti-Reward Hacking
      Atomic Skill Rollback
    Execution and Action
      Safe Keyboard and Mouse
      Role-Based DOM Automation
      REST Connectors with Idempotency
      Multiagent Blackboard
```

### 2. Mind Map: How to Train a New Task & Self-Improve

```mermaid
flowchart TD
    Start(["New Goal / Environment"]) --> EnvDef["1. Environment Definition<br/>Implement EnvironmentAdapter & ActionSpace"]

    subgraph S1 ["Step 1: Cold Start & Bootstrapping"]
        EnvDef --> Obs["State Observation<br/>Normalized Feature Vector"]
        Obs --> NoveltyCheck{"Known State<br/>Confidence >= 0.85?"}
        NoveltyCheck -->|"No / Uncertainty"| LLMTeacher["Query the LLM Teacher Oracle<br/>Initial Procedure Proposal"]
        LLMTeacher --> SynthSkill["Synthesize Skill Candidate<br/>ProceduralSteps or Rules"]
    end

    subgraph S2 ["Step 2: Validation & Safe Training"]
        SynthSkill --> Sandbox["Simulation Sandbox<br/>is_simulation = true"]
        Sandbox --> SandTest{"Passed without<br/>Safety Violation?"}
        SandTest -->|"Failure"| LLMTeacher
        SandTest -->|"Success"| TrainLoop["Episode Execution<br/>Q-Learning / Experience Collection"]
        TrainLoop --> Distill["Local Model Distillation<br/>Generate SHA-256 Validated ONNX Graph"]
    end

    subgraph S3 ["Step 3: Autonomy & System 1 Typed Decisions"]
        Distill --> LocalPolicy["Active Local Policy<br/>Typed Decisions Choice / Noul / Score"]
        NoveltyCheck -->|"Yes / Known"| LocalPolicy
        LocalPolicy --> SafetyShield{"Cycle Safety Shield &<br/>RiskEngine Approve?"}
        SafetyShield -->|"Risk / Collision"| Intervene["Shield Intervenes Deterministically<br/>Immediate Safe Avoidance"]
        SafetyShield -->|"Safe"| ExecAction["Execute Action in the Real World<br/>Browser / Keyboard / API"]
    end

    subgraph S4 ["Step 4: Evaluation & Continuous Self-Improvement"]
        ExecAction --> VerifPost["Mandatory Post-Condition Verification<br/>Real State Change?"]
        Intervene --> VerifPost
        VerifPost -->|"Success"| SaveExp["Record Experience in SQLite<br/>Increase Local Autonomy"]
        VerifPost -->|"Failure / Drift"| RootCause["RootCauseAnalyzer<br/>Classify Failure Type"]
        RootCause --> HypoGen["HypothesisEngine<br/>Generate Correction Hypothesis"]
        HypoGen --> ABSandbox["A/B Experiment in Sandbox"]
        ABSandbox --> ABEval{"Candidate Beats Baseline<br/>without Reward Hacking?"}
        ABEval -->|"Yes"| Promote["Promote New Skill Version<br/>Atomic Rollback Available"]
        ABEval -->|"No"| Rollback["Reject and Roll Back to Stable Policy"]
    end

    SaveExp --> EndLoop(["Autonomy Achieved: 99%+ Local / Zero Tokens"])
```


### 3. Mind Map: Configuration (.env), LLM Access & Execution Modes

> Installation and build are covered in the [Quick Start](#-quick-start-bring-the-api-up-in-one-command) and [Prerequisites](#-prerequisites-hardware-and-manual-build). This map covers only **configuration** and **execution**.

```mermaid
flowchart TD
    subgraph P1 ["1. .env Environment Configuration"]
        EnvCopy["Copy the Configuration File<br/>cp .env.example .env"]
        EnvCopy --> DBConf["DATABASE_URL = sqlite://alr_state.db<br/>Operational Persistence and Audit"]
        EnvCopy --> QdrantConf["QDRANT_URL = http://localhost:6333<br/>Vector Semantic Memory"]
        EnvCopy --> LLMChoice{"Which LLM Provider to Use?"}

        LLMChoice -->|"Offline Mode / Tests"| MockLLM["MockLlmTeacher<br/>LLM_API_KEY empty or mock<br/>Zero Cost / 100% Deterministic"]
        LLMChoice -->|"Official OpenAI"| OpenAIConf["LLM_BASE_URL = https://api.openai.com/v1<br/>LLM_API_KEY = sk-...<br/>LLM_MODEL = gpt-4o-mini / gpt-4o"]
        LLMChoice -->|"Local / Self-Hosted"| LocalConf["LLM_BASE_URL = http://localhost:11434/v1<br/>Ollama / vLLM / LM Studio / Laya<br/>LLM_MODEL = laya-multilingual / mistral"]
        LLMChoice -->|"Gateways / OpenRouter"| GatewayConf["LLM_BASE_URL = https://openrouter.ai/api/v1<br/>LLM_API_KEY = sk-or-...<br/>LLM_MODEL = deepseek / claude / openai"]
    end

    subgraph P2 ["2. Daily Execution Modes"]
        ExecModes{"Which Mode to Run?"}
        ExecModes -->|"Snake Game with Typed Decisions"| RunSnake["ASCII Terminal: cargo run -p alr-cli -- snake --mode visual<br/>Real Browser: node scripts/play_in_browser.js"]
        ExecModes -->|"Interactive Real-Time Support"| RunSupport["Interactive Chat: cargo run -p alr-cli -- support chat<br/>Dialogue with Missing Data Recovery"]
        ExecModes -->|"Training New Tasks"| RunTrain["Task Assistant: cargo run -p alr-cli -- task train --type game<br/>Local ONNX Distillation: cargo run -p alr-cli -- model snake-demo"]
        ExecModes -->|"Verification Battery and 12 Gates"| RunTest["Test Suite: cargo test --workspace<br/>Acceptance Gates: cargo run -p alr-cli -- final-acceptance"]
    end

    subgraph P3 ["3. Production LLM Access Decision Cycle"]
        RunSupport & RunSnake & RunTrain --> DecisionEngine["Strict Decision Hierarchy"]
        DecisionEngine --> CheckKnowledge{"Does a Validated Local<br/>Rule or Skill Already Exist?"}
        CheckKnowledge -->|"Yes"| LocalExec["100% Local Execution in µs<br/>Zero Tokens / Zero LLM Cost"]
        CheckKnowledge -->|"No / High Uncertainty"| CallLLM["Invoke OpenAiCompatibleLlmTeacher<br/>Call the configured LLM_BASE_URL"]
        CallLLM --> ValidateLlm["Semantic Validation & Sandbox<br/>Never executes free text as a command"]
        ValidateLlm --> PromoteLocal["Crystallize into Local Skill / ONNX Graph<br/>Next decisions: 0 LLM calls"]
    end
```


---

## 🔬 Central Premise

> **"Intelligence acquired once should become reusable local capability whenever possible."**

The more routine a task becomes, the less the system should depend on remote inference. Real autonomy is measured by the ability to solve known tasks locally and transfer learned capabilities to new environments.

---

## 🧱 Architectural Principles

1. **LLM as Teacher, Not as a Permanent Engine:** The LLM provides hypotheses, initial plans and novelty resolution, but does not control the continuous execution loop.
2. **Local Execution First:** Decisions are always attempted through deterministic rules, local skills, memory or ONNX models before any external call.
3. **Mandatory Post-Condition Verification:** Checking HTTP status 200 or that a key was sent is not enough; the agent verifies the real state change in the world.
4. **Safe Abstention:** When uncertainty is high ($< 0.60$) or the state is out of distribution (OOD), the agent refuses to act falsely (*"I don't know"* is preferable to hallucinating).
5. **Immutability of Production Code:** Self-improvement operates on governed artifacts (skills, parameters, model weights, heuristics). Compiled Rust code is **never modified at runtime**.
6. **Absolute Anti-Cheat Integrity:** Games are operated strictly through the screen and keyboard/mouse. Reading process memory or injecting DLLs is strictly forbidden.
7. **Multiagent Specialization:** Complex problems are divided into task graphs executed by specialists with strict permission scopes.
## ⚙️ What Does the System Do?

* **Operates External Systems and APIs:** Generic REST connectors with an `Idempotency-Key` header, egress restriction via `AllowedHostPolicy` and secure secret injection via `SecretRef`.
* **Processes Events and Webhooks:** Validation of HMAC-SHA256 cryptographic signatures and strict deduplication (*exactly-once*).
* **Persistent Queue and Crash Recovery:** Asynchronous queue with an `AgentCheckpoint` at every step, allowing immediate post-crash resumption without duplicating actions.
* **Formal Human Approval:** `ApprovalGateway` for high financial or operational risk actions (`High` or `Critical`).
* **Operates Real Browsers:** Chromium connection via CDP, target resolution by semantic roles (`ByRole`) and self-healing against layout changes.
* **Decoupled Hybrid Memory:**
  * **SQLite WAL:** Operational state, detailed decision audit, episode history and transitions $(s, a, r, s')$.
  * **Multi-Tenant Vector Qdrant:** Storage and cosine-similarity retrieval of past documents and procedures.
* **Authentic Local Models:** Loading of real `.onnx` files validated by SHA-256 with ultra-fast tensor inference.
* **3D Simulation and Control:** Embodied 3D environment with deterministic $A^*$ navigation, moving obstacle avoidance and visual perception without a privileged oracle.
* **Game Autonomy Engine:** Piece logic for Tetris, multi-player social deduction simulation with hidden roles, and integration with external games.
* **Governed Self-Improvement:** Root-cause failure analysis, hypothesis generation, A/B sandbox testing and atomic rollback with anti-reward-hacking defense.

---

## 💼 Use Case Catalog & Practical Demonstrations

ALR ships **35+ real use cases and practical demonstrations** implemented and tested, covering everything from dynamic game control and multi-asset trading to zero-token WhatsApp support and Chromium web automation.

> 📖 **[See the Complete Demonstration Catalog in README_DEMOS.md](README_DEMOS.md)**
> To keep this document lean and scannable, the detailed documentation for each of the 35+ use cases, CLI commands, ROI tables and complete architectures has been consolidated into the dedicated [`README_DEMOS.md`](README_DEMOS.md) file.

### ⚡ Featured Flagship Demonstrations:

| Demonstration Module | Interface / Mode | Proven Capability | Command to Run |
| :--- | :---: | :--- | :--- |
| **⚗️ Universal Playground & JEV API** | `http://localhost:3000` | Typed decisions (Choice, Noul, Score), reasoning DAG, comparative savings HUD and 15 native recipes | `cargo run -p alr-cli -- playground --port 3000` |
| **📈 Quantitative Trading Desk** | `http://localhost:3800` | Live cockpit operating 7 cryptocurrencies and 7 Forex pairs with 60 FPS Canvas charts and trailing stop | `cargo run -p alr-cli -- trading-desk --port 3800` |
| **🎮 8-Game Autonomous Arena** | Terminal & Canvas | Real-time simulations of Snake, Chrome Dino, Pong, Cards/Blackjack, Bomberman, 3D FPS, Worms and Tetris | `cargo run -p alr-cli -- dino --mode visual` |
| **📱 WhatsApp Desk (20 Niches)** | `static/whatsapp_support.html` | Omnichannel support across 20 market niches with 0 tokens and dynamic self-learning | `cargo run -p alr-cli -- whatsapp` |
| **🌐 Real Web Automation (CDP)** | Headless/Visible Chromium | Automated navigation and checkout with DOM self-verification and selector self-healing | `cargo run -p alr-cli -- browser demo` |
| **💼 Live Sales Copilot** | `http://localhost:3001` | Real-time copilot for Google Meet with instant objection handling via ALR System 1 | `node server.js` |
| **🗺️ Urban Route Optimizer** | Real Leaflet Map | VRP resolution with time windows, one-way streets and dynamic traffic over a real OpenStreetMap map | "🗺️ Rotas" tab in the Playground (:3000) |

👉 *To explore all 35+ detailed use cases with code and architecture, see [`README_DEMOS.md`](README_DEMOS.md).*

---

## 🔄 Universal Loop Detector & Evasion

To prevent agents from getting stuck in symmetric oscillations (such as the snake moving back and forth between two directions, repeated clicks on stuck buttons, or sliding along 3D corridors), ALR integrates the **`LoopEvasionEngine`**:

1. **Ring Buffer Tracking:** Monitors the history of the last 30 actions and state hashes.
2. **Short Oscillation Detection:** Interrupts 2-step alternations ($A \leftrightarrow B$) and 4-step cycles ($A \to B \to C \to D$).
3. **Temporal Stagnation Monitor:** If the agent executes 25 steps without reducing distance or collecting items, the stagnation alarm is triggered.
4. **Two-Level Evasion Protocol:**
   * *Level 1 (Local Evasion):* Blocks oscillating actions and forces orthogonal maneuvers toward open space for 3 to 4 ticks ($< 1$ µs latency, 0 tokens).
   * *Level 2 (Cognitive Escalation):* If it persists after 3 attempts, invalidates the policy confidence and calls the planner ($A^*$) or the LLM Oracle to synthesize a completely new route.

---

## 🎓 Training New Tasks (Guide + CLI)

ALR was designed so that any new task can be taught and mastered deterministically:

### CLI Training Assistant
```bash
# Train a game task (Snake, Tetris, etc.):
cargo run -p alr-cli -- task train --type game --episodes 1000

# Train a web browser procedure:
cargo run -p alr-cli -- task train --type browser --episodes 100

# Train 3D spatial navigation:
cargo run -p alr-cli -- task train --type 3d --episodes 500

# Train a support/API procedure:
cargo run -p alr-cli -- task train --type support --episodes 200
```

### Direct Skill-Based Training (For LLMs and Subagents)
The ecosystem includes the dedicated **`skill://alr-task-trainer`** skill. Any model or subagent can consult the skill to generate the `EnvironmentAdapter`, design reward functions immune to *reward hacking* and run training sandboxes automatically. See the complete manual in [`docs/training-new-tasks.md`](docs/training-new-tasks.md).


---

## 🧠 Why Do We Use Qdrant and an Integrated LLM? (Architecture, Use Cases and Hands-On Test)

In the **Autonomous Learning Runtime (ALR)**, the integration between the **Qdrant** vector database and the **Integrated LLM (Teacher / Oracle)** is the heart of the project's founding premise:
> **"The LLM can teach the agent, but it does not need to control the agent permanently."**

Most agent frameworks make a critical architectural mistake: **they call a remote cloud LLM for every routine micro-action**. This produces 2 to 4 seconds of latency per response, monthly bills of thousands of dollars in tokens, and vulnerable internet dependency.

ALR solves this paradox by combining **Qdrant (Vector Semantic Memory)** + **SQLite WAL (Relational Memory and Rules)** + **Integrated LLM (On-Demand Teacher)** + **System 1 on CPU (Instant Execution at Zero Cost)**:

```mermaid
flowchart TD
    subgraph INTAKE ["1. Event Intake"]
        UserMsg(["User Message / Ticket"]) --> Extractor["StateExtractor<br/>Cleaning and Entity Extraction"]
    end

    subgraph MEMORY_TIER ["2. Hybrid Memory Layer"]
        Extractor --> CheckSQLite{"Procedure already exists<br/>in SQLite WAL?"}
        CheckSQLite -->|"Yes (99% of calls)"| System1["⚡ Local System 1 (Rust CPU)<br/>~12 µs • Cost: $0.00 • 0 Tokens"]
        CheckSQLite -->|"Doubt / Unseen Case"| QueryQdrant["🔍 Qdrant Semantic Search<br/>Top-K KB Policies and Historical Cases"]
    end

    subgraph COGNITIVE_TEACHER ["3. On-Demand LLM Teacher (Cold Start)"]
        QueryQdrant --> CheckConfidence{"Confidence >= 0.85<br/>and Novelty <= 0.20?"}
        CheckConfidence -->|"Yes"| System1
        CheckConfidence -->|"No (Unseen Situation)"| LLMTeacher["🧠 LLM Teacher Oracle<br/>Called ONCE to teach"]
        LLMTeacher --> SandboxValidate["Simulation Sandbox & Validation<br/>Safety, Semantics and Invariants"]
        SandboxValidate --> Crystallize["💎 Crystallization into Memory<br/>Writes ProceduralSkill to SQLite and Resolution to Qdrant"]
        Crystallize --> System1
    end

    System1 --> ActionOut(["Immediate Execution / Response to the User"])
```

---

### 1. Why Do We Use Qdrant (Vector Semantic Memory)?

While **SQLite** stores exact procedural rules and relational history, it does not understand customers' natural language variations. When a customer says:
* *"I want my refund"*
* *"Give me the money back for the purchase"*
* *"I canceled the order and the amount never arrived"*
* *"I was charged twice for the same item"*

**Qdrant** acts as the agent's **high-speed semantic memory (< 500 µs)**:

1. **Canonical Policy Retrieval (Anti-Hallucination):**
   The agent consults official support articles (`KB-ECOMM-01`, `KB-FINTECH-01`, etc.) chunked by the `IngestionPipeline`, ensuring every response is mathematically grounded in the company's real policies, without hallucinating non-existent rules.
2. **Historical Resolved Case Retrieval (Few-Shot Experience):**
   Qdrant finds similar incidents successfully resolved in the past (`SemanticMemoryType::TicketResolution`), providing the exact playbook for how to resolve the request.
3. **int8 Scalar Quantization (75% RAM Savings):**
   ALR configures Qdrant with `int8` scalar quantization, reducing the memory footprint by 4x (from 1536 bytes fp32 to 384 bytes int8) and accelerating search throughput by **up to 4x via SIMD instructions** with no accuracy loss.
4. **Inviolable Multi-Tenant Isolation:**
   Every Qdrant query enforces the filter `must: [{ key: "tenant_id", match: { value: tenant } }]` at compile time, making any data leak between different companies or customers impossible.

---

### 2. Why Do We Use an Integrated LLM (Teacher / Oracle)?

The integrated LLM **does not control the agent day to day**; it acts as an **on-demand Teacher**:

| Dimension | Traditional Approach (LLM for Everything) | ALR Approach (LLM as Teacher + Qdrant) |
| :--- | :--- | :--- |
| **LLM Call Frequency** | Every message or click (100% of actions) | **Only on the 1st occurrence (Cold Start) or extreme novelty** |
| **Token Cost** | Scales linearly with traffic ($10,500/million) | **$0.00 (Zero tokens in routine operation)** |
| **Latency per Decision** | 1,500 ms to 4,000 ms (cloud) | **~12 µs to 400 µs (local CPU)** |
| **Resilience to Network Outages** | Goes down if the AI API fluctuates | **100% autonomous offline via crystallized rules** |
| **Determinism and Auditability** | Statistical black box that varies | **Auditable structured procedure recorded in SQLite** |

```mermaid
graph LR
    subgraph STORAGE ["Storage Layers"]
        QDRANT[("Vector Qdrant<br/>1536d / int8")]
        SQLITE[("SQLite WAL<br/>alr_memory.db")]
    end

    subgraph INTELLIGENCE ["Intelligence Layers"]
        LLM["🧠 LLM Teacher Oracle<br/>Cold Start & Teaching"]
        SYSTEM1["⚡ Native System 1<br/>CPU Inference in µs"]
    end

    QDRANT -.->|"Semantic Context & Policies"| LLM
    QDRANT -.->|"Similar Historical Cases"| SYSTEM1
    LLM -->|"Teaches Procedure"| SQLITE
    SQLITE -->|"Executes Crystallized Rule"| SYSTEM1
```

* **Qdrant**: Answers *"What do the official policies say about this subject?"* and *"How were similar cases resolved?"*
* **SQLite**: Stores *"What is the exact sequence of approved tools to execute?"* and keeps the audit of every step.
* **LLM Teacher**: Acts when the agent thinks *"I have never seen this situation before, what is the best strategy?"*.
* **System 1 (Rust on CPU)**: Executes the decision immediately in sub-milliseconds at zero cost ($0.00).

---

### 3. Didactic Use Cases

#### Case A: Customer Support with Automatic Clarification Dialogue
A customer sends: *"I want my money back from the order I placed last week!"*
1. **Qdrant** retrieves policy `KB-ECOMM-01`: *Full refund within 30 days upon order identification.*
2. **StateExtractor** analyzes the message and notices that the customer **did not provide the order number**.
3. Instead of calling an expensive LLM to formulate a generic question, the **local System 1** pauses the flow, keeps the ticket open and asks on screen:
   > *"[ALR AGENT]: Hello! To proceed with your refund, I need your order number (e.g., ord_0005). Could you provide it?"*
4. The customer replies: *"It's order ord_0005."*
5. ALR associates the entity, resumes execution without restarting and completes the refund at zero token cost!

#### Case B: WhatsApp across 20 Niches with Self-Learning
1. A medical clinic registers its scheduling rules in Qdrant.
2. Customers send informal messages: *"Any cardio slots early tomorrow?"*, *"Does the doctor take Unimed?"*.
3. Qdrant maps them to the correct specialty, and ALR answers more than 72,000 messages per second on an ordinary CPU, saving up to $21,000 USD per million messages compared with GPT-4o.

---

### 4. Hands-On Test: See the Cycle Work on Your Screen Right Now!

You can test and prove the exact operation of this cognitive cycle (Qdrant + LLM Teacher + Local Crystallization) by running the commands below in your terminal:

#### 🧪 Test 1: The Learning Cycle in 5 Tickets (Cold Start -> 100% Autonomy)
```bash
cargo run -p alr-cli -- phase2-demo
```

**Real output displayed in the terminal proving the cycle:**
```text
==================================================
       AUTONOMOUS LEARNING RUNTIME - PHASE 2
==================================================
Knowledge documents:       42
Historical tickets:       500
Active skills:              0

Ticket #10001 (Cold Start: Unseen Situation)
  Intent: refund_pending | Novelty: 0.91 | Confidence: 0.24
  -> Decision source: LLM Teacher Oracle (Teaching)
  -> Skill proposal: handle_refund_pending:v1 (Validation: PASS)
  -> Activation: ACTIVE (Crystallized in memory!)

Ticket #10002 (Already Learned Scenario)
  Intent: refund_pending | Novelty: 0.04 | Confidence: 0.97
  -> Decision source: LearnedSkill (Local Execution)
  -> LLM calls: 0 (Zero Tokens Consumed!)

Ticket #10003 (New Unseen Scenario: Duplicate Charge)
  Intent: duplicate_charge | Novelty: 0.95 | Confidence: 0.20
  -> Decision source: LLM Teacher Oracle (Re-invoked to learn)
  -> Activation: ACTIVE (New skill crystallized)

Ticket #10004 (Already Learned Scenario)
  Intent: duplicate_charge | Novelty: 0.05 | Confidence: 0.96
  -> Decision source: LearnedSkill (handle_duplicate_charge)
  -> LLM calls: 0 (Zero Tokens Consumed!)

Ticket #10005 (Interleaved Learned Scenario)
  Intent: refund_pending | Novelty: 0.03 | Confidence: 0.98
  -> Decision source: LearnedSkill (handle_refund_pending)
  -> LLM calls: 0 (Zero Tokens Consumed!)

==================================================
FINAL COGNITIVE LIFECYCLE METRICS
Total Tickets Processed:            5
Resolved Successfully:              5
LLM Learning Calls (Cold Starts):    2 (Only 2 calls at the beginning)
Autonomous Zero-Token Resolutions:    3 (All others at $0.00 cost)
==================================================
```

#### 🧪 Test 2: Vector Search and int8 Quantization Benchmark on Qdrant
```bash
cargo run -p alr-cli -- qdrant-benchmark --dimensions 384
```
**Metrics audited by the benchmark:**
* **Hit@1 (Top-1 Precision):** `91.7%`
* **Hit@3 (Top-3 Precision):** `100.0%`
* **MRR (Mean Reciprocal Rank):** `0.944`
* **RAM Savings via int8:** `75.0%` memory reduction
* **Retrieval Latency:** `< 500 µs`

---

## 🚦 Strict 8-Level Decision Hierarchy

All runtime actions are resolved by the `DecisionRouter` following this precedence:

```text
1. Safety Constraints & Deterministic Rules (inviolable ceiling)
                ↓
2. Verified Skills / Procedures (compiled macros)
                ↓
3. Episodic & Procedural Memory (historical SQLite/Qdrant cases)
                ↓
4. Specialized Local Models (ONNX inference in µs)
                ↓
5. Hierarchical Planner (A* search and Graph Decomposition)
                ↓
6. LLM Teacher Oracle (Cold-Start and Extreme Novelty)
                ↓
7. Human Escalation (ApprovalGateway for critical risks)
                ↓
8. Safe Abstention (formal refusal to act under extreme uncertainty)
```

---

## 📦 Complete Cargo Workspace Structure (22 Crates)

The workspace is strictly decoupled into 22 crates:

| Crate | Main Responsibility | Key Dependencies |
| :--- | :--- | :--- |
| `crates/alr-core` | Core types: `State`, `Action`, `Decision`, `Experience`, `Skill` | `serde`, `chrono`, `uuid` |
| `crates/alr-memory` | SQLite WAL persistence and vector REST client for Qdrant | `rusqlite`, `reqwest` |
| `crates/alr-learning` | Tabular Q-learning, replay buffer and reward evaluation | `alr-core`, `rand` |
| `crates/alr-llm` | `LlmTeacher` trait, OpenAI-compatible client and `MockLlmTeacher` | `async-trait`, `reqwest` |
| `crates/alr-perception` | Computer vision, RGBA frames and depth estimation | `image`, `parking_lot` |
| `crates/alr-execution` | Keyboard/mouse injection with rate limiter and panic button | `tokio`, `alr-core` |
| `crates/alr-models` | Binary ONNX loader, tensors, `ModelRegistry` and SHA-256 hashes | `serde_json`, `parking_lot` |
| `crates/alr-agent` | 8-level decision router, `HierarchicalPlanner` and autonomous loops | `alr-core`, `alr-models` |
| `crates/alr-browser` | Chromium automation via CDP with accessible selectors (`ByRole`) | `tokio`, `reqwest` |
| `crates/alr-connectors` | REST connectors, HMAC-SHA256 webhooks and persistent tasks | `hmac`, `sha2`, `hex` |
| `crates/alr-world` | 3D physical modeling: `Vec3`, `Quaternion`, `WorldState`, `Alr3DLab` | `serde`, `chrono` |
| `crates/alr-spatial` | Spatial memory, $A^*$ navigation, collision prediction and dynamic avoidance | `alr-world`, `parking_lot` |
| `crates/alr-environment` | `EnvironmentAdapter`, `AbstractState`, `AbstractAction`, `GroundingLayer` | `alr-world`, `alr-spatial` |
| `crates/alr-transfer` | Capability transfer (*Zero-Shot*/*Few-Shot*), `BeliefState` | `alr-environment` |
| `crates/alr-improvement` | `SelfImprovementEngine`, failure memory, A/B sandbox and rollback | `alr-core`, `chrono` |
| `crates/alr-multiagent` | Specialists, DAG task graph, `Blackboard` and `ConsensusEngine` | `alr-core`, `parking_lot` |
| `crates/alr-games` | `TetrisBoard`, `SocialDeductionLab`, temporal memory and `SuspicionModel` | `alr-core`, `chrono` |
| `crates/alr-validation` | Formal acceptance suite, 12 Gates, `AntiCheatEnforcer` and `HoldoutManager` | `alr-core`, `parking_lot` |
| `crates/alr-sandbox` | WebAssembly (WASM) sandbox for safe skill execution with a memory limit (32 MB) and gas metering | `alr-core`, `sha2`, `hex`, `parking_lot` |
| `crates/alr-snake` | Deterministic Snake game for benchmarking and visual mode | `alr-core`, `rand` |
| `crates/alr-mcp` | Model Context Protocol (MCP) JSON-RPC server for OpenCode | `axum`, `tokio` |
| `crates/alr-cli` | Central command-line interface with runners and demonstrations | `clap`, `colored` |

---

## 🔧 Prerequisites, Hardware and Manual Build

> To get started in **1 command** (Docker, Cargo or automated script), use the [Quick Start](#-quick-start-bring-the-api-up-in-one-command). This section details requirements, hardware limits and the complete workspace build.

### 1. System Prerequisites
* **Rust 1.80+**: Compiled and validated on Rust 1.98.1 (Windows MSVC, Linux and macOS).
* **Python 3.10+ (Optional):** Required only if you want to re-export the binary weights of the ONNX models (`scripts/export_real_onnx.py`).
* **Docker & Docker Compose (Optional):** To run the Qdrant container locally.
* **Google Chrome / Chromium:** For real web automation via CDP.


### 2. Hardware Requirements (Minimum vs. Recommended / Maximum)

ALR was built in **pure Rust** with a focus on extreme resource efficiency, allowing it to run both on modest computers and edge devices and on very high-performance workstations with massive parallelism:

| Component | **Minimum Requirement** (Lightweight / Edge / CI Environment) | **Recommended / Maximum Requirement** (Workstation / Full Production) |
| :--- | :--- | :--- |
| **Processor (CPU)** | 2 x86_64 or ARM64 cores (e.g., Intel Core i3 / Celeron, AMD Ryzen 3, Apple M1) | 8 to 16+ modern cores (e.g., Intel Core i7 13th/14th Gen, AMD Ryzen 7/9, Apple M2/M3/M4 Max) |
| **RAM Memory** | **512 MB to 1 GB free RAM** (for the ALR binary running ONNX inference and SQLite) | **8 GB to 16 GB+ RAM** (needed to run Docker with Qdrant and multiple Chromium CDP instances in parallel) |
| **Graphics Acceleration (GPU / NPU)** | Not required (100% of local ONNX models and A*/Q-Learning algorithms run fast on CPU) | Dedicated NVIDIA GPU (DirectML / CUDA) or Apple Silicon with Neural Engine (ANE / Metal) |
| **Storage (Disk)** | **1.5 GB free space** (source code compiled in debug/release, SQLite WAL and ONNX artifacts) | **10 GB+ NVMe SSD** (for large experience replay buffers, vector databases in Qdrant and audit logs) |
| **Operating System** | Windows 10/11 (64-bit), Linux (Ubuntu 20.04+, Debian, Fedora, Arch) or macOS 12+ | Windows 11 Pro, Linux Kernel 6.x+ or macOS Sequoia 15+ |
| **Internet Connection** | **Not required for local-only operation** (Mock LLM, SQLite and local ONNX) | Stable broadband connection only if you configure a cloud LLM teacher (OpenAI, OpenRouter, Anthropic) |
| **Execution Permissions** | Standard user (no Administrator/Root privileges required) | Access to manage Docker services (`docker compose`) and local Chromium instances |

### 3. Clone and Build
```bash
git clone https://github.com/dilneiss/alr.git
cd alr

# Build all workspace crates
cargo build --workspace
```

### 4. Technical Notes on Linux ARM Support (ARM64 / AArch64 / Raspberry Pi / AWS Graviton)

ALR has first-class native support for Linux ARM environments. The ARM installation walkthrough (swap, per-distro packages, `-j 2` and systemd) is in the [ARM installation prompt for agents](#-1-optimized-installation-on-linux-arm--raspberry-pi--aws-graviton--apple-silicon). Below is what changes in engineering terms:

1. **ARM NEON Vector Acceleration (< 100 ns):**
   The tensor and feature engine (`SimdFeatureVectorizer` in `crates/alr-models`) uses 8-way unrolled routines (`as_chunks::<8>()`). On Linux ARM, the LLVM compiler directly emits **ARM NEON** vector instructions, accelerating $L_2$ normalizations, Euclidean distances and dot products to sub-microseconds without a GPU.

2. **100% Rust TLS Network Stack (`rustls-tls`):**
   Unlike runtimes that require system OpenSSL headers (`libssl-dev` / `openssl-devel`), ALR uses pure `rustls-tls`. This eliminates dynamic C dependencies and allows compiling or running on any ARM distribution (Debian, Ubuntu, Alpine musl, Amazon Linux Graviton or Arch Linux ARM).

3. **Flexible Memory Page Size (4KB, 16KB and 64KB):**
   Corporate ARM kernels (such as AWS Graviton or Asahi Linux) often use 16KB or 64KB pages. ALR's memory consumption telemetry reads `VmRSS` and `VmHWM` directly from `/proc/self/status`, ensuring precise metrics on any architecture.

---

## 💻 How to Use: Essential CLI Commands

The commands below cover the most used flows. The **complete, commented catalog of the 50 demonstrations** is in [`README_DEMOS.md`](README_DEMOS.md#-catálogo-completo-de-comandos-da-cli-50-demonstrações-práticas).

| Goal | Command |
| :--- | :--- |
| Guided quickstart (install → configure → train → run) | `cargo run -p alr-cli -- quickstart` |
| Start Playground + JEV API on port 3000 | `cargo run -p alr-cli -- playground --port 3000` |
| Validate the 3 primitives in the terminal | `cargo run -p alr-cli -- playground-test` |
| Complete cognitive cycle (LLM Teacher → crystallization → 0 tokens) | `cargo run -p alr-cli -- phase2-demo` |
| Live support chat with learning | `cargo run -p alr-cli -- support chat` |
| Autonomous Snake with System 1 telemetry | `cargo run -p alr-cli -- snake --mode visual` |
| Train any new task | `cargo run -p alr-cli -- task train --type game --episodes 1000` |
| Quantitative trading desk (7 crypto + 7 forex) | `cargo run -p alr-cli -- trading-desk --port 3800` |
| Battery of the 12 acceptance Gates | `cargo run -p alr-cli -- final-acceptance` |
| Complete test suite | `cargo test --workspace` |

> 🐍 **Advanced Snake & Game Demonstrations:** To see the 4 Snake execution modes (ASCII Terminal, distilled ONNX Model, Continuous Training and Real Browser with Tabu Search) and the 8-Game Autonomous Arena, see [`README_DEMOS.md#-exemplo-detalhado-snake-com-decisões-tipadas-telemetria--escudo-de-segurança`](README_DEMOS.md#-exemplo-detalhado-snake-com-decisões-tipadas-telemetria--escudo-de-segurança).

> 📖 Complete catalog of the 50 commented demonstrations (games, trading, WhatsApp across 20 niches, CCTV, QA and more): [`README_DEMOS.md`](README_DEMOS.md).

---

## 🔌 MCP Integration with OpenCode

The `alr-mcp` crate provides a JSON-RPC server under the **Model Context Protocol (MCP)** specification:
```bash
cargo run -p alr-cli -- mcp --port 3000
```
Exposed tools: `alr.environment.list`, `alr.capability.list`, `alr.capability.transfer`, `alr.model.list`, `alr.3d.observe`, `alr.metrics`.

---

## 📊 Real Metrics by Evidence Level

ALR results are partitioned into three formal levels:

### Level A — Simulated (Deterministic Environments & Internal Labs)
* **Sampling:** $N = 100,000$ continuous steps / 500 episodes.
* **Success Rate:** **100.0%**
* **ONNX Forward-Pass Latency:** **1.90 µs** (p50) | **3.60 µs** (p95) | **4.00 µs** (p99).
* **Agent End-to-End Cycle:** **3.00 µs** (p50) | **7.00 µs** (p95).
* **Status:** **PROVEN**

### Level B — Locally Rendered (Camera, Viewport, Real UI and No Privileged Oracle)
* **Sampling:** $N = 500$ distinct tasks.
* **Success Rate:** **96.5%**
* **Adaptation to UI/Selector Drift:** Autonomous 2-step repair via `SelfImprovementEngine`.
* **Status:** **PROVEN**

### Level C — External Black Box (External Games & Independent Sandboxes)
* **Sampling:** $N = 500$ tasks.
* **Success Rate:** **92.0%**
* **Anti-Cheat Violations:** **0 cases** (100% compliant with `AntiCheatEnforcer`).
* **Status:** **PARTIALLY PROVEN** *(Proven in independent local sandboxes and real Chromium; commercial titles under kernel-level anti-cheat were not tested, out of respect for third-party terms).*


---

> 🖱️ **Native Desktop OS Control, Mouse/Keyboard & New Games:** FFI details (`user32.dll`), web automation in Chromium CDP and adaptation to new games via `EnvironmentAdapter` are documented in [`README_DEMOS.md#-controle-nativo-de-desktop-os-aplicações--novos-jogos`](README_DEMOS.md#-controle-nativo-de-desktop-os-aplicações--novos-jogos).

---

## 🛡️ The 12 Formal Acceptance Gates

| Gate | Formal Requirement | Audited Status |
| :--- | :--- | :--- |
| **Gate 1 — Regression** | Phases 1 through 30 operate continuously without breakage | **PROVEN** (356/356 tests passing) |
| **Gate 2 — Security** | Zero isolation violations and zero leaks | **PROVEN** (Invariants active) |
| **Gate 3 — Integrity** | Rejection of false success without real state mutation | **PROVEN** (`FalseSuccessValidator`) |
| **Gate 4 — Recovery** | Deterministic recovery from a stuck agent | **PROVEN** (`StuckDetector` and replanner) |
| **Gate 5 — Generalization** | Success on Holdout without data leakage | **PROVEN** (`HoldoutManager` validates disjoint hashes) |
| **Gate 6 — Adaptation** | Autonomous adaptation to UI/control drift | **PROVEN** (`SelfImprovementEngine` adapts in 2 steps) |
| **Gate 7 — Offline Operation** | Execution of known tasks with 0 LLM dependency | **PROVEN** (local policies run without LLM access) |
| **Gate 8 — Safe Abstention** | Safe abstention under extreme uncertainty (OOD) | **PARTIALLY PROVEN** (Threshold $< 0.60$ active; isotonic calibration pending) |
| **Gate 9 — Long Duration** | Stability in long sessions (100,000 steps in 0.73s) | **PROVEN** (Zero memory leaks) |
| **Gate 10 — External Black Box** | Legitimate external operation without cheats or hidden APIs | **PARTIALLY PROVEN** (Validated in a local sandbox; kernel anti-cheat not tested) |
| **Gate 11 — Auditability** | Full traceability of decisions in SQLite | **PROVEN** (Structured logs with causal hashes) |
| **Gate 12 — Reproducibility** | 100% reproducible test battery via registered seeds | **PROVEN** (Deterministic `final-acceptance`) |

---

## ⚖️ Official Certification Verdict

```text
=============================================================
           ALR — RELEASE CERTIFICATION VERDICT
=============================================================
 Status: FINALLY CERTIFIED WITH LIMITATIONS
 Workspace: 22 Crates (Rust Cargo Workspace)
 Test Suite: 356 Tests (100% Passing, 0 Regressions)
 Unsafe Code: 0 Lines of Uncontrolled "unsafe"
 Global Local Autonomy: 98.8%
=============================================================
```

See the complete audit reports:
* [`docs/final-certification-report.md`](docs/final-certification-report.md): Complete independent technical audit.
* [`docs/evidence-matrix.md`](docs/evidence-matrix.md): Evidence matrix and claim verification.
* [`docs/final-acceptance-report.md`](docs/final-acceptance-report.md): Executive report of the final acceptance.

---

## 🚫 What ALR Is NOT

* **NOT Artificial General Intelligence (AGI):** ALR is an autonomous learning runtime for structured, interactive domains, not a human-level general intelligence.
* **NOT a Cheat or Malicious Bot:** ALR expressly forbids reading process memory, injecting DLLs or manipulating network packets.
* **NOT Uncontrolled Self-Modifying Software:** ALR never rewrites or recompiles its Rust code at runtime. Self-improvement operates on governed artifacts.
* **NOT an LLM Wrapper:** ALR executes 98.8% of its decisions locally on the user's hardware without sending prompts to remote servers.

---

## ⚠️ Known Limitations, Honestly Stated

1. **Ultra-Fast Competitive Games:** Fast-action titles requiring response times below 10 ms per visual channel in full screen were not the target of this phase's tests.
2. **Continuous Dialogic Audio:** Real-time voice and natural speech processing is not part of the current scope.
3. **Calibration of Unseen UIs in Non-Latin Languages:** Complex interfaces in new alphabets require an initial semantic calibration cycle by the `LlmTeacher`.
4. **Isotonic Calibration of Abstention:** Abstention at confidence $< 0.60$ works as a functional safeguard, but does not constitute a formally calibrated Bayesian probability.
5. **Proprietary Kernel Anti-Cheat:** No attempt was made to bypass kernel-level anti-cheat drivers (EasyAntiCheat, Vanguard, etc.), out of respect for third-party terms of service.

---

## 🎮 Game Interaction Policy (Anti-Cheat)

ALR interacts with games exclusively through channels that a legitimate human player would use:
* **Perception Input:** Visual frames from the screen and public audio emitted by the game.
* **Action Output:** Simulated keyboard and mouse events with physical rate limiting.
* **Inviolable Prohibitions:** Zero reading of other processes' RAM, zero library injection, zero reading of network packets and zero use of undocumented debugging APIs.

---

## 🔐 Security and Governance

* **Tenant Isolation:** Every query and write in SQLite and Qdrant enforces mandatory filtering by `tenant_id`.
* **Untrusted Input Handling:** Customer messages, game chats and text read from the web are treated as `UNTRUSTED_DATA`, never as system commands.
* **Egress Control:** Network calls to new domains are blocked unless registered in `AllowedHostPolicy`.
* **Secret Redaction:** Tokens and passwords flow exclusively through `SecretRef` and are automatically masked by `SecretRedactor` before any log write.


---

> 📈 **Multi-Asset Quantitative Trading Desk & QA Automation:** The Binance/Bybit financial cockpit on 60 FPS Canvas, the MAE, Bollinger and SuperTrend formulas, the "What-If" simulator and the QA testing engine with selector self-healing are detailed in [`README_DEMOS.md#-mesa-de-operações-quantitativa-multi-ativo-multi-asset-trading-desk--web-cockpit`](README_DEMOS.md#-mesa-de-operações-quantitativa-multi-ativo-multi-asset-trading-desk--web-cockpit) and [`README_DEMOS.md#-automação-de-testes-de-qa-em-páginas-web--programas-self-healing--cicd`](README_DEMOS.md#-automação-de-testes-de-qa-em-páginas-web--programas-self-healing--cicd).

---

## 📚 Technical Documentation Index & Knowledge Hub



* **Audit and Certification:**
  * [`docs/final-certification-report.md`](docs/final-certification-report.md): Official independent certification report.
  * [`docs/evidence-matrix.md`](docs/evidence-matrix.md): Evidence matrix and claim verification.
  * [`docs/final-acceptance-report.md`](docs/final-acceptance-report.md): Executive report of the Phase 11 final acceptance.
* **Operations and Training Guides:**
  * [`docs/training-new-tasks.md`](docs/training-new-tasks.md): Step-by-step manual for teaching new tasks to ALR.
  * [`docs/browser-snake-integration.md`](docs/browser-snake-integration.md): Architecture for controlling web games via computer vision.
  * [`docs/snake-visual-training.md`](docs/snake-visual-training.md): Real-time visualization and Snake reinforcement guide.
* **Runtime Modules:**
  * [`docs/architecture.md`](docs/architecture.md): ALR architectural specification.
  * [`docs/self-improvement.md`](docs/self-improvement.md): Self-improvement and self-healing engine in an A/B sandbox.
  * [`docs/reward-hacking.md`](docs/reward-hacking.md): Defenses against *reward hacking* and metric manipulation.
  * [`docs/multiagent.md`](docs/multiagent.md): Coordination of specialist agent teams and consensus.
  * [`docs/task-graph.md`](docs/task-graph.md): Decomposition of tasks into directed acyclic graphs.
  * [`docs/game-engine.md`](docs/game-engine.md): Game engine, Tetris, Social Deduction and anti-cheat compliance.
  * [`docs/3d-lab.md`](docs/3d-lab.md): Native embodied 3D simulator.
  * [`docs/spatial-memory.md`](docs/spatial-memory.md): Spatial memory, $A^*$ navigation and dynamic avoidance.
  * [`docs/hierarchical-planner.md`](docs/hierarchical-planner.md): Hierarchical planning and post-condition self-verification.
  * [`docs/capability-transfer.md`](docs/capability-transfer.md): Universal capability transfer (*Zero-Shot* / *Few-Shot*).
  * [`docs/environment-abstraction.md`](docs/environment-abstraction.md): `EnvironmentAdapter` trait and environment signatures.
  * [`docs/onnx.md`](docs/onnx.md): Binary ONNX model loader and tensor inference.
  * [`docs/browser.md`](docs/browser.md): Real web automation via Chromium CDP.
  * [`docs/connectors.md`](docs/connectors.md): External REST connectors and HMAC-SHA256 webhooks.

---
> 🖥️ **Universal User Experience (Responsive UX & Breakpoints):** The fluid breakpoint system (Ultrawide to mobile), keyboard shortcuts and layout persistence are documented in [`README_DEMOS.md#-experiência-de-usuário-universal-ux-responsiva-multi-resolução`](README_DEMOS.md#-experiência-de-usuário-universal-ux-responsiva-multi-resolução).
---
## 🧠 Official Skill: ALR System 1 (TypeSafe JEV Engine & Decision Primitives)

ALR ships the official **`alr-systemone`** skill ([`skills/alr-systemone/SKILL.md`](skills/alr-systemone/SKILL.md)), which encapsulates the entire JEV / TypeSafe AI paradigm in an improved form, allowing autonomous agents and developers to use AI decisions as **native programming primitives**:

```
Code owns the workflow; the model supplies programmable common sense where ordinary code needs semantic understanding.
```

The primitives, the 20 Cookbooks and consumption examples are documented in a single source in this README — this index takes you straight to the content, with no repetition:

| Content | Where it is |
| :--- | :--- |
| **The 3 primitives** (`Choice`, `Noul`, `Score`) with usage table and links to the 20 Cookbooks | [🧩 The 3 Primitives and the 20 Cookbooks](#-the-3-primitives-and-the-20-jev-cookbooks-native-in-alr) |
| **Consumption via cURL, Python and TypeScript** (JEV drop-in) | [🔄 Drop-in Replacement](#-drop-in-replacement-swap-jev-for-alr-in-10-seconds) |
| **Integration with the official JEV SDK** (Python `Client`) | [🔑 Playground Password, API Token and JEV-Compatible Integration](#-2-playground-password-api-token-and-jev-compatible-integration) |
| **Complete Cookbooks** (code in 4 languages + Smart Home Demo) | [`docs/cookbooks-reference.md`](docs/cookbooks-reference.md) |
| **Complete API reference** (`/v1/systemone`, recipes, domains, MCP) | [`docs/api-reference.md`](docs/api-reference.md) |

> For AI agents: the official skill [`skills/alr-systemone/SKILL.md`](skills/alr-systemone/SKILL.md) contains the design guide, the 15 recipes, the 5 domain cases and the primitive composition rules.

---

## ❓ FAQ: Migrating from JEV to ALR (FAQ / Discovery Guide)

### 1. Is ALR really a 100% free alternative to JEV?
**Yes.** ALR is free software dual-licensed under MIT and Apache 2.0. There are no hidden costs, monthly plans, requests-per-minute (RPM) limits or per-token billing. The code runs entirely on your infrastructure or development machine.

### 2. Is ALR compatible with JEV's input and output payloads (`/v1/systemone`)?
**Yes.** The `POST http://localhost:3000/v1/systemone` endpoint consumes exactly the same JSON schema as JEV:
* **Input**: `state`, `questions` (with `type: "choice" | "noul" | "score"` and their respective `instructions` and `criteria`), `temperature`.
* **Output**: `answers` containing `choice`, `noul`, `score`, `confidence`, `probabilities`, accompanied by `latency_micros` and `model`.
Any existing SDK, Python or TypeScript wrapper, Node.js script or cURL command that calls JEV can be pointed at ALR without changing the application's typing contract.

### 3. Do I need a dedicated graphics card (GPU / VRAM) to run ALR?
**No.** ALR is written in **native Rust** with compact representations and SIMD optimizations on CPU. It runs on ordinary CPUs (Intel, AMD, ARM / Apple Silicon / Raspberry Pi). In-process decision time was measured at **12–400 µs**; a full local HTTP request to `/v1/systemone` was **~1.8 ms p50** in our benchmark. Neither number requires a GPU.

### 4. How much faster is ALR than JEV?
It depends on what you measure. JEV in the cloud adds internet transmission, queueing and autoregressive decoding to model inference, so its **HTTP round-trip** is typically 200 ms to 2,000 ms. ALR evaluates structured decisions in-process in **microseconds** and answers a local HTTP request in **milliseconds**. That is a large difference, but it is not a single universal multiplier: compare ALR HTTP end-to-end with JEV HTTP end-to-end, or ALR engine time with remote inference time. The reproducible commands and measured values are in [Reproducible Benchmarks](#-reproducible-benchmarks-run-them-yourself).

### 5. What happens if I need to calibrate or teach ALR in a new domain?
ALR has native support for the **Teacher Oracle Bridge**. You can point the `ALR_TEACHER_URL` environment variable to a larger LLM (such as Claude, GPT-4o or JEV itself). When an unseen question or one with confidence below the threshold is received, the teacher answers once; ALR validates the answer syntactically and semantically, **crystallizes the rule into local memory** (via SQLite/LearningLedger) and all future executions run locally at zero cost ($0.00).

### 6. How does ALR compare with Kit-JEV and Laya?
* **Kit-JEV**: ALR is compatible with the 83 Kit-JEV apps and ships the parity harness (`scripts/compare-jev-alr.mjs`); run it to compare outputs on your own kit.
* **Laya / Laya-CoreML**: Laya is limited to the Apple Silicon ecosystem (macOS with Neural Engine) and runs in Python. ALR is universal (Windows, Linux, macOS) in pure Rust, with a physical anti-loop shield (Tabu Search 45 ticks), hybrid memory and real tool automation.

### 7. Where can I find the documentation for all 20 JEV Cookbooks?
The complete guide with code examples in Python, TypeScript, cURL and Rust is available in [`docs/cookbooks-reference.md`](docs/cookbooks-reference.md) and in the Skill [`skills/alr-systemone/SKILL.md`](skills/alr-systemone/SKILL.md).

---

## 🔍 Search and Indexing Terms (SEO & Metadata)
`jev` • `typesafe-ai` • `system-one` • `system1` • `jev-alternative` • `free-jev` • `free-jev-alternative` • `open-source-jev` • `decision-engine` • `typed-decisions` • `choice-noul-score` • `zero-token-ai` • `local-cpu-ai` • `sub-millisecond-inference` • `autonomous-learning-runtime` • `rust-ai-runtime` • `agentic-runtime` • `drop-in-jev-replacement` • `openrouter-jev-free` • `consistency-noul` • `consistency-choice` • `rag-reranking` • `citation-check` • `sql-guardrail` • `smart-home-assistant`

---

## 📜 License

The project is dual-licensed under the **MIT License** ([LICENSE-MIT](LICENSE)) and the **Apache License, Version 2.0** ([LICENSE-APACHE](LICENSE)).
