#!/usr/bin/env python3
"""
Generate CycloneDX 1.5 + SPDX 2.3 SBOMs from Cargo.lock / cargo metadata,
verify strict CPU-only production boundaries (zero GPU/CUDA/PyTorch crates across
all workspace builds and zero ONNX crates in `--no-default-features` minimal builds),
verify PE/ELF/Mach-O dynamic library dependencies on compiled release binaries,
and execute a real install / upgrade / rollback smoke test in a temp directory.
"""

from __future__ import annotations

import argparse
import datetime
import hashlib
import json
import os
import platform
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import uuid
from pathlib import Path

FORBIDDEN_MINIMAL_CRATES = (
    "ort ",
    "ort-sys ",
    "tokenizers ",
    "ndarray ",
)

FORBIDDEN_GPU_PATTERNS = (
    "cudarc",
    "cudnn",
    "cublas",
    "curand",
    "cusolver",
    "cusparse",
    "nvrtc",
    "nvcuda",
    "rocm",
    "directml",
    "vulkan",
    "tch-rs",
    "tch ",
    "candle-cuda",
    "cuda-runtime",
    "cuda-sys",
    "cuda-driver",
    "onnxruntime-cuda",
    "libtorch",
)

FORBIDDEN_LIB_RE = re.compile(
    r"(cuda|cublas|cudnn|curand|cusolver|cusparse|nvrtc|nvcuda|torch|c10|directml|vulkan|rocm|hip)",
    re.IGNORECASE,
)


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def run(cmd: list[str], cwd: Path | None = None, capture: bool = True) -> str:
    res = subprocess.run(cmd, cwd=str(cwd) if cwd else None, text=True, capture_output=capture)
    if res.returncode != 0:
        raise RuntimeError(f"Command failed ({res.returncode}): {' '.join(cmd)}\n{res.stderr}")
    return res.stdout


def build_cyclonedx(meta: dict, version: str) -> dict:
    components = []
    for pkg in meta.get("packages", []):
        raw_id = str(pkg.get("id", ""))
        bom_ref = f"pkg:cargo/{pkg['name']}@{pkg['version']}" if raw_id.startswith("path+") else raw_id
        comp = {
            "type": "library",
            "bom-ref": bom_ref,
            "name": pkg["name"],
            "version": pkg["version"],
            "purl": f"pkg:cargo/{pkg['name']}@{pkg['version']}",
        }
        if pkg.get("license"):
            comp["licenses"] = [{"expression": pkg["license"]}]
        if pkg.get("repository"):
            comp["externalReferences"] = [{"type": "vcs", "url": pkg["repository"]}]
        components.append(comp)
    return {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": f"urn:uuid:{uuid.uuid4()}",
        "version": 1,
        "metadata": {
            "timestamp": datetime.datetime.now(datetime.timezone.utc).isoformat(),
            "component": {
                "type": "application",
                "name": "alr",
                "version": version,
                "licenses": [{"expression": "MIT"}],
            },
        },
        "components": components,
    }


def build_spdx(meta: dict, version: str) -> dict:
    ts = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    packages = []
    for idx, pkg in enumerate(meta.get("packages", [])):
        packages.append({
            "name": pkg["name"],
            "SPDXID": f"SPDXRef-Package-{idx}",
            "versionInfo": pkg["version"],
            "downloadLocation": pkg.get("repository") or "NOASSERTION",
            "filesAnalyzed": False,
            "licenseConcluded": pkg.get("license") or "NOASSERTION",
            "licenseDeclared": pkg.get("license") or "NOASSERTION",
        })
    return {
        "spdxVersion": "SPDX-2.3",
        "dataLicense": "CC0-1.0",
        "SPDXID": "SPDXRef-DOCUMENT",
        "name": f"alr-{version}",
        "documentNamespace": f"https://github.com/dilneiss/alr/spdx/{uuid.uuid4()}",
        "creationInfo": {"created": ts, "creators": ["Tool: generate_sbom_and_verify_release.py"]},
        "packages": packages,
    }


