"""Create a new diagnostic ASSIN2 split using connected sentence components.

Only the three original development exports are read. Repartitioning changes
historical development roles; these are not independent holdouts for old models.
"""
from __future__ import annotations

import argparse
import itertools
import json
from collections import Counter, defaultdict
from pathlib import Path

from v9_9_3_audit_dev_partitions import PARTITIONS, ROOT, compare, inventory, normalized, sha, summarize, strict_object, invalid_constant
from v9_9_3_clean_dev_partitions import encode

VERSION = "clean-v2-assin2"
FRACTIONS = {"train": .78, "calibration": .14, "validation": .08}
MIN_ROWS = {"train": 4000, "calibration": 700, "validation": 400}


def group_rows(source):
    """Deduplicate directional targets, then keep entire sentence graphs together."""
    by_id, by_pair = defaultdict(list), defaultdict(list)
    records = {}
    for partition in PARTITIONS:
        for index, row in enumerate(source[partition], 1):
            ref = (partition, index)
            key = (normalized(row["premise"]), normalized(row["hypothesis"]))
            records[ref] = (row, key)
            by_id[row["id"]].append(ref)
            by_pair[key].append(ref)
    excluded = {}
    for group in by_id.values():
        if len(group) > 1:
            excluded.update((ref, "repeated_id") for ref in group)
    for group in by_pair.values():
        targets = {(records[ref][0]["entailment"], records[ref][0]["similarity"]) for ref in group}
        if len(targets) > 1:
            for ref in group:
                excluded.setdefault(ref, "conflicting_targets")
        else:
            remaining = [ref for ref in group if ref not in excluded]
            for ref in remaining[1:]:
                excluded[ref] = "identical_target_repeat"

    parent = {}
    def find(x):
        parent.setdefault(x, x)
        while parent[x] != x:
            parent[x] = parent[parent[x]]
            x = parent[x]
        return x

    # Include excluded edges when forming components: removing a noisy edge
    # must not split a known family into different evaluation roles.
    for _, (a, b) in records.values():
        x, y = find(a), find(b)
        if x != y:
            parent[max(x, y)] = min(x, y)
    groups = defaultdict(list)
    for ref, (_, (a, _)) in records.items():
        if ref not in excluded:
            groups[find(a)].append(ref)
    return records, groups, excluded


def features(rows):
    counts = Counter({"rows": len(rows)})
    for row in rows:
        counts[f"label:{row['entailment']}"] += 1
        # Balance broad similarity bands without changing original targets.
        counts[f"similarity_band:{min(5, int(row['similarity']))}"] += 1
    return counts


def allocate(records, groups):
    total = features([records[ref][0] for group in groups.values() for ref in group])
    targets = {p: {k: n * FRACTIONS[p] for k, n in total.items()} for p in PARTITIONS}
    counts = {p: Counter() for p in PARTITIONS}
    assigned = {p: [] for p in PARTITIONS}
    # Stable order, independent of labels, with largest families placed first.
    ordered = sorted(groups.values(), key=lambda g: (-len(g), sha(encode(sorted(g)))))
    for group in ordered:
        delta = features([records[ref][0] for ref in group])
        def cost(p):
            return sum((4 if k == "rows" else 1) * (2 * (counts[p][k] - targets[p][k]) * n + n*n)
                       / max(targets[p][k], 1) for k, n in delta.items())
        chosen = min(PARTITIONS, key=lambda p: (cost(p), PARTITIONS.index(p)))
        assigned[chosen].extend(group)
        counts[chosen].update(delta)
    return {p: sorted(refs) for p, refs in assigned.items()}


