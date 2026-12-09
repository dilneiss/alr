#!/usr/bin/env python3
"""Compare frozen event development inventories with preserved runtime controls."""
import json
from pathlib import Path

from v9_9_3_eval_composition_round44 import evaluate
from v9_9_3_retain_round47_suites_round50 import checked, paired, ROOT
from v9_9_3_eval_decisions_research import sha256_file

DIR = ROOT / 'target/round50'
MODEL = ROOT / 'models/frozen/v9.9.3/candidates/v9_9_3_candidate_seed104.alrsr1'
MODEL_SHA = '5dd2ca84c7b233aa6578b025c9259869f7e79391ce3236106a07fc9e56e261c8'
CANDIDATE = '55f8b7f0a26aebe70c5553111837c432f235623039fba1e7991c19870ff5b5ec'
CONTROLS = {
    '47b': ('target/round47/47b-alr.exe', '626c4f9e289cd53926c78b733a2b5248e1fd7720ee3738cece812dd394e11c02'),
    'published_runtime_control': ('target/round36-control-alr.exe', '845f943aab442a9d746e76bc9fee1c5cfb21e32c65b2de71adf1c9f220ec1ea5'),
}
SUITES = {
    'events': ('natural-events.json', 'b3ec9c8ecef9e96ae9041a30d597115b616d0277d801e4d87443648f82a6954e'),
    'graph': ('event-graph.json', 'f7c1d4b3441d47ef369217f0795b9c993ba0b81cf4088ffc1982324d7edfe036'),
    'coreference': ('coreference.json', 'd0d61d09dc580b22122d438218d1abd62ebcb56dc63be5fbed76de86ec48e68c'),
    'dates': ('dated-events.json', 'da1cab9e913076de0ae2fde2eb939bfc10c73ef3a713c1afd288fcef0d557647'),
    'causal': ('causal-chains.json', '21a8806771c423c44084aa7935a087e47a0c4e7cf2ca805f362e6fa81f7f6026'),
}


def main():
    if sha256_file(MODEL) != MODEL_SHA or sha256_file(DIR / '50e-alr.exe') != CANDIDATE:
        raise ValueError('Candidate identity mismatch')
    out = DIR / 'control-comparison-50e'
    out.mkdir(exist_ok=False)
    summary = {}
    for name, (inventory, expected) in SUITES.items():
        rows = checked(DIR / inventory, expected)
        report = DIR / f'50d-50e-{name}.json'
        saved = json.loads(report.read_bytes())
        candidate = saved['after']
        if saved['inventory_sha256'] != expected or candidate['binary_sha256'] != CANDIDATE or candidate['model_sha256'] != MODEL_SHA:
            raise ValueError('Candidate observation binding mismatch')
        if [r['id'] for r in rows] != [r['id'] for r in candidate['rows']]:
            raise ValueError('Candidate inventory mismatch')
        summary[name] = {}
        for label, (path, digest) in CONTROLS.items():
            binary = ROOT / path
            if sha256_file(binary) != digest:
                raise ValueError('Control identity mismatch')
            before = evaluate(rows, binary, MODEL)
            comparison = paired(before['rows'], candidate['rows'])
            payload = dict(development_only=True, independently_human_reviewed=False,
                           inventory_sha256=expected, candidate_report_sha256=sha256_file(report),
                           before=before, after=candidate, paired=comparison)
            dest = out / f'{name}-{label}.json'
            dest.write_text(json.dumps(payload, ensure_ascii=False, sort_keys=True), encoding='utf-8')
            summary[name][label] = {**{k: v for k, v in comparison.items() if k != 'details'}, 'sha256': sha256_file(dest)}
            print(name, label, summary[name][label], flush=True)
    (out / 'summary.json').write_text(json.dumps(dict(development_only=True, candidate_sha256=CANDIDATE,
        model_sha256=MODEL_SHA, published_control_note='60defdd binary; no runtime source differences to 378bcea, not a fresh exact-commit rebuild',
        results=summary), indent=2, sort_keys=True), encoding='utf-8')


if __name__ == '__main__':
    main()
