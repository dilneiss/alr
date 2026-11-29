"""V8.9 Track H: Full Workspace Regression & JEV Compatibility Runner.

Runs formatting, clippy (default + rustc 1.100.0), full workspace tests (`cargo test
--workspace --no-fail-fast --locked`), release-only latency gate, JEV compatibility tests,
and frozen binary presence checks, recording machine-readable results to
`data/audit/v8/v8.9-regression.json`.
"""

from __future__ import annotations

import hashlib
import json
import re
import subprocess
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data" / "audit" / "v8"


def run_step(name: str, cmd: list[str], timeout: int = 900) -> dict:
    t0 = time.perf_counter()
    res = subprocess.run(cmd, cwd=str(ROOT), capture_output=True, text=True, timeout=timeout)
    dt = round(time.perf_counter() - t0, 2)
    return {
        "name": name,
        "command": " ".join(cmd),
        "exit_code": res.returncode,
        "passed": res.returncode == 0,
        "duration_s": dt,
        "stdout": res.stdout,
        "stderr": res.stderr,
    }


def parse_cargo_test_totals(text: str) -> dict:
    # Example: "test result: ok. 43 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.09s"
    targets = 0
    passed = 0
    failed = 0
    ignored = 0
    doc_targets = 0
    for line in text.splitlines():
        m = re.search(r"test result:\s+\w+\.\s+(\d+)\s+passed;\s+(\d+)\s+failed;\s+(\d+)\s+ignored", line)
        if m:
            targets += 1
            passed += int(m.group(1))
            failed += int(m.group(2))
            ignored += int(m.group(3))
        if "Doc-tests " in line:
            doc_targets += 1
    return {
        "test_result_blocks": targets,
        "doc_test_blocks": doc_targets,
        "passed": passed,
        "failed": failed,
        "ignored": ignored,
    }


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def main() -> int:
    ts = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())

    fmt_step = run_step("cargo_fmt_check", ["cargo", "fmt", "--all", "--", "--check"])
    clippy_def = run_step("clippy_default", ["cargo", "clippy", "--workspace", "--all-targets", "--all-features", "--locked", "--", "-D", "warnings"])
    clippy_1100 = run_step("clippy_rustc_1_100_0", ["cargo", "+1.100.0", "clippy", "--workspace", "--all-targets", "--all-features", "--locked", "--", "-D", "warnings"])
    ws_test = run_step("workspace_tests", ["cargo", "test", "--workspace", "--no-fail-fast", "--locked"], timeout=1200)
    rel_lat = run_step(
        "release_systemone_native_decision_latency",
        ["cargo", "test", "--release", "-p", "alr-cli", "--locked", "--test", "phase34_jev_and_agentscope_supremacy_tests", "--", "--include-ignored", "test_systemone_native_decision_latency"],
    )
    jev_suite = run_step(
        "jev_playground_compatibility",
        ["cargo", "test", "-p", "alr-cli", "--locked", "--test", "phase34_jev_and_agentscope_supremacy_tests"],
    )

    ws_totals = parse_cargo_test_totals(ws_test["stdout"] + "\n" + ws_test["stderr"])
    lat_totals = parse_cargo_test_totals(rel_lat["stdout"])
    jev_totals = parse_cargo_test_totals(jev_suite["stdout"])

    frozen = {}
    for label, rel in [
        ("alr_serve_minimal", "target/v89-frozen/alr-serve-minimal.exe"),
        ("alr_serve_semantic", "target/v89-frozen/alr-serve-semantic.exe"),
        ("alr_serve_default", "target/v89-frozen/alr-serve-default.exe"),
        ("alr_cli", "target/v89-frozen/alr.exe"),
    ]:
        p = ROOT / rel
        if p.is_file():
            frozen[label] = {"path": rel, "bytes": p.stat().st_size, "sha256": sha256_file(p)}

    checks_summary = [
        {"name": s["name"], "passed": s["passed"], "exit_code": s["exit_code"], "duration_s": s["duration_s"]}
        for s in (fmt_step, clippy_def, clippy_1100, ws_test, rel_lat, jev_suite)
    ]
    all_passed = all(s["passed"] for s in checks_summary) and ws_totals["failed"] == 0 and len(frozen) == 4

    report = {
        "schema": 1,
        "generated_at": ts,
        "all_passed": all_passed,
        "workspace_totals": ws_totals,
        "release_latency_gate_totals": lat_totals,
        "jev_compatibility_totals": jev_totals,
        "frozen_binaries": frozen,
        "checks": checks_summary,
        "workspace_test_tail": ws_test["stdout"].strip().splitlines()[-25:],
        "release_latency_stdout": [l for l in rel_lat["stdout"].splitlines() if "test " in l or "test result" in l],
    }
    (AUDIT / "v8.9-regression.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps({
        "all_passed": all_passed,
        "workspace_totals": ws_totals,
        "release_latency_passed": rel_lat["passed"],
        "jev_passed": jev_suite["passed"],
    }, indent=2))
    return 0 if all_passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
