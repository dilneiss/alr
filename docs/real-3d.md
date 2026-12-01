# Real Rendered 3D Environment & External Games (Phase 7)

## 1. Real 3D Lab
`Real3DRenderedLab` simulates a rendered environment with lighting, textures, camera angles and rigid physics. Evaluation in Visual Mode happens strictly through image/camera, with no access to the game engine's privileged state.

## 2. External Game Adapter
`ExternalGameAdapter` connects ALR to external 3D games (sandbox, offline and single-player):
- Interaction based purely on the screen plus keyboard/mouse input.
- Zero use of cheats, hidden APIs or internal memory reads.
- Empirical demonstration of transferring the navigation capability to a game unseen in training.