# 🚀 3-Minute Tutorial: From Zero to Your First Autonomous Agent with ALR

> **Goal of this tutorial:** install, configure, train and watch an autonomous agent operating live with **zero token cost and microsecond latency** in under 180 seconds.

---

## ⏱️ Step 1: Install (30 Seconds)

ALR is built in **pure Rust**. There is no heavy interpreter to configure and no dozens of dependencies that break across versions.

Open your terminal and clone the repository:

```bash
git clone https://github.com/dilneiss/alr.git
cd alr
```

Check that the Rust toolchain is ready (requires Rust 1.80+):
```bash
cargo --version
```

---

## ⚙️ Step 2: Zero Configuration (30 Seconds)

Unlike most agent frameworks that require paid OpenAI/Anthropic API keys from the start, ALR runs with **zero configuration**:

* **No Mandatory API Keys:** the runtime ships local inference models, a SQLite database in WAL mode and pre-embedded SIMD vectorizers.
* **Hybrid Memory Ready:** local persistence in `alr_state.db` is initialized automatically on the first run.
* **Qdrant (vector semantic memory):** part of the full stack, it runs through Docker Compose and persists in the `qdrant_storage` volume.

For the Web Playground and the full stack, create the `.env` with random credentials and start Qdrant:

```bash
[ -f .env ] || printf 'ALR_PLAYGROUND_PASSWORD=%s\nALR_API_KEY=%s\n' \
  "$(openssl rand -hex 24)" "$(openssl rand -hex 32)" > .env
docker compose up -d qdrant
curl -fsS http://localhost:6333/readyz   # healthz check passed
export QDRANT_URL=http://localhost:6333
```

---

## 🎯 Step 3: Train and Automate Something New (2 Minutes)

Run the guided 3-minute assistant straight in the terminal:

```bash
cargo run -p alr-cli -- quickstart
```

### What Happens in Seconds:
1. **Kernel Check:** ALR validates the workspace crates, enables the SIMD vectorizer (AVX2/NEON) and loads the secure WebAssembly container (`alr-sandbox`).
2. **Training and Crystallization:** a new autonomous omnichannel support skill with entity extraction and procedural rules is synthesized and saved into local SQLite (`handle_refund_pending:v1`).
3. **Live Execution:** the agent receives a real request, detects the intent, extracts the order number (`ord_9944`) and synthesizes the resolving answer with **0 tokens consumed** and **~13 microseconds** of latency.

Output shown on screen:
```text
==================================================================
   🚀 ALR QUICKSTART TUTORIAL: FROM ZERO TO AGENT IN 3 MINUTES
==================================================================
[STEP 1/3] INSTALLATION & ENVIRONMENT (30 seconds)
  ✔ Rust compiler & Cargo detected and operational
  ✔ ALR crates linked in the workspace
  ✔ Local inference kernel loaded with SIMD and WASM support

[STEP 2/3] ZERO CONFIGURATION (30 seconds)
  ✔ Operational SQLite database initialized (alr_state.db)
  ✔ Vector semantic memory ready (local mode / Qdrant)
  ✔ Zero mandatory external API keys: 100% autonomous offline

[STEP 3/3] TRAIN AND AUTOMATE SOMETHING NEW (2 minutes)
  Training a new autonomous omnichannel support skill...
  ✔ New skill learned and crystallized in SQLite (handle_refund_pending:v1)
  ✔ Automation execution completed successfully!

--- LIVE AUTOMATION RESULT ---
  📩 Input Received   : "I cancelled my order ord_9944 and would like the refund via PIX"
  🎯 Intent Detected  : RefundPending
  📦 Entity Extracted : Order Some("ord_9944")
  ⚡ Real Latency     : 13.50 µs
  💰 Tokens Consumed  : 0 TOKENS ($0.00 cost)
  💬 Answer Generated :
     "Hello Developer! We located your order ord_9944. We confirm that your refund request has already been approved and processed..."
--------------------------------------
🎉 CONGRATULATIONS! YOUR FIRST AUTONOMOUS AGENT IS OPERATIONAL!
```

---

## 🎮 What to Do Next (Pick Your Next Challenge)

Now that your first agent is operational, you can explore the graphical interfaces and interactive environments:

### 1. WhatsApp Web Visual Panel (Omnichannel Across 20 Niches)
Open the complete support center with 20 market niches (healthcare, fintech, real estate, e-commerce, etc.) and a tool to teach new answers live:
```bash
node scripts/launch_live_chat.js
```
*(Or run `cargo run -p alr-cli -- whatsapp` and open `http://localhost:3456`.)*

### 2. Unified Observability & SIMD Cockpit
Open the real-time telemetry panel with a WASM memory monitor (32 MB), throughput statistics (> 70,000 msg/s) and an interactive console:
```bash
cargo run -p alr-cli -- cockpit --port 3500
```
*(Open in your browser: `http://localhost:3500`)*

### 3. Chrome Dino Physics Game (T-Rex Runner)
Watch the agent play the classic Chrome Dino in the terminal with typed decisions and the Cycle Safety Shield:
```bash
cargo run -p alr-cli -- dino --mode visual
```
To train the Dino policy for more episodes:
```bash
cargo run -p alr-cli -- dino --train --episodes 100
```

### 4. One-Million-Message Stress Test
Validate the raw runtime performance by processing 1,000,000 real WhatsApp conversations at zero token cost:
```bash
cargo run -p alr-cli -- support stress-test --count 1000000
```
