"""Read-only overlap audit of the three public development exports.

Never opens raw, final-test, sealed evaluation, model or teacher-cache inputs.
Reports counts and byte digests only; no sample content or individual hashes.
"""

from __future__ import annotations

import argparse
import hashlib
import itertools
import json
import unicodedata
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DATASETS = ("banking77", "clinc150", "assin2")
PARTITIONS = ("train", "calibration", "validation")


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def normalized(text: str) -> str:
    if not isinstance(text, str) or not text.strip():
        raise ValueError("missing or blank text")
    return " ".join(unicodedata.normalize("NFC", text).casefold().split())


def strict_object(pairs):
    obj = {}
    for key, value in pairs:
        if key in obj:
            raise ValueError("duplicate JSON object key")
        obj[key] = value
    return obj


def invalid_constant(_):
    raise ValueError("non-finite JSON number")


def inventory(raw: bytes, dataset: str) -> dict:
    if dataset not in DATASETS:
        raise ValueError("unsupported dataset")
    observations = defaultdict(list)
    ids = set()
    components = set()
    count = 0
    for line in raw.decode("utf-8").splitlines():
        if not line.strip():
            continue
        row = json.loads(line, object_pairs_hook=strict_object, parse_constant=invalid_constant)
        if not isinstance(row, dict):
            raise ValueError("expected row object")
        identity = row.get("id")
        if not isinstance(identity, str) or not identity.strip() or identity in ids:
            raise ValueError("missing or duplicate row ID")
        ids.add(identity)
        if dataset == "assin2":
            key = (normalized(row.get("premise")), normalized(row.get("hypothesis")))
            label, score = row.get("entailment"), row.get("similarity")
            if not isinstance(label, str) or not label.strip() or type(score) not in (int, float) or not 1 <= score <= 5:
                raise ValueError("invalid relation targets")
            target = (label, score)
        else:
            key = (normalized(row.get("text")),)
            label, oos = row.get("label"), row.get("is_oos")
            if not isinstance(label, str) or not label.strip() or type(oos) is not bool:
                raise ValueError("invalid intent targets")
            target = (label, oos)
        components.update(key)
        observations[key].append(target)
        count += 1
    if not count:
        raise ValueError("empty partition")
    return dict(rows=count, ids=ids, observations=observations, components=components)


def summarize(part: dict) -> dict:
    obs = part["observations"]
    return dict(rows=part["rows"], unique_observations=len(obs),
                repeated_rows=part["rows"] - len(obs),
                conflicting_observations=sum(len(set(targets)) > 1 for targets in obs.values()))


def compare(left: dict, right: dict) -> dict:
    a, b = left["observations"], right["observations"]
    overlap = a.keys() & b.keys()
    return dict(shared_ids=len(left["ids"] & right["ids"]),
                shared_observations=len(overlap),
                left_overlap_rows=sum(len(a[k]) for k in overlap),
                right_overlap_rows=sum(len(b[k]) for k in overlap),
                conflicting_observations=sum(len(set(a[k] + b[k])) > 1 for k in overlap),
                reversed_pair_observations=sum(len(k) == 2 and k not in b and k[::-1] in b for k in a),
                shared_text_components=len(left["components"] & right["components"]))


def audit(root: Path) -> dict:
    results, loaded, snapshots = {}, {}, {}
    dev = (root / "data/datasets/dev_export").resolve(strict=True)
    if dev != root.resolve() / "data/datasets/dev_export":
        raise ValueError("development directory must not be redirected")
    for dataset in DATASETS:
        partitions = {}
        for partition in PARTITIONS:
            path = dev / dataset / f"{partition}.jsonl"
            if path.resolve(strict=True) != path:
                raise ValueError("development input must not be redirected")
            raw = path.read_bytes()
            snapshots[path] = sha(raw)
            partitions[partition] = inventory(raw, dataset)
        loaded[dataset] = partitions
        summaries = {p: summarize(v) for p, v in partitions.items()}
        comparisons = {f"{a}/{b}": compare(partitions[a], partitions[b])
                       for a, b in itertools.combinations(PARTITIONS, 2)}
        results[dataset] = dict(partitions=summaries, comparisons=comparisons,
                                strict_clean=not any(v["repeated_rows"] for v in summaries.values())
                                and not any(v["shared_ids"] or v["shared_observations"] for v in comparisons.values()))
    cross_intent = {f"{a}/{b}": compare(loaded["banking77"][a], loaded["clinc150"][b])["shared_observations"]
                    for a in PARTITIONS for b in PARTITIONS}
    if any(sha(path.read_bytes()) != digest for path, digest in snapshots.items()):
        raise ValueError("development input drift")
    return dict(schema=1, development_only=True, formal_qualification=False, promotion_eligible=False,
                audit_script_sha256=sha(Path(__file__).read_bytes()),
                normalization="NFC, Unicode casefold, whitespace collapse; punctuation retained",
                input_sha256={path.relative_to(root.resolve()).as_posix(): digest for path, digest in snapshots.items()},
                datasets=results, cross_intent_dataset_shared_observations=cross_intent,
                strict_clean=all(v["strict_clean"] for v in results.values()) and not any(cross_intent.values()),
                limitations=["Development exports only; no protected final inputs accessed.",
                             "Pair-component and reversed-pair overlap are diagnostics, not proof of duplicate directional NLI observations.",
                             "Exact normalized surface overlap only; no paraphrase or teacher pretraining coverage.",
                             "No proof that these exports are the complete training inventory of any model."])


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    report = audit(ROOT)
    with args.out.open("x", encoding="utf-8") as stream:
        json.dump(report, stream, indent=2, sort_keys=True)
        stream.write("\n")
    print(json.dumps({"strict_clean": report["strict_clean"], "datasets": report["datasets"]}))
    return 0 if report["strict_clean"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
