# Environment Abstraction & Grounding Layer (Phase 7)

## 1. EnvironmentAdapter
The `EnvironmentAdapter` trait (`alr-environment`) unifies every world under a single interface:
- **`EnvironmentDescription`**: Describes required capabilities, operational constraints and action rate limits.
- **`EnvironmentSignature`**: Vector of physical features, action space type and observation type, used to compute cosine/Jaccard similarity between environments.

## 2. AbstractState and AbstractAction
To avoid a fragile dependency on absolute cartesian coordinates:
- **`AbstractState`**: Encodes topological and qualitative relations (`RelativeDirection`, `DistanceCategory`, frontal/lateral collision flags).
- **`AbstractAction`**: High-level cognitive actions (`Approach`, `Avoid`, `Search`, `Collect`, `Navigate`).
- **`GroundingLayer`**: Converts `AbstractAction` into real physical primitives (3D `ContinuousAction`, mouse/keyboard events or API calls).