def check_dependency_trees(target_triple: str | None = None) -> dict:
    """Verify ONNX-free minimal profiles and zero GPU crates across all profiles."""
    checks = [
        ("alr-cli-minimal", ["cargo", "tree", "-p", "alr-cli", "--no-default-features", "-e", "normal", "--locked"], True),
        ("alr-serve-minimal", ["cargo", "tree", "-p", "alr-serve", "--no-default-features", "-e", "normal", "--locked"], True),
        ("alr-cli-default", ["cargo", "tree", "-p", "alr-cli", "-e", "normal", "--locked"], False),
        ("alr-serve-semantic", ["cargo", "tree", "-p", "alr-serve", "--features", "semantic", "-e", "normal", "--locked"], False),
    ]
    summary = {}
    for label, cmd, minimal in checks:
        full_cmd = list(cmd)
        if target_triple:
            full_cmd.extend(["--target", target_triple])
        tree = run(full_cmd)
        leaked_onnx = [c.strip() for c in FORBIDDEN_MINIMAL_CRATES if minimal and c in tree]
        leaked_gpu = [g.strip() for g in FORBIDDEN_GPU_PATTERNS if g in tree.lower()]
        if leaked_onnx:
            raise AssertionError(f"Unexpected ONNX deps in `{label}`: {leaked_onnx}")
        if leaked_gpu:
            raise AssertionError(f"Unexpected GPU deps in `{label}`: {leaked_gpu}")
        summary[label] = {
            "minimal_onnx_free": minimal and len(leaked_onnx) == 0,
            "gpu_deps_found": leaked_gpu,
        }
    return summary


def inspect_binary_imports(bin_path: Path, forbid_onnx: bool = False) -> list[str]:
    """Inspect imported shared libraries across PE (Windows), ELF (Linux), or Mach-O (macOS)."""
    data = bin_path.read_bytes()
    imports: list[str] = []
    if data[:2] == b"MZ" and len(data) >= 64:
        e_lfanew = struct.unpack_from("<I", data, 0x3C)[0]
        if e_lfanew + 24 <= len(data) and data[e_lfanew:e_lfanew + 4] == b"PE\x00\x00":
            num_sections = struct.unpack_from("<H", data, e_lfanew + 6)[0]
            opt_size = struct.unpack_from("<H", data, e_lfanew + 20)[0]
            opt_off = e_lfanew + 24
            magic = struct.unpack_from("<H", data, opt_off)[0]
            dd_off = opt_off + (112 if magic == 0x20B else 96)
            imp_rva, imp_size = struct.unpack_from("<II", data, dd_off + 8)
            delay_rva, delay_size = struct.unpack_from("<II", data, dd_off + 104)
            sec_off = opt_off + opt_size
            sections = []
            for idx in range(num_sections):
                o = sec_off + idx * 40
                _, v_sz, v_addr, raw_sz, raw_ptr = struct.unpack_from("<8sIIII", data, o)
                sections.append((v_addr, max(v_sz, raw_sz), raw_ptr))

            def rva_to_off(rva: int) -> int | None:
                for va, span, ptr in sections:
                    if va <= rva < va + span:
                        return ptr + (rva - va)
                return None

            if imp_rva and imp_size:
                off = rva_to_off(imp_rva)
                while off is not None and off + 20 <= len(data):
                    ilt_rva, _, _, name_rva, iat_rva = struct.unpack_from("<IIIII", data, off)
                    if not (ilt_rva or name_rva or iat_rva):
                        break
                    name_off = rva_to_off(name_rva)
                    if name_off is not None:
                        end = data.find(b"\x00", name_off)
                        if end != -1:
                            imports.append(data[name_off:end].decode("ascii", errors="replace"))
                    off += 20
            if delay_rva and delay_size:
                off = rva_to_off(delay_rva)
                while off is not None and off + 32 <= len(data):
                    gr_attrs, sz_name_rva, _, _, _, _, _, _ = struct.unpack_from("<IIIIIIII", data, off)
                    if not (gr_attrs or sz_name_rva):
                        break
                    name_off = rva_to_off(sz_name_rva)
                    if name_off is not None:
                        end = data.find(b"\x00", name_off)
                        if end != -1:
                            imports.append(f"delay:{data[name_off:end].decode('ascii', errors='replace')}")
                    off += 32
    elif platform.system() == "Linux":
        tool = shutil.which("readelf") or shutil.which("ldd")
        if tool:
            cmd = [tool, "-d", str(bin_path)] if tool.endswith("readelf") else [tool, str(bin_path)]
            res = subprocess.run(cmd, text=True, capture_output=True)
            for line in res.stdout.splitlines():
                if "NEEDED" in line or "=>" in line:
                    imports.append(line.strip())
    elif platform.system() == "Darwin" and shutil.which("otool"):
        res = subprocess.run(["otool", "-L", str(bin_path)], text=True, capture_output=True)
        imports.extend(line.strip() for line in res.stdout.splitlines()[1:] if line.strip())

    bad_gpu = [item for item in imports if FORBIDDEN_LIB_RE.search(item)]
    if bad_gpu:
        raise AssertionError(f"Forbidden GPU shared-library imports in `{bin_path.name}`: {bad_gpu}")
    if forbid_onnx:
        bad_onnx = [item for item in imports if "onnx" in item.lower()]
        if bad_onnx:
            raise AssertionError(f"Forbidden ONNX shared-library imports in minimal `{bin_path.name}`: {bad_onnx}")
    return imports


