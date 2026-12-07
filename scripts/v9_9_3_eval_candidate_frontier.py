#!/usr/bin/env python3
"""Re-measure registered automatic development gates with a paired candidate.

This is deliberately not a promotion manifest. The five-seed, independent
review, continual, serving and other outstanding gates require separate proof.
"""
import argparse
import json
import subprocess
import time
from pathlib import Path

from v9_9_3_build_evidence import ROOT, Registry, sha, source_snapshot, id_rows, miss_rows, simple_rows, score_rows
from verify_v9_9_3_acceptance import measure


def observations(data):
    def choice(name):
        return data[name]['cases']['id']
    def missing(name):
        return data[name]['cases']['missing']
    bank=id_rows(choice('banking77'),'banking77');clinc=id_rows(choice('clinc150'),'clinc150')
    score=score_rows(data['score']['v94_score_suite']['cases']);noul=data['noul']['cases']
    return {'G01':bank,'G02':clinc,'G03':id_rows(choice('v96_unseen_transfer'),'v96_transfer'),'G04':id_rows(data['compositional']['choice_unseen_action_entity_en_pt']['cases']['id'],'v96_transfer'),'G05':miss_rows(data['missing_candidate']['full_sweep']['cases']),'G06':simple_rows(noul['v87_controlled']),'G07':simple_rows(noul['v95_fresh_nli_3way']),'G08':simple_rows(noul['v95_fresh_quantity']),'G09':score,'G10':score_rows(data['score']['assin2_sts_explicit']['cases']),'R01':miss_rows(missing('banking77')),'R02':miss_rows(missing('clinc150')),'R03':miss_rows(missing('clinc150_natural_oos')),'R04':bank,'R05':clinc,'R06':score,'R07':score,'R08':simple_rows(noul['eval_78_4state'])}


def inventory(rows):
    out={}
    for r in rows:
        if r['id'] in out:raise ValueError('Duplicate case ID')
        out[r['id']]={k:r[k] for k in ('gold','query_sha256','absent_gold','k','tolerance') if k in r}
    if not out:raise ValueError('Empty inventory')
    return out


def compare(base,candidate,registered):
    registry=Registry();result={}
    for gate,rows in base.items():
        other=candidate[gate]
        if inventory(rows)!=inventory(other) or inventory(rows)!=inventory(registered[gate]):raise ValueError('Registered inventory mismatch: '+gate)
        if gate in registry.counts and len(rows)!=registry.counts[gate]:raise ValueError('Registered count mismatch: '+gate)
        if gate in ('G01','G02'):
            source='banking77' if gate=='G01' else 'clinc150';table=registry.gold[source]
            if any(table.get(r['query_sha256'])!=r['gold'] for r in rows):raise ValueError('Source gold mismatch: '+gate)
        result[gate]={'cases':len(rows),'base':measure(gate,rows,{}),'candidate':measure(gate,other,{})}
    return result


def run(binary,model,source,workers,expected_datasets):
    start=time.perf_counter();candidate_sha=sha(model);binary_sha=sha(binary)
    proc=subprocess.run([str(binary),'--eval-model',str(model),'--eval-model-json','--eval-model-json-cases','--skip-continual','--workers',str(workers)],cwd=ROOT,capture_output=True,encoding='utf8',errors='strict',timeout=1800)
    if proc.returncode:raise RuntimeError(proc.stderr[-1600:]+'\n'+proc.stdout[-1600:])
    lines=[s.removeprefix('EVAL_MODEL_JSON ') for s in proc.stdout.splitlines() if s.startswith('EVAL_MODEL_JSON ')]
    if len(lines)!=1:raise ValueError('Missing unique evaluator output')
    data=json.loads(lines[0]);p=data['provenance']
    if p['model_sha256']!=candidate_sha or p['executable_sha256']!=binary_sha or p['source_snapshot']!=source or sha(model)!=candidate_sha or sha(binary)!=binary_sha or source_snapshot()!=source or not p['cpu_only_runtime'] or p['probe_only'] or data['qualification_complete'] is not False:raise ValueError('Evaluator binding mismatch')
    if p['dataset_sha256']!=expected_datasets or any(sha(ROOT/k)!=v for k,v in expected_datasets.items()):raise ValueError('Dataset identity mismatch')
    print('evaluated',model.name,'in',round(time.perf_counter()-start,2),'seconds',flush=True)
    return data


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('base','candidate','binary','registered','output'):p.add_argument('--'+name,type=Path,required=True)
    p.add_argument('--workers',type=int,default=12);a=p.parse_args()
    if a.output.exists():raise ValueError('Refusing overwrite')
    source=source_snapshot();binary=a.binary.resolve();registered=json.loads(a.registered.read_bytes());registered_sha=sha(a.registered);datasets=registered['provenance']['dataset_sha256']
    if any(sha(ROOT/k)!=v for k,v in datasets.items()):raise ValueError('Registered dataset changed')
    base=run(binary,a.base.resolve(),source,a.workers,datasets);candidate=run(binary,a.candidate.resolve(),source,a.workers,datasets)
    result=compare(observations(base),observations(candidate),observations(registered))
    if sha(a.registered)!=registered_sha:raise ValueError('Registered report changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,source_snapshot_sha256=source,executable_sha256=sha(binary),registered_report_sha256=registered_sha,metrics=result,base=base,candidate=candidate,limitations=['Same current research evaluator and registered development inventories; no five-seed or independent qualification claim.','Exact registered inventory and gold comparison; G11-G13, R09 and D-series require separate evidence.','Research profile is not release performance qualification.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,indent=1);f.write('\n')
    print(json.dumps(result,indent=2))


if __name__=='__main__':main()