def verify_allocation(records, groups, excluded, assigned, *, enforce_support=True):
    all_refs = [ref for refs in assigned.values() for ref in refs]
    if len(set(all_refs)) != len(all_refs) or set(all_refs) & excluded.keys() or set(all_refs) | excluded.keys() != records.keys():
        raise ValueError("source allocation is incomplete or duplicated")
    owner = {ref: p for p, refs in assigned.items() for ref in refs}
    if any(len({owner[ref] for ref in group}) != 1 for group in groups.values()):
        raise ValueError("connected component split across roles")
    result = {}
    for p, refs in assigned.items():
        rows = [records[ref][0] for ref in refs]
        result[p] = inventory(encode(rows), "assin2")
        if summarize(result[p])["repeated_rows"]:
            raise ValueError("duplicate output observation")
        if enforce_support:
            counts = features(rows)
            labels = [v for k, v in counts.items() if k.startswith("label:")]
            if len(rows) < MIN_ROWS[p] or len(labels) != 2 or min(labels) / len(rows) < .35:
                raise ValueError("insufficient rows or label support")
    for a, b in itertools.combinations(PARTITIONS, 2):
        check = compare(result[a], result[b])
        if any(check[k] for k in ("shared_ids", "shared_observations", "reversed_pair_observations", "shared_text_components")):
            raise ValueError("cross-partition contamination")


def build(root: Path):
    dev = root.resolve() / "data/datasets/dev_export"
    if dev.resolve(strict=True) != dev:
        raise ValueError("redirected development root")
    destination = dev / VERSION
    if destination.exists() or destination.is_symlink():
        raise FileExistsError("refusing to overwrite grouped inventory")
    source, pins = {}, {}
    for p in PARTITIONS:
        path = dev / "assin2" / f"{p}.jsonl"
        if path.resolve(strict=True) != path:
            raise ValueError("redirected development input")
        raw = path.read_bytes()
        inventory(raw, "assin2")
        pins[path] = sha(raw)
        source[p] = [json.loads(line, object_pairs_hook=strict_object, parse_constant=invalid_constant)
                     for line in raw.decode("utf-8").splitlines() if line.strip()]
    records, groups, excluded = group_rows(source)
    assigned = allocate(records, groups)
    verify_allocation(records, groups, excluded, assigned)
    if any(sha(path.read_bytes()) != digest for path, digest in pins.items()):
        raise ValueError("source drift")
    payloads = {p: encode([records[ref][0] for ref in refs]) for p, refs in assigned.items()}
    ledger = encode([dict(source_partition=p, source_row=i, output_partition=owner)
                     for owner, refs in assigned.items() for p, i in refs] +
                    [dict(source_partition=p, source_row=i, exclusion=reason) for (p,i),reason in sorted(excluded.items())])
    report = dict(schema=1, version=VERSION, development_only=True, formal_qualification=False,
                  promotion_eligible=False, prior_models_independent=False,
                  source_sha256={p.relative_to(root.resolve()).as_posix(): d for p,d in pins.items()},
                  script_sha256=sha(Path(__file__).read_bytes()),
                  helper_sha256={name: sha(Path(__file__).with_name(name).read_bytes()) for name in ("v9_9_3_audit_dev_partitions.py", "v9_9_3_clean_dev_partitions.py")},
                  source_rows=len(records), retained_rows=sum(map(len,assigned.values())), excluded_rows=len(excluded),
                  exclusion_reasons=dict(Counter(excluded.values())), retained_components=len(groups),
                  largest_component=max(map(len, groups.values())), target_fractions=FRACTIONS, minimum_rows=MIN_ROWS,
                  partitions={p: dict(counts=dict(features([records[ref][0] for ref in refs])), sha256=sha(payloads[p]),
                                      source_roles=dict(Counter(ref[0] for ref in refs))) for p,refs in assigned.items()},
                  cross_partition_shared_components=0, ledger_sha256=sha(ledger))
    destination.mkdir()
    for p, raw in payloads.items():
        with (destination / f"{p}.jsonl").open("xb") as stream:
            stream.write(raw)
        if (destination / f"{p}.jsonl").read_bytes() != raw:
            raise ValueError("output drift")
    with (destination / "allocation.jsonl").open("xb") as stream:
        stream.write(ledger)
    if sha((destination / "allocation.jsonl").read_bytes()) != report["ledger_sha256"] or any(sha(path.read_bytes()) != digest for path,digest in pins.items()):
        raise ValueError("ledger or source drift")
    with (destination / "manifest.json").open("x", encoding="utf-8") as stream:
        json.dump(report, stream, indent=2, sort_keys=True)
        stream.write("\n")
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    if args.out.exists():
        parser.error("report already exists")
    report = build(ROOT)
    with args.out.open("x", encoding="utf-8") as stream:
        json.dump(report, stream, indent=2, sort_keys=True)
        stream.write("\n")
    print(json.dumps(report))
