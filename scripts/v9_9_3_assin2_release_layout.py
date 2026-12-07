"""Compare original and front-coded bundles with one pinned release executable."""
import argparse
import json
import statistics
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_compact_vocabulary import read_vocab, unpack_bundle
from v9_9_3_assin2_packed_vocabulary import check_storage
from v9_9_3_assin2_parallel_benchmark import measured_process, validate_parallel
from v9_9_3_assin2_rust_bundle import prediction_error, replay
from v9_9_3_assin2_fresh_baselines import labels
from v9_9_3_assin2_selective_fusion import summarize
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify


def run(binary):
    audit = ROOT/'data/audit/v9/v9.9.3'
    compact_path = audit/'assin2-compact-vocab-v1.json'
    release_path = audit/'assin2-packed-release-v1.json'
    quant_path = audit/'assin2-quantization-v1.json'
    snapshots = {p:p.read_bytes() for p in (compact_path,release_path,quant_path)}
    compact, release, quant = (json.loads(snapshots[p]) for p in (compact_path,release_path,quant_path))
    verified = verify(ROOT)
    if verified['manifest_sha256'] != quant['source_manifest_sha256']:
        raise ValueError('dataset identity mismatch')
    pins = {binary:sha(binary.read_bytes())}
    if pins[binary] != release['candidate_sha256']:
        raise ValueError('release executable identity mismatch')
    variants = {}
    for width in ('int8','int16'):
        paths = {'original':ROOT/f'target/assin2-bundle-replay-v1/relation-{width}.alrrel',
                 'compact':ROOT/f'target/assin2-compact-vocab-v1/relation-{width}.alrrel'}
        commands = {}; parts = {}
        for layout,path in paths.items():
            data = path.read_bytes(); pins[path] = sha(data)
            if pins[path] != compact['variants'][width][layout+'_sha256']:
                raise ValueError('bundle identity mismatch')
            parts[layout] = unpack_bundle(data)
            commands[layout] = [str(binary.resolve()),str(path.resolve()),pins[path]]
        if pins[paths['original']] != release['variants'][width]['bundle_sha256']:
            raise ValueError('release bundle mismatch')
        groups = read_vocab(parts['original'][2])
        if groups != read_vocab(parts['compact'][2],True) or any(parts['original'][i]!=parts['compact'][i] for i in (0,1,3)):
            raise ValueError('non-equivalent bundle layouts')
        storage = [check_storage(replay(args+['--vocab-storage'],''),groups) for args in commands.values()]
        if storage[0] != storage[1]: raise ValueError('resident storage mismatch')
        roles = {}
        for role in ('calibration','validation'):
            path = ROOT/'data/datasets/dev_export'/VERSION/f'{role}.jsonl'
            raw = path.read_bytes(); pins[path] = sha(raw)
            if pins[path] != quant['partition_sha256'][role]: raise ValueError('partition mismatch')
            rows = [json.loads(line) for line in raw.splitlines() if line.strip()]
            payload = ''.join(json.dumps({k:r[k] for k in ('premise','hypothesis')},ensure_ascii=True)+'\n' for r in rows)
            before,after = (replay(commands[k],payload) for k in ('original','compact'))
            error = prediction_error(before,after,len(rows))
            metrics = summarize(labels(rows),[r['decision'] for r in after])
            if error != 0 or metrics != release['variants'][width]['parity'][role]['metrics']:
                raise ValueError('layout parity mismatch')
            roles[role] = dict(rows=len(rows),changed_decisions=0,max_probability_error=error,metrics=metrics)
        # Only one worker: isolate loading and verify that the loaded model
        # remains equivalent. Randomized hash layouts vary between processes.
        runs = {k:[] for k in commands}
        for i in range(5):
            for k in (('original','compact') if i%2==0 else ('compact','original')):
                records,memory = measured_process(commands[k]+['--bench-threads','1'],payload)
                timing = validate_parallel(records,len(rows),1)
                runs[k].append(dict(timing=timing,memory=memory))
        medians = {k:{**{field:statistics.median(r['timing'][field] for r in captures) for field in ('load_ns','p50_ns','p95_ns','p99_ns','throughput_per_second')},
                       'max_sampled_rss_bytes':max(r['memory']['sampled_peak_rss_bytes'] for r in captures)} for k,captures in runs.items()}
        variants[width] = dict(bundle_sha256={k:pins[p] for k,p in paths.items()},bundle_bytes={k:p.stat().st_size for k,p in paths.items()},
                               storage=storage[0],roles=roles,runs=runs,medians=medians)
    if verify(ROOT)!=verified or any(sha(p.read_bytes())!=d for p,d in pins.items()) or any(p.read_bytes()!=v for p,v in snapshots.items()):
        raise ValueError('source drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,
                binary_sha256=pins[binary],script_sha256=sha(Path(__file__).read_bytes()),prior_release_sha256=sha(snapshots[release_path]),
                compact_report_sha256=sha(snapshots[compact_path]),rounds=5,workers=1,
                scope='same pinned release binary, alternating layout order; load includes reading and validating bundle; warm OS cache; sampled process RSS',variants=variants)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary',type=Path,required=True)
    parser.add_argument('--out',type=Path,required=True)
    args=parser.parse_args()
    if args.out.exists(): parser.error('report exists')
    report=run(args.binary)
    with args.out.open('x',encoding='utf8') as stream:
        json.dump(report,stream,indent=2,sort_keys=True,allow_nan=False);stream.write('\n')
    print(json.dumps({k:v['medians'] for k,v in report['variants'].items()}))
