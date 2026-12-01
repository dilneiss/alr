# Specialized Multi-Agent Architecture & Autonomous Coordination (Phase 9)

## 1. Overview
Phase 9 introduces autonomous cooperation between multiple specialized agents through the `alr-multiagent` crate. Instead of multiplying LLM calls, ALR orchestrates local **functional specialists** (`Planner`, `Researcher`, `Perception`, `Executor`, `Verifier`, `Critic`, `RedTeam`).

## 2. MetaPlanner & TaskGraph
`MetaPlanner` decomposes complex goals into directed acyclic task graphs (`TaskGraph`). Nodes with no mutual dependencies are fired in parallel, and the `Blackboard` acts as the shared data channel with strict trust and provenance levels.

## 3. Consensus, Verification & Red Team Defense
* **Evidence-Based Consensus**: `ConsensusEngine` arbitrates disagreements by weighting each agent's specialization and demonstrated confidence.
* **Privilege Isolation**: Agents operate strictly under the principle of least privilege (researchers have no database write tools; executors depend on approval for destructive actions).
* **Immediate Failover**: When an agent goes down or degrades, the coordinator reassigns the task to an equivalent specialist without losing the progress already validated.