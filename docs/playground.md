# Playground and Guided Onboarding

The three-minute onboarding path, guided tutorials and the local web cockpit.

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
| [`docs/quickstart-3-minutes.md`](quickstart-3-minutes.md) | 📄 Document | 180s step-by-step tutorial: Install $\to$ Configure $\to$ Train | Read directly on GitHub / Markdown |
| [`docs/api-reference.md`](api-reference.md) | 📡 API Reference | Complete documentation of all REST endpoints, `/v1/systemone`, 15 Recipes, Domains, Trading Desk and MCP | Read directly or in the **📡 API Docs** tab of the Playground (`http://localhost:3000`) |
| [`docs/cookbooks-reference.md`](cookbooks-reference.md) | 📖 Cookbooks | Exhaustive guide to the 20 official TypeSafe JEV Cookbooks + Smart Home Demo adapted for ALR System 1 | Read directly on GitHub / Markdown |
| [`static/install_and_usage.html`](../static/install_and_usage.html) | 🖥️ Interactive Web | Visual installation guide with OS selector (Win/Linux/Mac) and CLI simulator | `cargo run -p alr-cli -- install-guide` |
| [`static/showcase.html`](../static/showcase.html) | 🌟 Web Showcase | Complete animated demo: cognitive cycle, 20 niches, games and ROI calculator | `cargo run -p alr-cli -- showcase` |
| [`static/whatsapp_support.html`](../static/whatsapp_support.html) | 📱 WhatsApp Desk | Omnichannel hub across 20 niches with live chat and dynamic self-learning | `cargo run -p alr-cli -- whatsapp` |
| [`static/alr_cockpit.html`](../static/alr_cockpit.html) | 📊 Web Cockpit | High-performance observability panel: SIMD, WASM sandbox and telemetry | `cargo run -p alr-cli -- cockpit` |
| [`ALR Official Playground`](http://localhost:3000) | ⚗️ Interactive Web | Main Hub for Testing and Typed Decisions (English UI, Timeline & HUD) | `cargo run -p alr-cli -- playground` |
| [`extensions/alr-voz/`](../extensions/alr-voz/README.md) | 🎙️ Chrome Extension | ALR Voice: real-time browser control by voice connected to ALR System 1 | Load in Chrome (`chrome://extensions`) |
| [`Sales Call Copilot`](../README_COPILOTO.md) | 💼 Web Copilot | Real-time copilot for Google Meet with instant objection handling via ALR System 1 | `node server.js` (`http://localhost:3001`) |
| [`skills/alr-systemone/SKILL.md`](../skills/alr-systemone/SKILL.md) | 🧠 Official Skill | System 1 Typed Decision Engine (Choice, Noul, Score) on local CPU at $0.00 cost | Primitives for agents in Oh My Pi, Claude Code and the JEV SDK |

### ⚗️ Universal Playground & Web Cockpit

ALR ships an **interactive Universal Playground** on port `3000` (`cargo run -p alr-cli -- playground --port 3000`), combining typed decisions in sub-milliseconds, calibrated probability visualization with a DAG Timeline, a Canvas game arena, a SQLite/Qdrant database explorer and token savings telemetry ($0.00 vs $0.0025 Cloud LLM). The UI uses English only; multilingual decision inputs and explicit Portuguese evidence examples remain supported. The game arena has fixed per-game tick intervals, manual restart by default, and a persistent final-result banner. Auto-retry is opt-in and starts the next game or Blackjack hand only after a declared result. Pong ends at seven points, and FPS target practice ends at ten eliminations or ammunition exhaustion. `node scripts/i18n_audit.mjs --check` checks legacy static text dictionary coverage; `node --test scripts/test_playground_games.mjs` exercises the game lifecycle and `node scripts/smoke_playground_browser.mjs` runs an optional Chromium smoke test with local API fixtures.

The Playground registers the 100 kit apps (`examples/kit-jev`) as regular items inside its existing sections: Decisions & Models (builders), Game Arenas (home & games), Databases & Memory (data), Web & OS Automation (voice, support, instant, legal), QA & Governance (trust), Multiagent & Ops (sales, radar, live), and Tutorials & Hub (education). Each item appears in the section submenu and opens in the full-viewport (100%) modal. There is no separate Kit JEV page, and the legacy `/kit` URL redirects to `/`. The 83 decision models are built by the kit's own `lib/decidir.mjs` and executed on the local ALR engine, including the 42 models with a declared answer key. The catalog capabilities are available over HTTP at `GET /api/v1/kit/app/:id`, `POST /api/v1/kit/run` and `POST /api/v1/kit/test-all`; all of them accept a Playground login session or the API token. Details of an app remain available in its full detail panel: every example batch, the editable state/request JSON, each question and rubric, and a **Run on ALR** button that shows the local answer (choice probabilities, noul value, score rubric) next to the answer key with per-question badges. The catalog can be searched and filtered (runnable models, apps with examples, apps with answer key), and the **Test the 83 models with ALR** button keeps the aggregate run. The same capabilities are available over HTTP at `GET /api/v1/kit/app/:id`, `POST /api/v1/kit/run` and `POST /api/v1/kit/test-all`; all of them accept a Playground login session or the API token. Every Kit JEV app opens inside a full-viewport (100%) Playground modal, not in a separate window: ALR starts the Node app (the 17 interactive apps use their own `server.mjs`; the 83 model apps use `apps/modelos/server.mjs`) on a free loopback port with its own data folder under `data/kit_work_runtime/<id>`, and serves it through the same-origin `/__kit_work/:id/...` proxy with an embedded iframe. Closing the modal stops the Node process and revokes its temporary internal Playground session. This managed launcher needs Node.js 22 on `PATH` and the `examples/kit-jev/apps` plus `examples/kit-jev/shared` folders (or `ALR_KIT_WORK_ROOT`); the Docker image installs Node 22 and copies both folders, so remote Playground sessions also load the embedded apps. For the security works `escudo` and `golpe`, the gateway applies local compatibility rules after the ALR engine: clear prompt injection, SQL/XSS/command injection, data exposure and common scam patterns change the verdict, type, action and severity; safe messages are marked as allowed or not a scam. ALR exposes a Jev-compatible `POST /v1/decide` gateway (Playground session or `Authorization: Bearer <ALR_API_KEY>`) so those works can use ALR as their decision engine instead of OpenRouter: set `JEV_GATEWAY_URL=http://localhost:3000` and `JEV_GATEWAY_TOKEN=<ALR_API_KEY>`, then run `node examples/kit-jev/apps/<id>/server.mjs`. For example:

```bash
JEV_GATEWAY_URL=http://localhost:3000 JEV_GATEWAY_TOKEN=<ALR_API_KEY> node examples/kit-jev/apps/golpe/server.mjs
```

Run `node scripts/build_kit_jev_100.mjs` to regenerate the catalog after changing the kit. Run `python scripts/check_kit_playground_e2e.py target/debug/alr --browser --node-works --managed-works` to verify all 100 apps, every example batch, edited states, filters, modals, the aggregate run, the `/v1/decide` gateway and all 17 Node works started against ALR and through the managed Playground runtime.

> 📖 **Complete Playground Visual Guide:** To see the Canvas-style Dual-Sidebar layout, high-resolution screenshots, details of the 6 operational modules and the responsive UX architecture, see the [Official Demo Catalog (README_DEMOS.md#-guia-visual-do-playground-universal-do-alr)](../README_DEMOS.md#-guia-visual-do-playground-universal-do-alr).

```bash
# Start the Universal Playground locally (default port 3000)
cargo run -p alr-cli -- playground --port 3000

# Validate the automated Playground tests in the terminal
cargo run -p alr-cli -- playground-test

# Test the 83 JEV Kit 100 models on the ALR engine (3 dedicated tests)
cargo test -p alr-cli --test kit_jev_100_tests
```
---

## Verify local execution

The Playground sends typed decisions to the ALR Rust runtime. The optional standalone
teacher adapter is separate. Setting `ALR_TEACHER_URL` does not redirect Playground decisions.
The web QA examples use a simulated DOM. Keyboard and mouse demos use dry-run mode.
Geocoding, microphone access and deployment of standalone apps have separate requirements.

From the repository root, run the checks below with Python 3.10+, Node.js 24 and Chromium.
On Windows, append `.exe` to the executable path. Set `CHROME_PATH` if needed.

```sh
cargo build --locked -p alr-cli --no-default-features --bin alr
python scripts/check_playground_local.py target/debug/alr
python scripts/check_playground_local.py target/debug/alr --browser
# Full Kit JEV 100 end-to-end check (all 100 apps, 188 batches, 1431 answer-key checks, browser UI)
python scripts/check_kit_playground_e2e.py target/debug/alr --browser
# Exhaustive browser sweep: open all 100 cards and run all 222 batches in Chrome, plus mobile layout
python scripts/check_kit_playground_e2e.py target/debug/alr --browser --full-ui
# Interactive Node works using ALR as their /v1/decide gateway (all 17 servers started)
python scripts/check_kit_playground_e2e.py target/debug/alr --node-works
# Managed Playground runtime: start, check and stop all 17 works, and open each one in the browser overlay
python scripts/check_kit_playground_e2e.py target/debug/alr --managed-works --browser --full-ui
```

The checks use a temporary data directory, a loopback-only server and synthetic credentials.
The HTTP check submits the presets, catalog, SystemOne examples and module requests.
It fails if a decision reaches the test teacher endpoint. The browser check signs in,
opens each view and exercises the game renderer. These are execution checks, not accuracy benchmarks.
