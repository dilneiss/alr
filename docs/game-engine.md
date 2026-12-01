# ALR Game Autonomy Engine (Phase 10)

## 1. Overview
Phase 10 turns ALR into a universal autonomy engine for games (`alr-games`). Games stop being treated as ad-hoc functions and become formal instances of the `GameEnvironment` model, where the agent operates through visual perception and legitimate events, with no memory manipulation or hidden APIs.

## 2. Implemented Game Environments
1. **TetrisEnvironment**:
   - Spatial and temporal planning of piece placement.
   - Detection of aggregate height (`aggregate_height`), covered holes (`count_holes`) and line clears.
   - Visual, offline, real-time operation.
2. **SocialDeductionLab**:
   - Multi-player social deduction simulation with roles (*Crewmate* vs *Impostor*).
   - Execution of ship tasks, emergency meeting calls and suspect voting.
   - Probabilistic suspicion model (`SuspicionModel`) fed by `TemporalGameMemory`.

## 3. Integrity and Anti-Cheat Policy
ALR follows a non-negotiable compliance guideline:
- **Zero Memory Reading / DLL Injection**: Any internal RAM read of the game process is forbidden.
- **Zero Hidden-State Access**: The agent operates strictly on information visible on screen (camera, viewport, HUD).
- **Resistance to Chat Injections**: Text messages in the game chat are treated as untrusted player data, never as system instructions.
