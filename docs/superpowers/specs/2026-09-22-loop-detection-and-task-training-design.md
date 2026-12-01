# Technical Design Specification: Universal Loop Detection and Evasion System & New Task Training Pipeline

**Date:** 2026-09-22  
**Status:** Approved for Implementation  
**Author:** ALR Core Team  
**Modules Involved:** `crates/alr-agent`, `crates/alr-core`, `crates/alr-spatial`, `crates/alr-cli`, `scripts/play_in_browser.js`

---

## 1. Overview and Motivation

During the empirical tests of the autonomous agent operating the snake game in real browsers and spatial environments, a pathological behavior of **symmetric oscillation around local minima** was observed: the agent alternated continuously between opposite directions (e.g. `Up` $\leftrightarrow$ `Down`), getting stuck in the same place without advancing towards the next objective.

This document formalizes the architecture of **`LoopEvasionEngine`**, a universal multi-layered infinite-loop detection and evasion mechanism applicable across the entire ALR ecosystem (games, web automation, support procedures, 3D environments), as well as the **Training Manual and CLI for New Tasks**, allowing the operator to teach the runtime to solve new challenges deterministically and under governance.

---

## 2. Architecture of the Loop Detector and Evader (`LoopEvasionEngine`)

The component will live in `crates/alr-agent/src/reliability.rs` and will be integrated into the agent's main loop and the browser script.

### 2.1 Data Structure
```rust
pub struct LoopEvasionEngine {
    action_history: Vec<String>,
    state_history: Vec<String>,
    steps_since_progress: usize,
    max_repetition: usize,
    max_cycle_len: usize,
    stagnation_limit: usize,
    evasion_active_steps: usize,
    blocked_actions: Vec<String>,
}
```

### 2.2 Detection Layers
1. **Short Action Oscillation Detection (2 to 4 steps):**
   - Tracks immediate repetitions $A \leftrightarrow B \leftrightarrow A \leftrightarrow B$.
   - Tracks 4-step cycles $A \to B \to C \to D \to A \to B \to C \to D$.
2. **Spatial/State Hash Stagnation Detection:**
   - Keeps a history of the last $N$ positions $(x, y)$ or of `State::feature_hash()` state hashes.
   - If the same state is revisited more than 2 times with no positive reward, the spatial loop alarm fires.
3. **Progress Watchdog:**
   - Counts the number of steps since the last valid objective mutation (e.g. eating food, a click with URL transition, subgoal advancement).
   - Configurable limit: 25 steps in games, 15 steps in web navigation.

### 2.3 Two-Level Evasion Protocol
* **Level 1 (Local Evasion - Attempts 1 and 2):**
  - The runtime temporarily blocks the actions that caused the oscillation.
  - Forces an orthogonal/perpendicular maneuver towards the area with the most open space.
  - Keeps the forced maneuver for 3 consecutive ticks to break the spatial symmetry.
  - Fully local execution, latency $< 1$ µs, zero token consumption.
* **Level 2 (Cognitive Escalation - Attempt 3+):**
  - Temporarily zeroes the policy confidence for the current state.
  - Calls in the hierarchical planner ($A^*$) or the LLM Oracle to generate a new untangled route.
  - Stores the corrected experience in the Q-Table/SQLite learning buffer.

---

## 3. Integration in the Real Browser (`scripts/play_in_browser.js`)

The real-time snake control script at `https://wutools.com/pt/jogos/jogo-da-cobrinha` will incorporate:
1. Ring buffer of the last 6 head positions $(x, y)$.
2. Distance symmetry checker: when the horizontal and vertical distances are identical, it prioritizes the direction with the greater margin to the edges (0 to 500 px).
3. Back-and-forth evasion: if it alternates between two opposite directions in fewer than 4 frames, it locks those directions for 3 frames and forces a sideways turn towards the center of the canvas.

---

## 4. Pipeline and Training Guide for New Tasks

### 4.1 Documentation (`docs/training-new-tasks.md`)
The manual documents the standard ALR recipe for any new environment:
1. **Environment Modeling via `EnvironmentAdapter`:**
   - Implement `reset(seed)`, `observe()` and `act(action)`.
2. **Reward Function Design:**
   - Avoid reward hacking (time penalty $-0.1$, progress reward $+10.0$, collision/error penalty $-100.0$).
3. **Accelerated Training Execution:**
   - Run episodes in headless mode with continuous Q-Table updates.
4. **Crystallization and Persistence:**
   - Automatic save to SQLite and optional export to a `.onnx` artifact verified by SHA-256.
5. **Holdout Acceptance Gate:**
   - Validation on unseen maps/layouts to guarantee real generalization.

### 4.2 Training CLI Assistant
Expansion of the `alr-cli` binary:
```bash
cargo run -p alr-cli -- task train --type <game|browser|support|3d> --episodes <N>
```
Runs the training in a closed sandbox with real-time telemetry and automatic persistence.

---

## 5. Test and Verification Plan

1. `test_loop_evasion_detects_two_step_oscillation`: Proves detection of $A \leftrightarrow B$.
2. `test_loop_evasion_forces_orthogonal_escape`: Proves that the forced action breaks the stagnation.
3. `test_loop_evasion_escalates_to_planner_after_threshold`: Proves the level 2 escalation.
4. `test_browser_snake_evasion_logic`: Validation of the prevention logic in the browser script.
5. `test_task_training_cli_flow`: Validation of the training CLI command for new tasks.
6. Full regression: the 133 existing tests must remain 100% approved.