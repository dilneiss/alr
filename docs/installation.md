# Installation, Credentials and Updates

Complete installation paths, credentials, update procedures and agent prompts. For the short version, see the [Quick Start](../README.md#quick-start).

## ⚡ Quick Start: Bring the API Up in One Command


> 🔑 **The ALR API targets the JEV `/v1/systemone` wire format:**
> It accepts the same input shape (`state`, `questions`, `criteria`), provides the same typed primitives (`Choice`, `Noul`, `Score`) and accepts a Bearer token. This is wire compatibility, not semantic parity with JEV Cloud. Create your token (optional via `ALR_API_KEY`), point the base URL to `http://localhost:3000`, and test your own accuracy thresholds before production.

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

# Local call with the 3 primitives; see docs/benchmarks.md for measured latency.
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
> 📸 **Visual Demos, Cockpits & Screenshots:** The complete visual guide with high-resolution screenshots of the Dual-Sidebar Playground, Trading Cockpit, Database Explorer, 8-Game Arena, Route Optimizer and Tutorial Hub is in [`README_DEMOS.md#-guia-visual-do-playground-universal-do-alr`](../README_DEMOS.md#-guia-visual-do-playground-universal-do-alr).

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
13. **Omnichannel & WhatsApp Automation across 20 Market Niches (Local Execution, No Per-Call API Fee)**
14. **SIMD Hardware Acceleration, WASM Sandboxing and Unified Web Cockpit (Latency < 1 µs and Formal Security)**
15. **Native Desktop OS Control & Adaptation to New Games (Keyboard and Mouse FFI for Windows/OS, Pong & Environment Adapter)**
16. **Safe Stop, Emergency Button & Novelty Abstention (ScreenErrorDetector, GlobalEmergencyStop & OOD)**
17. **New Autonomous Game Genres (Cards/Blackjack, Bomberman, 3D FPS & Ballistic Worms)**
18. **Internal Latency Benchmark (see docs/benchmarks.md for hardware and methodology)**
19. **Autonomous Supervision & Auto-QA (Backlog Reading, Agent Dispatch, Test Execution and Feedback Loop)**
20. **Business & E-Commerce Automation (Product Categorization, Image Attributes on CPU and Email Triage)**
21. **Multidimensional Sentiment Analysis & Emotional Routing (Anger, Doubts, Urgency and Churn in < 10 µs)**
22. **Camera Surveillance & Desktop Notifications (CCTV on CPU < 1 ms, Tripwire and Windows Alerts)**
23. **Advanced Vector Memory in Qdrant (384d/1536d Embeddings, Sparse BM25, int8 Quantization and Hybrid RRF Search)**
24. **JEV Marketing Ops, SEO and Ad Optimization Suite (9 Native Tasks in Rust, $0.00 and Microsecond Latency)**
25. **Quantitative Trading, Crypto and Stock Robot (CryptoTraderEngine, Local Indicators, Inviolable Stop-Loss, Exchange Simulation and Trailing Stop)**
26. **Official Bybit Testnet V5 Connector (HMAC-SHA256 Signature, Order Book, Virtual Balance and Order Dispatch)**
27. **Official Binance Spot Testnet Connector (HMAC-SHA256 Signature, Ticker/Book, Virtual Balance, Klines and Order Dispatch)**
28. **Native JEV System 1 Engine & `/v1/systemone` API (Choice/Noul/Score Typed Decisions on CPU)**
29. **15 Specialized JEV Decision Recipes (Semantic Rerank, Line Search, RAG & Injection Filter, ISO Dates, Markdown Reconstruction, Function Calling, Skill Suggestion, Hierarchical Taxonomy, Field Verification and Feature Extraction)**
30. **5 Real JEV Domain Cases (4 Customer Support Forms, DOM Browser Action Supervision, Drone Telemetry & Risk, Silent API Failure Detection and Media Segment Classification)**
31. **Advanced AgentScope Context Management (Tool Result Offloader with SHA-256 for large outputs and Semantic Context Compactor)**
32. **Background Execution with Wakeup Dispatcher (BackgroundTaskManager with Asynchronous Wakeup Notification for Autonomous Resumption)**
33. **Urban Route Optimizer with Time Windows (VRP-TW, Dynamic Traffic and 50 Stops)**
34. **Multiagent A2A Protocol, Human-in-the-Loop Approval Cards and Real-Time Diff Viewer**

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
