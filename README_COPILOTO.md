# 🎙️ ALR Sales Call Copilot (Google Meet + TypeSafe Jev System 1)

A local real-time sales intelligence copilot for **Google Meet** calls. It listens to the meeting through two channels at once (your microphone and the Meet tab audio), classifies intents and objections in **sub-milliseconds** with ALR's canonical `/v1/systemone` API (**zero token cost, $0.00**) and instantly shows the battle card with **your pre-written argument** on screen.

> **Principle:** ALR does **not** generate text or copy: it only decides with surgical precision which objection the customer raised and which phase the call is in. The argument is 100% yours.

---

## ⚡ How to Run in 3 Steps

### Step 1: Start the ALR System 1 Engine (Port 3000)
Make sure the native ALR backend is running:
```bash
cargo run -p alr-cli -- playground --port 3000
```
*(The official `/v1/systemone` endpoint will be ready to receive typed decisions in microseconds.)*

### Step 2: Configure and Start the Copilot Server (Port 3001)
In another terminal (at the project root):
```bash
# Copy the configuration file (if it does not exist yet)
cp .env.example .env

# Start the pure Node.js server (no dependencies)
node server.js
```

### Step 3: Open in Google Chrome and Start Selling
1. Open in your browser: **[`http://localhost:3001`](http://localhost:3001)**
2. Click the big **"🎙️ Start listening"** button:
   - Allow access to your microphone (Salesperson channel).
   - In the screen-sharing window, select the **Google Meet tab** and check **"Share tab audio"** (Customer channel).
3. Run your call! When the customer objects, the matching card with your argument appears immediately in the center of the screen.
4. *(Optional)* You can also test at any time by clicking the **quick test chips** at the bottom of the center panel, without opening Meet.

---

## 🧪 Run the Automated Test Battery (20 Real Cases)

To validate accuracy, latency and cost of the decision model on 20 real customer lines:
```bash
node teste.js <!-- i18n-exempt: legacy script filename -->
```

### Benchmark Results
```text
=============================================================================
🏆 SALES BENCHMARK SUMMARY:
=============================================================================
Decisions Processed:      20 / 20
Decision Accuracy:        100.0% (20/20)
Average Engine Latency:   ~715 µs (0.71 ms)
Estimated Throughput:     ~1,400 decisions/second (1 CPU core)
Average HTTP Latency:     ~3.2 ms
Accumulated Total Cost:   $0.00 (zero tokens consumed)
=============================================================================
```

---

## 🛡️ The 7 Pre-registered Objections (AI Agent for SMBs)

1. **💸 It's expensive:**
   - *Triggers:* high price, five thousand is a lot, over budget, no money, steep price, doesn't fit the budget.
   - *Argument:* The agent is not a cost, it is a 24/7 salesperson with no payroll burden. Two extra sales a month and it pays for itself.
2. **🔧 Will it work for me:**
   - *Triggers:* my niche, auto shop, small company, specific, complex, will it really work.
   - *Argument:* We do not use generic ChatGPT answers: it is trained specifically on your company rules, catalog and price list.
3. **⏳ It's not the right moment:**
   - *Triggers:* not now, next year, later, next month, swamped, no time right now.
   - *Argument:* Being short on time is exactly why you need it: it takes 2h of repetitive support off your plate every day, starting today with a 30-min setup.
4. **👥 I need to talk to my partner:**
   - *Triggers:* need to talk to my partner, spouse, board, align, council, decide together.
   - *Argument:* A strategic decision needs alignment. May I send you a 2-min video of the agent answering so you can forward it to their WhatsApp now?
5. **⚠️ I tried it and it didn't work:**
   - *Triggers:* tried before, another company, went wrong, frustrated, dumb old chatbot, money thrown away.
   - *Argument:* The old button chatbot trapped customers. Our agent is cognitive and has strict safety locks so it never invents anything.
6. **🤔 I'll think about it:**
   - *Triggers:* I'll think about it, analyze calmly, get back to you, next week, digest the proposal.
   - *Argument:* Thinking it over makes total sense! It is usually about price or how it works. What is still open for us to take that step today?
7. **🔒 I don't trust it:**
   - *Triggers:* I don't trust it, AI hallucinates, afraid of getting it wrong with a customer, it will make up prices, burn the brand.
   - *Argument:* It has strict compliance locks: it only answers what you approve. For out-of-scope questions it hands off to a human immediately.

---

## 🏗️ Architecture and Data Security

```mermaid
flowchart TD
    subgraph Browser ["Google Chrome Browser"]
        MIC["🎙️ Microphone (You)"] --> WS1["Web Speech API (Channel 1)"]
        MEET["🎧 Meet Tab (Customer)"] --> WS2["Web Speech API (Channel 2)"]
        WS2 --> CLIENT_LOGIC["Debounce + Cancellation of Stale Requests"]
        CLIENT_LOGIC --> POST_PROXY["POST /alr (No credentials)"]
        UI["Visual HUD / Center Card / My Objections (localStorage)"]
    end

    subgraph Backend ["Pure Node.js Backend (server.js)"]
        POST_PROXY --> PROXY["Isolated Reverse Proxy"]
        DOTENV[".env (ALR_API_URL + ALR_API_KEY)"] --> PROXY
    end

    subgraph ALR ["Native ALR Engine (Rust Axum)"]
        PROXY --> SYSTEMONE["POST /v1/systemone (Sub-millisecond, $0.00)"]
        SYSTEMONE --> Q1["has_objection (Noul)"]
        SYSTEMONE --> Q2["objection (Choice)"]
        SYSTEMONE --> Q3["phase (Choice)"]
        SYSTEMONE --> Q4["finished_speaking (Noul)"]
    end

    SYSTEMONE --> POST_PROXY
    POST_PROXY --> UI
```

### Strict Frontend Decision Rules
- **Card Display:** the card is only shown when `has_objection >= 0.60` **AND** `confidence >= 0.50` **AND** `objection !== 'none'`.
- **Cut-off Speech:** if `finished_speaking < 0.50`, it waits for the rest of the sentence before firing the card.
- **No Repetition:** the same card is never shown twice in a row.
- **Automatic Cancellation:** if a new utterance arrives while a preliminary request is in flight, the previous response is discarded through `requestId`.
- **Key Safety:** the `ALR_API_KEY` stays confined to `server.js`, read from `.env`, and never travels through the browser.

---

## 🧠 LLM Self-Learning (ALR Cognitive Cycle)

The Copilot experimentally implements ALR's central thesis:
> **"The LLM can teach the agent, but it does not need to permanently control the agent."**

### How the Cycle Works:
1. **Novelty Detection:** during the call, if the customer raises an unseen doubt or objection (e.g. *"Do you have GDPR compliance and do you sign an NDA?"*):
   - The System 1 engine detects a high objection probability (`has_objection >= 0.60`).
   - The 7 default categories do not reach enough confidence (`objection == 'none'` or `confidence < 0.50`).
2. **LLM Teacher Activation (Level 5):**
   - If the `🧠 Auto-learn with LLM` switch is on in the top bar, the system calls the `/alr/auto-learn` endpoint.
   - The LLM Teacher analyzes the call context, identifies the new category (`Legal Compliance & GDPR`), extracts the triggers and writes the **ideal counter-argument**.
3. **Immediate Crystallization (Level 2 — Active Learned Skill):**
   - The new objection is saved instantly in the active catalog (`localStorage`) and recorded in the ALR rule memory with an FNV-1a signature.
   - The card appears on the salesperson screen with the `🧠 LEARNED BY LLM (Memorized)` badge.
4. **Sub-millisecond Reuse at Zero Cost ($0.00):**
   - The next time the customer (or other customers in future calls) mentions GDPR, confidentiality or compliance:
   - **ALR answers directly in < 1 ms through System 1, without calling the LLM again and at $0.00 cost!**

---

## 🖥️ Integration in the ALR Universal Playground (`http://localhost:3000`)

The Sales Call Copilot is also natively integrated into the main **ALR Universal Playground** interface:

1. **Automation & OS menu:** open the **`💼 Sales Call Copilot`** tab to see the live simulator, engine metrics and the interactive self-learning station.
2. **Official Tutorial 12:** open the **Guides & Tutorials Center** (`12. Sales Call Copilot on Google Meet`) for the full guide with architecture diagrams, typed contracts and best practices.
3. **Self-Learning Station in the Playground:** submit unseen lines, follow the LLM Teacher formulation, inspect the state signature and test the **"🔄 Immediate Replay"** button proving the 3 µs answer at $0.00.
