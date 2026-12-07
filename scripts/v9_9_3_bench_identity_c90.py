#!/usr/bin/env python3
"""Record C90 frozen identity/cache timings without granting activation authority."""
import argparse
import hashlib
import json
import math
import statistics
import subprocess
from pathlib import Path

from v9_9_3_build_evidence import source_snapshot

BASE = "5dd2ca84c7b233aa6578b025c9259869f7e79391ce3236106a07fc9e56e261c8"
METRICS = (
    "load_ns", "identity_cold_ns", "identity_warm_ns_per_call",
    "encoder_first_ns", "encoder_warm_ns_per_call", "runtime_init_ns",
    "warm_cache_ns_per_call",
)


def require(ok, message):
    if not ok:
        raise ValueError(message)


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def valid_digest(value):
    return isinstance(value, str) and len(value) == 64 and all(c in "0123456789abcdef" for c in value)


def valid_time(value):
    return type(value) in (int, float) and math.isfinite(value) and value >= 0


def validate(report, source, mode):
    require(report["source_snapshot"] == source and report["base_sha256"] == BASE
            and report["mode"] == mode, "Probe binding mismatch")
    require(report["development_only"] is True and report["formal_qualification"] is False
            and report["promotion_eligible"] is False, "Scope mismatch")
    rows = report["rows"]
    require(len(rows) == 3, "Expected three independent model loads")
    for row in rows:
        require((row["cache_hits"], row["cache_misses"], row["cache_entries"]) == (10000, 4, 4),
                "Cache accounting mismatch")
        require(all(valid_time(row[k]) for k in METRICS), "Invalid timing")
        require(len(row["cold_cache_ns"]) == 4 and all(map(valid_time, row["cold_cache_ns"])),
                "Invalid cold cache timing")
        require(valid_digest(row["content_identity"]) and valid_digest(row["encoder_identity"])
                and len(row["output_digests"]) == 4 and all(map(valid_digest, row["output_digests"])),
                "Invalid output digest")
        require(all(row[k] == rows[0][k] for k in
                    ("content_identity", "encoder_identity", "output_digests")), "Unstable identity or output")
    return {**{k: statistics.median(r[k] for r in rows) for k in METRICS},
            "cold_cache_median_ns": statistics.median(t for r in rows for t in r["cold_cache_ns"])}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for key in ("binary", "base", "output"):
        p.add_argument("--" + key, type=Path, required=True)
    a = p.parse_args()
    src = source_snapshot()
    binary = a.binary.resolve()
    base = a.base.resolve()
    require(not a.output.exists() and sha(base) == BASE, "Invalid frozen input or existing output")
    pin = sha(binary)
    modes = {}
    for mode in ("f32", "int8"):
        result = json.loads(subprocess.check_output([str(binary), str(base), mode], timeout=120))
        modes[mode] = {"raw": result, "median": validate(result, src, mode)}
    f32, int8 = (modes[m]["raw"]["rows"][0] for m in ("f32", "int8"))
    require(f32["content_identity"] == int8["content_identity"], "Precision changed content identity")
    require(f32["encoder_identity"] != int8["encoder_identity"], "Precision not bound")
    require(source_snapshot() == src and sha(binary) == pin and sha(base) == BASE, "Inputs changed")
    report = dict(development_only=True, formal_qualification=False, promotion_eligible=False,
                  source_snapshot_sha256=src, base_sha256=BASE, binary_sha256=pin,
                  modes=modes, limitations=[
                      "Three independent loads per precision; four authored inputs; sequential offline probe.",
                      "Cold cache timings exclude runtime and identity initialization, measured separately.",
                      "Same-binary fresh/cached parity only; no pre-C89 output comparison or HTTP qualification.",
                      "Run with research profile; not a production latency claim.",
                  ])
    with a.output.open("x", encoding="utf-8") as out:
        json.dump(report, out, indent=2, allow_nan=False)
        out.write("\n")


if __name__ == "__main__":
    main()
