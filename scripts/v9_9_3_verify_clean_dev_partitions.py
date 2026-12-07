"""Verify the on-disk clean-v1 inventory against its pinned source rows."""
import argparse
import itertools
import json
from collections import Counter, defaultdict
from pathlib import Path

from v9_9_3_audit_dev_partitions import DATASETS, PARTITIONS, ROOT, compare, inventory, sha, summarize


def verify(root: Path) -> dict:
    dev = root.resolve() / "data/datasets/dev_export"
    clean = dev / "clean-v1"
    if clean.resolve(strict=True) != clean:
        raise ValueError("redirected clean inventory")
    def read(path):
        if path.resolve(strict=True) != path:
            raise ValueError("redirected input")
        return path.read_bytes()
    manifest_bytes = read(clean / "manifest.json")
    manifest = json.loads(manifest_bytes)
    ledger_bytes = read(clean / "exclusions.jsonl")
    excluded = defaultdict(dict)
    for line in ledger_bytes.splitlines():
        item = json.loads(line)
        key = item["dataset"], item["partition"]
        row = item["row_number"]
        if key[0] not in DATASETS or key[1] not in PARTITIONS or type(row) is not int or row <= 0 or row in excluded[key]:
            raise ValueError("invalid exclusion ledger entry")
        excluded[key][row] = item["reason"]
    loaded, counts = {}, {}
    for dataset, partition in itertools.product(DATASETS, PARTITIONS):
        key = dataset, partition
        relative = f"{dataset}/{partition}.jsonl"
        original = read(dev / relative)
        output = read(clean / relative)
        declared = manifest["partitions"][relative]
        if sha(original) != manifest["source_sha256"][f"data/datasets/dev_export/{relative}"] or sha(output) != declared["sha256"]:
            raise ValueError("manifest digest mismatch")
        original_rows = [json.loads(line) for line in original.splitlines() if line.strip()]
        output_rows = [json.loads(line) for line in output.splitlines() if line.strip()]
        entries = excluded[key]
        if any(n > len(original_rows) for n in entries) or output_rows != [row for n, row in enumerate(original_rows, 1) if n not in entries]:
            raise ValueError("output is not the source minus recorded exclusions")
        if (len(original_rows), len(output_rows), len(entries), dict(Counter(entries.values()))) != (declared["before"], declared["after"], declared["excluded"], declared["reasons"]):
            raise ValueError("exclusion accounting mismatch")
        loaded[key] = inventory(output, dataset)
        if summarize(loaded[key])["repeated_rows"]:
            raise ValueError("duplicate output observations")
        label = "entailment" if dataset == "assin2" else "label"
        if {row[label] for row in original_rows} != {row[label] for row in output_rows}:
            raise ValueError("class coverage changed")
        counts[relative] = len(output_rows)
    for dataset in DATASETS:
        for a, b in itertools.combinations(PARTITIONS, 2):
            result = compare(loaded[dataset, a], loaded[dataset, b])
            if any(result[k] for k in ("shared_ids", "shared_observations", "reversed_pair_observations")):
                raise ValueError("partition overlap")
    for a, b in itertools.product(PARTITIONS, repeat=2):
        if compare(loaded["banking77", a], loaded["clinc150", b])["shared_observations"]:
            raise ValueError("cross-corpus overlap")
    return dict(schema=1, verified=True, formal_qualification=False, manifest_sha256=sha(manifest_bytes),
                exclusion_ledger_sha256=sha(ledger_bytes), rows=sum(counts.values()),
                excluded=sum(map(len, excluded.values())), counts=counts,
                verifier_sha256=sha(Path(__file__).read_bytes()))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    result = verify(ROOT)
    with args.out.open("x", encoding="utf-8") as stream:
        json.dump(result, stream, indent=2, sort_keys=True)
        stream.write("\n")
    print(json.dumps(result))
