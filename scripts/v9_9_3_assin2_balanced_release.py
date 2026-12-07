"""Paired same-binary pool scheduling measurements on natural and clustered rows."""
import argparse
import json
import platform
import re
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_batch_release_benchmark import summarize
from v9_9_3_assin2_balanced_batch_replay import run as replay_balanced, verify_report as verify_balanced
from v9_9_3_assin2_parallel_benchmark import measured_process
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify
from v9_9_3_verify_paired_benchmark import same_number, strict_json

MODES=('pool','balanced')
WORKLOADS=('natural','clustered')
CONFIGS=((64,4),(64,16),(256,4),(256,16))
ROUNDS=3
NAMES=('assin2-balanced-batch-v1.json','assin2-batch-replay-v1.json','assin2-parallel-batch-replay-v1.json','assin2-pool-arena-v1.json',
       'assin2-shared-batch-v1.json','assin2-prepared-batch-v1.json','assin2-prepared-batch-release-v1.json','assin2-quantization-v1.json')


def key(config):return '-'.join(map(str,config))


def permutation(costs,size,workload):
    if workload not in WORKLOADS or not 1<=size<=256 or not costs or any(type(c) is not int or c<1 for c in costs):raise ValueError('invalid scheduling inventory')
    result=[]
    for start in range(0,len(costs),size):
        indices=list(range(start,min(start+size,len(costs))))
        if workload=='clustered':indices.sort(key=lambda i:(-costs[i],i))
        result.extend(indices)
    return result


def estimated_load(costs,config,workload):
    size,workers=config;order=permutation(costs,size,workload);contiguous=balanced=0
    for start in range(0,len(order),size):
        chunk=[costs[i] for i in order[start:start+size]];n=len(chunk);step=(n+workers-1)//workers
        contiguous+=max(sum(chunk[i:i+step]) for i in range(0,n,step))
        loads=[0]*min(n,workers)
        for c in sorted(chunk,reverse=True):
            i=min(range(len(loads)),key=lambda j:(loads[j],j));loads[i]+=c
        balanced+=max(loads)
    return dict(contiguous_peak_sum=contiguous,balanced_peak_sum=balanced,order_sha256=sha(json.dumps(order,separators=(',',':')).encode()))


def verify_report(raw,parity_raw,prior_raw,quant_raw):
    r,p,old,quant=map(strict_json,(raw,parity_raw,prior_raw,quant_raw))
    fields=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,
                profile='compact',rounds=ROUNDS,modes=list(MODES),workloads=list(WORKLOADS),configurations=[list(c) for c in CONFIGS],
                balanced_report_sha256=sha(parity_raw),prior_report_sha256=sha(prior_raw),reference_sha256=p['reference_sha256'],
                quantization_report_sha256=sha(quant_raw),partition_sha256=quant['partition_sha256']['validation'],
                decision_comparisons=81810,probability_comparisons=163620,rejected_controls=78)
    for k,v in fields.items():
        if type(r.get(k)) is not type(v) or r[k]!=v:raise ValueError('invalid field: '+k)
    for k in ('binary_sha256','script_sha256','partition_sha256'):
        if not isinstance(r.get(k),str) or not re.fullmatch(r'[0-9a-f]{64}',r[k]):raise ValueError('digest mismatch')
    if r['binary_sha256'] in (p['binary_sha256'],old['binary_sha256'],p['reference_sha256']) or type(r.get('binary_bytes')) is not int or r['binary_bytes']<=0:raise ValueError('binary mismatch')
    costs=r['row_costs']
    if len(costs)!=550 or any(type(c) is not int or not 1<=c<=32769 for c in costs):raise ValueError('cost inventory mismatch')
    expected={w:{key(c):estimated_load(costs,c,w) for c in CONFIGS} for w in WORKLOADS}
    if r['estimated_loads']!=expected or set(r['variants'])!={'int8','int16'}:raise ValueError('load or width mismatch')
    count=predictions=0
    for width,v in r['variants'].items():
        if v['bundle_sha256']!=p['variants'][width]['bundle_sha256'] or v['bundle_sha256']!=old['variants'][width]['bundle_sha256'] or v['parity']!=p['variants'][width]:raise ValueError('parity mismatch')
        if set(v['workloads'])!=set(WORKLOADS):raise ValueError('workload mismatch')
        for w,work in v['workloads'].items():
            if any(set(work[f])!={key(c) for c in CONFIGS} for f in ('runs','medians')):raise ValueError('configuration mismatch')
            for c in CONFIGS:
                runs=work['runs'][key(c)];medians=work['medians'][key(c)]
                if set(runs)!=set(MODES) or set(medians)!=set(MODES):raise ValueError('mode mismatch')
                for mode in MODES:
                    summary=summarize(runs[mode],(mode,*c));actual=medians[mode]
                    if set(actual)!=set(summary) or any(not same_number(actual[f],v) for f,v in summary.items()):raise ValueError('summary mismatch')
                    count+=len(runs[mode]);predictions+=sum(x['timing']['exact_predictions'] for x in runs[mode])
    if (count,predictions)!=(96,528000):raise ValueError('incomplete matrix')
    return dict(runs=count,exact_predictions=predictions,formal_qualification=False,report_sha256=sha(raw))


