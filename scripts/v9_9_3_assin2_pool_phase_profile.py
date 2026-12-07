"""Profile opt-in pool phases and admitted text reuse on pinned development rows."""
import argparse
from collections import Counter
import json
import platform
import re
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_rust_bundle import replay
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify
from v9_9_3_verify_paired_benchmark import strict_json

CONFIGS = ((64,4),(64,16),(256,4),(256,16))
MODES = ('pool','shared')
PHASES = ('validate_ns','cache_count_ns','cache_prepare_ns','dispatch_ns','collect_ns','assemble_ns')
COUNTS = ('cache_candidates','cache_entries','cached_occurrences','cache_payload_bytes')
TIMES = PHASES + ('worker_compute_sum_ns','worker_compute_max_ns','total_ns')
NAMES = ('assin2-shared-batch-release-v1.json','assin2-quantization-v1.json','assin2-batch-reuse-v1.json')


def chunk_inventory(rows, size, workers):
    result=[]
    for start in range(0,len(rows),size):
        chunk=rows[start:start+size]; n=len(chunk)
        counts=Counter(t for pair in chunk for t in pair if len(t.encode('utf8'))<=2048)
        repeated=[count for count in counts.values() if count>=2]
        step=(n+workers-1)//workers
        result.append(dict(rows=n,active_workers=(n+step-1)//step,eligible_repeated_texts=len(repeated),eligible_occurrences=sum(repeated)))
    return result


def validate_profile(record, config, mode, inventory):
    size,workers=config; rows=sum(c['rows'] for c in inventory)
    fields=dict(mode=mode,batch_size=size,workers=workers,rows=rows,exact_predictions=rows*10)
    if any(type(record.get(k)) is not type(v) or record[k]!=v for k,v in fields.items()): raise ValueError('profile inventory mismatch')
    if type(record.get('load_ns')) is not int or record['load_ns']<=0: raise ValueError('invalid load timing')
    if len(record['samples'])!=len(inventory)*10: raise ValueError('sample inventory mismatch')
    summary={k:0 for k in TIMES+COUNTS};summary.update(rows=0,batches=0,uncategorized_ns=0,reused_occurrences=0)
    for sample,chunk in zip(record['samples'],inventory*10):
        if set(sample)!=set(TIMES+COUNTS+('rows','active_workers')) or any(type(v) is not int or v<0 for v in sample.values()): raise ValueError('invalid sample fields')
        if sample['rows']!=chunk['rows'] or sample['active_workers']!=chunk['active_workers']: raise ValueError('chunk inventory mismatch')
        phases=sum(sample[k] for k in PHASES)
        if not 0<sample['total_ns'] or phases>sample['total_ns']: raise ValueError('caller phase mismatch')
        maximum=sample['worker_compute_max_ns'];total=sample['worker_compute_sum_ns']
        if not maximum<=sample['total_ns'] or not maximum<=total<=maximum*sample['active_workers']: raise ValueError('worker time mismatch')
        candidates,entries,occurrences,payload=(sample[k] for k in COUNTS)
        if mode=='pool':
            if any(sample[k] for k in COUNTS+('cache_count_ns','cache_prepare_ns')): raise ValueError('uncached mode reports cache work')
        else:
            if candidates!=chunk['eligible_repeated_texts'] or not 0<=entries<=candidates or not 2*entries<=occurrences<=chunk['eligible_occurrences'] or payload>1048576: raise ValueError('cache admission mismatch')
            if (entries==0)!=(payload==0) or (entries==0)!=(occurrences==0): raise ValueError('empty cache mismatch')
            if entries==candidates and occurrences!=chunk['eligible_occurrences']: raise ValueError('complete admission mismatch')
        for k in TIMES+COUNTS:summary[k]+=sample[k]
        summary['rows']+=sample['rows'];summary['batches']+=1;summary['uncategorized_ns']+=sample['total_ns']-phases
        summary['reused_occurrences']+=occurrences-entries
    return summary


def key(c):return '-'.join(map(str,c))


def verify_report(raw, prior_raw, inventory_raw):
    report,prior,reuse=map(strict_json,(raw,prior_raw,inventory_raw))
    fields=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,
                profile='compact',configurations=[list(c) for c in CONFIGS],modes=list(MODES),prior_report_sha256=sha(prior_raw),reuse_report_sha256=sha(inventory_raw),
                partition_sha256=reuse['roles']['validation']['partition_sha256'])
    for k,v in fields.items():
        if type(report.get(k)) is not type(v) or report[k]!=v:raise ValueError('invalid report field: '+k)
    if report.get('build') not in ('debug','release'):raise ValueError('invalid build label')
    for k in ('binary_sha256','script_sha256'):
        if not isinstance(report.get(k),str) or not re.fullmatch(r'[0-9a-f]{64}',report[k]):raise ValueError('invalid digest')
    if report['binary_sha256']==prior['binary_sha256']:raise ValueError('stale profile binary')
    if set(report['variants'])!={'int8','int16'} or set(report['chunk_inventory'])!={key(c) for c in CONFIGS}:raise ValueError('matrix mismatch')
    for c in CONFIGS:
        size,workers=c; chunks=report['chunk_inventory'][key(c)]
        expected_rows=[min(size,550-i) for i in range(0,550,size)]
        if [r['rows'] for r in chunks]!=expected_rows:raise ValueError('chunk row inventory mismatch')
        for chunk in chunks:
            n=chunk['rows'];step=(n+workers-1)//workers
            if set(chunk)!={'rows','active_workers','eligible_repeated_texts','eligible_occurrences'} or any(type(v) is not int for v in chunk.values()):raise ValueError('invalid chunk inventory')
            if chunk['active_workers']!=(n+step-1)//step or not 0<=2*chunk['eligible_repeated_texts']<=chunk['eligible_occurrences']<=2*n:raise ValueError('invalid eligible inventory')
            if (chunk['eligible_repeated_texts']==0)!=(chunk['eligible_occurrences']==0):raise ValueError('empty eligibility mismatch')
        # The independent raw-text diagnostic is an upper bound on eligible reuse.
        if sum(r['eligible_occurrences']-r['eligible_repeated_texts'] for r in chunks)>reuse['roles']['validation']['batch_sizes'][str(size)]['batch_shared_repeat_occurrences']:raise ValueError('eligible reuse exceeds raw reuse')
    predictions=0
    for width,v in report['variants'].items():
        if v['bundle_sha256']!=prior['variants'][width]['bundle_sha256'] or set(v['runs'])!={key(c) for c in CONFIGS}:raise ValueError('bundle or run mismatch')
        for config in CONFIGS:
            k=key(config);runs=v['runs'][k]
            if set(runs)!=set(MODES):raise ValueError('mode mismatch')
            for mode,run in runs.items():
                expected=validate_profile(run['record'],config,mode,report['chunk_inventory'][k])
                if run['summary']!=expected or any(type(x) is not int for x in run['summary'].values()):raise ValueError('summary mismatch')
                predictions+=expected['rows']
    if predictions!=88000:raise ValueError('prediction inventory mismatch')
    return dict(exact_predictions=predictions,profiles=16,formal_qualification=False,report_sha256=sha(raw))


def run(binary,build):
    audit=ROOT/'data/audit/v9/v9.9.3';paths=[audit/n for n in NAMES];snapshots=[p.read_bytes() for p in paths];prior,quant,reuse=map(strict_json,snapshots)
    verified=verify(ROOT)
    if verified['manifest_sha256']!=quant['source_manifest_sha256']:raise ValueError('development inventory mismatch')
    source=ROOT/'data/datasets/dev_export'/VERSION/'validation.jsonl';raw=source.read_bytes();pins={binary:sha(binary.read_bytes()),source:sha(raw)}
    if pins[source]!=quant['partition_sha256']['validation'] or pins[source]!=reuse['roles']['validation']['partition_sha256']:raise ValueError('partition mismatch')
    records=[strict_json(line) for line in raw.splitlines() if line.strip()]
    if len(records)!=550:raise ValueError('row inventory mismatch')
    rows=[(r['premise'],r['hypothesis']) for r in records]
    payload=''.join(json.dumps(dict(premise=a,hypothesis=b),ensure_ascii=True)+'\n' for a,b in rows)
    inventories={key(c):chunk_inventory(rows,*c) for c in CONFIGS};variants={}
    for width in ('int8','int16'):
        bundle=ROOT/f'target/assin2-compact-vocab-v1/relation-{width}.alrrel';pins[bundle]=sha(bundle.read_bytes())
        if pins[bundle]!=prior['variants'][width]['bundle_sha256']:raise ValueError('bundle mismatch')
        runs={}
        for c in CONFIGS:
            k=key(c);runs[k]={}
            for mode in MODES:
                result=replay([str(binary.resolve()),str(bundle.resolve()),pins[bundle],'--profile-batch',mode,*map(str,c),'--profile','compact'],payload)
                if len(result)!=1:raise ValueError('profile output mismatch')
                runs[k][mode]=dict(record=result[0],summary=validate_profile(result[0],c,mode,inventories[k]))
        variants[width]=dict(bundle_sha256=pins[bundle],runs=runs)
    if verify(ROOT)!=verified or any(sha(p.read_bytes())!=d for p,d in pins.items()) or any(p.read_bytes()!=s for p,s in zip(paths,snapshots)):raise ValueError('source drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,
                profile='compact',configurations=CONFIGS,modes=MODES,prior_report_sha256=sha(snapshots[0]),reuse_report_sha256=sha(snapshots[2]),partition_sha256=pins[source],
                build=build,binary_sha256=pins[binary],script_sha256=sha(Path(__file__).read_bytes()),host=platform.platform(),chunk_inventory=inventories,variants=variants,
                scope='instrumented single run per configuration; caller intervals are disjoint; worker durations overlap; cache counts are admissions, not a speedup claim')


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary',type=Path);parser.add_argument('--build',choices=('debug','release'));parser.add_argument('--out',type=Path);parser.add_argument('--verify-report',type=Path)
    args=parser.parse_args();audit=ROOT/'data/audit/v9/v9.9.3';pins=[(audit/n).read_bytes() for n in (NAMES[0],NAMES[2])]
    if args.verify_report:
        if any(v is not None for v in (args.binary,args.build,args.out)):parser.error('verification requires only --verify-report')
        print(json.dumps(verify_report(args.verify_report.read_bytes(),*pins)));raise SystemExit(0)
    if any(v is None for v in (args.binary,args.build,args.out)) or args.out.exists():parser.error('benchmark requires binary, build label and new output path')
    report=run(args.binary,args.build);raw=(json.dumps(report,indent=2,sort_keys=True,allow_nan=False)+'\n').encode('utf8')
    print(json.dumps(verify_report(raw,*pins)))
    with args.out.open('xb') as stream:stream.write(raw)
