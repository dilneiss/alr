"""Paired release benchmark of packed resident vocabulary on identical original-format bundles."""
import argparse
import json
import statistics
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_rust_bundle import prediction_error, replay
from v9_9_3_assin2_parallel_benchmark import WORKERS, ROUNDS, measured_process, validate_parallel
from v9_9_3_assin2_fresh_baselines import labels
from v9_9_3_assin2_selective_fusion import summarize
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify


def run(baseline, candidate):
    audit = ROOT/'data/audit/v9/v9.9.3'
    report = audit/'assin2-structural-scratch-v1.json'
    quant = audit/'assin2-quantization-v1.json'
    report_bytes, quant_bytes = report.read_bytes(), quant.read_bytes()
    prior, quantization = json.loads(report_bytes), json.loads(quant_bytes)
    verified = verify(ROOT)
    if quantization['source_manifest_sha256'] != verified['manifest_sha256']:
        raise ValueError('inventory mismatch')
    pins = {baseline:sha(baseline.read_bytes()), candidate:sha(candidate.read_bytes())}
    if pins[baseline] != prior['candidate_sha256'] or pins[baseline] == pins[candidate]:
        raise ValueError('binary mismatch')
    variants = {}
    for width in ('int8','int16'):
        bundle = ROOT/f'target/assin2-bundle-replay-v1/relation-{width}.alrrel'
        pins[bundle] = sha(bundle.read_bytes())
        if pins[bundle] != prior['variants'][width]['bundle_sha256']:
            raise ValueError('bundle mismatch')
        commands = {k:[str(p.resolve()),str(bundle.resolve()),pins[bundle]] for k,p in (('baseline',baseline),('candidate',candidate))}
        parity = {}
        for role in ('calibration','validation'):
            path = ROOT/'data/datasets/dev_export'/VERSION/f'{role}.jsonl'
            raw = path.read_bytes(); pins[path] = sha(raw)
            if pins[path] != quantization['partition_sha256'][role]:
                raise ValueError('partition drift')
            rows = [json.loads(line) for line in raw.splitlines() if line.strip()]
            payload = ''.join(json.dumps({k:r[k] for k in ('premise','hypothesis')},ensure_ascii=True)+'\n' for r in rows)
            before,after = (replay(commands[k],payload) for k in ('baseline','candidate'))
            error = prediction_error(before,after,len(rows))
            metrics = summarize(labels(rows),[r['decision'] for r in after])
            if error != 0 or metrics != prior['variants'][width]['parity'][role]['metrics']:
                raise ValueError('exact prediction parity failed')
            parity[role] = dict(rows=len(rows),changed_decisions=0,max_probability_error=error,metrics=metrics)
        runs = {str(n):{k:[] for k in commands} for n in WORKERS}
        for i in range(ROUNDS):
            for n in (WORKERS if i%2==0 else reversed(WORKERS)):
                for k in (('baseline','candidate') if i%2==0 else ('candidate','baseline')):
                    records,memory = measured_process(commands[k]+['--bench-threads',str(n)],payload)
                    timing = validate_parallel(records,len(rows),n)
                    runs[str(n)][k].append(dict(timing=timing,memory=memory))
        medians = {}
        for n, versions in runs.items():
            medians[n] = {}
            for k,captures in versions.items():
                m = {field:statistics.median(r['timing'][field] for r in captures) for field in ('p50_ns','p95_ns','p99_ns','throughput_per_second','load_ns')}
                m['max_sampled_rss_bytes'] = max(r['memory']['sampled_peak_rss_bytes'] for r in captures)
                medians[n][k] = m
            a,b = (medians[n][k] for k in ('baseline','candidate'))
            medians[n]['throughput_ratio'] = b['throughput_per_second']/a['throughput_per_second']
            medians[n]['p50_reduction'] = 1-b['p50_ns']/a['p50_ns']
        variants[width] = dict(bundle_sha256=pins[bundle],parity=parity,runs=runs,medians=medians)
    if verify(ROOT)!=verified or any(sha(p.read_bytes())!=d for p,d in pins.items()) or report.read_bytes()!=report_bytes or quant.read_bytes()!=quant_bytes:
        raise ValueError('input drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,
                baseline_sha256=pins[baseline],candidate_sha256=pins[candidate],candidate_bytes=candidate.stat().st_size,
                prior_report_sha256=sha(report_bytes),script_sha256=sha(Path(__file__).read_bytes()),rounds=ROUNDS,workers=WORKERS,
                benchmark_scope='paired alternating order, one model per process, 5500 predictions per run, sampled whole-process RSS; reused validation workload',variants=variants)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('baseline','candidate','out'):
        parser.add_argument('--'+name,type=Path,required=True)
    args=parser.parse_args()
    if args.out.exists(): parser.error('report exists')
    report=run(args.baseline,args.candidate)
    with args.out.open('x',encoding='utf8') as stream:
        json.dump(report,stream,indent=2,sort_keys=True,allow_nan=False);stream.write('\n')
    print(json.dumps({k:v['medians'] for k,v in report['variants'].items()}))
