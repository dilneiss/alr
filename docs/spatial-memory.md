# Spatial Memory & Navigation (Phase 6)

## 1. Structured Representation
Spatial memory (`alr-spatial`) drops the exclusive dependency on embeddings for physical and trajectory data:
* **Landmarks**: Structured coordinates (`Vec3`), semantic label and action radius.
* **Visited Points**: Grid of positions already explored, to avoid loops and redundancy.
* **Hazard Map**: Persistent record of areas with previous damage or collisions.
* **Spatial Routes**: Waypoint sequences validated and weighted by success rate.

## 2. A* Navigation and Dynamic Avoidance
* **`AStarNavigator`**: Deterministic optimal route planning on a spatial grid.
* **`CollisionPredictor`**: Linear trajectory projection for the agent and moving obstacles over the next $T$ seconds.
* **`StuckDetector`**: Stall detection through an accumulated position delta below the threshold.
* **`DynamicReplanning`**: Immediate route invalidation when an obstacle intercepts any future waypoint.