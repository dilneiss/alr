#!/usr/bin/env python3
"""Development diagnostic: isolate policy-record sensitivity on Choice.

Run the complete original regression batch and a temporary variant removing
only policy_document records. Do not change the registered inventory, trust,
candidate, question set, or acceptance criteria. Modified inputs are not
qualification evidence; no policy-removal behavior is installed in the runtime.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import tempfile
from collections import Counter
from pathlib import Path

from v9_9_2_eval_decisions import MANIFESTS, load_inventory


def sha(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def remove_policy(request: dict) -> tuple[dict, list[str]]:
    removed = [e['id'] for e in request['evidence'] if e.get('source_type') == 'policy_document']
    variant = dict(request)
    variant['evidence'] = [e for e in request['evidence'] if e['id'] not in removed]
    if not variant['evidence']:
        raise ValueError('Policy removal would leave no evidence')
    return variant, removed


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--control', type=Path, required=True)
    p.add_argument('--candidate', type=Path, required=True)
    p.add_argument('--alr-bin', type=Path, required=True)
    p.add_argument('--output', type=Path, required=True)
    a = p.parse_args()
    if a.output.exists():
        raise ValueError('Refusing to overwrite diagnostic')
    control = json.loads(a.control.read_bytes())
    candidate_sha = sha(a.candidate)
    binary_sha = sha(a.alr_bin)
    if candidate_sha != control['candidate']['sha256'] or binary_sha != control['executable']['sha256']:
        raise ValueError('Control candidate or executable mismatch')
    base = {(r['scenario_id'], r['question_id']): r for r in control['partitions']['regression']['observations']['D01'] if r['primitive'] == 'choice'}
    rows = []
    def invoke(path):
        answer = json.loads(subprocess.check_output([str(a.alr_bin.resolve()), 'decisions', '--input', str(path), '--research-artifact', str(a.candidate.resolve())], encoding='utf-8'))
        if answer['candidate_sha256'] != candidate_sha or not answer['research_only'] or answer['action_authorized']:
            raise ValueError('Research binding or governance failed')
        return answer['answers']
    with tempfile.TemporaryDirectory(prefix='alr-policy-probe-') as tmp:
        for scenario in load_inventory('regression', MANIFESTS['regression']):
            qids = [k for k, v in scenario['questions'].items() if v['type'] == 'choice']
            if not qids:
                continue
            path = Path(scenario['path'])
            request = json.loads(path.read_bytes())
            variant, removed = remove_policy(request)
            original = invoke(path)
            variant_path = Path(tmp) / 'variant.json'
            variant_path.write_text(json.dumps(variant, ensure_ascii=False), encoding='utf-8')
            modified = invoke(variant_path)
            for qid in qids:
                r = base[scenario['id'], qid]
                if original[qid]['answer'] != r['answer'] or original[qid]['status'] != r['status']:
                    raise ValueError(f'Control replay drift: {r["id"]}')
                ans = modified[qid]
                rows.append({'id': r['id'], 'question_id': qid, 'request_sha256': sha(path), 'modified_request_sha256': sha(variant_path), 'before': r['answer'], 'after': ans['answer'], 'gold': r['gold_answer'], 'removed_policy_ids': removed, 'before_correct': r['correct'], 'after_correct': ans['answer'] == r['gold_answer'], 'strategy': ans['decision_strategy']})
    if len(rows) != len(base) or len({r['id'] for r in rows}) != len(base) or sha(a.alr_bin) != binary_sha or sha(a.candidate) != candidate_sha:
        raise ValueError('Incomplete inventory or changed inputs')
    transitions = Counter(('correct' if r['before_correct'] else 'incorrect') + '_to_' + ('correct' if r['after_correct'] else 'incorrect') for r in rows)
    result = {'development_only': True, 'formal_qualification': False, 'diagnostic_only': True, 'input_modified': True, 'full_batch_preserved': True, 'control_replay_verified': True, 'control_sha256': sha(a.control), 'candidate_sha256': candidate_sha, 'executable_sha256': binary_sha, 'questions': len(rows), 'baseline_correct': sum(r['before_correct'] for r in rows), 'diagnostic_correct': sum(r['after_correct'] for r in rows), 'transitions': dict(transitions), 'observations': rows, 'limitations': ['Policy records were removed from temporary copies only; this is not the registered evaluation.', 'Changes in context and retrieval rank are part of this perturbation.', 'The diagnostic does not establish which individual policy rule is applicable. No runtime policy removal is installed.']}
    with a.output.open('x', encoding='utf-8') as f:
        json.dump(result, f, indent=2, ensure_ascii=False)
        f.write('\n')
    print({k:v for k,v in result.items() if k != 'observations'})
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
