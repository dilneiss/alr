# Learning and Replay Engine (alr-learning)

## 1. Tabular Q-Learning Algorithm

For the Snake environment, the runtime uses a tabular Reinforcement Learning algorithm with the Bellman update:

$$Q(s, a) \leftarrow Q(s, a) + \alpha \left[ r + \gamma \max_{a'} Q(s', a') - Q(s, a) \right]$$

Where:
* $\alpha = 0.2$ (Learning rate).
* $\gamma = 0.9$ (Temporal discount factor).
* $\epsilon = 0.1$ (Greedy exploration rate).

### State Representation
The state is discretized into a single condensed key:
$$\text{state\_key} = \text{"danger\_front\_left\_right\_food\_up\_down\_left\_right\_direction"}$$
This maps a compact space of critical states that avoids the combinatorial explosion without losing the ability to navigate towards the food.

## 2. Reward Function (Reward Shaping)

The reward system was calibrated to promote survival and effectiveness without inducing degenerate behaviors (such as infinite loops):

| Event | Reward | Rationale |
|---|---|---|
| Eating Food | $+10.0$ | Primary objective achieved |
| Surviving the Step | $+1.0$ | Primary longevity incentive |
| Approaching Food | $+1.5$ | Directional reward (Manhattan distance decreased) |
| Moving Away from Food | $-1.5$ | Penalty for lost progress |
| Collision with Wall / Body | $-100.0$ | Catastrophic terminal failure |

## 3. Experience Replay Buffer

Transitions are kept in memory in a ring buffer of $5,000$ experiences:
```rust
pub struct Experience {
    pub state: State,
    pub action: Action,
    pub reward: f32,
    pub next_state: Option<State>,
    pub terminal: bool,
}
```
The buffer enables offline training (`PolicyTrainer::replay_train`), reprocessing matches recorded in SQLite to speed up convergence without extra requests to the environment.

## 4. Policy Evaluation Metrics

The `alr_learning::evaluation` module continuously monitors:
* `mean_reward`: Arithmetic mean reward per transition.
* `terminal_states`: Number of collisions in the sampled set.
* `mean_max_q`: Expected value of the reached states.