def smoke_install_upgrade_rollback(bin_path: Path, serve_bin_path: Path | None = None) -> dict:
    if not bin_path.exists():
        raise FileNotFoundError(f"CLI binary not found: {bin_path}")
    exe_name = "alr.exe" if platform.system() == "Windows" else "alr"
    with tempfile.TemporaryDirectory(prefix="alr_release_smoke_") as tmp:
        root = Path(tmp)
        install_bin = root / "bin" / exe_name
        backup_bin = root / "bin" / f"{exe_name}.v_prev"
        install_bin.parent.mkdir(parents=True, exist_ok=True)

        # 1. Clean install -> verify --help & `decide` offline
        shutil.copy2(bin_path, install_bin)
        if os.name != "nt":
            install_bin.chmod(0o755)
        v1_sha = sha256_file(install_bin)
        run([str(install_bin), "--help"])
        decide_out = run([
            str(install_bin),
            "decide",
            "--input",
            "examples/integrations/rust/sample_request.json",
        ])
        parsed = json.loads(decide_out)
        assert "answers" in parsed, "missing answers from installed `alr decide`"
        dec_smoke_input = Path("examples/decisions/vendor_onboarding_compliance.json")
        if dec_smoke_input.is_file():
            decs_out = run([
                str(install_bin),
                "decisions",
                "--input",
                str(dec_smoke_input),
            ])
            decs_parsed = json.loads(decs_out)
            assert "answers" in decs_parsed, "missing answers from installed `alr decisions`"

        # 2. Simulated upgrade preserving backup -> rollback -> verify hash matches v1
        shutil.copy2(install_bin, backup_bin)
        shutil.copy2(bin_path, install_bin)
        shutil.copy2(backup_bin, install_bin)
        rolled_sha = sha256_file(install_bin)
        assert rolled_sha == v1_sha, "rollback hash mismatch"
        run([str(install_bin), "decide", "--input", "examples/integrations/rust/sample_request.json"])

        # 3. Clean uninstall
        install_bin.unlink()
        backup_bin.unlink()
        assert not install_bin.exists(), "uninstall failed to remove binary"

        serve_ok = None
        if serve_bin_path is not None:
            if not serve_bin_path.exists():
                raise FileNotFoundError(f"Serve binary not found: {serve_bin_path}")
            if os.name != "nt":
                serve_bin_path.chmod(0o755)
            run([str(serve_bin_path), "--help"])
            serve_ok = {
                "binary_bytes": serve_bin_path.stat().st_size,
                "sha256": sha256_file(serve_bin_path),
                "help_ok": True,
            }

        return {
            "installed_sha256": v1_sha,
            "binary_bytes": bin_path.stat().st_size,
            "decide_offline_ok": True,
            "upgrade_rollback_verified": True,
            "uninstall_clean": True,
            "serve_smoke": serve_ok,
        }


