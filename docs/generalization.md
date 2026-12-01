# Spatial and Visual Generalization (Phase 7)

## 1. Topological Generalization
ALR proves invariance against:
- **Rotations**: Environments with a rotated cardinal orientation preserve the relative policy.
- **Scales**: Dimensional variations keep the distance categories (`Immediate`, `Near`, `Medium`, `Far`).
- **Position Shifts**: Targets and obstacles placed at unseen coordinates.

## 2. Visual and Semantic Object Invariance
- Visual perception (`Visual3DPerception`) does not depend on exact RGB values, but on bounding boxes and relative depth.
- Targets are identified by semantic category (`Target`, `Artifact`, `Resource`), allowing the user's language (*"find the blue artifact"*) to map directly to the appropriate capability via `GoalInterpreter`.