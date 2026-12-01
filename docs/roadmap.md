# Architectural Evolution Roadmap

ALR was designed with strong decoupling through traits and abstract types in the `alr-core` crate. That allows the runtime to expand into enterprise use cases and complex environments without rewriting the decision and learning core.

```text
┌──────────────────────────────────────────────────────────┐
│ V1: Snake & Benchmark (Completed)                        │
│ - Tabular Q-Learning + Replay Buffer                     │
│ - SQLite WAL for memories and skills                     │
│ - Visual perception through capture and grid detector    │
│ - Mock LLM Teacher & MCP Server for OpenCode             │
└────────────────────────────┬─────────────────────────────┘
                             │
                             ▼
┌──────────────────────────────────────────────────────────┐
│ V2: Qdrant Vector Memory                                 │
│ - `MemoryStore` implementation for Qdrant                │
│ - Local embeddings of states and history                 │
│ - Scalable semantic k-NN similarity search               │
└────────────────────────────┬─────────────────────────────┘
                             │
                             ▼
┌──────────────────────────────────────────────────────────┐
│ V3: Autonomous Customer Support Agent                    │
│ - Abstraction: Ticket -> Intent -> Memory Retrieval      │
│ - Answer generation with prior semantic validation       │
│ - Oracle consulted only for exceptions and new cases     │
└────────────────────────────┬─────────────────────────────┘
                             │
                             ▼
┌──────────────────────────────────────────────────────────┐
│ V4: Browser & Desktop Full OS Automation                 │
│ - Integration with native UI automation drivers          │
│ - Recognition of arbitrary visual elements               │
│ - Safe mouse and keyboard control inside a sandbox       │
└────────────────────────────┬─────────────────────────────┘
                             │
                             ▼
┌──────────────────────────────────────────────────────────┐
│ V5: Local Neural Networks & ONNX Runtime                 │
│ - `LocalModel` trait implementation over ONNX            │
│ - Local Deep Q-Networks (DQN) and Actor-Critic on GPU/NPU│
│ - Sub-millisecond decisions for games and robotics        │
└────────────────────────────┬─────────────────────────────┘
                             │
                             ▼
┌──────────────────────────────────────────────────────────┐
│ V6: 3D Environments and Simulators                       │
│ - Integration with Three.js, Unreal Engine or Bevy       │
│ - Three-dimensional observations (3D position, velocity) │
│ - Continuous learning in a continuous action space       │
└──────────────────────────────────────────────────────────┘
```
