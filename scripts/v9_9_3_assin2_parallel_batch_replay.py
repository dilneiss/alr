"""Check bounded parallel batches against the pinned scalar release."""
import argparse
import json
import re
import subprocess
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_batch_replay import encode_batches, flatten_batches, rejection_controls
from v9_9_3_assin2_lookup_profiles import PROFILES
from v9_9_3_assin2_rust_bundle import prediction_error, replay
from v9_9_3_assin2_fresh_baselines import labels
from v9_9_3_assin2_selective_fusion import summarize
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify
from v9_9_3_verify_paired_benchmark import strict_json

BATCH_SIZES = (1, 64, 256)
WORKERS = (1, 4, 16)


def verify_report(raw, prior_raw):
    """Reconcile the complete recorded matrix with its sequential predecessor."""
    report, prior = strict_json(raw), strict_json(prior_raw)
    expected = dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,debug_replay=True,
                    profiles=list(PROFILES),batch_sizes=list(BATCH_SIZES),workers=list(WORKERS),decision_comparisons=81810,probability_comparisons=163620,rejected_controls=78)
    for field, value in expected.items():
        if type(report.get(field)) is not type(value) or report[field]!=value: raise ValueError('invalid report field: '+field)
    for field in ('binary_sha256','reference_sha256','prior_report_sha256','script_sha256'):
        if not isinstance(report.get(field),str) or not re.fullmatch(r'[0-9a-f]{64}',report[field]): raise ValueError('invalid digest')
    if report['prior_report_sha256']!=sha(prior_raw) or report['reference_sha256']!=prior['reference_sha256'] or report['binary_sha256'] in (prior['binary_sha256'],prior['reference_sha256']):
        raise ValueError('provenance mismatch')
    if set(report['variants'])!={'int8','int16'}: raise ValueError('width inventory mismatch')
    total=controls=0
    for width,variant in report['variants'].items():
        old=prior['variants'][width]
        if variant['bundle_sha256']!=old['bundle_sha256'] or set(variant['roles'])!={'calibration','validation'} or set(variant['rejected_controls'])!=set(PROFILES):
            raise ValueError('variant inventory mismatch')
        for role,profiles in variant['roles'].items():
            if set(profiles)!=set(PROFILES): raise ValueError('profile inventory mismatch')
            for profile,record in profiles.items():
                reference=old['roles'][role][profile]
                if record['metrics']!=reference['metrics'] or set(record['runs'])!={str(n) for n in BATCH_SIZES}: raise ValueError('metric or batch inventory mismatch')
                for size,workers in record['runs'].items():
                    if set(workers)!={str(n) for n in WORKERS}: raise ValueError('worker inventory mismatch')
                    for run in workers.values():
                        if run!=reference['batches'][size] or type(run['rows']) is not int: raise ValueError('batch evidence mismatch')
                        total+=run['rows']
        for profile,observed in variant['rejected_controls'].items():
            expected_controls=sorted(old['rejected_controls'][profile]+['workers_0','workers_17','workers_-1'])
            if observed!=expected_controls: raise ValueError('rejection inventory mismatch')
            controls+=len(observed)
    if total!=report['decision_comparisons'] or controls!=report['rejected_controls']: raise ValueError('total inventory mismatch')
    return dict(decision_comparisons=total,probability_comparisons=2*total,rejected_controls=controls,formal_qualification=False)


