"""Retrospective family-disjoint relation-head complementarity diagnostic."""
import argparse
import json
from collections import defaultdict
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_grouped_distributional import verify_report as verify_distributional
from v9_9_3_assin2_grouped_soft_alignment import scores
from v9_9_3_verify_paired_benchmark import strict_json

SOURCES = ('assin2-grouped-soft-alignment-v1.json',
           'assin2-grouped-distributional-v1.json',
           'assin2-relation-interactions-v1.json')
HEADS = ('base', 'soft_alignment', 'distributional')
PROTOCOL = 'fixed equal probability mean and unanimous classification at 0.5; no fitting or threshold selection'


def summarize(rows):
    if not rows:
        raise ValueError('empty inventory')
    labels = [r['label'] for r in rows]
    metrics = {h: scores(labels, [r[h] for r in rows]) for h in HEADS}
    means = [sum(r[h] for h in HEADS) / len(HEADS) for r in rows]
    metrics['equal_mean'] = scores(labels, means)
    unanimous = []
    oracle = 0
    all_wrong = 0
    rescued = regressed = 0
    for r, mean in zip(rows, means):
        votes = [int(r[h] >= .5) for h in HEADS]
        gold = r['label']
        oracle += gold in votes
        all_wrong += gold not in votes
        rescued += votes[0] != gold and int(mean >= .5) == gold
        regressed += votes[0] == gold and int(mean >= .5) != gold
        if len(set(votes)) == 1:
            unanimous.append((gold, votes[0]))
    correct = sum(g == p for g, p in unanimous)
    negative_total = labels.count(0)
    false_affirmations = sum(g == 0 and p == 1 for g, p in unanimous)
    return dict(heads=metrics, oracle_correct=oracle, all_wrong=all_wrong,
                rescued=rescued, regressed=regressed,
                unanimous=dict(accepted=len(unanimous), correct=correct,
                               coverage=len(unanimous)/len(rows),
                               selective_accuracy=correct/len(unanimous) if unanimous else None,
                               false_affirmations=false_affirmations,
                               negative_total=negative_total,
                               far=false_affirmations/negative_total if negative_total else None))


def analyze(soft_raw, distributional_raw, base_raw):
    verify_distributional(distributional_raw, soft_raw, base_raw)
    soft, distributional = map(strict_json, (soft_raw, distributional_raw))
    rows = [{**a, 'distributional': b['distributional']}
            for a, b in zip(soft['observations'], distributional['observations'])]
    families = defaultdict(list)
    for row in rows:
        families[row['family']].append(row)
    family_delta = []
    for group in families.values():
        result = summarize(group)['heads']
        family_delta.append(result['equal_mean']['accuracy'] - result['base']['accuracy'])
    return dict(schema=1, development_only=True, prior_development_exposure=True,
                formal_qualification=False, promotion_eligible=False, runtime_artifact=False,
                protocol=PROTOCOL, source_sha256=dict(zip(SOURCES, map(sha, (soft_raw, distributional_raw, base_raw)))),
                families=len(families), overall=summarize(rows),
                folds={str(i): summarize([r for r in rows if r['fold'] == i]) for i in range(5)},
                family_equal_weight_delta=sum(family_delta)/len(family_delta),
                family_improved=sum(d > 0 for d in family_delta),
                family_regressed=sum(d < 0 for d in family_delta),
                family_unchanged=sum(d == 0 for d in family_delta))


def encode(report):
    return (json.dumps(report, sort_keys=True, indent=2, allow_nan=False)+'\n').encode('utf8')


def verify_report(raw, *sources):
    expected = analyze(*sources)
    if encode(strict_json(raw)) != encode(expected):
        raise ValueError('complementarity report mismatch')
    return expected


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument('--out', type=Path)
    group.add_argument('--verify-report', type=Path)
    args = parser.parse_args()
    audit = ROOT/'data/audit/v9/v9.9.3'
    sources = [(audit/name).read_bytes() for name in SOURCES]
    if args.out:
        report = analyze(*sources)
        with args.out.open('xb') as stream:
            stream.write(encode(report))
    else:
        report = verify_report(args.verify_report.read_bytes(), *sources)
    print(json.dumps(report['overall'], sort_keys=True))
