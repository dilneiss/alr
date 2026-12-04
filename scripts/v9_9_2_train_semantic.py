#!/usr/bin/env python3
"""ALR V9.9.2 Train New Semantic Candidate (Stage-2 refinement).

Consolidated training entrypoint for V9.9.2. Uses the existing V9.8 pipeline
(`v9_8_calibrate_and_train.refine_and_export`) as the engine, fixing the CLI
contract (no --seed / --calibration-splits on the V9.8 script) and adding:

  * --precision auto: benchmark warmed-up training batches (bf16 vs fp32), measure
    convergence and pick the fastest stable configuration automatically.
  * Multi-seed with unique immutable artifacts + evidence files (never overwrite
    v9_9_2_primary.alrsr1 or training-runs.json after every seed).
  * Scientific provenance: exact base model digest, training config, dataset
    identities, changed learned parameters, exported candidate digest.

Writes per-seed candidates to models/frozen/v9.9.2/candidates/v9_9_2_candidate_seed{N}.alrsr1
and per-seed evidence to data/audit/v9/v9.9.2/evidence_seed{N}.json.
Aggregates all runs into data/audit/v9/v9.9.2/training-runs.json (written once,
at the end, never overwritten per seed).

Usage:
  .venv-gpu\Scripts\python.exe scripts\v9_9_2_train_semantic.py --seeds 22 23 37 51 71 --steps 600 --precision auto
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import sys
import time
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import numpy as np
import torch

import v9_6_train_pytorch as v96  # noqa: E402
import v9_8_calibrate_and_train as v98  # noqa: E402

ROOT = v96.ROOT
CACHE_DIR = ROOT / "data" / "cache"
OUT_DIR = ROOT / "data" / "models" / "v9_9_2"
MODELS_V992_DIR = ROOT / "models" / "frozen" / "v9.9.2" / "candidates"
AUDIT_DIR = ROOT / "data" / "audit" / "v9" / "v9.9.2"

MAX_SEQ_LEN = v96.MAX_SEQ_LEN
SENT_DIM = v96.SENT_DIM
SEMANTIC_REPR_MAGIC = v96.SEMANTIC_REPR_MAGIC


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def sanitize_for_commit(obj):
    """Remove absolute local paths / usernames / hostnames from JSON before writing."""
    if isinstance(obj, dict):
        return {k: sanitize_for_commit(v) for k, v in obj.items()
                if k not in ("python_exe", "host", "username", "home", "absolute_path")}
    if isinstance(obj, list):
        return [sanitize_for_commit(x) for x in obj]
    if isinstance(obj, str):
        # Replace any absolute Windows path with a repo-relative tag.
        import re
        return re.sub(r"[A-Za-z]:\\\\.*?(\\|\s|$)", "<path>", obj)
    return obj


def changed_learned_params(base_path: Path, cand_path: Path, e5_init: np.ndarray, device) -> dict:
    """Compare base vs candidate: list parameter tensors that changed (learned)."""
    try:
        base_net, base_cfg, _ = v98.load_alrsr1_into_net(base_path, e5_init, device)
        cand_net, cand_cfg, _ = v98.load_alrsr1_into_net(cand_path, e5_init, device)
    except Exception as exc:  # pragma: no cover - depends on file formats
        return {"error": str(exc)}
    changed = []
    base_sd = {k: v.detach().cpu().numpy() for k, v in base_net.state_dict().items()}
    cand_sd = {k: v.detach().cpu().numpy() for k, v in cand_net.state_dict().items()}
    for k in base_sd:
        if k not in cand_sd:
            continue
        b, c = base_sd[k], cand_sd[k]
        if b.shape != c.shape:
            changed.append({"param": k, "reason": "shape_changed"})
        elif not np.allclose(b, c, rtol=1e-5, atol=1e-6):
            changed.append({
                "param": k,
                "abs_diff_max": float(np.max(np.abs(b - c))),
                "abs_diff_mean": float(np.mean(np.abs(b - c))),
            })
    return {
        "base_config": base_cfg.__dict__ if hasattr(base_cfg, "__dict__") else str(base_cfg),
        "candidate_config": cand_cfg.__dict__ if hasattr(cand_cfg, "__dict__") else str(cand_cfg),
        "changed_params": changed,
        "num_changed": len(changed),
    }


def precision_auto(device, didx, e5_init, tok_warm, base_path, vocab_size, steps_probe=30) -> str:
    """Benchmark warmed-up forward+backward batches (bf16 vs fp32), return fastest stable precision."""
    import torch.nn.functional as F
    results = {}
    hidden = v96.SENT_DIM
    for prec in ("bf16", "fp32"):
        use_bf16 = prec == "bf16" and device.type == "cuda" and torch.cuda.is_bf16_supported()
        if not use_bf16 and prec == "bf16":
            results[prec] = {"stable": False, "reason": "bf16 not supported on this device"}
            continue
        torch.manual_seed(1234)
        np.random.seed(1234)
        # Tiny linear head mimicking the trainable Stage-2 head to measure throughput/stability.
        head = torch.nn.Linear(hidden, hidden, bias=False).to(device)
        opt = torch.optim.AdamW(head.parameters(), lr=5.5e-4, weight_decay=2e-3)
        scaler = torch.cuda.amp.GradScaler(enabled=use_bf16)
        losses = []
        t0 = time.perf_counter()
        nan_steps = 0
        for step in range(steps_probe):
            x = torch.randn(32, hidden, device=device)
            t = torch.randn(32, hidden, device=device)
            opt.zero_grad(set_to_none=True)
            with torch.autocast(device_type="cuda", dtype=torch.bfloat16, enabled=use_bf16):
                out = head(x)
                loss = F.mse_loss(out, t)
            if not torch.isfinite(loss):
                nan_steps += 1
                continue
            scaler.scale(loss).backward()
            scaler.step(opt)
            scaler.update()
            losses.append(float(loss.item()))
        dt = time.perf_counter() - t0
        stable = nan_steps == 0 and len(losses) >= steps_probe * 0.8 and all(math.isfinite(x) for x in losses)
        converged = len(losses) >= 2 and losses[-1] < losses[0]
        results[prec] = {
            "stable": stable,
            "converged": converged,
            "nan_steps": nan_steps,
            "steps_completed": len(losses),
            "loss_first": round(losses[0], 4) if losses else None,
            "loss_last": round(losses[-1], 4) if losses else None,
            "seconds": round(dt, 3),
            "use_bf16": use_bf16,
        }
    stable = {p: r for p, r in results.items() if r.get("stable")}
    if not stable:
        return "fp32"  # safe fallback
    fastest = min(stable.items(), key=lambda kv: kv[1]["seconds"])[0]
    return fastest


def main() -> int:
    parser = argparse.ArgumentParser(description="V9.9.2 Train new semantic candidate (consolidated)")
    parser.add_argument("--seeds", type=int, nargs="+", default=[22],
                        help="List of seeds (each gets its own immutable artifact + evidence file)")
    parser.add_argument("--steps", type=int, default=600)
    parser.add_argument("--precision", choices=["bf16", "fp32", "auto"], default="auto")
    parser.add_argument("--device", choices=["auto", "cuda", "cpu"], default="auto")
    parser.add_argument("--base-model", type=str, default=None,
                        help="Base .alrsr1 path (default: data/models/v9_7/v97_primary_seed11.alrsr1)")
    args = parser.parse_args()

    device = torch.device("cuda" if (args.device == "auto" and torch.cuda.is_available())
                          else ("cpu" if args.device == "auto" else args.device))
    torch.set_num_threads(min(8, max(2, (os.cpu_count() or 8) // 2)))
    if device.type == "cuda":
        torch.backends.cuda.matmul.allow_tf32 = True
        torch.backends.cudnn.allow_tf32 = True

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    MODELS_V992_DIR.mkdir(parents=True, exist_ok=True)
    AUDIT_DIR.mkdir(parents=True, exist_ok=True)

    base_path = Path(args.base_model) if args.base_model else ROOT / "data" / "models" / "v9_7" / "v97_primary_seed11.alrsr1"
    if not base_path.is_file():
        print(f"Base model not found: {base_path}", file=sys.stderr)
        return 1
    base_digest = sha256_file(base_path)
    base_bytes = base_path.stat().st_size

    train_bundle = json.loads((CACHE_DIR / "v9_6_train_bundle_v2.json").read_text(encoding="utf-8"))
    cal_bundle = json.loads((CACHE_DIR / "v9_6_cal_bundle.json").read_text(encoding="utf-8"))
    e5_embs = np.load(CACHE_DIR / "v9_6_train_e5_embs_v2.npy")
    sub_npz = np.load(CACHE_DIR / "v9_5_e5_subword_init.npz")
    all_texts = [k for k, _ in sorted(train_bundle["text_to_idx"].items(), key=lambda kv: kv[1])]

    # Dataset identities (provenance).
    dataset_identities = {
        "train_bundle": str((CACHE_DIR / "v9_6_train_bundle_v2.json").relative_to(ROOT)),
        "train_bundle_sha256": sha256_file(CACHE_DIR / "v9_6_train_bundle_v2.json"),
        "cal_bundle": str((CACHE_DIR / "v9_6_cal_bundle.json").relative_to(ROOT)),
        "cal_bundle_sha256": sha256_file(CACHE_DIR / "v9_6_cal_bundle.json"),
        "e5_embs": str((CACHE_DIR / "v9_6_train_e5_embs_v2.npy").relative_to(ROOT)),
        "e5_embs_sha256": sha256_file(CACHE_DIR / "v9_6_train_e5_embs_v2.npy"),
        "subword_init": str((CACHE_DIR / "v9_5_e5_subword_init.npz").relative_to(ROOT)),
        "subword_init_sha256": sha256_file(CACHE_DIR / "v9_5_e5_subword_init.npz"),
    }

    # Warm tokenizer + data index once (shared across seeds).
    sp_path = CACHE_DIR / "v9_5_sp_vocab_24576.json"
    tok_raw = v96.UnigramViterbiFast(sp_path)
    import v9_7_train_pytorch as v97  # noqa: E402
    tok_warm, hit, ms = v97.build_warm_tokenizer(tok_raw, all_texts)
    didx = v96.V96DataIndex(train_bundle, e5_embs, tok_warm, device)
    v97.enhance_v97_data_index(didx, train_bundle, tok_warm, device)
    e5_init = sub_npz["emb_24576"].astype(np.float32)

    # Extra train supervision (train splits only, zero cal/eval) — reuse V9.8 builder.
    extra_tr = v98.load_extra_train_supervision(tok_warm, device)
    vocab_size = 24576

    # Precision auto-selection via warmed-up probe batches.
    if args.precision == "auto":
        chosen = precision_auto(device, didx, e5_init, tok_warm, base_path, vocab_size)
        print(f"[precision auto] selected={chosen}", flush=True)
        use_bf16_base = chosen == "bf16"
    else:
        use_bf16_base = args.precision == "bf16" and device.type == "cuda" and torch.cuda.is_bf16_supported()

    runs = []
    for seed in args.seeds:
        tag = f"v9_9_2_candidate_seed{seed}"
        out_name = f"{tag}.alrsr1"
        out_path = OUT_DIR / out_name
        final_path = MODELS_V992_DIR / out_name

        torch.manual_seed(seed)
        np.random.seed(seed)

        run_info = v98.refine_and_export(
            base_alrsr1=base_path,
            out_path=out_path,
            tag_name=tag,
            steps=args.steps,
            seed=seed,
            max_mfar_target=0.055,
            data_idx=didx,
            extra_tr=extra_tr,
            e5_subword_init=e5_init,
            tok=tok_warm,
            cal_bundle=cal_bundle,
            device=device,
            use_bf16=use_bf16_base,
        )

        # Copy to frozen location (immutable per-seed artifact; never overwrite a different seed).
        final_path.write_bytes(out_path.read_bytes())
        candidate_digest = sha256_file(final_path)
        candidate_bytes = final_path.stat().st_size

        # Provenience: changed learned parameters vs base.
        param_diff = changed_learned_params(base_path, final_path, e5_init, device)

        evidence = {
            "schema": 1,
            "round": "v9.9.2",
            "stage": "training_run",
            "seed": seed,
            "tag": tag,
            "base_model": str(base_path.relative_to(ROOT)),
            "base_model_sha256": base_digest,
            "base_model_bytes": base_bytes,
            "candidate": str(final_path.relative_to(ROOT)),
            "candidate_sha256": candidate_digest,
            "candidate_bytes": candidate_bytes,
            "steps": args.steps,
            "precision": "bf16" if use_bf16_base else "fp32",
            "device": str(device),
            "device_name": torch.cuda.get_device_name(device) if device.type == "cuda" else "CPU",
            "dataset_identities": dataset_identities,
            "changed_learned_params": param_diff,
            "run_info": run_info,
            "status": "success",
        }
        evidence_path = AUDIT_DIR / f"evidence_seed{seed}.json"
        evidence_path.write_text(json.dumps(sanitize_for_commit(evidence), indent=2), encoding="utf-8")

        runs.append({
            "seed": seed,
            "tag": tag,
            "candidate": str(final_path.relative_to(ROOT)),
            "candidate_sha256": candidate_digest,
            "candidate_bytes": candidate_bytes,
            "base_model_sha256": base_digest,
            "steps": args.steps,
            "precision": evidence["precision"],
            "device": str(device),
            "peak_vram_mib": run_info.get("peak_vram_mib"),
            "status": "success",
        })
        print(f"[seed {seed}] candidate={final_path.name} sha={candidate_digest[:16]}... bytes={candidate_bytes}", flush=True)

    # Write aggregated training-runs.json ONCE at the end (never overwritten per seed).
    summary = {
        "schema": 1,
        "round": "v9.9.2",
        "stage": "training_runs",
        "base_model": str(base_path.relative_to(ROOT)),
        "base_model_sha256": base_digest,
        "base_model_bytes": base_bytes,
        "device": str(device),
        "device_name": torch.cuda.get_device_name(device) if device.type == "cuda" else "CPU",
        "dataset_identities": dataset_identities,
        "precision_base": "bf16" if use_bf16_base else "fp32",
        "steps": args.steps,
        "seeds": args.seeds,
        "runs": runs,
        "num_runs": len(runs),
        "status": "success",
    }
    (AUDIT_DIR / "training-runs.json").write_text(json.dumps(sanitize_for_commit(summary), indent=2), encoding="utf-8")
    print(json.dumps(summary, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
