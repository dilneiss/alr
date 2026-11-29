"""V8.9 Track D: Dependency Security Audit, Policy Check & SBOM Generator.

Runs:
- `cargo audit --json`
- `cargo deny check`
- `cargo tree` exact deduplicated normal dependency counts for minimal / semantic / CLI
- `cargo metadata --locked` -> CycloneDX 1.5 & SPDX 2.3 JSON SBOMs under `data/audit/v8/sbom/`

Writes machine-readable report `data/audit/v8/v8.9-dependency-security.json`.
"""

from __future__ import annotations

import hashlib
import json
import subprocess
import time
import uuid
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data" / "audit" / "v8"
SBOM_DIR = AUDIT / "sbom"


def run_cmd(args: list[str]) -> subprocess.CompletedProcess[str]:
    return subprocess.run(args, cwd=str(ROOT), capture_output=True, text=True)


def normal_dep_count(pkg_args: list[str]) -> tuple[int, bool]:
    cmd = ["cargo", "tree", "--prefix", "none", "-e", "normal", "--locked"] + pkg_args
    res = run_cmd(cmd)
    if res.returncode != 0:
        raise RuntimeError(f"cargo tree failed: {res.stderr}")
    unique = set()
    onnx_found = False
    for line in res.stdout.splitlines():
        tok = line.strip().split()
        if len(tok) >= 2 and tok[1].startswith("v"):
            name = tok[0]
            unique.add(f"{name}@{tok[1]}")
            if name in {"ort", "ort-sys", "tokenizers", "ndarray"}:
                onnx_found = True
    return len(unique), onnx_found


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main() -> int:
    SBOM_DIR.mkdir(parents=True, exist_ok=True)

    # 1. cargo audit --json
    audit_proc = run_cmd(["cargo", "audit", "--json"])
    audit_json = json.loads(audit_proc.stdout)
    vulns = audit_json.get("vulnerabilities", {}).get("list", [])
    warnings = {}
    for kind, items in audit_json.get("warnings", {}).items():
        warnings[kind] = [
            {
                "package": w.get("package", {}).get("name"),
                "version": w.get("package", {}).get("version"),
                "advisory_id": w.get("advisory", {}).get("id"),
                "title": w.get("advisory", {}).get("title"),
            }
            for w in items
        ]

    # 2. cargo deny check
    deny_proc = run_cmd(["cargo", "deny", "check"])

    # 3. Normal dependency graph counts (strictly deduplicated package@version)
    minimal_deps, minimal_onnx = normal_dep_count(["-p", "alr-serve", "--no-default-features"])
    semantic_deps, semantic_onnx = normal_dep_count(["-p", "alr-serve", "--features", "semantic"])
    cli_deps, cli_onnx = normal_dep_count(["-p", "alr-cli"])

    # 4. CycloneDX 1.5 & SPDX 2.3 SBOM generation from `cargo metadata --locked`
    meta_proc = run_cmd(["cargo", "metadata", "--locked", "--format-version", "1"])
    if meta_proc.returncode != 0:
        raise RuntimeError(f"cargo metadata failed: {meta_proc.stderr}")
    meta = json.loads(meta_proc.stdout)
    ts = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())

    cdx_components = []
    spdx_packages = []
    for pkg in meta.get("packages", []):
        name = pkg["name"]
        ver = pkg["version"]
        lic = pkg.get("license") or "NOASSERTION"
        purl = f"pkg:cargo/{name}@{ver}"
        cdx_components.append({
            "type": "library",
            "bom-ref": purl,
            "name": name,
            "version": ver,
            "purl": purl,
            "licenses": [{"license": {"id": lic}}] if lic != "NOASSERTION" else [],
        })
        spdx_packages.append({
            "name": name,
            "SPDXID": f"SPDXRef-Package-{name}-{ver}".replace("_", "-"),
            "versionInfo": ver,
            "downloadLocation": pkg.get("repository") or "https://crates.io",
            "filesAnalyzed": False,
            "licenseConcluded": lic,
            "licenseDeclared": lic,
            "externalRefs": [{"referenceCategory": "PACKAGE-MANAGER", "referenceType": "purl", "referenceLocator": purl}],
        })

    cdx_path = SBOM_DIR / "alr-v8.9-cyclonedx.json"
    cdx_doc = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": f"urn:uuid:{uuid.uuid4()}",
        "version": 1,
        "metadata": {"timestamp": ts, "component": {"type": "application", "name": "alr", "version": "0.1.0"}},
        "components": cdx_components,
    }
    cdx_path.write_text(json.dumps(cdx_doc, indent=2), encoding="utf-8")

    spdx_path = SBOM_DIR / "alr-v8.9-spdx.json"
    spdx_doc = {
        "spdxVersion": "SPDX-2.3",
        "dataLicense": "CC0-1.0",
        "SPDXID": "SPDXRef-DOCUMENT",
        "name": "ALR V8.9 Workspace SBOM",
        "documentNamespace": "https://github.com/dilneiss/alr/spdx/v8.9",
        "creationInfo": {"created": ts, "creators": ["Tool: alr-v89-sbom-generator"]},
        "packages": spdx_packages,
    }
    spdx_path.write_text(json.dumps(spdx_doc, indent=2), encoding="utf-8")

    passed = (len(vulns) == 0) and (deny_proc.returncode == 0) and (not minimal_onnx)
    report = {
        "schema": 1,
        "generated_at": ts,
        "passed": passed,
        "cargo_audit": {
            "exit_code": audit_proc.returncode,
            "vulnerabilities_count": len(vulns),
            "vulnerabilities": vulns,
            "warnings": warnings,
        },
        "cargo_deny": {
            "exit_code": deny_proc.returncode,
            "summary": [line for line in (deny_proc.stderr + "\n" + deny_proc.stdout).splitlines() if line.strip().endswith("ok") or "advisories" in line or "error" in line.lower()][-6:],
            "advisory_exception": "RUSTSEC-2026-0543 (chrono 0.4.45 unmaintained; ignored explicitly in deny.toml with rationale)",
        },
        "normal_dependency_graphs": {
            "minimal_alr_serve_no_default": {"packages": minimal_deps, "contains_onnx": minimal_onnx},
            "semantic_alr_serve_semantic": {"packages": semantic_deps, "contains_onnx": semantic_onnx},
            "cli_alr_default": {"packages": cli_deps, "contains_onnx": cli_onnx},
        },
        "sboms": {
            "cyclonedx_path": str(cdx_path.relative_to(ROOT)).replace("\\", "/"),
            "cyclonedx_sha256": sha256_file(cdx_path),
            "cyclonedx_components": len(cdx_components),
            "spdx_path": str(spdx_path.relative_to(ROOT)).replace("\\", "/"),
            "spdx_sha256": sha256_file(spdx_path),
            "spdx_packages": len(spdx_packages),
        },
    }
    (AUDIT / "v8.9-dependency-security.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps({
        "passed": passed,
        "vulns": len(vulns),
        "deny_rc": deny_proc.returncode,
        "deps": {"minimal": minimal_deps, "semantic": semantic_deps, "cli": cli_deps},
        "minimal_onnx": minimal_onnx,
    }, indent=2))
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
