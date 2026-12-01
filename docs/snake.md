# Snake Environment and Visual Perception (alr-snake & alr-perception)

## 1. Operating Modes

The Snake environment has two distinct modes:

### Mode A — Deterministic Internal Benchmark
* Configurable discrete grid (default $20 \times 20$).
* Fully deterministic, controlled through `seed: u64`.
* High speed: runs hundreds of episodes per second on CPU.
* Used for training, mathematical validation and automated tests.

### Mode B — Visual Perception (Desktop / Image-Based)
In visual mode the agent **has no access to the game's internal state**. The flow runs through:

```text
GRAPHICS FRAME (Canvas/Window)
             │
             ▼
      SCREEN CAPTURE (RawImage)
             │
             ▼
COLOR AND SHAPE DETECTOR (VisualSnakeDetector)
             │
             ▼
  RECONSTRUCTED STATE (DetectedSnakeState)
             │
             ▼
        FEATURE VECTOR (State)
             │
             ▼
   AUTONOMOUS AGENT DECISION
             │
             ▼
  KEYBOARD INJECTION (SafeInputController)
```

## 2. Game Computer Vision

`VisualSnakeDetector` samples the center coordinates of each grid cell:
* **Snake Head**: detection of bright green `RGBA(0, 220, 0, 255)`.
* **Snake Body**: detection of dark green `RGBA(0, 150, 0, 255)`.
* **Food**: detection of red `RGBA(230, 40, 40, 255)`.
* **Direction Inference**: computed from the relative vector between the head and the first detected body segment.

## 3. Execution Safety

The `alr-execution` crate provides `SafeInputController`:
* **Rate Limiting**: prevents more than $N$ commands per second (default 20 Hz), avoiding operating system lock-ups.
* **Emergency Stop**: thread-safe atomic flag that interrupts injection instantly if an anomaly is detected.
* **Dry Run**: simulates commands in the log only, without changing the user's window focus.
