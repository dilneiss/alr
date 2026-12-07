"""Compare sequential and parallel preparation, including actual cache admission."""
import argparse
import json
import re
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_pool_phase_profile import CONFIGS, COUNTS, key, chunk_inventory, validate_profile
from v9_9_3_assin2_rust_bundle import replay
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify
from v9_9_3_verify_paired_benchmark import strict_json

MODES = ('pool','shared','prepared')
NAMES = ('assin2-pool-phase-debug-v1.json','assin2-quantization-v1.json','assin2-batch-reuse-v1.json')


def validate(record, config, mode, chunks):
    if record.get('mode') != mode:
        raise ValueError('mode mismatch')
    canonical = dict(record,mode='shared') if mode=='prepared' else record
    return validate_profile(canonical,config,canonical['mode'],chunks)


def verify_report(raw, prior_raw):
    report,prior=map(strict_json,(raw,prior_raw))
    fields=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,
                profile='compact',configurations=[list(c) for c in CONFIGS],modes=list(MODES),prior_report_sha256=sha(prior_raw),
                partition_sha256=prior['partition_sha256'],prepare_wave_limit=32)
    for k,v in fields.items():
        if type(report.get(k)) is not type(v) or report[k]!=v:raise ValueError('invalid field: '+k)
    if report.get('build') not in ('debug','release'):raise ValueError('invalid build label')
    for k in ('binary_sha256','script_sha256'):
        if not isinstance(report.get(k),str) or not re.fullmatch(r'[0-9a-f]{64}',report[k]):raise ValueError('invalid digest')
    if report['binary_sha256']==prior['binary_sha256']:raise ValueError('stale binary')
    if report['chunk_inventory']!=prior['chunk_inventory'] or set(report['variants'])!={'int8','int16'}:raise ValueError('inventory mismatch')
    predictions=0
    for width,v in report['variants'].items():
        if v['bundle_sha256']!=prior['variants'][width]['bundle_sha256'] or set(v['runs'])!={key(c) for c in CONFIGS}:raise ValueError('bundle or configuration mismatch')
        for config in CONFIGS:
            k=key(config);runs=v['runs'][k]
            if set(runs)!=set(MODES):raise ValueError('mode inventory mismatch')
            for mode,run in runs.items():
                expected=validate(run['record'],config,mode,report['chunk_inventory'][k])
                if run['summary']!=expected or any(type(x) is not int for x in run['summary'].values()):raise ValueError('summary mismatch')
                predictions+=expected['rows']
            for a,b in zip(runs['shared']['record']['samples'],runs['prepared']['record']['samples']):
                if any(a[f]!=b[f] for f in COUNTS):raise ValueError('parallel admission differs from sequential')
    if predictions!=132000:raise ValueError('prediction inventory mismatch')
    return dict(exact_predictions=predictions,profiles=24,formal_qualification=False,report_sha256=sha(raw))


def run(binary,build):
    audit=ROOT/'data/audit/v9/v9.9.3';paths=[audit/n for n in NAMES];snapshots=[p.read_bytes() for p in paths];prior,quant,reuse=map(strict_json,snapshots)
    verified=verify(ROOT)
    if verified['manifest_sha256']!=quant['source_manifest_sha256']:raise ValueError('development inventory mismatch')
    source=ROOT/'data/datasets/dev_export'/VERSION/'validation.jsonl';raw=source.read_bytes();pins={binary:sha(binary.read_bytes()),source:sha(raw)}
    if pins[source]!=quant['partition_sha256']['validation'] or pins[source]!=reuse['roles']['validation']['partition_sha256'] or pins[source]!=prior['partition_sha256']:raise ValueError('partition mismatch')
    records=[strict_json(line) for line in raw.splitlines() if line.strip()]
    if len(records)!=550:raise ValueError('row inventory mismatch')
    rows=[(r['premise'],r['hypothesis']) for r in records]
    payload=''.join(json.dumps(dict(premise=a,hypothesis=b),ensure_ascii=True)+'\n' for a,b in rows)
    inventories={key(c):chunk_inventory(rows,*c) for c in CONFIGS};variants={}
    for width in ('int8','int16'):
        bundle=ROOT/f'target/assin2-compact-vocab-v1/relation-{width}.alrrel';pins[bundle]=sha(bundle.read_bytes())
        if pins[bundle]!=prior['variants'][width]['bundle_sha256']:raise ValueError('bundle mismatch')
        runs={}
        for index,c in enumerate(CONFIGS):
            k=key(c);runs[k]={}
            for mode in MODES[index%3:]+MODES[:index%3]:
                result=replay([str(binary.resolve()),str(bundle.resolve()),pins[bundle],'--profile-batch',mode,*map(str,c),'--profile','compact'],payload)
                if len(result)!=1:raise ValueError('profile output mismatch')
                runs[k][mode]=dict(record=result[0],summary=validate(result[0],c,mode,inventories[k]))
        variants[width]=dict(bundle_sha256=pins[bundle],runs=runs)
    if verify(ROOT)!=verified or any(sha(p.read_bytes())!=d for p,d in pins.items()) or any(p.read_bytes()!=s for p,s in zip(paths,snapshots)):raise ValueError('source drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,
                profile='compact',configurations=CONFIGS,modes=MODES,prior_report_sha256=sha(snapshots[0]),partition_sha256=pins[source],prepare_wave_limit=32,
                build=build,binary_sha256=pins[binary],script_sha256=sha(Path(__file__).read_bytes()),chunk_inventory=inventories,variants=variants,
                scope='same executable; instrumented single run per configuration; preparation includes worker dispatch, collection and deterministic admission; worker metrics cover inference only')


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary',type=Path);parser.add_argument('--build',choices=('debug','release'));parser.add_argument('--out',type=Path);parser.add_argument('--verify-report',type=Path)
    args=parser.parse_args();prior=(ROOT/'data/audit/v9/v9.9.3'/NAMES[0]).read_bytes()
    if args.verify_report:
        if any(v is not None for v in (args.binary,args.build,args.out)):parser.error('verification requires only --verify-report')
        print(json.dumps(verify_report(args.verify_report.read_bytes(),prior)));raise SystemExit(0)
    if any(v is None for v in (args.binary,args.build,args.out)) or args.out.exists():parser.error('benchmark requires binary, build label and new output path')
    report=run(args.binary,args.build);raw=(json.dumps(report,indent=2,sort_keys=True,allow_nan=False)+'\n').encode('utf8')
    print(json.dumps(verify_report(raw,prior)))
    with args.out.open('xb') as stream:stream.write(raw)
