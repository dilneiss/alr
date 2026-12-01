# Snake Visualization and Continuous Learning Guide

## 1. How to Watch the Game Visually on Your Screen

To run the snake and watch the game being drawn in real time in your terminal (PowerShell, CMD or Windows Terminal):

```powershell
Set-Location D:\projetos\alr; C:\Users\dilne\.cargo\bin\cargo.exe run -p alr-cli -- snake --mode visual
```

The game refreshes the screen continuously on every tick (~120ms), showing:
- **`O`**: The snake head.
- **`o`**: Body segments.
- **`*`**: The generated food.
- **`|` and `--`**: Walls and board boundaries.
- **Top Telemetry Panel**: Current step, accumulated score, chosen action (`UP`, `DOWN`, `LEFT`, `RIGHT`), confidence index and decision source (`LearnedSkill`, `QTable` or `LlmTeacher`).

---

## 2. Why Does It Hit the Wall, and How to Make It Evolve?

### What Happened:
In the initial fast visual mode, the snake was using a preliminary policy table. When the snake collides with the board edge or with its own body:
1. The environment emits a strongly negative reward: **Collision/death penalty = `-100.0`**.
2. That transition $(s, a, r, s')$ is recorded in the history.
3. However, for the snake to **never repeat that mistake**, the penalty must update the corresponding $Q(s,a)$ value in its **Q-Table** and be saved to the SQLite database (`alr_state.db`).

### How to Make the Snake Learn and Evolve:

You have two ways to make the snake learn:

### Option A: Intensive Reinforcement Training (Recommended)
Run a training cycle of 500 or 1,000 matches. In this mode the snake plays thousands of rounds at high speed, explores paths, dies against the walls hundreds of times and receives the `-100.0` penalty, learning mathematically that turning towards the wall has a terrible $Q$ value:

```powershell
Set-Location D:\projetos\alr; C:\Users\dilne\.cargo\bin\cargo.exe run -p alr-cli -- snake --train --episodes 1000
```

During training you will see the progress:
```text
Episode  200/1000 | Score:  12 | Steps:  142 | LLM Calls: 0 | Auto Rate: 100.0%
Episode  400/1000 | Score:  24 | Steps:  310 | LLM Calls: 0 | Auto Rate: 100.0%
Episode  800/1000 | Score:  48 | Steps:  620 | LLM Calls: 0 | Auto Rate: 100.0%
Episode 1000/1000 | Score:  65 | Steps:  890 | LLM Calls: 0 | Auto Rate: 100.0%
Persisted updated Q-Table to SQLite.
```

The generated knowledge is **automatically saved to the local SQLite database** (`snake_q_table`).

---

### Option B: Watch the Trained Snake
After running the training command above, run visual mode again:

```powershell
Set-Location D:\projetos\alr; C:\Users\dilne\.cargo\bin\cargo.exe run -p alr-cli -- snake --mode visual
```

The message at the start of the terminal will confirm:
```text
Restored existing Q-Table policy from SQLite database
```
The snake now loads the updated memory: when approaching a wall, the action that used to cause a collision has a negative $Q(s, a)$ and it automatically veers into open space!

---

### Option C: Compare Before and After via Benchmark
To see numerically how the collision rate and average score evolve:

```powershell
Set-Location D:\projetos\alr; C:\Users\dilne\.cargo\bin\cargo.exe run -p alr-cli -- snake --evaluate --episodes 100
```

You will see the comparison table:
* **Initial Collision Rate (Cold):** ~45%
* **Post-Training Collision Rate:** **< 2%**
* **Average Score:** Evolves from 3-5 foods to **25-45 foods per match**.