#!/usr/bin/env python3
"""Measure document-window ranking in isolation, never acceptance qualification.

The registered development requests and frozen weights remain unchanged. The
probe emits raw ranking diagnostics, not a new decision or calibrated score.
The fixed primary aggregator is the mean of centered full-pool logits; no
parameters, weights or thresholds are fitted against the regression labels.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import statistics
import subprocess
from collections import Counter
from pathlib import Path

from v9_9_2_eval_decisions import MANIFESTS, load_inventory
from v9_9_3_build_evidence import source_snapshot


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def top_label(ranking):
    """Do not award a winner to an exact or numerically near tie."""
    if not ranking:
        return None
    if len(ranking) > 1 and abs(ranking[0][1]-ranking[1][1]) < 1e-4:
        return None
    return ranking[0][0]


def validate_rankings(row, labels):
    rankings = [row['joined']['ranking']] + [d['outcome']['ranking'] for d in row['documents']]
    expected = set(labels)
    for ranking in rankings:
        if len(ranking) != len(expected) or {r['label'] for r in ranking} != expected or any(not math.isfinite(r['raw_logit']) for r in ranking):
            raise ValueError('Incomplete or nonfinite candidate ranking')
    agg = row['mean_centered_ranking']
    if row['documents'] and (len(agg) != len(expected) or {r[0] for r in agg} != expected or any(not math.isfinite(r[1]) for r in agg)):
        raise ValueError('Invalid aggregate ranking')
    if not row['documents'] and agg:
        raise ValueError('Aggregate without evidence')
    if row['action_authorized'] is not False:
        raise ValueError('Unauthorized diagnostic action')


def summarize(rows):
    if not rows:
        raise ValueError('No Choice observations')
    transitions = Counter(('correct' if r['joined_rank_correct'] else 'incorrect') + '_to_' + ('correct' if r['aggregate_rank_correct'] else 'incorrect') for r in rows)
    return {
        'questions': len(rows),
        'baseline_answers_correct': sum(r['baseline_answer_correct'] for r in rows),
        'baseline_replay_mismatches': sum(not r['baseline_replay_match'] for r in rows),
        'joined_rank_correct': sum(r['joined_rank_correct'] for r in rows),
        'aggregate_rank_correct': sum(r['aggregate_rank_correct'] for r in rows),
        'rank_transitions': dict(transitions),
        'joined_overflow_questions': sum(r['joined_tokens'] > r['token_budget'] for r in rows),
        'document_windows': sum(len(r['documents']) for r in rows),
        'truncated_document_windows': sum(d['truncated'] for r in rows for d in r['documents']),
        'any_document_correct_rank_oracle': sum(r['any_document_correct_rank'] for r in rows),
        'unanimous_accepted_count': sum(r['unanimous_legacy_accepted_label'] is not None for r in rows),
        'unanimous_accepted_correct': sum(r['unanimous_legacy_accepted_label'] == r['gold'] for r in rows),
        'joined_accepted_correct': sum(r['joined']['accepted_label'] == r['gold'] for r in rows),
        'joined_accepted_count': sum(r['joined']['accepted_label'] is not None for r in rows),
        'joined_gate_reasons': dict(Counter(r['joined']['reason'] for r in rows)),
        'joined_median_eval_us': statistics.median(r['joined_eval_us'] for r in rows),
        'documents_median_eval_us': statistics.median(r['document_eval_us'] for r in rows),
    }


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--probe', type=Path, required=True)
    p.add_argument('--candidate', type=Path, required=True)
    p.add_argument('--control', type=Path, required=True)
    p.add_argument('--output', type=Path, required=True)
    a = p.parse_args()
    if a.output.exists():
        raise ValueError('Refusing overwrite')
    candidate_sha, probe_sha, source_sha = digest(a.candidate), digest(a.probe), source_snapshot()
    control = json.loads(a.control.read_bytes())
    if control['candidate']['sha256'] != candidate_sha:
        raise ValueError('Control candidate mismatch')
    baseline = {(r['scenario_id'],r['question_id']):r for r in control['partitions']['regression']['observations']['D01'] if r['primitive']=='choice'}
    rows=[]
    for scenario in load_inventory('regression',MANIFESTS['regression']):
        qids={k for k,v in scenario['questions'].items() if v['type']=='choice'}
        if not qids: continue
        path=Path(scenario['path'])
        raw=json.loads(subprocess.check_output([str(a.probe.resolve()),str(a.candidate.resolve()),str(path.resolve())],encoding='utf-8',timeout=180))
        if raw['candidate_sha256']!=candidate_sha or raw['request_sha256']!=digest(path):
            raise ValueError('Candidate or request digest mismatch')
        result=raw['result']
        if not result['research_only'] or result['formal_qualification'] or result['action_authorized'] or set(result['questions'])!=qids:
            raise ValueError('Probe scope mismatch')
        for qid,row in result['questions'].items():
            ref=baseline[scenario['id'],qid]; gold=ref['gold_answer']
            criteria=scenario['questions'][qid]['criteria']
            labels=list(criteria) if isinstance(criteria,dict) else [v if isinstance(v,str) else v.get('label',v.get('id',f'option_{i}')) for i,v in enumerate(criteria)]
            validate_rankings(row,labels)
            joined=top_label([(v['label'],v['raw_logit']) for v in row['joined']['ranking']]); aggregate=top_label(row['mean_centered_ranking'])
            oracle=any(top_label([(v['label'],v['raw_logit']) for v in d['outcome']['ranking']])==gold for d in row['documents'])
            rows.append({**row,'id':ref['id'],'scenario_id':scenario['id'],'question_id':qid,'request_sha256':digest(path),'gold':gold,'baseline_replay_match':row['baseline_answer']==ref['answer'] and row['baseline_status']==ref['status'],'baseline_answer_correct':row['baseline_answer']==gold,'joined_top_label':joined,'aggregate_top_label':aggregate,'joined_rank_correct':joined==gold,'aggregate_rank_correct':aggregate==gold,'any_document_correct_rank':oracle})
    if len(rows)!=len(baseline) or len({r['id'] for r in rows})!=len(rows) or digest(a.candidate)!=candidate_sha or digest(a.probe)!=probe_sha or source_snapshot()!=source_sha:
        raise ValueError('Incomplete inventory or changed inputs')
    report={'schema':1,'development_only':True,'diagnostic_only':True,'formal_qualification':False,'promotion_eligible':False,'candidate_sha256':candidate_sha,'probe_sha256':probe_sha,'source_snapshot_sha256':source_sha,'control_sha256':digest(a.control),'aggregator':'unweighted_mean_centered_full_pool_raw_logits','summary':summarize(rows),'observations':rows,'limitations':['Offline developer probe, no serving activation, no new acceptance calibration or production decision.','Only the existing top-eight eligible documents are considered; a single document may still be truncated.','Any-document oracle uses gold only for post-hoc analysis and cannot be used as an inference policy.','Individual gate outputs use their original calibrator; aggregate rankings have no calibrated probability.','Timing measures warmed in-process neural evaluation, not full request latency.']}
    with a.output.open('x',encoding='utf-8') as f: json.dump(report,f,indent=2,ensure_ascii=False); f.write('\n')
    print(json.dumps(report['summary'],indent=2))


if __name__=='__main__': main()
