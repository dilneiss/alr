"""Audit frozen adaptive choices on a deterministic train-only workload sample."""
import argparse
import json
import re
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_balanced_release import CONFIGS, permutation, key
from v9_9_3_assin2_pool_phase_profile import validate_profile
from v9_9_3_assin2_rust_bundle import replay
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify
from v9_9_3_verify_paired_benchmark import strict_json

WORKLOADS=('natural','clustered','interleaved')
POLICY='four-workers-min32-peak125-lower-bound'
SAMPLE=tuple(i*5370//550 for i in range(550))
NAMES=('assin2-balanced-release-v1.json','assin2-quantization-v1.json','assin2-adaptive-batch-v1.json')


def selected(costs,workers):
    if workers!=4 or len(costs)<32:return False
    step=(len(costs)+workers-1)//workers
    peak=max(sum(costs[i:i+step]) for i in range(0,len(costs),step))
    lower=max(max(costs),(sum(costs)+workers-1)//workers)
    return 4*peak>=5*lower


def order(costs,size,workload):
    if workload!='interleaved':return permutation(costs,size,workload)
    result=[]
    for start in range(0,len(costs),size):
        ranked=sorted(range(start,min(start+size,len(costs))),key=lambda i:(-costs[i],i))
        # Alternate high and low cost within the same batch membership.
        lo,hi=0,len(ranked)-1
        while lo<=hi:
            result.append(ranked[lo]);lo+=1
            if lo<=hi:result.append(ranked[hi]);hi-=1
    return result


def inventory(costs,config,workload):
    size,workers=config;indices=order(costs,size,workload);chunks=[]
    for start in range(0,len(indices),size):
        chunk=[costs[i] for i in indices[start:start+size]];n=len(chunk);balance=selected(chunk,workers);step=(n+workers-1)//workers
        chunks.append(dict(rows=n,active_workers=min(n,workers) if balance else (n+step-1)//step,
                           adaptive_balanced=balance,eligible_repeated_texts=0,eligible_occurrences=0))
    return chunks


def validate(record,config,chunks):
    if record.get('mode')!='adaptive' or len(record['samples'])!=len(chunks)*10:raise ValueError('profile inventory mismatch')
    samples=[]
    for sample,chunk in zip(record['samples'],chunks*10):
        if sample.get('adaptive_balanced') is not chunk['adaptive_balanced']:raise ValueError('adaptive branch mismatch')
        samples.append({k:v for k,v in sample.items() if k!='adaptive_balanced'})
    canonical=dict(record,mode='pool',samples=samples)
    summary=validate_profile(canonical,config,'pool',chunks)
    return dict(summary,balanced_batches=sum(c['adaptive_balanced'] for c in chunks)*10,
                balanced_rows=sum(c['rows'] for c in chunks if c['adaptive_balanced'])*10)


def verify_report(raw,prior_raw,quant_raw,parity_raw):
    r,prior,quant,parity=map(strict_json,(raw,prior_raw,quant_raw,parity_raw))
    fields=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,train_only=True,
                prior_development_exposure=True,build='debug',profile='compact',policy=POLICY,prior_report_sha256=sha(prior_raw),
                quantization_report_sha256=sha(quant_raw),parity_report_sha256=sha(parity_raw),partition_sha256=quant['partition_sha256']['train'],
                binary_sha256=parity['binary_sha256'],sample_indices=list(SAMPLE),workloads=list(WORKLOADS),configurations=[list(c) for c in CONFIGS])
    for k,v in fields.items():
        if type(r.get(k)) is not type(v) or r[k]!=v:raise ValueError('invalid field: '+k)
    if not isinstance(r.get('script_sha256'),str) or not re.fullmatch(r'[0-9a-f]{64}',r['script_sha256']):raise ValueError('script digest mismatch')
    if r['binary_sha256']==prior['binary_sha256']:raise ValueError('stale binary')
    costs=r['row_costs']
    if len(costs)!=550 or any(type(c) is not int or not 1<=c<=32769 for c in costs):raise ValueError('invalid costs')
    expected={w:{key(c):inventory(costs,c,w) for c in CONFIGS} for w in WORKLOADS}
    if r['chunk_inventory']!=expected or set(r['variants'])!={'int8','int16'}:raise ValueError('inventory mismatch')
    count=balanced=rows=0
    for width,v in r['variants'].items():
        if v['bundle_sha256']!=prior['variants'][width]['bundle_sha256'] or v['bundle_sha256']!=parity['variants'][width]['bundle_sha256'] or set(v['workloads'])!=set(WORKLOADS):raise ValueError('bundle or workload mismatch')
        for w,work in v['workloads'].items():
            if set(work)!={key(c) for c in CONFIGS}:raise ValueError('configuration mismatch')
            for c in CONFIGS:
                run=work[key(c)];summary=validate(run['record'],c,expected[w][key(c)])
                if run['summary']!=summary or any(type(x) is not int for x in run['summary'].values()):raise ValueError('summary mismatch')
                count+=1;balanced+=summary['balanced_batches'];rows+=summary['rows']
    if count!=24 or rows!=132000 or balanced==0:raise ValueError('incomplete branch coverage')
    return dict(profiles=count,exact_predictions=rows,balanced_batches=balanced,formal_qualification=False,report_sha256=sha(raw))


def run(binary,parity_path):
    audit=ROOT/'data/audit/v9/v9.9.3';paths=[audit/NAMES[0],audit/NAMES[1],parity_path];raws=[p.read_bytes() for p in paths];prior,quant,parity=map(strict_json,raws)
    verified=verify(ROOT);pins={p:sha(p.read_bytes()) for p in (binary,Path(__file__))}
    if verified['manifest_sha256']!=quant['source_manifest_sha256'] or pins[binary]!=parity['binary_sha256']:raise ValueError('source mismatch')
    source=ROOT/'data/datasets/dev_export'/VERSION/'train.jsonl';raw=source.read_bytes();pins[source]=sha(raw)
    if pins[source]!=quant['partition_sha256']['train']:raise ValueError('partition mismatch')
    all_rows=[strict_json(line) for line in raw.splitlines()]
    if len(all_rows)!=5370:raise ValueError('train inventory mismatch')
    rows=[{k:all_rows[i][k] for k in ('premise','hypothesis')} for i in SAMPLE];costs=[1+sum(len(t.encode('utf8')) for t in r.values()) for r in rows]
    inventories={w:{key(c):inventory(costs,c,w) for c in CONFIGS} for w in WORKLOADS};variants={}
    for width in ('int8','int16'):
        bundle=ROOT/f'target/assin2-compact-vocab-v1/relation-{width}.alrrel';pins[bundle]=sha(bundle.read_bytes())
        if pins[bundle]!=prior['variants'][width]['bundle_sha256']:raise ValueError('bundle mismatch')
        workloads={}
        for w in WORKLOADS:
            workloads[w]={}
            for c in CONFIGS:
                payload=''.join(json.dumps(rows[i],ensure_ascii=True)+'\n' for i in order(costs,c[0],w))
                result=replay([str(binary.resolve()),str(bundle.resolve()),pins[bundle],'--profile-batch','adaptive',*map(str,c),'--profile','compact'],payload)
                if len(result)!=1:raise ValueError('unexpected output')
                workloads[w][key(c)]=dict(record=result[0],summary=validate(result[0],c,inventories[w][key(c)]))
            print('completed',width,w,flush=True)
        variants[width]=dict(bundle_sha256=pins[bundle],workloads=workloads)
    if verify(ROOT)!=verified or any(sha(p.read_bytes())!=d for p,d in pins.items()) or any(p.read_bytes()!=v for p,v in zip(paths,raws)):raise ValueError('source drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,train_only=True,prior_development_exposure=True,build='debug',profile='compact',
                policy=POLICY,prior_report_sha256=sha(raws[0]),quantization_report_sha256=sha(raws[1]),parity_report_sha256=sha(raws[2]),partition_sha256=pins[source],
                binary_sha256=pins[binary],script_sha256=pins[Path(__file__)],sample_indices=SAMPLE,workloads=WORKLOADS,configurations=CONFIGS,row_costs=costs,chunk_inventory=inventories,variants=variants,
                scope='debug branch conformance only; deterministic train sample; three within-batch orders; scalar parity checked by executable; not release performance')


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for n in ('binary','parity','out','verify-report'):parser.add_argument('--'+n,type=Path)
    args=parser.parse_args();audit=ROOT/'data/audit/v9/v9.9.3'
    pins=[(audit/n).read_bytes() for n in NAMES[:2]]
    if args.verify_report:
        if any(x is not None for x in (args.binary,args.out,args.parity)):parser.error('verification requires only --verify-report')
        print(json.dumps(verify_report(args.verify_report.read_bytes(),*pins,(audit/NAMES[2]).read_bytes())));raise SystemExit(0)
    if any(x is None for x in (args.binary,args.parity,args.out)) or args.out.exists():parser.error('binary, parity and new output required')
    r=run(args.binary,args.parity);raw=(json.dumps(r,sort_keys=True,indent=2,allow_nan=False)+'\n').encode('utf8');print(json.dumps(verify_report(raw,*pins,args.parity.read_bytes())))
    with args.out.open('xb') as f:f.write(raw)
