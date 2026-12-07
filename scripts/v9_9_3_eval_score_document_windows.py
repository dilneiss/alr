#!/usr/bin/env python3
"""Offline Score window diagnostics. Pooling is not a calibrated decision."""
import argparse
import hashlib
import json
import math
import statistics
import subprocess
from pathlib import Path

from v9_9_2_eval_decisions import MANIFESTS, load_inventory
from v9_9_3_build_evidence import source_snapshot


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def distribution(out, anchors):
    if out['abstained']:
        return None
    p=out['probabilities']
    if len(p)!=len(anchors) or not all(math.isfinite(v) and 0<=v<=1 for v in p) or abs(sum(p)-1)>1e-6:
        raise ValueError('Invalid resolved distribution')
    if abs(sum(a*v for a,v in zip(anchors,p))-out['score'])>1e-6:
        raise ValueError('Score expectation mismatch')
    return p


def modal(p):
    if p is None:return None
    best=max(p)
    winners=[i for i,v in enumerate(p) if best-v<1e-8]
    return winners[0] if len(winners)==1 else None


def pool(distributions):
    valid=[p for p in distributions if p is not None]
    if not valid:return None
    if any(len(p)!=len(valid[0]) for p in valid):raise ValueError('Incompatible level count')
    return [sum(v)/len(valid) for v in zip(*valid)]


def summarize(rows):
    result={'questions':len(rows),'joined_overflow':sum(r['joined']['tokens']>r['token_budget'] for r in rows),'document_windows':sum(len(r['documents']) for r in rows),'truncated_document_windows':sum(d['outcome']['tokens']>r['token_budget'] for r in rows for d in r['documents']),'accepted_document_windows':sum(not d['outcome']['abstained'] for r in rows for d in r['documents']),'any_document_correct_modal_oracle':sum(r['any_document_correct_modal'] for r in rows),'baseline_replay_mismatches':sum(not r['baseline_replay_match'] for r in rows)}
    for name in ('joined','mean'):
        selected=[r for r in rows if r[name+'_distribution'] is not None]
        result[name]={'coverage':len(selected),'modal_correct':sum(r[name+'_modal']==r['gold'] for r in selected),'mae':statistics.mean(abs(r[name+'_expected']-r['gold']) for r in selected) if selected else None,'rps':statistics.mean(sum((sum(r[name+'_distribution'][:i+1])-float(i>=r['gold']))**2 for i in range(len(r['anchors'])-1))/(len(r['anchors'])-1) for r in selected) if selected else None}
    result['paired_modal_recovered']=sum(r['joined_modal']!=r['gold'] and r['mean_modal']==r['gold'] for r in rows)
    result['paired_modal_regressed']=sum(r['joined_modal']==r['gold'] and r['mean_modal']!=r['gold'] for r in rows)
    return result


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('probe','candidate','control','output'):p.add_argument('--'+name,type=Path,required=True)
    a=p.parse_args()
    if a.output.exists():raise ValueError('Refusing overwrite')
    candidate_sha,probe_sha,source_sha=sha(a.candidate),sha(a.probe),source_snapshot()
    control=json.loads(a.control.read_bytes())
    if control['candidate']['sha256']!=candidate_sha:raise ValueError('Control candidate mismatch')
    part=control['partitions']['regression']
    if not part['candidate_binding_verified']:raise ValueError('Unverified control')
    base={(r['scenario_id'],r['question_id']):r for r in part['observations']['D01'] if r['primitive']=='score'}
    traces={r['id']:r for r in part['observations']['D08']}
    rows=[]
    for scenario in load_inventory('regression',MANIFESTS['regression']):
        qids={k for k,v in scenario['questions'].items() if v['type']=='score'}
        if not qids:continue
        path=Path(scenario['path']);request_sha=sha(path)
        raw=json.loads(subprocess.check_output([str(a.probe.resolve()),str(a.candidate.resolve()),str(path.resolve())],encoding='utf8',timeout=180))
        result=raw['result']
        if raw['candidate_sha256']!=candidate_sha or raw['request_sha256']!=request_sha or not result['research_only'] or result['formal_qualification'] or result['action_authorized'] or set(result['questions'])!=qids:raise ValueError('Probe binding failed')
        for qid,row in result['questions'].items():
            ref=base[scenario['id'],qid];gold=ref['gold_answer'];anchors=row['anchors']
            if anchors!=list(range(len(anchors))) or type(gold) is not int or not 0<=gold<len(anchors) or row['action_authorized']:raise ValueError('Expected uniform ordinal research rubric')
            joined=distribution(row['joined'],anchors);docs=[distribution(d['outcome'],anchors) for d in row['documents']];mean=pool(docs)
            replay=row['baseline_answer']==ref['answer'] and row['baseline_status']==ref['status'] and row['baseline_probabilities']==traces[ref['id']]['reported_probabilities']
            if not replay:raise ValueError('Baseline replay drift: '+ref['id'])
            for name,value in [('joined',joined),('mean',mean)]:
                row[name+'_distribution']=value;row[name+'_modal']=modal(value);row[name+'_expected']=sum(i*v for i,v in enumerate(value)) if value is not None else None
            rows.append({**row,'id':ref['id'],'question_id':qid,'gold':gold,'request_sha256':request_sha,'baseline_replay_match':replay,'any_document_correct_modal':any(modal(p)==gold for p in docs)})
    if len(rows)!=len(base) or len({r['id'] for r in rows})!=len(rows) or sha(a.candidate)!=candidate_sha or sha(a.probe)!=probe_sha or source_snapshot()!=source_sha:raise ValueError('Incomplete or changed inputs')
    report=dict(development_only=True,formal_qualification=False,diagnostic_only=True,promotion_eligible=False,candidate_sha256=candidate_sha,probe_sha256=probe_sha,source_snapshot_sha256=source_sha,control_sha256=sha(a.control),aggregator='unweighted_mean_of_resolved_window_distributions',summary=summarize(rows),observations=rows,limitations=['Mean pooling is an offline heuristic, not a calibrated probability or authorized decision. Abstained windows are excluded; coverage is reported.','Oracle uses gold after inference to identify whether any document got the modal level right. It is not an inference policy.','Uniform ordinal rubrics only, top-eight eligible records; individual documents may truncate.','D01 exact accuracy is unchanged; diagnostic mode and expected-score errors are not gate substitutes.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,indent=2);f.write('\n')
    print(json.dumps(report['summary'],indent=2))


if __name__=='__main__':main()
