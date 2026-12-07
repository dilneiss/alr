"""Build a new, local-only development inventory; never modify original inputs."""
from __future__ import annotations

import argparse
import itertools
import json
from collections import Counter, defaultdict
from pathlib import Path

from v9_9_3_audit_dev_partitions import (
    DATASETS, PARTITIONS, ROOT, compare, inventory, normalized, sha, strict_object,
    invalid_constant, summarize,
)

VERSION = "clean-v1"


def clean_rows(source):
    """Exclude whole cross-partition families, not only the evaluation copy.

    No row is moved between partitions, relabeled, or used for model selection.
    Reversed ASSIN2 pairs share a family but retain directional targets.
    """
    groups, ids = defaultdict(list), defaultdict(list)
    records = {}
    for (dataset, partition), rows in source.items():
        for index, row in enumerate(rows):
            ref = (dataset, partition, index)
            if dataset == "assin2":
                key = (normalized(row["premise"]), normalized(row["hypothesis"]))
                family = ("pair", *sorted(key))
                target = (row["entailment"], row["similarity"])
            else:
                key = (normalized(row["text"]),)
                family = ("intent", *key)
                target = (row["label"], row["is_oos"])
            records[ref] = (key, target)
            groups[family].append(ref)
            ids[dataset, row["id"]].append(ref)
    excluded = {}
    for group in ids.values():
        if len(group) > 1:
            excluded.update((ref, "repeated_id") for ref in group)
    for group in groups.values():
        if len({ref[:2] for ref in group}) > 1:
            for ref in group:
                excluded.setdefault(ref, "cross_inventory_family")
            continue
        directional = defaultdict(list)
        for ref in group:
            directional[records[ref][0]].append(ref)
        for matching in directional.values():
            if len({records[ref][1] for ref in matching}) > 1:
                for ref in matching:
                    excluded.setdefault(ref, "conflicting_targets")
            else:
                for ref in matching[1:]:
                    excluded.setdefault(ref, "identical_target_repeat")
    result = {key: [row for index, row in enumerate(rows) if (*key, index) not in excluded]
              for key, rows in source.items()}
    return result, excluded


def encode(rows):
    return b"".join((json.dumps(row, ensure_ascii=False, sort_keys=True, allow_nan=False) + "\n").encode("utf-8") for row in rows)


def build(root: Path) -> dict:
    root = root.resolve()
    dev = root / "data/datasets/dev_export"
    if dev.resolve(strict=True) != dev:
        raise ValueError("redirected development root")
    destination = dev / VERSION
    if destination.exists() or destination.is_symlink():
        raise FileExistsError("clean inventory already exists; refusing overwrite")
    source, pins = {}, {}
    for dataset in DATASETS:
        for partition in PARTITIONS:
            path = dev / dataset / f"{partition}.jsonl"
            if path.resolve(strict=True) != path:
                raise ValueError("redirected development partition")
            raw = path.read_bytes()
            inventory(raw, dataset)
            pins[path] = sha(raw)
            source[dataset, partition] = [json.loads(line, object_pairs_hook=strict_object, parse_constant=invalid_constant)
                                          for line in raw.decode("utf-8").splitlines() if line.strip()]
    cleaned, exclusions = clean_rows(source)
    payloads, verified, stats = {}, {}, {}
    for key, rows in cleaned.items():
        dataset, partition = key
        raw = encode(rows)
        verified[key] = inventory(raw, dataset)
        summary = summarize(verified[key])
        if summary["repeated_rows"]:
            raise ValueError("repeated output observations")
        label = "entailment" if dataset == "assin2" else "label"
        before = Counter(row[label] for row in source[key])
        after = Counter(row[label] for row in rows)
        if before.keys() != after.keys():
            raise ValueError("cleaning removed a complete class from a partition")
        reasons = Counter(reason for ref, reason in exclusions.items() if ref[:2] == key)
        if len(source[key]) != len(rows) + sum(reasons.values()):
            raise ValueError("unreconciled exclusions")
        relative = f"{dataset}/{partition}.jsonl"
        payloads[relative] = raw
        stats[relative] = dict(before=len(source[key]), after=len(rows), excluded=sum(reasons.values()),
                               reasons=dict(reasons), classes=len(after), sha256=sha(raw))
    comparisons = {}
    for dataset in DATASETS:
        for a, b in itertools.combinations(PARTITIONS, 2):
            result = compare(verified[dataset, a], verified[dataset, b])
            if any(result[k] for k in ("shared_ids", "shared_observations", "reversed_pair_observations")):
                raise ValueError("output partition leakage")
            comparisons[f"{dataset}/{a}/{b}"] = result
    for a, b in itertools.product(PARTITIONS, repeat=2):
        if compare(verified["banking77", a], verified["clinc150", b])["shared_observations"]:
            raise ValueError("cross-corpus overlap remains")
    if any(sha(path.read_bytes()) != digest for path, digest in pins.items()):
        raise ValueError("source input drift")
    report = dict(schema=1, version=VERSION, development_only=True, formal_qualification=False,
                  promotion_eligible=False, strict_clean=True, policy="exclude complete cross-inventory families; no reassignment; quarantine conflicting directional targets; retain first exact-target repeat",
                  source_sha256={p.relative_to(root).as_posix(): v for p, v in pins.items()},
                  script_sha256=sha(Path(__file__).read_bytes()),
                  audit_helper_sha256=sha(Path(__file__).with_name("v9_9_3_audit_dev_partitions.py").read_bytes()),
                  partitions=stats, comparisons=comparisons, cross_intent_overlap=0,
                  limitations=["No protected final data accessed", "Shared individual sentence components may remain", "No semantic paraphrase or model-training provenance guarantee"])
    # Exclusive output directory; a failed write is never advertised as complete.
    destination.mkdir()
    for relative, raw in payloads.items():
        path = destination / relative
        path.parent.mkdir(exist_ok=True)
        with path.open("xb") as stream:
            stream.write(raw)
        if sha(path.read_bytes()) != stats[relative]["sha256"]:
            raise ValueError("output verification failed")
    with (destination / "exclusions.jsonl").open("xb") as stream:
        stream.write(encode([dict(dataset=d, partition=p, row_number=i+1, reason=reason)
                             for (d, p, i), reason in sorted(exclusions.items())]))
    if any(sha(path.read_bytes()) != digest for path, digest in pins.items()):
        raise ValueError("source input drift after writing")
    with (destination / "manifest.json").open("x", encoding="utf-8") as stream:
        json.dump(report, stream, sort_keys=True, indent=2)
        stream.write("\n")
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    report = build(ROOT)
    with args.out.open("x", encoding="utf-8") as stream:
        json.dump(report, stream, sort_keys=True, indent=2)
        stream.write("\n")
    print(json.dumps(report["partitions"], sort_keys=True))


if __name__ == "__main__":
    main()
