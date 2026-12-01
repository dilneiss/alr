# Hierarchical Planning and 3D Strategies (Phase 6)

## 1. Goal Decomposition (`HierarchicalPlanner`)
The agent translates a high-level objective (e.g. *"Find and collect the blue artifact"*) into atomic, sequential subgoals:
1. `LocateTarget`: Visual search or spatial memory lookup.
2. `FindSafeRoute`: Route computation via A*.
3. `NavigateTo`: Continuous waypoint traversal.
4. `AvoidObstacle`: Monitoring of dynamic collision risks.
5. `ApproachTarget`: Closing the distance to the interaction radius (< 1.2m).
6. `Interact`: Executing the contextual action (`collect_artifact`).
7. `VerifyAcquisition`: Post-condition validation (artifact present in the inventory).

## 2. Self-Verification and Recovery
After each subgoal, the expected state is compared against the real world state. On divergence or blockage, the `Recovery3DStrategy` component takes over with backing-off maneuvers, disengagement turns or a full replan.