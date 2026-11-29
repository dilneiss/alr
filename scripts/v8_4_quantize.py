#!/usr/bin/env python3
"""Quantize the installed e5-small ONNX model to dynamic INT8.

The source model is never modified. A new ModelStore entry is written next to
it, with a manifest that pins both the source and the converted bytes, the
conversion tool version, the quantization configuration and the license.

Usage:
    python scripts/v8_4_quantize.py
"""

from __future__ import annotations

import hashlib
import json
import shutil
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "models/semantic/e5-small"
DST = ROOT / "models/semantic/e5-small-int8"


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def main() -> int:
    from onnxruntime.quantization import QuantType, quantize_dynamic
    import onnxruntime

    source_model = SRC / "model.onnx"
    if not source_model.is_file():
        raise SystemExit(f"missing {source_model}; install the model first")
    if not (SRC / "manifest.json").is_file():
        raise SystemExit("source manifest is missing")

    DST.mkdir(parents=True, exist_ok=True)
    target_model = DST / "model.onnx"
    source_sha = sha256(source_model)
    source_bytes = source_model.stat().st_size

    quantize_dynamic(
        model_input=str(source_model),
        model_output=str(target_model),
        weight_type=QuantType.QInt8,
        per_channel=False,
        reduce_range=False,
    )
    target_sha = sha256(target_model)
    target_bytes = target_model.stat().st_size

    for name in [
        "tokenizer.json",
        "config.json",
        "tokenizer_config.json",
        "special_tokens_map.json",
    ]:
        shutil.copyfile(SRC / name, DST / name)

    source_manifest = json.loads((SRC / "manifest.json").read_text(encoding="utf-8"))
    files = []
    for name in [
        "model.onnx",
        "tokenizer.json",
        "config.json",
        "tokenizer_config.json",
        "special_tokens_map.json",
    ]:
        path = DST / name
        files.append(
            {
                "path": name,
                "sha256": sha256(path),
                "bytes": path.stat().st_size,
            }
        )

    manifest = dict(source_manifest)
    manifest["slug"] = "e5-small-int8"
    manifest["architecture"] = (
        "BertModel (XLMRobertaTokenizer, 12 layers, hidden 384), dynamic INT8 weights"
    )
    manifest["files"] = files
    manifest["notes"] = (
        "Dynamic INT8 weight quantization of the pinned e5-small export. The source "
        "model is unchanged. This model is opt-in: select it with ALR_SEMANTIC_MODEL=e5-small-int8."
    )
    manifest["quantization"] = {
        "method": "onnxruntime.quantization.quantize_dynamic",
        "weight_type": "QInt8",
        "per_channel": False,
        "reduce_range": False,
        "graph_optimization": "onnxruntime quantizer default",
        "source_slug": "e5-small",
        "source_model_sha256": source_sha,
        "source_model_bytes": source_bytes,
        "converted_model_sha256": target_sha,
        "converted_model_bytes": target_bytes,
        "tool": f"onnxruntime {onnxruntime.__version__}",
        "calibration_data": "none (dynamic quantization of weights; activations are quantized at runtime)",
        "license": manifest.get("license"),
        "created_at": datetime.now(timezone.utc).isoformat(),
    }
    manifest["manifest_sha256"] = ""
    (DST / "manifest.json").write_text(
        json.dumps(manifest, indent=2) + "\n", encoding="utf-8"
    )

    summary = {
        "source_model_bytes": source_bytes,
        "source_model_sha256": source_sha,
        "converted_model_bytes": target_bytes,
        "converted_model_sha256": target_sha,
        "compression_ratio": target_bytes / source_bytes,
        "ort_version": onnxruntime.__version__,
        "out": DST.relative_to(ROOT).as_posix(),
    }
    print(json.dumps(summary, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
