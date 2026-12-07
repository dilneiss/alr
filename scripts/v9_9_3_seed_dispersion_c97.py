#!/usr/bin/env python3
"""C97: quantify shared rank errors and acceptance dispersion across frozen seeds."""
import argparse
import itertools
import json
import statistics
from pathlib import Path

from v9_9_3_build_evidence import (ROOT, CAND_DIR, SEEDS, SEED_INPUTS, sha,
                                      source_snapshot, validate_seed_capture,
                                      validate_capture_log)

DOMAINS = ("banking77", "clinc150", "v96_unseen_transfer")


def require(ok, message):
    if not ok:
        raise ValueError(message)


def index(cases, *, missing=False, allow_empty=False):
    rows = {}
    for row in cases:
        identity = (row["id"], row["query_sha256"], row["candidate_sha256"])
        require(identity not in rows, "duplicate case identity")
        rank = row["ranking_top_10"]
        require(isinstance(rank, list) and rank and len({r["label"] for r in rank})==len(rank),
                "invalid ranking")
        require(type(row["resolved"]) is bool and type(row["abstained"]) is bool
                and row["resolved"] != row["abstained"], "inconsistent acceptance")
        require(not row["resolved"] or row["prediction"]==rank[0]["label"],
                "accepted prediction differs from top rank")
        if missing:
            require(row["absent_gold"] is True, "missing candidate not verified")
        else:
            require(isinstance(row["gold"],str) and row["gold"], "missing gold")
        rows[identity]=row
    require(bool(rows) or allow_empty, "empty cases")
    return rows


def paired_diagnostics(captures, domain):
    indexed = [index(d[domain]["cases"]["id"]) for d in captures]
    ids = list(indexed[0])
    require(all(set(x)==set(ids) for x in indexed), "seed case inventories differ")
    n, k = len(ids), len(indexed)
    counts = dict(all_top1_correct=0, any_top1_correct=0, none_top1_correct=0,
                  unanimous_top1_label=0, majority_top1_correct=0,
                  all_resolved_correct=0, any_resolved_correct=0,
                  correct_top1_all_abstained=0, correct_top1_mixed_acceptance=0,
                  unanimous_correct_all_accepted=0, shared_wrong_acceptance=0)
    rates, pairwise = [], []
    for seed in indexed:
        rates.append(dict(top1=sum(r["ranking_top_10"][0]["label"]==r["gold"] for r in seed.values())/n,
                          correct_resolution=sum(r["resolved"] and r["prediction"]==r["gold"] for r in seed.values())/n,
                          coverage=sum(r["resolved"] for r in seed.values())/n))
    for a,b in itertools.combinations(indexed,2):
        pairwise.append(sum(a[i]["ranking_top_10"][0]["label"]==b[i]["ranking_top_10"][0]["label"] for i in ids)/n)
    for i in ids:
        rows=[s[i] for s in indexed]; gold=rows[0]["gold"]
        require(all(r["gold"]==gold for r in rows),"gold changed between seeds")
        top=[r["ranking_top_10"][0]["label"] for r in rows]
        correct=[label==gold for label in top]
        accepted=[r["resolved"] for r in rows]
        resolved=[a and c for a,c in zip(accepted,correct)]
        counts["all_top1_correct"]+=all(correct); counts["any_top1_correct"]+=any(correct)
        counts["none_top1_correct"]+=not any(correct)
        counts["unanimous_top1_label"]+=len(set(top))==1
        counts["majority_top1_correct"]+=sum(correct)>k/2
        counts["all_resolved_correct"]+=all(resolved); counts["any_resolved_correct"]+=any(resolved)
        counts["correct_top1_all_abstained"]+=all(correct) and not any(accepted)
        counts["correct_top1_mixed_acceptance"]+=all(correct) and any(accepted) and not all(accepted)
        counts["unanimous_correct_all_accepted"]+=all(correct) and all(accepted)
        counts["shared_wrong_acceptance"]+=all(accepted) and len(set(top))==1 and not any(correct)
    # Transfer has separate missing/absent views; an empty pool is unmeasured,
    # never interpreted as zero false acceptance.
    missing = [index(d[domain]["cases"]["missing"],missing=True,allow_empty=True) for d in captures]
    mids = list(missing[0])
    require(all(set(x)==set(mids) for x in missing),"missing pools differ")
    for i in mids:
        require(all(s[i]["gold"]==missing[0][i]["gold"] for s in missing),"missing gold changed")
    missing_counts=[sum(s[i]["resolved"] for s in missing) for i in mids]
    return dict(present=n,missing=len(mids),counts=counts,
                rates={x:y/n for x,y in counts.items()},
                mean_pairwise_top1_agreement=statistics.mean(pairwise),
                seed_top1_stdev=statistics.stdev(r["top1"] for r in rates),
                seed_correct_resolution_stdev=statistics.stdev(r["correct_resolution"] for r in rates),
                seed_coverage_stdev=statistics.stdev(r["coverage"] for r in rates),
                per_seed=rates,
                missing_false_accept_any_seed=sum(v>0 for v in missing_counts) if mids else None,
                missing_false_accept_all_seeds=sum(v==k for v in missing_counts) if mids else None,
                missing_far_by_seed=[sum(s[i]["resolved"] for i in mids)/len(mids) if mids else None for s in missing])


def main():
    ap=argparse.ArgumentParser(description=__doc__)
    for name in ("seed-dir","binary","out"):
        ap.add_argument("--"+name,type=Path,required=True)
    a=ap.parse_args()
    require(not a.out.exists(),"output exists")
    snapshot=source_snapshot(); binary_sha=sha(a.binary)
    inputs={p:sha(ROOT/p) for p in sorted(SEED_INPUTS)}
    captures=[]; pins={}
    for s in SEEDS:
        path=a.seed_dir/f"seed{s}-eval.json"
        log=a.seed_dir/f"seed{s}-process.log"
        candidate=CAND_DIR/f"v9_9_3_candidate_seed{s}.alrsr1"
        raw=json.loads(path.read_text(encoding="utf8"))
        validate_seed_capture(raw,sha(candidate),binary_sha,snapshot,inputs)
        validate_capture_log(raw,log,a.binary,candidate)
        captures.append(raw)
        pins[str(s)]={"capture_sha256":sha(path),"log_sha256":sha(log),"model_sha256":sha(candidate)}
    results={d:paired_diagnostics(captures,d) for d in DOMAINS}
    require(source_snapshot()==snapshot and sha(a.binary)==binary_sha
            and all(sha(ROOT/p)==h for p,h in inputs.items()),"inputs changed")
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,
                source_snapshot_sha256=snapshot,binary_sha256=binary_sha,script_sha256=sha(Path(__file__)),
                seed_order=list(SEEDS),captures=pins,domains=results,
                limitations=["Retrospective diagnostic on exposed validation, never used to select policy.",
                             "Any-seed correct is an oracle ceiling, not deployable accuracy.",
                             "No Rust or model change; no qualification credit."])
    with a.out.open("x",encoding="utf8") as f: json.dump(report,f,indent=2,allow_nan=False);f.write("\n")
    print(json.dumps(results,indent=1))


if __name__=="__main__":
    main()
