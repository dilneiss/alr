# Operations, Evidence and Governance

CLI commands, MCP, metrics by evidence level, acceptance gates, limitations and security posture.

## 💻 How to Use: Essential CLI Commands

The commands below cover the most used flows. The **complete, commented catalog of the 50 demonstrations** is in [`README_DEMOS.md`](../README_DEMOS.md#-catálogo-completo-de-comandos-da-cli-50-demonstrações-práticas). <!-- i18n-exempt: preserve legacy README heading anchor -->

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

> 🐍 **Advanced Snake & Game Demonstrations:** To see the 4 Snake execution modes (ASCII Terminal, distilled ONNX Model, Continuous Training and Real Browser with Tabu Search) and the 8-Game Autonomous Arena, see [`README_DEMOS.md#-exemplo-detalhado-snake-com-decisões-tipadas-telemetria--escudo-de-segurança`](../README_DEMOS.md#-exemplo-detalhado-snake-com-decisões-tipadas-telemetria--escudo-de-segurança). <!-- i18n-exempt: preserve legacy README heading anchor -->

> 📖 Complete catalog of the 50 commented demonstrations (games, trading, WhatsApp across 20 niches, CCTV, QA and more): [`README_DEMOS.md`](../README_DEMOS.md).

---

---

## 🔌 MCP Integration with OpenCode

The `alr-mcp` crate provides a JSON-RPC server under the **Model Context Protocol (MCP)** specification:
```bash
cargo run -p alr-cli -- mcp --port 3000
```
Exposed tools: `alr.environment.list`, `alr.capability.list`, `alr.capability.transfer`, `alr.model.list`, `alr.3d.observe`, `alr.metrics`.

---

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

> 🖱️ **Native Desktop OS Control, Mouse/Keyboard & New Games:** FFI details (`user32.dll`), web automation in Chromium CDP and adaptation to new games via `EnvironmentAdapter` are documented in [`README_DEMOS.md#-controle-nativo-de-desktop-os-aplicações--novos-jogos`](../README_DEMOS.md#-controle-nativo-de-desktop-os-aplicações--novos-jogos). <!-- i18n-exempt: preserve legacy README heading anchor -->

---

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
 Autonomy Figure: from the project's certification run; rerun final-acceptance for current numbers
=============================================================
```

See the complete audit reports:
* [`docs/final-certification-report.md`](final-certification-report.md): Complete independent technical audit.
* [`docs/evidence-matrix.md`](evidence-matrix.md): Evidence matrix and claim verification.
* [`docs/final-acceptance-report.md`](final-acceptance-report.md): Executive report of the final acceptance.

---

---

## 🚫 What ALR Is NOT

* **NOT Artificial General Intelligence (AGI):** ALR is an autonomous learning runtime for structured, interactive domains, not a human-level general intelligence.
* **NOT a Cheat or Malicious Bot:** ALR expressly forbids reading process memory, injecting DLLs or manipulating network packets.
* **NOT Uncontrolled Self-Modifying Software:** ALR never rewrites or recompiles its Rust code at runtime. Self-improvement operates on governed artifacts.
* **NOT an LLM Wrapper:** ALR resolves routine decisions locally; novel or low-confidence cases can still call a configured teacher.

---

---

## ⚠️ Known Limitations, Honestly Stated

1. **Ultra-Fast Competitive Games:** Fast-action titles requiring response times below 10 ms per visual channel in full screen were not the target of this phase's tests.
2. **Continuous Dialogic Audio:** Real-time voice and natural speech processing is not part of the current scope.
3. **Calibration of Unseen UIs in Non-Latin Languages:** Complex interfaces in new alphabets require an initial semantic calibration cycle by the `LlmTeacher`.
4. **Isotonic Calibration of Abstention:** Abstention at confidence $< 0.60$ works as a functional safeguard, but does not constitute a formally calibrated Bayesian probability.
5. **Proprietary Kernel Anti-Cheat:** No attempt was made to bypass kernel-level anti-cheat drivers (EasyAntiCheat, Vanguard, etc.), out of respect for third-party terms of service.

---

---

## 🎮 Game Interaction Policy (Anti-Cheat)

ALR interacts with games exclusively through channels that a legitimate human player would use:
* **Perception Input:** Visual frames from the screen and public audio emitted by the game.
* **Action Output:** Simulated keyboard and mouse events with physical rate limiting.
* **Inviolable Prohibitions:** Zero reading of other processes' RAM, zero library injection, zero reading of network packets and zero use of undocumented debugging APIs.

---

---

## 🔐 Security and Governance

* **Tenant Isolation:** Every query and write in SQLite and Qdrant enforces mandatory filtering by `tenant_id`.
* **Untrusted Input Handling:** Customer messages, game chats and text read from the web are treated as `UNTRUSTED_DATA`, never as system commands.
* **Egress Control:** Network calls to new domains are blocked unless registered in `AllowedHostPolicy`.
* **Secret Redaction:** Tokens and passwords flow exclusively through `SecretRef` and are automatically masked by `SecretRedactor` before any log write.


---

> 📈 **Multi-Asset Quantitative Trading Desk & QA Automation:** The Binance/Bybit financial cockpit on 60 FPS Canvas, the MAE, Bollinger and SuperTrend formulas, the "What-If" simulator and the QA testing engine with selector self-healing are detailed in [`README_DEMOS.md#-mesa-de-operações-quantitativa-multi-ativo-multi-asset-trading-desk--web-cockpit`](../README_DEMOS.md#-mesa-de-operações-quantitativa-multi-ativo-multi-asset-trading-desk--web-cockpit) and [`README_DEMOS.md#-automação-de-testes-de-qa-em-páginas-web--programas-self-healing--cicd`](../README_DEMOS.md#-automação-de-testes-de-qa-em-páginas-web--programas-self-healing--cicd). <!-- i18n-exempt: preserve legacy README heading anchors -->

---

---

## 📚 Technical Documentation Index & Knowledge Hub



* **Audit and Certification:**
  * [`docs/final-certification-report.md`](final-certification-report.md): Official independent certification report.
  * [`docs/evidence-matrix.md`](evidence-matrix.md): Evidence matrix and claim verification.
  * [`docs/final-acceptance-report.md`](final-acceptance-report.md): Executive report of the Phase 11 final acceptance.
* **Operations and Training Guides:**
  * [`docs/training-new-tasks.md`](training-new-tasks.md): Step-by-step manual for teaching new tasks to ALR.
  * [`docs/browser-snake-integration.md`](browser-snake-integration.md): Architecture for controlling web games via computer vision.
  * [`docs/snake-visual-training.md`](snake-visual-training.md): Real-time visualization and Snake reinforcement guide.
* **Runtime Modules:**
  * [`docs/architecture.md`](architecture.md): ALR architectural specification.
  * [`docs/self-improvement.md`](self-improvement.md): Self-improvement and self-healing engine in an A/B sandbox.
  * [`docs/reward-hacking.md`](reward-hacking.md): Defenses against *reward hacking* and metric manipulation.
  * [`docs/multiagent.md`](multiagent.md): Coordination of specialist agent teams and consensus.
  * [`docs/task-graph.md`](task-graph.md): Decomposition of tasks into directed acyclic graphs.
  * [`docs/game-engine.md`](game-engine.md): Game engine, Tetris, Social Deduction and anti-cheat compliance.
  * [`docs/3d-lab.md`](3d-lab.md): Native embodied 3D simulator.
  * [`docs/spatial-memory.md`](spatial-memory.md): Spatial memory, $A^*$ navigation and dynamic avoidance.
  * [`docs/hierarchical-planner.md`](hierarchical-planner.md): Hierarchical planning and post-condition self-verification.
  * [`docs/capability-transfer.md`](capability-transfer.md): Universal capability transfer (*Zero-Shot* / *Few-Shot*).
  * [`docs/environment-abstraction.md`](environment-abstraction.md): `EnvironmentAdapter` trait and environment signatures.
  * [`local-models.md`](local-models.md): Binary ONNX model loader and tensor inference.
  * [`docs/browser.md`](browser.md): Real web automation via Chromium CDP.
  * [`docs/connectors.md`](connectors.md): External REST connectors and HMAC-SHA256 webhooks.

---
> 🖥️ **Universal User Experience (Responsive UX & Breakpoints):** The fluid breakpoint system (Ultrawide to mobile), keyboard shortcuts and layout persistence are documented in [`README_DEMOS.md#-experiência-de-usuário-universal-ux-responsiva-multi-resolução`](../README_DEMOS.md#-experiência-de-usuário-universal-ux-responsiva-multi-resolução). <!-- i18n-exempt: preserve legacy README heading anchor -->
---