def run(binary,reference):
    audit=ROOT/'data/audit/v9/v9.9.3';paths=[audit/n for n in NAMES];raws=[p.read_bytes() for p in paths]
    parity,_,_,_,_,_,old,quant=map(strict_json,raws);verify_balanced(*raws[:6])
    verified=verify(ROOT)
    if verified['manifest_sha256']!=quant['source_manifest_sha256']:raise ValueError('manifest mismatch')
    pins={p:sha(p.read_bytes()) for p in (binary,reference,Path(__file__))}
    if pins[reference]!=parity['reference_sha256'] or pins[binary] in (pins[reference],parity['binary_sha256'],old['binary_sha256']):raise ValueError('binary drift')
    fresh=replay_balanced(binary,reference)
    if fresh['variants']!=parity['variants'] or any(fresh[k]!=parity[k] for k in ('decision_comparisons','probability_comparisons','rejected_controls')):raise ValueError('release parity drift')
    path=ROOT/'data/datasets/dev_export'/VERSION/'validation.jsonl';raw=path.read_bytes();pins[path]=sha(raw)
    if pins[path]!=quant['partition_sha256']['validation']:raise ValueError('partition mismatch')
    rows=[{k:r[k] for k in ('premise','hypothesis')} for r in map(strict_json,raw.splitlines())]
    costs=[1+sum(len(t.encode('utf8')) for t in r.values()) for r in rows]
    if len(rows)!=550:raise ValueError('row mismatch')
    loads={w:{key(c):estimated_load(costs,c,w) for c in CONFIGS} for w in WORKLOADS};variants={}
    for width in ('int8','int16'):
        bundle=ROOT/f'target/assin2-compact-vocab-v1/relation-{width}.alrrel';pins[bundle]=sha(bundle.read_bytes())
        if pins[bundle]!=parity['variants'][width]['bundle_sha256']:raise ValueError('bundle mismatch')
        args=[str(binary.resolve()),str(bundle.resolve()),pins[bundle]]
        workloads={w:dict(runs={key(c):{m:[] for m in MODES} for c in CONFIGS}) for w in WORKLOADS}
        for round in range(ROUNDS):
            for w in WORKLOADS if round%2==0 else reversed(WORKLOADS):
                for c in CONFIGS if round%2==0 else reversed(CONFIGS):
                    payload=''.join(json.dumps(rows[i],ensure_ascii=True)+'\n' for i in permutation(costs,c[0],w))
                    for m in MODES if round%2==0 else reversed(MODES):
                        result,memory=measured_process(args+['--bench-batch',m,*map(str,c),'--profile','compact'],payload)
                        if len(result)!=1:raise ValueError('unexpected output')
                        workloads[w]['runs'][key(c)][m].append(dict(timing=result[0],memory=memory))
            print('completed',width,'round',round+1,flush=True)
        for work in workloads.values():work['medians']={key(c):{m:summarize(work['runs'][key(c)][m],(m,*c)) for m in MODES} for c in CONFIGS}
        variants[width]=dict(bundle_sha256=pins[bundle],parity=fresh['variants'][width],workloads=workloads)
    if verify(ROOT)!=verified or any(sha(p.read_bytes())!=d for p,d in pins.items()) or any(p.read_bytes()!=r for p,r in zip(paths,raws)):raise ValueError('source drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,profile='compact',rounds=ROUNDS,
                modes=MODES,workloads=WORKLOADS,configurations=CONFIGS,balanced_report_sha256=sha(raws[0]),prior_report_sha256=sha(raws[6]),reference_sha256=pins[reference],
                binary_sha256=pins[binary],script_sha256=pins[Path(__file__)],partition_sha256=pins[path],quantization_report_sha256=sha(raws[7]),binary_bytes=binary.stat().st_size,host=platform.platform(),
                decision_comparisons=81810,probability_comparisons=163620,rejected_controls=78,row_costs=costs,estimated_loads=loads,variants=variants,
                scope='clustered workload reorders within each batch only; no new texts; estimated load is a byte proxy; sampled RSS; no production promotion')


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for n in ('binary','reference','out','verify-report'):parser.add_argument('--'+n,type=Path)
    args=parser.parse_args();audit=ROOT/'data/audit/v9/v9.9.3';pins=[(audit/n).read_bytes() for n in (NAMES[0],NAMES[6],NAMES[7])]
    if args.verify_report:
        if any(x is not None for x in (args.binary,args.reference,args.out)):parser.error('verification requires only --verify-report')
        print(json.dumps(verify_report(args.verify_report.read_bytes(),*pins)));raise SystemExit(0)
    if any(x is None for x in (args.binary,args.reference,args.out)) or args.out.exists():parser.error('binary, reference and new output required')
    r=run(args.binary,args.reference);raw=(json.dumps(r,sort_keys=True,indent=2,allow_nan=False)+'\n').encode('utf8');print(json.dumps(verify_report(raw,*pins)))
    with args.out.open('xb') as f:f.write(raw)
