#!/usr/bin/env python3
"""ALR V9.9.2 Mandatory Real CUDA Smoke Test.

Executes an actual training loop on the GPU using the existing ALR training
architecture (`AlrV96Net` from `scripts/v9_6_train_pytorch.py`), not an
unrelated matrix-multiplication benchmark:

  * GPU tensor allocation
  * model transfer to GPU
  * forward pass
  * loss calculation
  * backpropagation
  * optimizer update
  * GPU synchronization
  * verification that parameters changed
  * finite loss and gradient checks
  * actual device and memory measurements

Runs BF16 and FP32/TF32 and selects the fastest stable precision through
measured results. Exits non-zero on any failure.

Usage:
  .venv-gpu\Scripts\python.exe scripts\v9_9_2_cuda_smoke_test.py
"""

from __future__ import annotations

import json
import sys
import time
from contextlib import nullcontext
from pathlib import Path

import numpy as np
import torch

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import v9_6_train_pytorch as v96  # noqa: E402

AUDIT_DIR = SCRIPT_DIR.parent / "data" / "audit" / "v9" / "v9.9.2"
OUT = AUDIT_DIR / "cuda-training-proof.json"

MAX_SEQ_LEN = v96.MAX_SEQ_LEN
SENT_DIM = v96.SENT_DIM


def mem_bytes() -> int | None:
    if torch.cuda.is_available():
        return int(torch.cuda.memory_allocated(0))
    return None


def run_precision(dtype: torch.dtype, label: str, device: torch.device) -> dict:
    """Run one training step in `dtype` and return a measured report.

    The model stays in FP32 (master weights). For BF16 we use `torch.autocast`
    around forward+backward so the compute runs in BF16 while master weights
    stay FP32 — the standard, stable pattern. FP32/TF32 runs plainly (TF32 is
    the Ampere+ default for CUDA matmul).
    """
    cfg = v96.RunConfig(name=f"smoke-{label}", vocab_size=512, dim=128,
                        num_layers=1, hidden_dir=48, ff_dim=256,
                        tok_dim=32, cross_dim=32, esim_hidden=48,
                        cross_hidden=64, steps=1, seed=11, lr=2.4e-3)

    torch.manual_seed(cfg.seed)
    np.random.seed(cfg.seed)

    emb_init = torch.randn(cfg.vocab_size, SENT_DIM, dtype=torch.float32).numpy()

    model = v96.AlrV96Net(cfg, emb_init).to(device)
    optimizer = torch.optim.SGD(model.parameters(), lr=cfg.lr)

    # Capture pre-update parameters.
    before = {n: p.detach().clone() for n, p in model.named_parameters()}

    # GPU tensor allocation: token ids + lengths on the GPU.
    ids = torch.randint(0, cfg.vocab_size, (2, MAX_SEQ_LEN), device=device)
    lens = torch.full((2,), MAX_SEQ_LEN, device=device, dtype=torch.int64)
    lens_cpu = lens.to("cpu")
    targets = torch.tensor([0.0, 1.0], device=device, dtype=torch.float32)

    t0 = time.perf_counter()

    # Forward pass (BF16 compute via autocast; FP32/TF32 plain).
    use_autocast = dtype == torch.bfloat16
    ctx = torch.autocast(device_type="cuda", dtype=torch.bfloat16) if use_autocast else nullcontext()
    with ctx:
        out = model.encode_batch(ids, lens, lens_cpu)
        # Use the sentence vector (first output) and project to a scalar logit.
        sent = out[0]
        logits = sent.mean(dim=1)

        # Loss calculation.
        loss = torch.nn.functional.mse_loss(logits, targets)

    # Backpropagation.
    loss.backward()

    # GPU synchronization.
    torch.cuda.synchronize()

    t1 = time.perf_counter()

    # Optimizer update (FP32 master weights).
    optimizer.step()
    torch.cuda.synchronize()

    t2 = time.perf_counter()

    # Verification that parameters changed.
    changed = 0
    total = 0
    max_param_delta = 0.0
    for n, p in model.named_parameters():
        total += 1
        d = (p.detach() - before[n]).abs().max().item()
        max_param_delta = max(max_param_delta, d)
        if d > 0:
            changed += 1

    # Finite loss and gradient checks.
    loss_finite = bool(torch.isfinite(loss).all().item())
    grads_finite = True
    for n, p in model.named_parameters():
        if p.grad is not None and not bool(torch.isfinite(p.grad).all().item()):
            grads_finite = False

    after_mem = mem_bytes()

    return {
        "label": label,
        "dtype": str(dtype),
        "device": str(device),
        "device_name": torch.cuda.get_device_name(device),
        "bf16_supported": bool(torch.cuda.is_bf16_supported()),
        "forward_ms": round((t1 - t0) * 1000, 4),
        "update_ms": round((t2 - t1) * 1000, 4),
        "total_step_ms": round((t2 - t0) * 1000, 4),
        "loss": float(loss.detach().item()),
        "loss_finite": loss_finite,
        "grads_finite": grads_finite,
        "params_changed": changed,
        "params_total": total,
        "max_param_delta": round(max_param_delta, 8),
        "vram_allocated_bytes_after": after_mem,
        "ok": loss_finite and grads_finite and changed > 0,
    }


def main() -> int:
    if not torch.cuda.is_available():
        print("CUDA unavailable; smoke test cannot run on GPU.", file=sys.stderr)
        OUT.parent.mkdir(parents=True, exist_ok=True)
        OUT.write_text(json.dumps({"ok": False, "issue": "CUDA unavailable"},
                                  indent=2), encoding="utf-8")
        return 1

    device = torch.device("cuda:0")
    results = {}

    # TF32 is the default on Ampere+ for matmul on CUDA; measure FP32/TF32.
    results["fp32_tf32"] = run_precision(torch.float32, "fp32/tf32", device)

    # BF16.
    results["bf16"] = run_precision(torch.bfloat16, "bf16", device)

    # Select fastest stable precision.
    stable = {k: v for k, v in results.items() if v["ok"]}
    if stable:
        fastest = min(stable, key=lambda k: stable[k]["total_step_ms"])
    else:
        fastest = None

    report = {
        "schema": 1,
        "round": "v9.9.2",
        "stage": "cuda_training_proof",
        "device": torch.cuda.get_device_name(device),
        "torch_version": torch.__version__,
        "torch_cuda": torch.version.cuda,
        "cuda_available": True,
        "bf16_supported": bool(torch.cuda.is_bf16_supported()),
        "results": results,
        "fastest_stable_precision": fastest,
        "ok": all(v["ok"] for v in results.values()) and fastest is not None,
    }

    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps(report, indent=2))
    return 0 if report["ok"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
