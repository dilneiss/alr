# World Model, Exploration and Belief State (Phase 7)

## 1. BeliefState
Under partial observability, the agent does not assume that whatever is outside the field of view does not exist. `BeliefState` tracks:
- Known and confirmed entities.
- Spatial hypotheses (e.g. *"target probably located behind the frontal barrier"*).
- Quantitative uncertainty score.

## 2. Safe Exploration
When uncertainty is high and the information gain outweighs the risk, the planner prioritizes low-risk routes for inspection before advancing into dangerous areas.