"""Measure the V8.4 process-memory matrix on real release binaries.

A. Minimal runtime, no knowledge artifact.
B. Semantic runtime at startup, encoder not loaded.
C. Encoder loaded and idle (INT8, two sessions).
D. NLI loaded and idle: not exposed by the serving runtime; the FP32 profile
   process that already holds the encoder is reported instead, clearly labelled.
E. Encoder and NLI loaded: same FP32 profile process.
F. One active INT8 inference.
G. Eight concurrent INT8 inferences.
H. Model unloading: not supported (`OnceLock` keeps the session for process
   lifetime); reported explicitly rather than guessed.

RSS is the Windows working set of the serving process. Model bytes on disk are
reported separately and are never equated with resident memory.
"""

from __future__ import annotations

import importlib.util
import json
import shutil
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data" / "audit" / "v8"

spec = importlib.util.spec_from_file_location(
    "v84e2e", ROOT / "scripts" / "v8_4_headless_e2e.py")
e2e = importlib.util.module_from_spec(spec)
spec.loader.exec_module(e2e)


def mib(value):
    return round(value / (1024 * 1024), 3) if value else None


def main() -> int:
    shutil.rmtree(e2e.WORK, ignore_errors=True)
    e2e.WORK.mkdir(parents=True, exist_ok=True)
    minimal = e2e.Runtime(e2e.MINIMAL, semantic=False)
    semantic = e2e.Runtime(e2e.SEMANTIC, semantic=True)
    result = {
        "schema": 1,
        "round": "v8.4",
        "meta": {
            "reproduction": "python scripts/v8_4_memory_matrix.py",
            "git_revision": __import__("subprocess").check_output(
                ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
            "binaries": {
                "minimal": {"bytes": e2e.MINIMAL.stat().st_size, "sha256": e2e.sha256(e2e.MINIMAL)},
                "semantic": {"bytes": e2e.SEMANTIC.stat().st_size, "sha256": e2e.sha256(e2e.SEMANTIC)},
            },
            "models": {
                "e5-small-int8": {
                    "bytes": (ROOT / "models/semantic/e5-small-int8/model.onnx").stat().st_size,
                    "sha256": "8da4c9ba0ad59f58e8566839425d7fd6339d31414d0ce5cba2d7d0afb75dd8b6",
                    "sessions": 2,
                    "threads": 2,
                },
                "e5-small (FP32, profile reference)": {"bytes": 470268510},
            },
            "measurement": "K32GetProcessMemoryInfo working set and peak working set",
            "limitations": [
                "D and E come from the FP32 profile example and already contain the encoder; NLI was never loaded in isolation.",
                "Peak working set is high-water mark for the whole process lifetime, not instantaneous usage.",
                "No Linux/cgroup measurement was possible on this host (Docker pipe unavailable).",
            ],
        },
        "matrix": {},
    }
    try:
        minimal.start()
        result["matrix"]["A_minimal_no_knowledge"] = {
            "working_set_bytes": minimal.memory().get("working_set_bytes"),
            "peak_working_set_bytes": minimal.memory().get("peak_working_set_bytes"),
        }
        minimal.stop()

        semantic.start()
        result["matrix"]["B_semantic_startup_no_encoder"] = {
            "working_set_bytes": semantic.memory().get("working_set_bytes"),
            "peak_working_set_bytes": semantic.memory().get("peak_working_set_bytes"),
        }

        began = time.perf_counter()
        status, embed = e2e.request("POST", "/v1/semantic/embed", e2e.KEYS["reader"],
                                    {"text": "I did not receive my refund"}, timeout=300)
        first_ms = (time.perf_counter() - began) * 1000
        result["matrix"]["F_first_inference"] = {
            "status": status,
            "dimension": (embed or {}).get("dimension"),
            "latency_ms": first_ms,
            "working_set_bytes": semantic.memory().get("working_set_bytes"),
            "peak_working_set_bytes": semantic.memory().get("peak_working_set_bytes"),
        }
        result["matrix"]["C_encoder_loaded_idle"] = result["matrix"]["F_first_inference"] | {
            "note": "measured immediately after the first inference, no other request in flight"
        }

        for _ in range(20):
            e2e.request("POST", "/v1/semantic/embed", e2e.KEYS["reader"],
                        {"text": "where is my card"}, timeout=300)
        result["matrix"]["F_warm_single_inference"] = {
            "working_set_bytes": semantic.memory().get("working_set_bytes"),
            "peak_working_set_bytes": semantic.memory().get("peak_working_set_bytes"),
            "warm_requests": 20,
        }

        errors = []
        lock = threading.Lock()

        def worker(index):
            for _ in range(8):
                status, _ = e2e.request("POST", "/v1/semantic/embed", e2e.KEYS["reader"],
                                        {"text": "the payment was taken twice"}, timeout=300)
                if status != 200:
                    with lock:
                        errors.append(status)

        began = time.perf_counter()
        threads = [threading.Thread(target=worker, args=(i,)) for i in range(8)]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join()
        result["matrix"]["G_concurrent_inference"] = {
            "concurrency": 8,
            "requests": 64,
            "errors": errors,
            "seconds": time.perf_counter() - began,
            "working_set_bytes": semantic.memory().get("working_set_bytes"),
            "peak_working_set_bytes": semantic.memory().get("peak_working_set_bytes"),
        }
        semantic.stop()

        profile = json.loads((AUDIT / "v8.4-semantic-profile.json").read_text(encoding="utf-8"))
        result["matrix"]["D_nli_loaded_idle"] = {
            "source": "v8.4-semantic-profile.json (FP32 e5-small process; encoder also resident)",
            "working_set_bytes": profile["nli"]["rss_after_load_bytes"]["working_set"],
            "peak_working_set_bytes": profile["nli"]["rss_after_load_bytes"]["peak"],
            "load_ms": profile["nli"]["load_ms"],
            "inference_ms": profile["nli"]["inference_ms"],
            "labels": profile["nli"]["labels"],
        }
        result["matrix"]["E_encoder_and_nli_loaded"] = result["matrix"]["D_nli_loaded_idle"]
        result["matrix"]["H_unload"] = {
            "supported": False,
            "reason": "the serving runtime caches the encoder in a OnceLock for process lifetime; restart is the supported unload path",
        }

        for key, value in result["matrix"].items():
            for field in ("working_set_bytes", "peak_working_set_bytes"):
                if value.get(field):
                    value[field + "_mib"] = mib(value[field])

        (AUDIT / "v8.4-memory.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
        for key, value in result["matrix"].items():
            print(key, value.get("working_set_bytes_mib"), value.get("peak_working_set_bytes_mib"))
        return 0
    finally:
        minimal.stop()
        semantic.stop()


if __name__ == "__main__":
    raise SystemExit(main())
