"""Freeze the V8.6 submission from artifacts that actually exist on disk.

Nothing here is hand-written: every digest is computed from the file, every gate
status is read from the log the gate itself produced, and a missing or failing
log is recorded as such instead of being assumed green.
"""

import hashlib
import json
import pathlib
import re
import shutil
import subprocess
import sys

ROOT = pathlib.Path(".")
FREEZE = ROOT / "models" / "frozen" / "v8.6"
AUDIT = ROOT / "data" / "audit" / "v8"

COPIES = [
    ("suite", ROOT / "data" / "eval" / "v8.6" / "bilingual_suite.jsonl", "bilingual controlled suite"),
    ("suite", ROOT / "data" / "eval" / "v8.6" / "suite_summary.json", "suite composition and provenance"),
    ("intelligence", ROOT / "crates" / "alr-models" / "src" / "dynamic_choice.rs", "dynamic choice module"),
    ("intelligence", ROOT / "crates" / "alr-models" / "src" / "dynamic_score.rs", "dynamic score module"),
    ("intelligence", ROOT / "crates" / "alr-models" / "src" / "concept_lexicon.rs", "bilingual concept lexicon"),
    ("governance", ROOT / "crates" / "alr-serving" / "src" / "learning.rs", "governed proposal/validation service"),
    ("governance", ROOT / "crates" / "alr-serving" / "src" / "artifacts.rs", "artifact and dataset trust registry"),
    ("governance", ROOT / "crates" / "alr-serving" / "src" / "rest.rs", "authenticated REST surface"),
    ("governance", ROOT / "crates" / "alr-serving" / "src" / "mcp.rs", "MCP surface"),
    ("tests", ROOT / "tests" / "v8_6_governance_tests.rs", "live-transport governance suite"),
    ("scripts", ROOT / "scripts" / "build_v8_6_suite.py", "suite generator"),
    ("scripts", ROOT / "scripts" / "build_v8_6_governance_evidence.py", "governance evidence generator"),
]

GATES = {
    "fmt": (AUDIT / "v8.6-fmt.log", "cargo fmt --all --check"),
    "clippy": (AUDIT / "v8.6-clippy.log", "cargo clippy --workspace --all-targets --all-features --locked -- -D warnings"),
    "test": (AUDIT / "v8.6-workspace-tests.log", "cargo test --workspace --no-fail-fast --locked"),
    "governance": (AUDIT / "v8.6-governance-tests.log", "cargo test -p alr-cli --test v8_6_governance_tests"),
    "build_minimal": (AUDIT / "v8.6-build-minimal.log", "cargo build --release -p alr-serve"),
    "build_semantic": (AUDIT / "v8.6-build-semantic.log", "cargo build --release -p alr-serve --features semantic"),
    "build_cli": (AUDIT / "v8.6-build-cli.log", "cargo build --release -p alr-cli --bin alr"),
}


def digest(path: pathlib.Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def gate_status(path: pathlib.Path) -> dict:
    if not path.exists():
        return {"exit": None, "status": "not_run"}
    text = path.read_text(encoding="utf-8", errors="replace")
    match = re.search(r"^EXIT=(-?\d+)$", text, re.MULTILINE)
    exit_code = int(match.group(1)) if match else None
    summary = re.search(r"test result: (\w+)\. (\d+) passed; (\d+) failed", text)
    return {
        "exit": exit_code,
        "status": "not_run" if exit_code is None else ("passed" if exit_code == 0 else "failed"),
        "tests_passed": int(summary.group(2)) if summary else None,
        "tests_failed": int(summary.group(3)) if summary else None,
    }


def git_revision() -> str:
    try:
        return subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    except Exception:
        return "unknown"


def main() -> int:
    FREEZE.mkdir(parents=True, exist_ok=True)
    files = []
    for folder, source, role in COPIES:
        if not source.exists():
            print(f"missing source: {source}", file=sys.stderr)
            return 2
        target = FREEZE / folder / source.name
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, target)
        files.append(
            {
                "role": role,
                "path": str(target).replace("\\", "/"),
                "source": str(source).replace("\\", "/"),
                "bytes": target.stat().st_size,
                "sha256": digest(target),
            }
        )

    evidence_dir = FREEZE / "evidence"
    evidence_dir.mkdir(parents=True, exist_ok=True)
    for path in sorted(AUDIT.glob("v8.6-*.json")):
        target = evidence_dir / path.name
        shutil.copyfile(path, target)
        files.append(
            {
                "role": "V8.6 evidence",
                "path": str(target).replace("\\", "/"),
                "source": str(path).replace("\\", "/"),
                "bytes": target.stat().st_size,
                "sha256": digest(target),
            }
        )

    gates = {name: {"command": command, **gate_status(log)} for name, (log, command) in GATES.items()}
    manifest = {
        "candidate": "V8.6 generalisation, dynamic intelligence and semantic reliability submission",
        "frozen_at": subprocess.check_output(
            ["git", "log", "-1", "--format=%cI"], text=True
        ).strip()
        if (ROOT / ".git").exists()
        else "unknown",
        "git_revision_at_measurement": git_revision(),
        "gates": gates,
        "gate_summary": {
            "passed": sorted(name for name, gate in gates.items() if gate["status"] == "passed"),
            "failed": sorted(name for name, gate in gates.items() if gate["status"] == "failed"),
            "not_run": sorted(name for name, gate in gates.items() if gate["status"] == "not_run"),
        },
        "files": files,
        "active_artifact": {
            "note": "V8.6 adds no new learned artifact: the dynamic modules are training-free and the active governed artifact is still the V8.5 candidate",
            "path": "models/frozen/v8.5/candidates/learned-banking.alrka",
            "sha256": digest(ROOT / "models" / "frozen" / "v8.5" / "candidates" / "learned-banking.alrka"),
        },
        "scope": {
            "added_intelligence": "description-driven Choice, rubric-aware Score, typed Noul on the shared engine, plus a bilingual concept lexicon",
            "governance_corrections": [
                "SEC-V86-1 validator identity is taken from the authenticated credential",
                "SEC-V86-2 feedback provenance cannot exceed the authority of the submitting principal",
                "SEC-V86-3 evaluation datasets carry a trust tier and self-declared ones cannot produce accepted evidence",
            ],
            "preserved": "V8.1 exact-preserving retrieval, ALRKA1/ALRKV1 formats, auth, tenant isolation, evidence integrity, governed promotion, rollback, revocation, REST/MCP parity",
        },
    }
    manifest_path = FREEZE / "submission-manifest.json"
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(manifest["gate_summary"], indent=2))
    return 0 if not manifest["gate_summary"]["failed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
