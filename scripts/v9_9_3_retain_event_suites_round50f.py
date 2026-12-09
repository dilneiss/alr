#!/usr/bin/env python3
"""Compare a morphological experimental runtime with all frozen event controls."""
import argparse
import json
from pathlib import Path
from v9_9_3_eval_composition_round44 import evaluate
from v9_9_3_retain_round47_suites_round50 import checked, paired, ROOT
from v9_9_3_eval_decisions_research import sha256_file
from v9_9_3_compare_event_candidates_round50e import DIR, MODEL, MODEL_SHA, CANDIDATE, CONTROLS, SUITES

MANIFEST_SHA = 'f8ec27c49bd6645c8d7a78a4f53825470a2bd83cca452b51bd75799111e12134'

def main():
    p = argparse.ArgumentParser()
    p.add_argument('--binary', type=Path, required=True)
    p.add_argument('--output', type=Path, required=True)
    args = p.parse_args()
    assert sha256_file(MODEL) == MODEL_SHA
    snapshot = checked(DIR / 'source-50e/manifest.json', MANIFEST_SHA)
    def previous(rel):
        path = DIR / rel
        return checked(path, snapshot['artifacts'][path.relative_to(ROOT).as_posix()]['sha256'])
    args.output.mkdir(parents=True, exist_ok=False)
    binary_sha = sha256_file(args.binary)
    summary = {}
    for name, (inventory, digest) in SUITES.items():
        rows = checked(DIR / inventory, digest)
        prior = previous(f'50d-50e-{name}.json')['after']
        assert prior['binary_sha256'] == CANDIDATE and prior['model_sha256'] == MODEL_SHA
        after = evaluate(rows, args.binary, MODEL)
        assert after['binary_sha256'] == binary_sha
        comparisons = {'50e': paired(prior['rows'], after['rows'])}
        for label, (_, control_sha) in CONTROLS.items():
            old = previous(f'control-comparison-50e/{name}-{label}.json')
            assert old['inventory_sha256'] == digest
            before = old['before']
            assert before['binary_sha256'] == control_sha and before['model_sha256'] == MODEL_SHA
            comparisons[label] = paired(before['rows'], after['rows'])
        report = dict(development_only=True, independently_human_reviewed=False,
                      inventory_sha256=digest, candidate=after, comparisons=comparisons)
        path = args.output / f'{name}.json'
        path.write_text(json.dumps(report, ensure_ascii=False, sort_keys=True), encoding='utf-8')
        summary[name] = {k: {kk: vv for kk, vv in v.items() if kk != 'details'} for k, v in comparisons.items()}
        print(name, summary[name], flush=True)
    (args.output / 'summary.json').write_text(json.dumps(dict(development_only=True,
        model_sha256=MODEL_SHA, binary_sha256=binary_sha, results=summary), sort_keys=True, indent=2), encoding='utf-8')

if __name__ == '__main__':
    main()
