#!/usr/bin/env python3
"""Replay frozen learned document proposals through the native complete-record solver."""
import argparse
import collections
import hashlib
import json
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / 'target/round57/document-proposals'
EXE = ROOT / 'target/research/examples/relational_proposal_replay.exe'
def sha(data): return hashlib.sha256(data).hexdigest()
def checked(path, expected):
    raw = path.read_bytes()
    if sha(raw) != expected: raise ValueError(f'Hash mismatch: {path}')
    return raw

def main():
    parser=argparse.ArgumentParser();parser.add_argument('--output',type=Path,default=OUT/'native-proof-replay-v2.json');args=parser.parse_args()
    report = json.loads(checked(OUT/'results.json', 'fd9c0f4c2e7eaa31d3c7a53fe9f51e49517e7cf8fb64684a7ea44c03038c86a5'))
    manifest_dirs = {'contract': ROOT/'target/round48/contractnli', 'document': ROOT/'target/round45/document'}
    cases, observations = [], []
    for name, directory in manifest_dirs.items():
        manifest = json.loads(checked(directory/'manifest.json', report['contract_manifest_sha256' if name == 'contract' else 'document_manifest_sha256']))
        rows = [json.loads(l) for l in checked(directory/'dev.jsonl', manifest['artifacts']['dev']['sha256']).splitlines()]
        for seed in report['seeds']:
            obs = json.loads(checked(OUT/f'{name}-{seed}-observations.json', report['metrics'][str(seed)][name]['observations_sha256']))
            if [r['id'] for r in rows] != [o['id'] for o in obs]: raise ValueError('Row mismatch')
            for row, o in zip(rows, obs, strict=True):
                if o['gold'] < 0: continue
                doc, claim = row['document'], row['claim']
                if sha(doc.encode()) != o['document_sha256'] or sha(claim.encode()) != o['claim_sha256']: raise ValueError('Source mismatch')
                result = dict(corpus=name, seed=seed, id=row['id'], gold=o['gold'], proposed=o['predicted'])
                observations.append(result)
                if o['predicted'] not in (0, 2): result['status'] = 'no_proposal'; continue
                if len(doc.encode()) > 16384: result['status'] = 'runtime_document_limit'; continue
                request = dict(reference_time='2026-01-01T00:00:00Z', profile='fast', evidence=[dict(id='doc', excerpt=doc, sha256=o['document_sha256'])], questions={'q': {'type':'noul','proposition':claim}})
                cases.append((result, dict(request=request, question_id='q', selected_option=int(o['predicted']==2), claim_sha256=o['claim_sha256'], sources=[dict(evidence_id='doc', sha256=o['document_sha256'], selected_ranges=o['selected_ranges'], alignment=[{'claim':a['claim'],'source':a['source']} for a in o['alignment']])])))
    raw = ''.join(json.dumps(p, ensure_ascii=False)+'\n' for _, p in cases).encode()
    proc = subprocess.run([str(EXE)], input=raw, capture_output=True, check=True)
    results = [json.loads(l) for l in proc.stdout.splitlines()]
    if len(results) != len(cases): raise ValueError('Replay row count mismatch')
    for (row, _), result in zip(cases, results, strict=True): row.update(result)
    summary = collections.Counter(f"{o['corpus']}:{o['seed']}:{o['status']}" for o in observations)
    dest = args.output
    with dest.open('x', encoding='utf8') as f: json.dump(dict(development_only=True, proof_granularity='complete_records', proposal_input_sha256=sha(raw), binary_sha256=sha(EXE.read_bytes()), summary=dict(summary), observations=observations), f, ensure_ascii=False, sort_keys=True, indent=2)
    print(dict(summary), flush=True)

if __name__ == '__main__': main()
