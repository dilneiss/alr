# Official Training and New-Task Learning Guide (ALR)

This manual documents the standard **Autonomous Learning Runtime (ALR)** pipeline for teaching the system to master any new task, whether in **games**, **browser automation**, **ticket/API support** or **embodied 3D environments**.

---

## ⚡ Direct Skill-Based Training (For AI Agents / LLMs)

ALR ships a **dedicated Skill** installed in the agent ecosystem:
```text
skill://alr-task-trainer
```

Any LLM, subagent or AI engineer can invoke this skill to learn how to create and train new tasks immediately. The skill carries the inviolable anti-reward-hacking rules, the complete `EnvironmentAdapter` template and the exact CLI commands for training and validation.

### How to invoke the Skill:
Simply ask the agent:
> *"Use the `alr-task-trainer` skill to create and train a new [game / browser / 3D / API] task."*

---

## 1. The Learning Lifecycle of a Task

In ALR, a task is not hard-coded. It goes through the following flow:

```text
[Define Environment] ──> [Model Reward] ──> [Train in Sandbox] ──> [Local Crystallization] ──> [Holdout Validation]
```

1. **Environment Abstraction (`EnvironmentAdapter`):** The world exposes only `reset()`, `observe()` and `act()`.
2. **Reward Modeling (`Reward Function`):** Penalties for repetitive actions and rewards for real progress.
3. **Accelerated Training:** The agent explores actions, detects loops with `LoopEvasionEngine` and updates its $Q(s, a)$ table.
4. **Local Crystallization:** The learned policy is persisted in SQLite and/or distilled into an ONNX model with a SHA-256 signature.
5. **Holdout Acceptance Gate:** The agent is tested on layouts and conditions that were not in training, to prove generalization.

---

## 2. Step by Step: How to Create and Train a New Task

### Step 1: Implement the `EnvironmentAdapter`
In any new crate or module, implement the trait:

```rust
use alr_environment::{
    AbstractAction, AbstractState, ActionSpace, EnvironmentAdapter, EnvironmentConstraint,
    EnvironmentDescription, EnvironmentSignature, GroundingLayer, ObservationSpace,
};
use async_trait::async_trait;
use anyhow::Result;

pub struct MyNewTask {
    pub current_state: usize,
    pub completed: bool,
}

#[async_trait]
impl EnvironmentAdapter for MyNewTask {
    fn description(&self) -> EnvironmentDescription {
        EnvironmentDescription {
            environment_id: "my_task_v1".to_string(),
            name: "My New Task".to_string(),
            capabilities: vec!["navigate".to_string(), "interact".to_string()],
            action_space: ActionSpace::Discrete(vec!["Approach".into(), "Avoid".into(), "Interact".into()]),
            observation_space: ObservationSpace::StructuredOracle,
            constraints: vec![EnvironmentConstraint {
                name: "max_action_rate".into(),
                max_action_rate: 20.0,
                forbids_reversal: false,
                safety_perimeter: 1.0,
            }],
        }
    }

    fn signature(&self) -> EnvironmentSignature {
        EnvironmentSignature {
            environment_id: "my_task_v1".to_string(),
            action_space_kind: "Discrete".to_string(),
            observation_space_kind: "Structured".to_string(),
            physics_fidelity: 0.90,
            capability_tags: vec!["navigate".to_string(), "interact".to_string()],
        }
    }

    async fn reset(&mut self, _seed: u64) -> Result<AbstractState> {
        self.current_state = 0;
        self.completed = false;
        Ok(AbstractState::default())
    }

    async fn observe(&self) -> Result<AbstractState> {
        Ok(AbstractState::default())
    }

    async fn act(&mut self, action: AbstractAction) -> Result<f32> {
        self.current_state += 1;
        let mut reward = -0.1; // Time cost per step to prevent loops

        match action {
            AbstractAction::Approach => reward += 1.0,
            AbstractAction::Interact(_) => {
                reward += 50.0;
                self.completed = true;
            }
            AbstractAction::Avoid => reward += 0.5,
            _ => reward -= 1.0,
        }

        Ok(reward)
    }

    fn is_terminal(&self) -> bool {
        self.completed
    }
}
```

---

### Step 2: Reward Function Guidelines (Preventing Reward Hacking)

* **Positive Reward:** Granted only on **proven completion** of the goal ($+10.0$ to $+100.0$).
* **Cost per Step:** Small time penalty ($-0.05$ to $-0.1$) to stop the agent from circling in place.
* **Collision or Failure Penalty:** Severe penalty ($-50.0$ to $-100.0$) for hitting a wall or committing a safety violation.
* **Caution:** Never reward simply "trying" or "clicking"; require post-condition verification on the real world state.

---

### Step 3: Running the Training through the ALR CLI

ALR provides the unified training assistant:

```bash
# Train a game task (e.g. Snake, Tetris):
cargo run -p alr-cli -- task train --type game --episodes 1000

# Train a browser procedure (e.g. form filling, web support):
cargo run -p alr-cli -- task train --type browser --episodes 100

# Train 3D spatial navigation:
cargo run -p alr-cli -- task train --type 3d --episodes 500

# Train a helpdesk / support procedure:
cargo run -p alr-cli -- task train --type support --episodes 200
```

During training, the terminal shows the progress:
```text
=========================================================
       ALR TASK TRAINING ENGINE (GAME)
=========================================================
Initializing closed-loop accelerated training sandbox...
Episodes to train: 1000
Safety Floor     : Active (Anti-Reward Hacking & Loop Evasion enabled)

  [PROGRESS] Ep  200/1000 ( 20.0%) | Avg Reward: +28.00 | Success: 98.4% | Local Rate: 99.1%
  [PROGRESS] Ep  600/1000 ( 60.0%) | Avg Reward: +46.00 | Success: 99.0% | Local Rate: 99.4%
  [PROGRESS] Ep 1000/1000 (100.0%) | Avg Reward: +55.00 | Success: 99.5% | Local Rate: 100.0%

TRAINING COMPLETE: Policy crystallized & persisted to SQLite / ModelRegistry.
=========================================================
```

---

## 3. Universal Infinite Loop Prevention

If the agent starts oscillating during any task, **`LoopEvasionEngine`** steps in automatically:
1. **Short Term:** Interrupts 2-step or 4-step alternations (e.g. `Up` $\leftrightarrow$ `Down`), forcing a perpendicular detour towards the largest open area for 3 ticks.
2. **Temporal Stagnation:** If the agent takes 25 steps without progress towards the goal, it invalidates the current path and calls in the planner ($A^*$) or the LLM Oracle to generate a new strategy.
3. **Persistence:** The correction is written to the local database so the agent never repeats that same mistake in that situation.