# ALR 3D Lab: Simulation Environment & Embodied Autonomy (Phase 6)

## 1. Overview
The **ALR 3D Lab** (`alr-world`) is a deterministic three-dimensional environment built in Rust to test and validate embodied autonomy, spatial perception and hierarchical planning in partially observable worlds.

## 2. Supported Scenarios
1. **Navigation**: Waypoint-oriented movement on a continuous mesh.
2. **Target Acquisition**: Locating, approaching and collecting artifacts with physical interaction.
3. **Obstacle Avoidance**: Deterministic avoidance of static barriers with replanning.
4. **Dynamic Obstacle**: Trajectory prediction for moving obstacles with reactive collision handling.
5. **Resource Collection**: Sequential collection of crystals and resources on the map.
6. **Multi-Step Objective**: Complex goals that depend on inventory and post-conditions.
7. **Unknown Map**: Exploration under partial observability (non-visible states marked as `UNKNOWN`).