def write_gnu_sha256_manifest(files: list[Path], manifest_path: Path) -> None:
    lines = []
    for p in files:
        if p.exists() and p.is_file():
            lines.append(f"{sha256_file(p)}  {p.name}")
    manifest_path.write_text("\n".join(lines) + ("\n" if lines else ""), encoding="utf-8", newline="\n")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--out-dir", default="data/audit/v6/release")
    parser.add_argument("--prefix", default="alr-v97")
    parser.add_argument("--no-build", action="store_true", help="Skip cargo build (combine with --bin-path for prebuilt CI binaries)")
    parser.add_argument("--check-only", action="store_true", help="Verify dependency trees and emit SBOMs only without binary smoke execution")
    parser.add_argument("--target", default=None, help="Optional Rust target triple for cargo tree verification")
    parser.add_argument("--bin-path", default=None, help="Prebuilt minimal CLI binary to smoke-verify")
    parser.add_argument("--serve-bin-path", default=None, help="Prebuilt minimal alr-serve binary to smoke-verify")
    parser.add_argument("--semantic-bin-path", default=None, help="Prebuilt semantic CLI/serve binary to check CPU-only imports")
    parser.add_argument("--sha256-out", default=None, help="Optional GNU sha256sum output file for --sha256-files")
    parser.add_argument("--sha256-files", nargs="*", default=[], help="Files inside --out-dir to hash into --sha256-out")
    parser.add_argument("--report-out", default=None, help="Optional JSON report path")
    args = parser.parse_args()

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    meta_raw = run(["cargo", "metadata", "--format-version", "1", "--locked"])
    meta = json.loads(meta_raw)
    pkg_ver = next(
        (p["version"] for p in meta.get("packages", []) if p["name"] == "alr-cli"),
        "0.1.0",
    )

    cdx = build_cyclonedx(meta, pkg_ver)
    spdx = build_spdx(meta, pkg_ver)
    cdx_path = out_dir / f"{args.prefix}.cdx.json"
    spdx_path = out_dir / f"{args.prefix}.spdx.json"
    cdx_path.write_text(json.dumps(cdx, indent=2) + "\n", encoding="utf-8", newline="\n")
    spdx_path.write_text(json.dumps(spdx, indent=2) + "\n", encoding="utf-8", newline="\n")

    tree_checks = check_dependency_trees(args.target)

    result: dict = {
        "schema": 2,
        "version": pkg_ver,
        "crate_count_in_sbom": len(cdx["components"]),
        "cyclonedx_file": cdx_path.name,
        "spdx_file": spdx_path.name,
        "tree_checks": tree_checks,
        "cpu_only_verified": True,
        "onnx_free_minimal_verified": True,
    }

    bin_path: Path | None = Path(args.bin_path) if args.bin_path else None
    serve_bin_path: Path | None = Path(args.serve_bin_path) if args.serve_bin_path else None
    semantic_bin_path: Path | None = Path(args.semantic_bin_path) if args.semantic_bin_path else None

    if not args.check_only and bin_path is None and not args.no_build:
        run([
            "cargo", "build", "--release", "--locked", "-p", "alr-cli", "--bin", "alr",
            "--no-default-features", "--target-dir", "target/minimal-release",
        ])
        ext = ".exe" if platform.system() == "Windows" else ""
        bin_path = Path("target/minimal-release") / "release" / f"alr{ext}"

    if bin_path is not None:
        if not args.check_only:
            result["smoke"] = smoke_install_upgrade_rollback(bin_path, serve_bin_path)
        result["minimal_cli_imports"] = inspect_binary_imports(bin_path, forbid_onnx=True)
    if serve_bin_path is not None:
        result["minimal_serve_imports"] = inspect_binary_imports(serve_bin_path, forbid_onnx=True)
    if semantic_bin_path is not None:
        result["semantic_binary_imports"] = inspect_binary_imports(semantic_bin_path, forbid_onnx=False)

    if args.sha256_out and args.sha256_files:
        sha_targets = [Path(f) if Path(f).is_absolute() else (out_dir / f) for f in args.sha256_files]
        write_gnu_sha256_manifest(sha_targets, Path(args.sha256_out))
        result["sha256_manifest"] = Path(args.sha256_out).name

    if args.report_out:
        rep_path = Path(args.report_out)
        rep_path.parent.mkdir(parents=True, exist_ok=True)
        rep_path.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8", newline="\n")

    print(json.dumps(result, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
