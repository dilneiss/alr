"""Read-only paired calibration surface diagnostic. No fitting or gate credit."""
import argparse
import json
from collections import Counter
from pathlib import Path

from v9_9_3_build_evidence import ROOT, sha, source_snapshot
from v9_9_3_lexical_anchor_c97 import partition, DOMAINS, FROZEN, require


def summarize(pairs):
    require(bool(pairs), 'empty pairs')
    counts = Counter()
    for a, b in pairs:
        require(a['gold'] == b['gold'] and a['query'] == b['query'], 'pair identity mismatch')
        x, y = a['rank'], b['rank']
        counts['both_top1' if x == y == 1 else 'primary_only' if x == 1 else 'paraphrase_only' if y == 1 else 'neither_top1'] += 1
        counts['same_winner'] += a['winner'] == b['winner']
        counts['either_top3'] += min(x,y) <= 3
        counts['both_top3'] += max(x,y) <= 3
        counts['either_top5'] += min(x,y) <= 5
        counts['neither_top5'] += min(x,y) > 5
        counts['primary_top1'] += x == 1
        counts['paraphrase_top1'] += y == 1
        counts['primary_top3'] += x <= 3
        counts['paraphrase_top3'] += y <= 3
    return dict(pairs=len(pairs), **dict(counts))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--out', type=Path, required=True)
    a = p.parse_args()
    require(not a.out.exists(), 'output exists')
    history = ROOT/'data/audit/v9/v9.9.3/token-interaction-c100.json'
    historical = json.loads(history.read_text(encoding='utf8'))
    work = ROOT/'target/c100-token-interaction'
    files = {history: sha(history)}
    for name in ('cal-inventory.json','cal-capture.json'):
        path = work/name
        require(sha(path) == historical['files'][name], 'historical capture hash mismatch')
        files[path] = sha(path)
    rels = ['data/eval/v9/natural_splits.json'] + [f'data/eval/v9/{d}_descriptions.json' for d in DOMAINS] + [f'data/datasets/dev_export/{d}/calibration.jsonl' for d in DOMAINS]
    for rel in rels:
        path = ROOT/rel
        require(sha(path) == historical['inputs'][rel], 'dataset hash mismatch')
        files[path] = sha(path)
    def load(path): return json.loads(path.read_text(encoding='utf8'))
    inventory = load(work/'cal-inventory.json')
    capture = load(work/'cal-capture.json')
    require(capture['artifact_sha256'] == FROZEN == historical['base_sha256'] and capture['source_snapshot'] == historical['source_snapshot_sha256'] and capture['inventory_sha256'] == files[work/'cal-inventory.json'] and capture['policy_sha256'] is None, 'capture identity mismatch')
    registry = load(ROOT/rels[0]); expected = {}; grouped = {d:{} for d in DOMAINS}
    for d in DOMAINS:
        labels, rows = partition(ROOT,d,'calibration',registry[d]); labels = sorted(labels)
        descriptions = load(ROOT/f'data/eval/v9/{d}_descriptions.json')
        for row in rows:
            if row['is_oos']: continue
            for surface in ('primary','paraphrase'):
                ident = f'cal:{d}:{row["id"]}:{surface}'
                expected[ident] = (d,row,surface,labels,[descriptions[l][surface] for l in labels])
    groups, observations = inventory['groups'], capture['rows']
    require(len(groups) == len(observations) == len(expected) == 1204, 'inventory length mismatch')
    seen = set()
    for g,o in zip(groups,observations):
        ident=g['id']; require(ident==o['id'] and ident in expected and ident not in seen,'invalid case identity'); seen.add(ident)
        d,row,surface,labels,candidates=expected[ident]
        require(g['query']==row['text'] and g['candidates']==candidates, 'case content mismatch')
        rank=o['runtime_rank']; require(sorted(rank)==list(range(len(labels))), 'invalid ranking')
        grouped[d].setdefault(row['id'],{})[surface]=dict(gold=row['label'],query=row['text'],rank=rank.index(labels.index(row['label']))+1,winner=labels[rank[0]])
    result={}
    for d, cases in grouped.items():
        require(all(set(v)=={'primary','paraphrase'} for v in cases.values()), 'incomplete surfaces')
        result[d]=summarize([(v['primary'],v['paraphrase']) for v in cases.values()])
    require(all(sha(f)==h for f,h in files.items()), 'input changed')
    report=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,diagnostic_only=True,source_snapshot_at_analysis=source_snapshot(),historical_source=capture['source_snapshot'],inputs={str(f.relative_to(ROOT)).replace('\\','/'):h for f,h in files.items()},summary=result,limitations=['Historical C100 calibration captures only, no new inference.','Oracle top-k is an upper bound, not deployable accuracy.','No model fitting, threshold change or protected evaluation.'])
    with a.out.open('x',encoding='utf8') as f: json.dump(report,f,indent=2);f.write('\n')
    print(json.dumps(result))


if __name__=='__main__': main()
