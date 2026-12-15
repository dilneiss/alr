# 🎬 ALR Official Demo Catalog & Use Cases

> **Complete guide to the demo projects, hands-on simulations, game arena, web automation, WhatsApp support across the 20 niches, quantitative trading and the 35+ real use cases of the Autonomous Learning Runtime (ALR).**
>
> ⬅️ *Back to the [Main README (Overview, JEV API and Installation)](README.md)*

---

## 📑 Demo Table of Contents

1. [Local Ports and Services](#-local-ports-and-services)
2. [Visual Guide to the ALR Universal Playground](#-visual-guide-to-the-alr-universal-playground)
3. [Universal User Experience (Responsive Multi-Resolution UX)](#-universal-user-experience-responsive-multi-resolution-ux)
4. [Complete CLI Command Catalog (50 Practical Demos)](#-complete-cli-command-catalog-50-practical-demos)
5. [The 35+ Real ALR Use Cases (Phases 1 to 43)](#-the-35-real-alr-use-cases-phases-1-to-43)
6. [Detailed Example: Snake with Typed Decisions, Telemetry & Safety Shield](#-detailed-example-snake-with-typed-decisions-telemetry--safety-shield)
7. [Arena with 8 Autonomous Games (Canvas & Terminal)](#-arena-with-8-autonomous-games-canvas--terminal)
8. [Native Desktop OS, Application & New Game Control](#-native-desktop-os-application--new-game-control)
9. [WhatsApp Automation Guide Across the 20 Niches & ROI Table](#-whatsapp-automation-guide-across-the-20-niches--roi-table)
10. [Multi-Asset Quantitative Trading Desk & Web Cockpit](#-multi-asset-quantitative-trading-desk--web-cockpit)
11. [QA Test Automation for Web Pages & Programs (Self-Healing & CI/CD)](#-qa-test-automation-for-web-pages--programs-self-healing--cicd)
12. [Urban Route Optimizer on a Real Map (OpenStreetMap)](#-urban-route-optimizer-on-a-real-map-openstreetmap)
---

## 🌐 Local Ports and Services

| Service / Demo | Default Port | Exact Command to Run | Browser URL |
| :--- | :---: | :--- | :--- |
| **Universal Playground & JEV API (/v1/systemone)** | `3000` | `cargo run -p alr-cli -- playground --port 3000` | [http://localhost:3000](http://localhost:3000) |
| **Live Sales Copilot (Google Meet)** | `3001` | `node server.js` | [http://localhost:3001](http://localhost:3001) |
| **Quantitative Trading Desk (7 Cryptos + 7 Forex)** | `3800` | `cargo run -p alr-cli -- trading-desk --port 3800` | [http://localhost:3800](http://localhost:3800) |
| **MCP Server (Model Context Protocol)** | `4000` | `cargo run -p alr-cli -- mcp --port 4000` | `POST http://localhost:4000/mcp` |
| **Omnichannel WhatsApp Desk (20 Niches)** | `3000` | `cargo run -p alr-cli -- whatsapp` | [http://localhost:3000/whatsapp](http://localhost:3000/whatsapp) |
| **Unified Telemetry & SIMD Cockpit** | `3000` | `cargo run -p alr-cli -- cockpit` | [http://localhost:3000/cockpit](http://localhost:3000/cockpit) |

---
## ⚗️ Visual Guide to the ALR Universal Playground

The **ALR Playground** is the official unified environment for experimenting with, validating and auditing **everything the ALR ecosystem offers**. It brings together typed decisions in sub-milliseconds, calibrated probability visualization, an arena with 8 autonomous Canvas games, and complete Marketing Ops, Security, Trading and support suites at zero token cost:

<div align="center">
  <br>
  <h2>Dual-Sidebar Layout (Canvas Style) & Typed Decisions (System 1)</h2>
  <img src="static/playground-playground-en.png" alt="ALR Universal Playground - Canvas-style Dual-Sidebar Layout and Reasoning Timeline" width="100%" />
  <p><em>Figure 1: The ALR Playground redesigned in the Dual-Sidebar pattern (icon dock on the far left + secondary sidebar with submenus and live search), showing the vertical Reasoning Timeline (DAG pipeline), the comparative savings HUD ($0.00 local vs $0.0025 Cloud LLM) and calibrated probability bars.</em></p>
  <br>
  <h2>📈 Multi-Asset Quantitative Trading Cockpit (Binance Spot Testnet)</h2>
  <img src="static/trading-desk-hero.png" alt="ALR Live Trading Desk - 7-Asset Quantitative Cockpit" width="100%" />
  <p><em>Figure 2: The ALR Live Trading Desk cockpit operating 7 crypto assets simultaneously with 60 FPS Canvas candlestick charts, a live order book, automatic trailing stop, local technical indicators and a 'What-If' simulator.</em></p>
  <br>
  <h2>🗄️ Operational Database & Qdrant (1536d) Explorer and Inspector</h2>
  <img src="static/playground-database-hero.png" alt="ALR Database Explorer - SQLite WAL and Vector Qdrant" width="100%" />
  <p><em>Figure 3: The Playground's native database explorer inspecting SQLite tables (alr_memory.db, support.db, trading.db) and Qdrant vector collections with int8 scalar quantization and a side drawer for deep JSON inspection.</em></p>
  <br>
  <h2>🎮 Arena with 8 Autonomous Games (Canvas & Three.js 3D with Auto-Retry)</h2>
  <img src="static/playground-games-hero.png" alt="Autonomous Game Arena in the ALR Playground" width="100%" />
  <p><em>Figure 4: The Autonomous Game Arena with 8 games (Snake with anti-collision flood-fill, Dino Runner, Pong 2D, Cards/Blackjack, Bomberman with real damage, Three.js 3D FPS, ballistic Worms and 10x20 Tetris) plus a continuous Auto-Retry button.</em></p>
  <br>
  <h2>🗺️ Route Optimizer on a Real Map (OpenStreetMap, Brazilian ZIP Code & Dynamic VRP)</h2>
  <img src="static/playground-routes-hero.png" alt="ALR Route Optimizer - Routing on a Real OpenStreetMap Map with ZIP Code" width="100%" />
  <p><em>Figure 5: The ALR route optimizer on a real map (OpenStreetMap / Leaflet) autonomously computing the optimal delivery route from the given ZIP code (e.g. 01310-100 Av. Paulista, São Paulo), with numbered pins, a polyline following real roads, traffic telemetry and a complete manifest.</em></p> <!-- i18n-exempt: proper noun "São Paulo" -->
  <br>
  <h2>📚 ALR Knowledge Center & Tutorial Hub (Modern, Scannable UI)</h2>
  <img src="static/playground-tutorials-modern.png" alt="ALR Knowledge Center & Tutorials - Modern and Scannable UI" width="100%" />
  <p><em>Figure 6: The redesigned ALR Knowledge Center and Tutorials interface, with a hero metrics card, categorized cards with thematic icons, a live quick-search bar, a Traditional Approach vs ALR comparison and a 4-step Cognitive Cycle diagram.</em></p>
  <br>
</div>

### 🌟 The 6 Operational Modules Available in the Playground

1. **⚗️ Typed Decisions (System 1):** Evaluation of calibrated probabilities with a vertical Reasoning Timeline (Canva/Figma style), dynamic form, JSON editing and a savings HUD ($0.00 vs $0.000016 vs $0.0025).
2. **🎮 Game Arena (ALR's 8 Games):** High-performance Canvas simulations with autonomous AI and manual controls:
   * 🐍 **Autonomous Snake:** Cycle Safety Shield, Q-Learning and direction probability vector (`UP`, `DOWN`, `LEFT`, `RIGHT`).
   * 🦖 **Chrome Dino Runner:** Parabolic-physics jumping, continuous gravity and cactus dodging.
   * 🏓 **Pong 2D:** Intelligent paddle interception and dynamic returns.
   * 🃏 **Cards / Blackjack:** Real-time bust probability calculation and Stand/Hit decisions.
   * 💣 **Bomberman:** Cross-shaped blast escape via breadth-first search (BFS) and an animated fuse.
   * 🎯 **3D Raycasting FPS:** Smooth aiming, depth-sorted 3D targets and recoil computation.
   * 🐛 **Ballistic Worms:** Ballistic cannon with dynamic wind, angle and parabolic trajectory with craters.
   * 🧱 **Autonomous Tetris:** Rotating and fitting tetrominoes to clear lines.
3. **📈 Marketing Ops & SEO:** The 9 JEV Catalog tasks (Google Ads Triage, Meta Ads Tagging, Landing Page Adherence, Internal Linking, 301 Cannibalization, Thin-Page Gate, etc.).
4. **🛡️ Security, Risk & Vision:** CCTV surveillance with an intrusion tripwire, HTTP 500 error screen detector, extreme OOD novelty detection and emergency stop (Kill Switch).
5. **💰 Quantitative Trading:** Multi-asset monitoring of the Binance Spot Testnet, local technical indicator computation and signal confluence.
6. **💬 Omnichannel & WhatsApp Support:** Support hub across the 20 niches, sentiment analysis with litigation/PROCON detection and email triage.

```bash
# Start the Universal Playground locally (default port 3000)
cargo run -p alr-cli -- playground --port 3000

# Validate the Playground's automated tests in the terminal
cargo run -p alr-cli -- playground-test
```

---

## 🖥️ Universal User Experience (Responsive Multi-Resolution UX)

The **ALR Universal Playground** and every integrated web cockpit were designed and calibrated to deliver an impeccable visualization and control experience at **any screen resolution**, removing the need to zoom out to see forms, buttons or results.

### 1. Fluid Breakpoint System

* **Ultra-Wide Monitors ($\ge 1920\text{px}$ and $\ge 2400\text{px}$ / $3440\times1440$):**
  * The layout expands fluidly to `max-width: 98vw; width: 100%;`, eliminating empty side gutters.
  * Dashboards and metric grids rearrange into 3 to 4 wide columns, widening the DAG timeline and the tabular view space.
* **Standard Desktop ($1441\text{px}$ to $1919\text{px}$ / $1920\times1080$):**
  * Layouts calibrated with proportional `minmax(0, 1fr)` columns that use the full width without clipping.
* **Laptops & Medium Screens ($1101\text{px}$ to $1440\text{px}$ - e.g. $1366\times768$, $1280\times800$, $1440\times900$):**
  * The typed-decisions panel adapts to `160px minmax(360px, 420px) 1fr` with `min-width: 0`, preventing the probability column or submit buttons from overflowing the viewport.
* **Compact Laptops & Tablets ($769\text{px}$ to $1100\text{px}$ - e.g. $1024\times768$):**
  * The secondary menu collapses automatically on load to free up **$270\text{px}$ immediately** for active content.
  * When expanded, it behaves as a floating drawer (*overlay*) without squeezing the workspace.
  * Decision layouts switch to 2 columns with quick-access presets at the top.
* **Portrait Tablets & Smartphones ($\le 768\text{px}$ and $< 500\text{px}$):**
  * Vertical reorganization into a single fluid column with smooth scrolling.
  * Compact navigation dock ($52\text{px}$) with optimized touch targets ($\ge 40\text{px}$).

### 2. Sidebar Control with a Global Shortcut

* **Header Toggle Button (`☰`)**: Instantly toggles the visibility of the secondary module menu.
* **Keyboard Shortcut**: Press <kbd>Alt</kbd> + <kbd>B</kbd> to collapse or expand the sidebars at any time.
* **Smart Persistence**: The user's choice is automatically stored in the browser's `localStorage`.

### 3. Autonomous Panels with Sticky Actions

* Every input and output panel has **isolated vertical scrolling** (`overflow-y: auto; max-height: calc(100vh - 160px)`), ensuring the header and the execution buttons (`sticky-action-bar`) stay visible and clickable without scrolling the whole page.
* The SQLite, Qdrant and CSV tables have dedicated smooth horizontal scrolling (`-webkit-overflow-scrolling: touch`), preserving columns and action buttons at any window width.

### 4. Smooth Vertical Scrolling Across All 23 Views

* The master container `.workspace-views-container` uses `overflow-y: auto !important; height: calc(100vh - 48px);`, while child sections use `height: auto !important;` and rely on the `.page-bottom-spacer` class at the footer (80px to 90px of breathing room). No page clips the bottom cards or traps scrolling.

---

## 💻 Complete CLI Command Catalog (50 Practical Demos)

Run any of the commands below from the repository root:

```bash
# ==============================================================================
# 1. CORE AUTONOMY & DECISION DEMOS
# ==============================================================================

# 1. Autonomous Snake with Computer Vision (Cold Start -> Learning -> Local Autonomy)
cargo run -p alr-cli -- demo

# 2. Customer Support with Qdrant Semantic Memory (0 Tokens in the Routine)
cargo run -p alr-cli -- phase2-demo

# 3. Real Web Automation over Chromium CDP (Login -> Navigation -> DOM Self-Verification)
cargo run -p alr-cli -- browser demo

# 4. REST Connectors and Webhooks with Post-Condition Verification
cargo run -p alr-cli -- external-demo

# 5. ALR Universal Playground / JEV System 1 (Web Interface on port 3000)
cargo run -p alr-cli -- playground --port 3000

# 6. Automated Terminal Validation of the 3 Canonical Playground Scenarios
cargo run -p alr-cli -- playground-test

# 7. Full QA Test Automation (Checkout, Inputs, Asserts and DOM Self-Healing)
cargo run -p alr-cli -- qa-demo

# 8. 3D Embodied Planning in the 3D Lab (A*, Moving Obstacle Avoidance and Inventory)
cargo run -p alr-cli -- 3d demo

# 9. Zero-Shot Skill Transfer to a Never-Before-Seen Environment
cargo run -p alr-cli -- transfer zero-shot-demo

# 10. Formal Acceptance Battery for the 12 Certification Gates
cargo run -p alr-cli -- final-acceptance

# ==============================================================================
# 2. AUTONOMOUS GAME ARENA
# ==============================================================================

# 11. Chrome Dino Runner in the Terminal with Parabolic Physics and Cycle Safety Shield
cargo run -p alr-cli -- dino --mode visual

# 12. Visual ASCII Match of Pong 2D with Paddle Interception
cargo run -p alr-cli -- pong --play

# 13. Cards / Blackjack Game with Real-Time Bust Probability Calculation
cargo run -p alr-cli -- cards --play

# 14. Autonomous Bomberman with Cross-Shaped Fire Escape via Breadth-First Search (BFS)
cargo run -p alr-cli -- bomberman --play

# 15. 3D Raycasting FPS Simulation with Mouse Aim, FOV and Shot Recoil
cargo run -p alr-cli -- fps --play

# 16. Worms Tactical Artillery Duel with Gravity, Wind and Destructible Terrain
cargo run -p alr-cli -- worms --play

# ==============================================================================
# 3. OMNICHANNEL WHATSAPP & SUPPORT ACROSS THE 20 NICHES
# ==============================================================================

# 17. Massive Stress Test: 1 Million WhatsApp Conversations on CPU (> 72,000 msg/s)
cargo run -p alr-cli -- support stress-test --count 1000000

# 18. WhatsApp Desk Web Hub with Interactive Simulation and Dynamic Auto-Learning
cargo run -p alr-cli -- whatsapp

# 19. Multidimensional Sentiment Analysis (Anger, Churn, Urgency and Litigation)
cargo run -p alr-cli -- sentiment-demo

# ==============================================================================
# 4. QUANTITATIVE TRADING & EXCHANGES (BINANCE SPOT & BYBIT V5)
# ==============================================================================

# 20. Trader Bot Simulation with ASCII Charts, Indicators and PnL Statement
cargo run -p alr-cli -- trader-demo --asset BTC-USDT --candles 50

# 21. Continuous Real-Time Execution via Binance Spot Testnet (Trailing Stop and Polling)
cargo run -p alr-cli -- trader-live --exchange binance --asset BTCUSDT --poll-interval 3

# 22. Continuous Real-Time Execution via Bybit Testnet V5 (HMAC-SHA256 Signing)
cargo run -p alr-cli -- trader-live --exchange bybit --asset BTCUSDT --poll-interval 3

# 23. Continuous Execution in the Forex Market via OANDA v20 REST API or Paper Broker
cargo run -p alr-cli -- trader-live --exchange oanda --asset EUR-USD --poll-interval 1

# 24. Local Offline Deterministic Paper Trading
cargo run -p alr-cli -- trader-live --exchange paper --asset BTCUSDT --poll-interval 1 --max-cycles 10

# 25. Live Multi-Asset Trading Desk (7 Cryptos + 7 Forex) on Port 3800
cargo run -p alr-cli -- trading-desk --port 3800

# ==============================================================================
# 5. PERIMETER SECURITY, OS CONTROL AND SAFEGUARDS
# ==============================================================================

# 26. CPU CCTV Surveillance with Intrusion Tripwire and Sound Alerts
cargo run -p alr-cli -- cctv-demo

# 27. Global Emergency Button Demo with Atomic Interruption in 0 µs
cargo run -p alr-cli -- emergency-demo

# 28. HTTP 500 Error Screen and Blue Screen (BSOD) Detector Demo
cargo run -p alr-cli -- screen-error-demo

# 29. Extreme Novelty (OOD) Detection and Safe Abstention Demo
cargo run -p alr-cli -- novelty-demo

# 30. Safe Native Mouse Control (Simulated / Dry-Run Mode)
cargo run -p alr-cli -- mouse-demo

# 31. Enable Physical Control of the Real Cursor on the User's Screen
cargo run -p alr-cli -- mouse-demo --live

# ==============================================================================
# 6. MARKETING OPS, E-COMMERCE AND ANALYTICAL TOOLS
# ==============================================================================

# 32. Complete Walkthrough of the JEV 9-Task Marketing Ops Suite
cargo run -p alr-cli -- marketing-suite --demo

# 33. Hierarchical Classification of an E-Commerce Catalog (> 20,000 items/s)
cargo run -p alr-cli -- categorize

# 34. Extraction of Visual Image Attributes (Colors, White Background and Geometry)
cargo run -p alr-cli -- image-attributes

# 35. Email Triage and Sanitization with Prompt Injection Detection and PII Redaction
cargo run -p alr-cli -- email-triage

# 36. Real Speed Benchmark: ALR System 1 (4.0 µs) vs Cloud VLMs (1.5s)
cargo run -p alr-cli -- benchmark-vlm --iterations 1000

# ==============================================================================
# 7. PLAYGROUND, COCKPIT, MCP AND SUPPORT TOOLS
# ==============================================================================

# 37. Guided Quickstart (installs -> configures -> trains -> runs)
cargo run -p alr-cli -- quickstart

# 38. Visual Installation and Usage Guide (port 3700)
cargo run -p alr-cli -- install-guide --port 3700

# 39. Unified Web Cockpit for Observability and Auto-Learning (port 3500)
cargo run -p alr-cli -- cockpit --port 3500

# 40. MCP (Model Context Protocol) Server on port 4000
cargo run -p alr-cli -- mcp --port 4000

# 41. Local WhatsApp Support Desk Server (port 3456)
cargo run -p alr-cli -- whatsapp --port 3456

# ==============================================================================
# 8. TRAINING, MODELS AND EVALUATION
# ==============================================================================

# 42. Train any new task through the CLI assistant
cargo run -p alr-cli -- task train --type game --episodes 1000

# 43. Capability transfer (Phase 7): zero-shot to an unseen environment
cargo run -p alr-cli -- transfer zero-shot-demo

# 44. Embodied 3D arena: A* planning, moving obstacles and inventory
cargo run -p alr-cli -- 3d demo

# 45. List local ONNX models and registered environments
cargo run -p alr-cli -- model list
cargo run -p alr-cli -- env list

# 46. Snake: distilled ONNX model, policy training and evaluation
cargo run -p alr-cli -- model snake-demo
cargo run -p alr-cli -- snake --train --episodes 500
cargo run -p alr-cli -- snake --evaluate --episodes 100

# 47. Chrome Dino: training, evaluation and execution in the real browser
cargo run -p alr-cli -- dino --train --episodes 100
cargo run -p alr-cli -- dino --evaluate --episodes 50
node scripts/play_dino_in_browser.js

# 48. Runtime latency and memory stability benchmark
cargo run -p alr-cli --bin audit_latency

# ==============================================================================
# 9. AUTOMATED TEST SUITES
# ==============================================================================

# 49. Full suite (523 tests across 103 suites)
cargo test --workspace

# 50. Formal battery of the 12 Acceptance Gates
cargo run -p alr-cli -- final-acceptance
```

---

## 💼 The 35+ Real ALR Use Cases (Phases 1 to 43)

### Case 1: Dynamic Game Control (Snake)
The agent controls the snake by observing screen pixels and acting through the keyboard, without reading internal memory variables:
1. Captures the screen and detects the head, body and food through computer vision on `RawImage`.
2. Builds the state vector with danger sensors in all 4 directions.
3. Queries the local policy and injects asynchronous keyboard commands (`UP`, `DOWN`, `LEFT`, `RIGHT`).
4. Learns continuously through Q-Learning and replay buffers, reaching **99.2% local autonomy**.

### Case 2: Support with Semantic Memory & Interactive Clarification Dialog
Acts as automated technical support for e-commerce/SaaS with LLM-level autonomous reasoning:
1. Receives a ticket or live chat message and extracts the intent (`refund_pending`, `duplicate_charge`, etc.) and entities (`order_id`, `email`, `transaction_id`).
2. **Autonomous Detection of Missing Data:** If the customer requests a refund or an investigation without providing the order number or transaction ID, the agent autonomously decides to pause tool execution, keeps the ticket open and **asks for the missing data directly in the screen/chat**.
3. **Context Resumption and Autonomous Execution:** When the customer replies with the pending information (e.g. `"The order number is ord_0005"`), the agent recovers the pending context, associates the new data, resumes execution without restarting the flow and resolves the request.
4. Retrieves policies and similar historical cases from **Qdrant**.
5. On first occurrence, the LLM teaches the procedure: `get_order` $\to$ `get_payment` $\to$ `get_refund_policy` $\to$ `send_ticket_reply`.
6. The procedure is validated in the simulation Sandbox and stored as a `ProceduralSkill`.
7. Identical future tickets are resolved locally with **zero LLM calls**.

### Case 3: Real Web Automation in the Browser (Chromium CDP)
Operates complete web applications:
1. Opens real Chromium instances and authenticates on the `/login` form.
2. Navigates to work queues and resolves semantic targets (`ByRole`).
3. Submits data and verifies the real state mutation in the DOM (toast notifications and thread update).
4. If the application layout changes (e.g. migration from WebApp V1 to V2), the agent detects the drift and repairs the skill in 2 attempts without stalling.

### Case 4: Operating External Systems and Real Connectors
1. Validates HMAC-SHA256 webhook signatures and deduplicates events in the `EventStore`.
2. Creates tasks in the `TaskQueue` and executes calls through `HelpdeskSaaSConnector` or `RestConnector`.
3. Applies post-condition verification (reads the subsequent state from the external system before marking the task as complete).
4. Suspends execution and calls for human supervision via the `ApprovalGateway` on high financial-risk operations.

### Case 5: Local Specialized Models, ONNX Inference & Typed Decisions (JEV / Laya Paradigm)
Runs System 1 decision models in sub-milliseconds with calibrated probabilities:
1. **Typed Decision Primitives (`TypedJudge`):** Supports `Choice` (weighted categorical selection with a softmax probability distribution), `Score` (normalized ordinal/continuous evaluation) and `Noul` (calibrated boolean evaluation of propositions) without generating a single text token.
2. **Rigorous Calibration & Brier Loss:** Evaluates calibration error via `calculate_brier_score` and the informational entropy of the distributions.
3. Loads real `.onnx` graphs and validates the SHA-256 signature of the binary weights.
4. Monitors Out-Of-Distribution (OOD) via `DistributionShiftDetector`.
5. If the state is out of distribution, it abstains immediately and calls in the planner or the LLM Oracle.

### Case 6: 3D Embodied Autonomy & Hierarchical Planning
Decomposes macro goals (*"find and collect the blue artifact"*) into spatial subgoals in the **ALR 3D Lab**:
1. Builds the `WorldState` from the 3D camera without accessing the internal oracle.
2. Plots collision-free routes via $A^*$ and dodges moving dynamic obstacles.
3. Self-verifies physical possession of the item in the inventory before declaring success.

### Case 7: Capability Transfer & Generalization
Learns a capability in environment $A$ and reuses it in never-seen environments:
1. Decouples cartesian coordinates into topological relations (`RelativeDirection`, `DistanceCategory`).
2. Transfers navigation and collection capabilities *Zero-Shot* to Environment $B$ with **96.5% success**.
3. Adapts in a few steps (*Few-Shot*) to new dynamic barriers in Environment $C$.

### Case 8: Autonomous Self-Improvement & Self-Healing
1. On detecting failures (e.g. selector drift on web pages or insufficient collision perimeters), it triggers the `RootCauseAnalyzer`.
2. The `HypothesisEngine` designs a fix and runs A/B experiments in a sandbox.
3. If the candidate beats the baseline without violating safety invariants, it is promoted to a new skill version with atomic rollback support (`rollback_skill`).

### Case 9: Specialized Multi-Agent Coordination
Receives complex goals and decomposes them into a directed acyclic graph (`TaskGraph`):
1. Specialists (`Researcher`, `Executor`, `Verifier`, `Critic`, `RedTeam`) execute steps in parallel.
2. Data and evidence are shared on the structured `Blackboard`.
3. Decision conflicts are arbitrated by evidence-weighted consensus, with immediate failover if an agent goes down.

### Case 10: Game Autonomy Engine (Tetris, Social Lab & External)
1. **Tetris:** Evaluates piece placement, computes aggregate height and holes with lookahead of upcoming pieces.
2. **Social Deduction Lab:** Operates crewmates and impostors, completes spatial tasks, records sightings in `TemporalGameMemory` and computes probabilistic suspicion without hallucinations.
3. **External Games:** Operates external game windows purely through vision and keyboard input, without access to internal memory.

### Case 11: Adversarial Validation & Final Certification
Subjected to 12 Formal Acceptance Gates covering absence of regressions, anti-cheat defenses, offline resilience and black-box operation, earning the official **`CERTIFIED WITH LIMITATIONS`** rating.

### Case 12: Chrome Dino Runner (Rust Simulator & Computer Vision in the Browser)
A complete, auditable environment for Google Chrome's classic offline game (`chrome://dino`):
1. **Deterministic Physical Simulator in Rust:** Implements real discrete gravity physics ($g = -0.8$), parabolic-arc jumping ($v_y = 12.0$), progressive horizontal speed ($6.0 \to 13.0$ px/tick), ground ducking (height reduction from $48 \to 26$ px) and accelerated mid-air falling.
2. **Obstacle Diversity:** Ground cacti and Pterodactyls at 3 calibrated altitudes (low, medium and high).
3. **System 1 Typed Decision & Cycle Safety Shield:** Evaluates the danger window with `Choice` (`RUN`, `JUMP`, `DUCK`) and `Noul` (imminent danger risk), with deterministic shield intervention in microseconds ($\approx 35$ µs).
4. **Real Web Automation via Computer Vision (Puppeteer):** Pixel scanning of the `<canvas>` via `getImageData` without reading internal variables, driving native keys and automatic restart.

### Case 13: Omnichannel & WhatsApp Automation Across 20 Niches at Zero Token Cost
1. **20 Native Niches:** Modeled by the `BusinessNiche` enum and managed by the `NicheRegistry`.
2. **Omnichannel Response Pipeline via Webhook:** Integration with Evolution API, Z-API, Baileys and the Meta Cloud API.
3. **Response Synthesis with Knowledge Base Articles:** Empathic, humanized interpolation based on `KB-001` through `KB-012`.
4. **Real-Time Dynamic Auto-Learning:** Instant crystallization of new response patterns in SQLite at zero token cost.
5. **1,000,000-Message Stress Test:** Throughput above **72,000 msg/s** on commodity CPUs.

### Case 14: SIMD Acceleration, WASM Sandboxing and Unified Web Cockpit
1. **SIMD Mathematical Vectorization (AVX2 / ARM NEON):** $L_2$ normalization, dot product and euclidean distances with 8-way unrolled loops (< 100 ns).
2. **Atomic Lock-Free Ring Buffer:** Enqueueing with latency below 500 ns and no mutex contention.
3. **WebAssembly Sandbox (WasmSkillSandbox):** Strict 32 MB linear memory limit and gas accounting to abort infinite loops.

### Case 15: Physical Desktop OS Mouse and Keyboard Control
1. **Low-Level Native FFI:** Smooth movement (`smooth_move`), clicks, double clicks, drag and scroll via `user32.dll`.
2. **Native Keyboard:** Physical character-by-character typing into the focused application.
3. **Safety Lock:** Requires `ALR_ALLOW_REMOTE_OS_CONTROL=true` for network commands, preventing unauthorized control.

### Case 16: New Autonomous Game Genres (Cards, Bomberman, 3D FPS, Worms & Pong)
1. **Blackjack:** Bust probability calculation and optimal standing.
2. **Bomberman:** Cross-shaped bomb escape via breadth-first search (BFS).
3. **3D FPS:** Three-dimensional smooth aiming through mouse coordinates, FOV and shot recoil.
4. **Worms:** Turn-based ballistic artillery with gravity and dynamic wind.
5. **Pong:** Intelligent 2D paddle interception.

### Case 17: Safe Stop, Global Panic Button and Novelty-Based Abstention (OOD)
1. **ScreenErrorDetector:** Visual recognition of HTTP 500/503 errors, crashes and blue screens.
2. **GlobalEmergencyStop:** Atomic interruption in 0 µs via code, trigger file or panic keys.
3. **Extreme Novelty Abstention:** Freezes physical actions if confidence is $< 0.50$ on unseen states.

### Case 18: Autonomous Supervisor & Auto-QA (Agent Meta-Orchestration)
1. Consumes task queues (Web, Desktop or CLI).
2. Dispatches the specification and monitors execution completion.
3. Extracts test commands and runs the physical validation.
4. If the test fails, feeds the exact error back to the agent until 100% approval is reached.

### Case 19: E-Commerce Automations (Categorization and Image Attributes on CPU)
1. **ProductCategorizerEngine:** Hierarchical classification of more than 50,000 products/s with no token cost.
2. **VisualAttributeExtractor:** Identification of colors, geometric shape and white-background compliance for marketplace studios.

### Case 20: Corporate Email Triage and Protection
1. **Anti-Prompt Injection Protection:** Detection of hidden injections in HTML (`display:none`, comments).
2. **PII Redaction:** Anonymization of CPFs, CNPJs and cards.
3. **Smart Routing:** Replies with canonical articles and escalation to human approval for cancellations or litigation.

### Case 21: Multidimensional Sentiment Analysis and Emotional Routing
1. Real-time matrix of anger, doubt, praise, legal threat and churn risk processed in < 10 µs.
2. Automatic routing to the Ombudsman, VIP Retention, Finance or N1 Self-Service.

### Case 22: CCTV Surveillance and Desktop Notifications
1. Temporal motion detection and morphological classification (Person, Vehicle, Suspicious Package) in real time (< 1 ms/frame).
2. Perimeter tripwire that fires a visual and audible notification on restricted-area intrusion.

### Case 23: Vector Semantic Memory in Qdrant
1. 1536d embeddings with strict $L_2$ normalization.
2. BM25 sparse vectorization for exact terms and technical IDs.
3. int8 scalar quantization (75% RAM reduction) and RRF hybrid search.

### Case 24: Marketing Ops, SEO and High-Performance Ads Suite (JEV Suite)
The 9 native tasks of the JEV catalog implemented in Rust at $0.00 cost and microsecond latency:
1. Search-Term Triage (Google Ads).
2. Creative Tagging (Meta Ads).
3. Landing Page Match (promise adherence).
4. Internal Link Map (Noul boolean decision for internal structure).
5. Cannibalization Detector (identification and 301 mitigation).
6. Thin-Page Gate (content quality and depth gate).
7. Citation Checks (LLM GEO Share of Voice).
8. Who Got Cited Instead (competitor monitoring).
9. Converting Terms with No Page (revenue-oriented SEO agenda).

### Case 25: Quantitative Trading, Crypto and Exchange Bot (CryptoTraderEngine)
1. More than 20 local technical indicators (RSI, MACD, Bollinger, ATR, Ichimoku Kumo, VWAP, Keltner, etc.).
2. Arena with 400 concurrent competing profiles (200 Crypto + 200 Forex) and per-asset Champion selection.
3. Official connection to Binance Spot Testnet, Bybit Testnet V5 and OANDA v20 REST.
4. Dynamic trailing stop, position sizing by the Kelly Criterion and strict risk control.

### Case 26: Interactive Typed Decisions Playground (ALR System 1 Engine)
A complete visual environment on port 3000 with:
* Vertical Reasoning Timeline (DAG pipeline).
* Comparative savings HUD in dollars ($0.00 vs $0.0025 Cloud LLM).
* Dynamic Choice, Noul and Score forms with calibrated probability bars.

### Case 27: Operational and Vector Database Explorer and Inspector
A visual interface to inspect SQLite tables (`alr_memory.db`, `support.db`, `trading.db`) and Qdrant vector collections, with a JSON inspection drawer and strict anti-SQL Injection validation.

### Case 28: Computer Vision, Product Attributes and Screen Error Detection on CPU
Analytical extraction on the local CPU in < 100 µs of image attributes and error screens, with no GPU required.

### Case 29: CCTV Perimeter Surveillance with Tripwire
Continuous 15 FPS monitoring with virtual barriers and Win32 / desktop sound alerts.

### Case 30: Automatic Discovery of E-Commerce Categories
Cataloging with dynamic auto-learning and throughput above 50,000 products/s.

### Case 31: Autonomous Route Optimization on a Real Map (OpenStreetMap, ZIP Code and VRP)
VRP solving with time windows, one-way streets and dynamic traffic over a real Leaflet/OpenStreetMap map.

### Case 32: Batch CSV Decision Workbench on CPU
Processing and export of CSV spreadsheets with throughput above 50,000 rows/s.

### Case 33: The 5 Specialized JEV Decision Recipes
AmountExtractor, PhoneValidator, EntityAligner, CitationChecker and SqlGuardrail, native in Rust.

### Case 34: A2A (Agent-to-Agent) Protocol & HitL Approval Cards
Structured communication between agents, human approval cards and a real-time diff viewer.

### Case 35: Universal Learning Cycle in the Playground
Local response suggestion, confirmed human correction and immediate deterministic reuse at zero cost.

### Case 43: Intelligent Social Security WhatsApp
Instant triage, entity extraction from social security legislation (INSS, LOAS), legal viability score and automatic handover via a `wa.me` link.

---

## 🐍 Detailed Example: Snake with Typed Decisions, Telemetry & Safety Shield

The snake game ships with the **Typed Decisions (System 1)** engine, the **Cycle Safety Shield** and real-time probability telemetry:

1. **Visual Mode in the Terminal (ASCII Animation + Real-Time Telemetry):**
   ```bash
   cargo run -p alr-cli -- snake --mode visual
   ```
   * *What you will see:* The board rendered in real time (~120ms/step), the executed action, the confidence, the probability vector for each direction (`UP:X% | DOWN:Y% | LEFT:Z% | RIGHT:W%`), the inference latency in microseconds and the `Cycle Safety Shield` alert when a dangerous route is intercepted.

2. **Snake Distilled ONNX Model Demo:**
   ```bash
   cargo run -p alr-cli -- model snake-demo
   ```
   * *What you will see:* Batch training, instant distillation into an `.onnx` artifact, SHA-256 verification and tensor inference with sub-millisecond response times.

3. **Continuous Policy Training and Updates:**
   ```bash
   # Train 500 episodes and persist to SQLite:
   cargo run -p alr-cli -- snake --train --episodes 500

   # Evaluate the survival rate and average score:
   cargo run -p alr-cli -- snake --evaluate --episodes 100
   ```

4. **Real Browser (Google Chrome via Computer Vision + Tabu Search Memory):**
   ```bash
   node scripts/play_in_browser.js
   ```
   * *What you will see:* Chromium opening the real game screen on `wutools.com`, reading the screen pixels through computer vision and automatically breaking stalls via a 45-tick Tabu Search quarantine.

---

## 🎮 Arena with 8 Autonomous Games (Canvas & Terminal)

ALR integrates a complete arena of autonomous games to prove that the cognitive core operates with dynamic real-time control (< 40 µs):

1. **🐍 Autonomous Snake:** Cycle Safety Shield, tabular Q-Learning and direction probability vector (`UP`, `DOWN`, `LEFT`, `RIGHT`).
2. **🦖 Chrome Dino Runner:** Parabolic-physics jumping, discrete gravity and dodging of ground cacti and pterodactyls.
3. **🏓 Pong 2D:** Intelligent paddle interception and predictive returns in a closed arena.
4. **🃏 Cards / Blackjack:** Real-time bust probability calculation and Stand/Hit decisions.
5. **💣 Bomberman:** Countdown bomb detonation and cross-shaped blast escape via breadth-first search (BFS).
6. **🎯 3D Raycasting FPS:** Three-dimensional smooth aiming, depth-sorted targets and shot recoil computation.
7. **🐛 Ballistic Worms:** Artillery cannon with dynamic wind, gravity and terrain destruction into craters.
8. **🧱 Autonomous Tetris:** Rotating and fitting tetrominoes with piece lookahead for continuous line clears.

---

## 🖱️ Native Desktop OS, Application & New Game Control

ALR was built to answer "yes" and prove in practice three fundamental questions of autonomous automation:

### 1. Can the system control my computer's mouse to perform an action?
**YES.** The runtime has two integrated layers of mouse control:
* **Web Browser (Chromium CDP):** The `alr-browser` module (`ChromiumCdpDriver`) dispatches native pointer events, clicks accessible selectors (`ByRole`), fills form fields and interacts with any web page.
* **Desktop Operating System (Windows / Native OS):** The `alr-execution` module implements `NativeDesktopMouseController` through direct FFI with the Windows API (`user32.dll` via `SetCursorPos`, `GetCursorPos` and `mouse_event`). ALR is able to:
  * Smoothly move the physical mouse cursor on the user's monitor (`smooth_move`).
  * Fire real left clicks, right clicks and double clicks (`click`, `right_click`, `double_click`).
  * Perform drag-and-drop operations (`drag`) and mouse wheel scrolling (`scroll`).
  * Has a formal safety mode with an emergency button (`SafeInputController`), `GlobalEmergencyStop` and a `dry_run` mode for tests and audits (`cargo run -p alr-cli -- emergency-demo`).
  * To test on your screen: `cargo run -p alr-cli -- mouse-demo` (safe mode) or `cargo run -p alr-cli -- mouse-demo --live` (controls the real cursor).

### 2. Can the system control any application I grant access to and do what I train it to do?
**YES.** ALR adopts a 3-way multimodal strategy to control any application authorized by the user:
1. **Web Applications (SaaS, CRMs, ERPs, WhatsApp Web, E-Commerce):** Semantic control via `alr-browser` with resilient element resolution, DOM mutation self-verification, autonomous search and price comparison (`cargo run -p alr-cli -- web-demo`).
2. **Applications with REST APIs & Webhooks (Banks, Helpdesks, Microservices):** Auditable external mutations via `alr-connectors` with idempotency keys, HMAC validation and mandatory post-condition verification.
3. **Native Desktop Applications (Any window open on Windows/Linux/macOS):**
   * **Perception:** `alr-perception` (`ScreenCapturer` / `CaptureRegion` / `ScreenErrorDetector`) captures the application window or the whole screen into image frames (`RawImage`) and identifies error screens and critical failures (`cargo run -p alr-cli -- screen-error-demo`).
   * **Reasoning & Procedure:** `SupportAgent` and `ProceduralSkill` record action sequences (*"click button A $\to$ type text B $\to$ press Enter"*).
   * **Actuation:** `NativeDesktopMouseController` moves the mouse and clicks the window's visual element, while `NativeDesktopKeyboardController` types the characters via `type_text` directly into the focused application.

### 3. Can the system play a new game?
**YES.** ALR's architecture was designed around the universal contract of the **`EnvironmentAdapter`** trait (`crates/alr-environment/src/lib.rs`). Any new game can be integrated in under 100 lines of code by implementing 4 fundamental methods:
* `reset(seed)`: Restarts the match and generates the initial state.
* `observe()`: Returns the observation (normalized feature vector or screen capture via computer vision).
* `act(action)`: Sends the action (mouse, physical keyboard or engine event).
* `is_terminal()`: Indicates victory, defeat or episode end.

**Proven Examples in the Repository:**
* **Snake:** 4-direction control with pixel vision and Q-Learning.
* **Chrome Dino:** 30 Hz parabolic physics, gravity, Time-To-Impact (TTI) computation and Cycle Safety Shield.
* **Tetris:** Piece lookahead, aggregate height computation and hole prevention.
* **Pong (New Game Added in Phase 16):** In `crates/alr-games/src/pong.rs`, ALR implements a complete ball-interception environment with continuous physics and return rewards, demonstrating how the same cognitive core learns and plays any new game (`cargo run -p alr-cli -- pong --play`).

---

## 📱 WhatsApp Automation Guide Across the 20 Niches & ROI Table

### ROI Comparison Table: Cloud LLMs vs Local Autonomous ALR

| Operational Metric | Cloud LLM APIs (GPT-4o / Claude 3.5) | ALR Autonomous Learning Runtime (Local Rust) | ALR Competitive Advantage |
| :--- | :--- | :--- | :--- |
| **Cost per 1,000,000 Messages** | **$10,500.00 to $21,000.00 USD** | **$0.00 USD (Zero Cost)** | **100% cost savings** |
| **Average Latency per Response** | $1,500\text{ ms} \text{ to } 4,000\text{ ms}$ | **$13.5\text{ µs}$** | **$100,000\times$ faster** |
| **Processing Throughput** | $20 \text{ to } 50\text{ msg/s}$ (subject to *Rate Limits*) | **$> 72,000\text{ msg/s}$ on a commodity CPU** | **Handles Black Friday peaks with no queue** |
| **Data Privacy & LGPD** | Customer data sent to US servers | **100% On-Premise / Air-Gapped** | **Full regulatory compliance** |
| **Resilience to Network Outages** | Unavailable if the AI API goes down | **100% Operationally Offline** | **Zero third-party dependency** |
| **Auto-Learning of Responses** | Requires a new, costly fine-tuning run ($$$) | **Instant crystallization in SQLite** | **Learns from a single example at no cost** |

### Catalog of the 20 Supported Business Niches at Zero Cost

<!-- i18n-exempt:start — sample Brazilian customer messages (data fixtures) -->
| ID | Business Niche | Icon | Canonical Article (KB) | Sample Real WhatsApp Message | Autonomy Status |
| :--- | :--- | :---: | :--- | :--- | :--- |
| 1 | **E-commerce & Retail** | 🛒 | `KB-ECOMM-01` | "Cancelei meu pedido ord_1024 e quero meu reembolso" | **PROVEN (0 Tokens)** |
| 2 | **Fintech & Digital Banks** | 💳 | `KB-FINTECH-01` | "Cobrança duplicada no cartão pay_8892 do banco digital" | **PROVEN (0 Tokens)** |
| 3 | **SaaS & B2B Platforms** | 💻 | `KB-SAAS-01` | "Upgrade de plano Pro e erro 500 no webhook de API" | **PROVEN (0 Tokens)** |
| 4 | **Healthcare, Clinics & Telemedicine** | 🏥 | `KB-HEALTH-01` | "Agendar consulta com cardiologista e preparo de exame" | **PROVEN (0 Tokens)** |
| 5 | **Education, Courses & EdTech** | 🎓 | `KB-EDTECH-01` | "Concluí o curso e quero meu certificado autenticado" | **PROVEN (0 Tokens)** |
| 6 | **Real Estate & Rentals** | 🏢 | `KB-IMOB-01` | "Preciso da 2ª via do boleto de aluguel do contrato ord_3311" | **PROVEN (0 Tokens)** |
| 7 | **Telecom & ISPs** | 📡 | `KB-ISP-01` | "Internet fibra sem sinal desde cedo, preciso de visita técnica" | **PROVEN (0 Tokens)** |
| 8 | **Travel & Hospitality** | ✈️ | `KB-TRAVEL-01` | "Voo cancelado e remarcação da reserva do localizador ord_9912" | **PROVEN (0 Tokens)** |
| 9 | **Delivery & Food** | 🍔 | `KB-FOOD-01` | "Meu pedido de almoço ord_4401 está atrasado há 40 minutos" | **PROVEN (0 Tokens)** |
| 10 | **Insurance & 24h Assistance** | 🛡️ | `KB-INSUR-01` | "Meu carro quebrou na rodovia e preciso acionar o guincho 24h" | **PROVEN (0 Tokens)** |
| 11 | **Logistics & Freight Carriers** | 🚚 | `KB-LOG-01` | "Rastrear o status da carga do conhecimento CT-e ord_5521" | **PROVEN (0 Tokens)** |
| 12 | **Automotive & Repair Shops** | 🚗 | `KB-AUTO-01` | "Agendar revisão de 30.000 km na oficina mecânica do veículo" | **PROVEN (0 Tokens)** |
| 13 | **HR & Payroll** | 👥 | `KB-RH-01` | "Preciso da 2ª via do meu holerite do mês passado no DP" | **PROVEN (0 Tokens)** |
| 14 | **Legal & Law Firms** | ⚖️ | `KB-LEGAL-01` | "Andamento atualizado do meu processo judicial com advogado" | **PROVEN (0 Tokens)** |
| 15 | **Aesthetics, Beauty & Barbershops** | ✂️ | `KB-BEAUTY-01` | "Agendar horário para corte e barba na barbearia estética" | **PROVEN (0 Tokens)** |
| 16 | **Gyms & Fitness** | 🏋️ | `KB-GYM-01` | "Vou viajar e preciso trancar minha matrícula da academia" | **PROVEN (0 Tokens)** |
| 17 | **Pets & Veterinary Clinics** | 🐾 | `KB-PET-01` | "Agendar vacina anual V10 e consulta para meu cachorro pet" | **PROVEN (0 Tokens)** |
| 18 | **Solar Energy & Utilities** | ☀️ | `KB-SOLAR-01` | "Status da homologação do meu sistema solar fotovoltaico" | **PROVEN (0 Tokens)** |
| 19 | **Events, Concerts & Tickets** | 🎟️ | `KB-EVENT-01` | "QR Code do ingresso para o show festival deste sábado" | **PROVEN (0 Tokens)** |
| 20 | **Construction & Renovation** | 🏗️ | `KB-CONST-01` | "Previsão de entrega do material de construção para a obra" | **PROVEN (0 Tokens)** |
<!-- i18n-exempt:end -->

---

## 📈 Multi-Asset Quantitative Trading Desk & Web Cockpit

<div align="center">
  <img src="static/alr-logo.webp" alt="ALR Official Logo" width="120" />
  <br/><br/>
  <img src="static/trading_desk.png" alt="ALR Multi-Asset Quantitative Trading Desk Cockpit" width="100%" />
  <p><em>Interactive Web Cockpit of the Multi-Asset Quantitative Desk running live on the Binance Spot Testnet, with a 60 FPS Canvas chart, 7 liquid coins, a transparent Risk Rationale and a Log Center.</em></p>
</div>

ALR expands its local financial engine into a professional, autonomous **Trading Desk**, simultaneously operating the 7 most liquid pairs in the global market:
* **`BTC-USDT`** (Bitcoin)
* **`ETH-USDT`** (Ethereum)
* **`SOL-USDT`** (Solana)
* **`BNB-USDT`** (Binance Coin)
* **`XRP-USDT`** (Ripple)
* **`ADA-USDT`** (Cardano)
* **`DOGE-USDT`** (Dogecoin)

### 1. Two-Level Architecture: System 1 (Micro) & System 2 (Macro)

```mermaid
flowchart TD
    MarketTicks["Market Ticks and Candles for the 7 Assets"] --> System1["System 1: Local Technical Inference Sub-20us"]
    System1 --> Indicators["Advanced Indicators: EMA 9/21, RSI-14, MACD, ATR, Bollinger, SuperTrend"]
    Indicators --> EarlyExit["Adverse Excursion Detector - MAE & Momentum Break"]
    EarlyExit --> SafeAction["Deterministic Action: Buy, Sell, Stop-Loss, Take-Profit, Early Exit"]
    
    MarketTicks --> System2["System 2: LLM Market Regime Advisor"]
    System2 --> MacroReport["Macro Report: Strong Trend, Volatility Shock, Risk Multiplier"]
    MacroReport --> PortfolioManager["Portfolio Manager: Concurrent Position Cap and Global Risk"]
    
    SafeAction --> PortfolioManager
    PortfolioManager --> SqliteWAL["SQLite WAL Persistence: trading_positions & trading_executions tables"]
    SqliteWAL --> WebAPI["Axum Server: REST APIs & Dashboard static/trading_desk.html"]
```

### 2. Advanced Safety Indicators and Early-Exit Filters

* **Bollinger Bands (20 periods, 2 standard deviations):** Continuous monitoring of band width (`bandwidth = (upper - lower) / middle`). Detects *Squeeze* periods ($\text{BW} < 3.5\%$) that precede explosive breakouts and over-extension zones at tops and bottoms.
* **SuperTrend (ATR 10, Multiplier 3.0):** A dynamic trend-reversal line that combines true volatility with the mid channel $(H+L)/2$, confirming confluence with the fast and slow moving averages (EMA-9 / EMA-21).
* **Maximum Adverse Excursion (MAE) & Early Exit Trigger:** Tracks the maximum unfavorable excursion while the position is open and the count of consecutive adverse bars. If 3 consecutive candles close against the position by breaking the EMA-9, or if the MAE exceeds the $1.25\%$ contingency limit, the engine fires an automatic **Early Exit**, closing the position even before it reaches the full $2.0\%$ Stop-Loss, saving precious capital.
* **Transparent Risk Rationale (`RiskRationale`):** Every order and open position stores a detailed, auditable explanation:
  * *Stop-Loss:* Exact price, distance in points and percentage, and contextual rationale (e.g. *"Stop anchored at 1.5x ATR below entry and protected by the EMA-21 support average to filter intraday noise"*).
  * *Take-Profit:* Exact price, distance in points and percentage, and contextual rationale (e.g. *"Target with a 1:2.0 R:R ratio calibrated at the Bollinger Upper Band resistance"*).

### 3. Relational Persistence in SQLite and Post-Restart Continuity

Every open position, moving Trailing Stop update and order close is persisted in the `trading_positions` table of SQLite in WAL mode (`Write-Ahead Logging`).
When the bot restarts (`cargo run -p alr-cli -- trading-desk`), the `restore_open_positions_from_store()` method automatically reconnects the execution engines to active orders, deducts custody balances and keeps managing Stop-Loss, Take-Profit and contingency exits without any loss of operational state (*Crash & Reboot Continuity*).

### 4. LLM Macro Regime Advisor (System 2)

`LlmMarketRegimeAdvisor` periodically evaluates the indicator consensus of the 7 leading assets:
* **`StrongTrendingBull`:** $\ge 60\%$ of assets in bullish confluence $\to$ risk multiplier $1.25\times$ and up to 4 concurrent positions allowed.
* **`StrongTrendingBear`:** $\ge 60\%$ of assets in bearish confluence $\to$ risk multiplier $0.65\times$ and a reduced cap of 2 positions.
* **`HighVolatilitySpike`:** Average ATR volatility $> 4.0\% \to$ risk multiplier $0.50\times$, reducing exposure to a single position with widened stops.
* **`SidewaysConsolidation`:** Divided market $\to$ focus on mean reversion and short targets.

### 5. Interactive Web Trading Desk (`static/trading_desk.html` and Axum)

* **Active Trades Widget at the Top:** A consolidated real-time panel with the count of assets in custody, total open profit, total open loss, global net PnL, System 1 decision badges (`🛡️ Trailing Active`, `🎯 Target Imminent`, `⚠️ Momentum Alert`) and a visual Risk/Return progress thermometer ($R:R$ Bar) with one-click quick buttons ("Flatten at Market" and "Lock 0 to 0").
* **Configurable Maximum Ceiling per Entry (`max_trade_allocation_usd`):** Strict control of the maximum dollar allocation per trade (e.g. $\$10$, $\$25$, $\$50$, $\$100$, etc.), allowing users with smaller bankrolls to trade without risking over-allocation of capital (`--max-trade-usd <VALUE>` or through the instant adjustment modal in the Cockpit).
* **Counterfactual Sizing Simulator ("What-If" Sizing Analysis):** An analytical tool that instantly recalculates the entire order history: *"If I had capped each entry at $\$10.00$ instead of the actual amount, how much would I have won or lost?"*, showing Real vs Simulated Capital side by side, Real vs Simulated PnL, Risk Reduction (%) and relative efficiency.
* **Max Drawdown Display with the Maximum Negative Value ($):** Shows the historical peak and the portfolio's maximum drawdown as a percentage and in absolute monetary value (e.g. `Max Drawdown: -1.85% (-$925.00)`).
* **60 FPS Canvas Chart:** Fluid rendering of green/red candles with wicks, overlaid moving averages (cyan EMA 9, amber EMA 21, violet Bollinger) and dotted Entry (blue), Stop-Loss (red) and Take-Profit (green) lines with real-time distance badges.
* **Log Center & File Diagnostics (`logs/trading_desk.log`):** Persistent logging and an integrated terminal in the web interface for real-time debugging, with a button to download the complete `.log` file.

```bash
# Start the Multi-Asset Trading Desk with a $50 Ceiling per Trade
cargo run -p alr-cli -- trading-desk --port 3800 --capital 50000 --max-trade-usd 50

# Open the Cockpit via Automated Script (with Google Chrome)
node scripts/launch_trading_desk.js
```

---

## 🧪 QA Test Automation for Web Pages & Programs (Self-Healing & CI/CD)

<div align="center">
  <img src="static/playground-qa-automation.png" alt="ALR QA Test Automation in Playground" width="100%" />
  <p><em>QA Automation Module integrated into the Playground, with E2E Web Checkout tests, Process/API assertions, Self-Healing and a Release Verdict.</em></p>
</div>

ALR implements an **Autonomous QA Test Automation Engine (`QaAutomationEngine`)**, designed to run test batteries against **real web pages** and **desktop programs/executables** with state-integrity assertions and self-recovery from selector breakage:

### 1. Supported Test Modes

* **Internet Pages (Web Apps & E-Commerce):**
  * Connection via **Chromium CDP** (*Chrome DevTools Protocol*).
  * Automatic filling of forms and inputs with type verification.
  * Firing checkout and submit buttons with DOM state hash computation (`initial_page_hash` vs `new_page_hash`).
  * Modal visibility assertions and success text checks.
  * **Screen Error Monitor (`ScreenErrorDetector`):** Active validation that no HTTP 500, crash modal or error alert occurred during the user journey.
* **Programs, Binaries & Backend APIs:**
  * Controlled spawning of child processes with argument and environment passing.
  * Synchronous capture of the `stdout` and `stderr` channels.
  * Strict verification of the exit code (`Exit Code 0`) and absence of *panics* or memory leaks.
  * Latency measurement and assertion of the maximum allowed performance (e.g. $< 5,000\text{ ms}$).

### 2. Selector Self-Healing

One of the biggest challenges for QA teams is **tests broken by visual CSS or ID changes** made by developers (e.g. a `#submit-btn` button is renamed to `.btn-primary`).
In ALR, if a primary selector fails, the engine:
1. Immediately queries the **DOM accessibility tree** (`ByRole`).
2. Locates the element by its semantic role (e.g. `button[name='Finalizar Pedido']`). <!-- i18n-exempt: external application locator -->
3. Executes the action successfully, marks the assertion as `[SELF-HEALED: Selector Recovered]` and issues the `ConditionallyApprovedWithHealedBugs` verdict, saving hours of manual test maintenance!

### 3. How to Prepare and Run QA Batteries

```bash
# Run the complete demo battery in the terminal (Web + Program)
cargo run -p alr-cli -- qa-demo

# Run only tests against web pages
cargo run -p alr-cli -- qa-demo --target web

# Run only tests against programs/APIs
cargo run -p alr-cli -- qa-demo --target program

# Open the Interactive Playground to test visually with decision graphs
cargo run -p alr-cli -- playground --port 3000
```
---

## 🗺️ Urban Route Optimizer on a Real Map (OpenStreetMap)

* **Free Cartographic Layer:** Leaflet + OpenStreetMap integration with no limits or paid API key costs.
* **ZIP Code Geocoding:** Support for any Brazilian ZIP code (São Paulo, Rio de Janeiro, Belo Horizonte, Curitiba, Brasília). <!-- i18n-exempt: proper nouns -->
* **2-Opt Algorithm in Rust:** Optimization of up to 100 urban stops with one-way street constraints, average speed by peak hour and delivery windows.

To run locally:
```bash
cargo run -p alr-cli -- playground --port 3000
# Open the "🗺️ Route Optimizer" tab in the sidebar
```

---

⬅️ *Back to the [Main README](README.md)*
