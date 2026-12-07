"""Reproduce the grouped development allocation from pinned source bytes."""
import argparse
import json
from pathlib import Path

from v9_9_3_group_assin2 import PARTITIONS, ROOT, VERSION, allocate, encode, group_rows, verify_allocation
from v9_9_3_audit_dev_partitions import inventory, sha, strict_object, invalid_constant


def verify(root):
    root = root.resolve()
    dev = root / "data/datasets/dev_export"
    destination = dev / VERSION

    def read(path):
        if path.resolve(strict=True) != path:
            raise ValueError("redirected inventory path")
        return path.read_bytes()

    manifest_bytes = read(destination / "manifest.json")
    manifest = json.loads(manifest_bytes, object_pairs_hook=strict_object, parse_constant=invalid_constant)
    if manifest["version"] != VERSION or manifest["formal_qualification"] or manifest["prior_models_independent"] or manifest["promotion_eligible"]:
        raise ValueError("invalid development-only declaration")
    for name, digest in {**manifest["helper_sha256"], "v9_9_3_group_assin2.py": manifest["script_sha256"]}.items():
        if name not in ("v9_9_3_audit_dev_partitions.py", "v9_9_3_clean_dev_partitions.py", "v9_9_3_group_assin2.py") or sha(Path(__file__).with_name(name).read_bytes()) != digest:
            raise ValueError("builder source drift")
    source = {}
    for p in PARTITIONS:
        path = dev / "assin2" / f"{p}.jsonl"
        raw = read(path)
        if sha(raw) != manifest["source_sha256"][path.relative_to(root).as_posix()]:
            raise ValueError("source digest mismatch")
        inventory(raw, "assin2")
        source[p] = [json.loads(line, object_pairs_hook=strict_object, parse_constant=invalid_constant) for line in raw.decode("utf-8").splitlines() if line.strip()]
    records, groups, excluded = group_rows(source)
    assigned = allocate(records, groups)
    verify_allocation(records, groups, excluded, assigned)
    ledger = encode([dict(source_partition=p, source_row=i, output_partition=owner)
                     for owner, refs in assigned.items() for p, i in refs] +
                    [dict(source_partition=p, source_row=i, exclusion=reason) for (p,i),reason in sorted(excluded.items())])
    if read(destination / "allocation.jsonl") != ledger or sha(ledger) != manifest["ledger_sha256"]:
        raise ValueError("allocation ledger mismatch")
    for p, refs in assigned.items():
        raw = read(destination / f"{p}.jsonl")
        if raw != encode([records[ref][0] for ref in refs]) or sha(raw) != manifest["partitions"][p]["sha256"]:
            raise ValueError("output allocation mismatch")
    return dict(schema=1, verified=True, formal_qualification=False, prior_models_independent=False,
                manifest_sha256=sha(manifest_bytes), ledger_sha256=sha(ledger),
                rows=sum(map(len, assigned.values())), excluded=len(excluded), components=len(groups),
                counts={p: len(refs) for p, refs in assigned.items()}, verifier_sha256=sha(Path(__file__).read_bytes()))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    result = verify(ROOT)
    with args.out.open("x", encoding="utf-8") as stream:
        json.dump(result, stream, indent=2, sort_keys=True)
        stream.write("\n")
    print(json.dumps(result))
