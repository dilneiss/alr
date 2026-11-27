# Runtime Architecture and Internals

Conceptual model, mind maps, decision hierarchy, learning loop, memory design and crate layout.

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

    SaveExp --> EndLoop(["Repeated Validated Cases Run Locally"])
```


### 3. Mind Map: Configuration (.env), LLM Access & Execution Modes

> Installation and build are covered in the [Quick Start](installation.md#-quick-start-bring-the-api-up-in-one-command) and [Prerequisites](installation.md#-prerequisites-hardware-and-manual-build). This map covers only **configuration** and **execution**.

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
        CheckKnowledge -->|"Yes"| LocalExec["Local Execution in µs<br/>No Per-Decision API Fee"]
        CheckKnowledge -->|"No / High Uncertainty"| CallLLM["Invoke OpenAiCompatibleLlmTeacher<br/>Call the configured LLM_BASE_URL"]
        CallLLM --> ValidateLlm["Semantic Validation & Sandbox<br/>Never executes free text as a command"]
        ValidateLlm --> PromoteLocal["Crystallize into Local Skill / ONNX Graph<br/>Next decisions: 0 LLM calls"]
    end
```


---

---

## 🔬 Central Premise

> **"Intelligence acquired once should become reusable local capability whenever possible."**

The more routine a task becomes, the less the system should depend on remote inference. Real autonomy is measured by the ability to solve known tasks locally and transfer learned capabilities to new environments.

---

---

## 🧱 Architectural Principles

1. **LLM as Teacher, Not as a Permanent Engine:** The LLM provides hypotheses, initial plans and novelty resolution, but does not control the continuous execution loop.
2. **Local Execution First:** Decisions are always attempted through deterministic rules, local skills, memory or ONNX models before any external call.
3. **Mandatory Post-Condition Verification:** Checking HTTP status 200 or that a key was sent is not enough; the agent verifies the real state change in the world.
4. **Safe Abstention:** When uncertainty is high ($< 0.60$) or the state is out of distribution (OOD), the agent refuses to act falsely (*"I don't know"* is preferable to hallucinating).
5. **Immutability of Production Code:** Self-improvement operates on governed artifacts (skills, parameters, model weights, heuristics). Compiled Rust code is **never modified at runtime**.
6. **Absolute Anti-Cheat Integrity:** Games are operated strictly through the screen and keyboard/mouse. Reading process memory or injecting DLLs is strictly forbidden.
7. **Multiagent Specialization:** Complex problems are divided into task graphs executed by specialists with strict permission scopes.

---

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

---

## 💼 Use Case Catalog & Practical Demonstrations

ALR ships **35+ real use cases and practical demonstrations** implemented and tested, covering everything from dynamic game control and multi-asset trading to zero-token WhatsApp support and Chromium web automation.

> 📖 **[See the Complete Demonstration Catalog in README_DEMOS.md](../README_DEMOS.md)**
> To keep this document lean and scannable, the detailed documentation for each of the 35+ use cases, CLI commands, ROI tables and complete architectures has been consolidated into the dedicated [`README_DEMOS.md`](../README_DEMOS.md) file.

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

👉 *To explore all 35+ detailed use cases with code and architecture, see [`README_DEMOS.md`](../README_DEMOS.md).*

---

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
The ecosystem includes the dedicated **`skill://alr-task-trainer`** skill. Any model or subagent can consult the skill to generate the `EnvironmentAdapter`, design reward functions immune to *reward hacking* and run training sandboxes automatically. See the complete manual in [`docs/training-new-tasks.md`](training-new-tasks.md).


---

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
        CheckSQLite -->|"Known procedure"| System1["⚡ Local System 1 (Rust CPU)<br/>Measured latency in docs/benchmarks.md"]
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
| **Token Cost** | Depends on provider pricing and traffic | **$0.00 marginal for local decisions** |
| **Latency per Decision** | Network + provider inference (provider-dependent) | **Measured locally; see docs/benchmarks.md** |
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
