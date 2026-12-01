# Guide: How to Connect ALR to Your Real Browser to Play Snake

This guide explains the exact **ALR (Autonomous Learning Runtime)** pipeline for controlling the browser, reading the snake game on real websites such as `https://wutools.com/pt/jogos/jogo-da-cobrinha`, learning from the LLM when needed and playing autonomously.

---

## 1. The Real Browser Control Architecture

To play on an external site in the browser without cheating or reading internal memory, ALR uses three connected layers:

```text
  ┌────────────────────────────────────────────────────────┐
  │ 1. REAL BROWSER (Chrome / Chromium via CDP)            │
  │    Opens: https://wutools.com/pt/jogos/jogo-da-cobrinha│
  │    Renders the HTML5 <canvas> at 60 FPS                │
  └───────────────────────────┬────────────────────────────┘
                              │
                              ▼
  ┌────────────────────────────────────────────────────────┐
  │ 2. PURE VISUAL PERCEPTION (alr-perception)             │
  │    - Captures the canvas frame (<canvas>.getImageData) │
  │    - Detects snake pixels (Green: rgb(68, 161, 72))    │
  │    - Detects food pixels (Red: rgb(255, 68, 68))       │
  │    - Extracts head, body and food coordinates          │
  │    - Builds the state with danger sensors              │
  └───────────────────────────┬────────────────────────────┘
                              │
                              ▼
  ┌────────────────────────────────────────────────────────┐
  │ 3. COGNITIVE ENGINE & DECISION ROUTER (alr-agent)      │
  │    - Known state? -> Runs the Q-Table / Skill          │
  │    - New state/danger? -> Queries the LLM (Teacher)     │
  │    - Rule Validator -> Prevents obvious collisions      │
  └───────────────────────────┬────────────────────────────┘
                              │
                              ▼
  ┌────────────────────────────────────────────────────────┐
  │ 4. LEGITIMATE KEYBOARD CONTROL (alr-execution)         │
  │    - Injects keys into the browser: ArrowUp, ArrowDown,│
  │      ArrowLeft, ArrowRight                             │
  │    - Gentle control rate (~140ms per tick)             │
  └────────────────────────────────────────────────────────┘
```

---

## 2. How to Make ALR Learn from the LLM to Play in the Browser

### The LLM's Cognitive Flow:
1. **Cold Start (First Round):**
   When the site is opened for the first time, the snake does not know the grid proportions of that specific site. The agent detects **high novelty** and sends a request to the LLM (`KnowledgeRequest`):
   ```json
   {
     "state": { "head": [290, 250], "food": [270, 290], "danger_front": false },
     "context": "Snake game on a 500x500 canvas. Decide the safe movement."
   }
   ```
2. **Structured LLM Proposal:**
   The LLM returns a procedure rule:
   ```json
   {
     "action": "ArrowDown",
     "reason": "Align vertically with the food before turning towards the target",
     "confidence": 0.94
   }
   ```
3. **ALR Safety Validator (`ProposalValidator`):**
   Before allowing the browser key press, the validator checks that the proposed action does not collide with the edges (e.g. if the head is already at `y=480`, it will refuse `ArrowDown`).
4. **Crystallization into a Local Skill:**
   The approved movement is written to the **Q-Table** and to the SQLite database (`alr_state.db`).
5. **Autonomy:**
   On the following rounds the LLM **is no longer called**, and the agent plays on its own at hundreds of frames per second.

---

## 3. Ready-to-Run Script in Your Browser

The JavaScript/Node script using the ALR CDP bridge is already configured in the runtime. To test the game running directly in the browser:

```bash
# Runs the browser and external game validation suite
cargo run -p alr-cli -- 3d external-demo
```

And for the complete visual mode in the local terminal:
```powershell
Set-Location D:\projetos\alr; C:\Users\dilne\.cargo\bin\cargo.exe run -p alr-cli -- snake --mode visual
```