def run(binary, reference):
    audit = ROOT/'data/audit/v9/v9.9.3'
    paths = [audit/n for n in ('assin2-batch-replay-v1.json', 'assin2-profile-release-v1.json', 'assin2-quantization-v1.json')]
    snapshots = {p:p.read_bytes() for p in paths}
    prior, release, quant = (json.loads(snapshots[p]) for p in paths)
    verified = verify(ROOT)
    if verified['manifest_sha256'] != quant['source_manifest_sha256'] or prior['prior_report_sha256'] != sha(snapshots[paths[1]]):
        raise ValueError('provenance drift')
    pins = {binary:sha(binary.read_bytes()), reference:sha(reference.read_bytes())}
    if pins[reference] != release['binary_sha256'] or pins[reference] != prior['reference_sha256'] or pins[binary] in (pins[reference],prior['binary_sha256']):
        raise ValueError('binary mismatch')
    variants = {}; comparisons = rejected = 0
    for width in ('int8','int16'):
        bundle = ROOT/f'target/assin2-compact-vocab-v1/relation-{width}.alrrel'
        pins[bundle] = sha(bundle.read_bytes())
        if pins[bundle] != release['variants'][width]['bundle_sha256'] or pins[bundle] != prior['variants'][width]['bundle_sha256']:
            raise ValueError('bundle mismatch')
        args = [str(binary.resolve()),str(bundle.resolve()),pins[bundle]]
        ref = [str(reference.resolve()),str(bundle.resolve()),pins[bundle]]
        result = dict(bundle_sha256=pins[bundle],roles={},rejected_controls={})
        for role in ('calibration','validation'):
            path = ROOT/'data/datasets/dev_export'/VERSION/f'{role}.jsonl'
            raw = path.read_bytes(); pins[path] = sha(raw)
            if pins[path] != quant['partition_sha256'][role]: raise ValueError('partition drift')
            rows = [json.loads(line) for line in raw.splitlines() if line.strip()]
            payload = ''.join(json.dumps({k:r[k] for k in ('premise','hypothesis')},ensure_ascii=True)+'\n' for r in rows)
            profiles = {}
            for profile in PROFILES:
                expected = replay(ref+['--profile',profile],payload)
                metrics = summarize(labels(rows),[r['decision'] for r in expected])
                if metrics != prior['variants'][width]['roles'][role][profile]['metrics']: raise ValueError('frozen metrics drift')
                runs = {}
                for size in BATCH_SIZES:
                    encoded, counts = encode_batches(rows,size)
                    runs[str(size)] = {}
                    for workers in WORKERS:
                        actual = flatten_batches(replay(args+['--batch-threads',str(workers),'--profile',profile],encoded),counts)
                        error = prediction_error(expected,actual,len(rows))
                        if error != 0: raise ValueError('parallel batch parity failure')
                        comparisons += len(rows)
                        runs[str(size)][str(workers)] = dict(rows=len(rows),frames=len(counts),max_frame_rows=max(counts),changed_decisions=0,max_probability_error=error)
                profiles[profile] = dict(metrics=metrics,runs=runs)
            result['roles'][role] = profiles
        for profile in PROFILES:
            controls = rejection_controls(args+['--batch-threads','16','--profile',profile])
            for workers in ('0','17','-1'):
                invalid = subprocess.run(args+['--batch-threads',workers,'--profile',profile],input='',text=True,capture_output=True,timeout=30)
                if invalid.returncode == 0 or invalid.stdout.strip(): raise ValueError('invalid worker count accepted')
                controls.append('workers_'+workers)
            result['rejected_controls'][profile] = sorted(controls)
            rejected += len(controls)
        variants[width] = result
    if verify(ROOT)!=verified or any(sha(p.read_bytes())!=d for p,d in pins.items()) or any(p.read_bytes()!=v for p,v in snapshots.items()):
        raise ValueError('source drift')
    if comparisons != 81810 or rejected != 78: raise ValueError('incomplete experiment')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,debug_replay=True,
                profiles=PROFILES,batch_sizes=BATCH_SIZES,workers=WORKERS,decision_comparisons=comparisons,probability_comparisons=2*comparisons,rejected_controls=rejected,
                binary_sha256=pins[binary],reference_sha256=pins[reference],prior_report_sha256=sha(snapshots[paths[0]]),script_sha256=sha(Path(__file__).read_bytes()),variants=variants)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('binary','reference','out'): parser.add_argument('--'+name,type=Path,required=True)
    args=parser.parse_args()
    if args.out.exists(): parser.error('report exists')
    result=run(args.binary,args.reference)
    raw=(json.dumps(result,indent=2,sort_keys=True,allow_nan=False)+'\n').encode('utf8')
    verify_report(raw,(ROOT/'data/audit/v9/v9.9.3/assin2-batch-replay-v1.json').read_bytes())
    with args.out.open('xb') as f: f.write(raw)
    print(json.dumps({k:result[k] for k in ('decision_comparisons','probability_comparisons','rejected_controls')}))
