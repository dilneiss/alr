"""Measure bounded concurrent inference on unchanged research bundles.

The benchmark shares one immutable model in a process. RSS is sampled for
the full benchmark process, including input, executable and worker buffers.
No protected evaluation data, retraining, selection or promotion.
"""
import argparse
import json
import os
import platform
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_rust_bundle import prediction_error, replay, validate_benchmark
from v9_9_3_assin2_fresh_baselines import labels
from v9_9_3_assin2_selective_fusion import summarize
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify

WORKERS = (1, 2, 4, 8, 16)
ROUNDS = 3
SAMPLE_INTERVAL_SECONDS = .005


def validate_parallel(records, rows, workers):
    result = validate_benchmark(records, rows)
    counts = result.get('worker_counts')
    expected = [len(range(i, rows*10, workers)) for i in range(workers)]
    if (type(result.get('workers')) is not int or result['workers'] != workers
        or type(result.get('exact_predictions')) is not int or result['exact_predictions'] != rows*10
        or not isinstance(counts, list) or any(type(n) is not int for n in counts) or counts != expected):
        raise ValueError('invalid parallel work accounting')
    return result


def measured_process(args, payload):
    import psutil

    samples, peak_samples = [], []
    # File-backed standard streams avoid a pipe deadlock during sampling.
    with tempfile.TemporaryFile() as stdin, tempfile.TemporaryFile() as stdout, tempfile.TemporaryFile() as stderr:
        stdin.write(payload.encode('utf8')); stdin.seek(0)
        with subprocess.Popen(args, stdin=stdin, stdout=stdout, stderr=stderr) as process:
            start = time.monotonic()
            try:
                observer = psutil.Process(process.pid)
                while process.poll() is None:
                    if time.monotonic()-start > 180:
                        raise TimeoutError('benchmark process exceeded time limit')
                    try:
                        info = observer.memory_info()
                        if info.rss > 0:
                            samples.append(info.rss)
                        peak = getattr(info, 'peak_wset', None)
                        if peak is not None and peak > 0:
                            peak_samples.append(peak)
                    except (psutil.NoSuchProcess, psutil.ZombieProcess):
                        break
                    time.sleep(SAMPLE_INTERVAL_SECONDS)
                process.wait(timeout=5)
            except BaseException:
                process.kill(); process.wait()
                raise
            if process.returncode:
                stderr.seek(0)
                raise RuntimeError(f'benchmark failed: {stderr.read(4096).decode("utf8", errors="replace")}')
        stdout.seek(0)
        records = [json.loads(line) for line in stdout.read().splitlines()]
    if not samples:
        raise ValueError('no live RSS measurements')
    return records, dict(rss_samples=len(samples), sampled_peak_rss_bytes=max(samples),
                         sampled_windows_peak_working_set_bytes=max(peak_samples) if peak_samples else None)


def run(binary, reference):
    import psutil

    audit = ROOT/'data/audit/v9/v9.9.3'
    report_path = audit/'assin2-sparse-optimization-v1.json'
    quant_path = audit/'assin2-quantization-v1.json'
    report_bytes, quant_bytes = report_path.read_bytes(), quant_path.read_bytes()
    prior, quant = json.loads(report_bytes), json.loads(quant_bytes)
    verified = verify(ROOT)
    if quant['source_manifest_sha256'] != verified['manifest_sha256']:
        raise ValueError('development inventory identity mismatch')
    pins = {binary:sha(binary.read_bytes()), reference:sha(reference.read_bytes())}
    if pins[reference] != prior['candidate_sha256'] or pins[binary] == pins[reference]:
        raise ValueError('binary identity mismatch')
    results = {}
    for width in ('int8','int16'):
        bundle=ROOT/f'target/assin2-bundle-replay-v1/relation-{width}.alrrel'
        pins[bundle]=sha(bundle.read_bytes())
        if pins[bundle]!=prior['variants'][width]['bundle_sha256']:
            raise ValueError('bundle identity mismatch')
        args=[str(binary.resolve()),str(bundle.resolve()),pins[bundle]]
        ref=[str(reference.resolve()),str(bundle.resolve()),pins[bundle]]
        parity={}
        for role in ('calibration','validation'):
            path=ROOT/'data/datasets/dev_export'/VERSION/f'{role}.jsonl'
            data=path.read_bytes(); pins[path]=sha(data)
            if pins[path]!=quant['partition_sha256'][role]: raise ValueError('partition drift')
            rows=[json.loads(line) for line in data.splitlines() if line.strip()]
            payload=''.join(json.dumps({k:r[k] for k in ('premise','hypothesis')},ensure_ascii=True)+'\n' for r in rows)
            before,after=replay(ref,payload),replay(args,payload)
            error=prediction_error(before,after,len(rows))
            metrics=summarize(labels(rows),[r['decision'] for r in after])
            if error != 0 or metrics!=prior['variants'][width]['roles'][role]['metrics']:
                raise ValueError('frozen replay mismatch')
            parity[role]=dict(rows=len(rows),max_probability_error=error,changed_decisions=0,metrics=metrics)
        # Validation rows are used solely as a stable performance workload.
        runs={str(n):[] for n in WORKERS}
        for round_index in range(ROUNDS):
            order=WORKERS if round_index%2==0 else tuple(reversed(WORKERS))
            for workers in order:
                records,memory=measured_process(args+['--bench-threads',str(workers)],payload)
                timing=validate_parallel(records,len(rows),workers)
                runs[str(workers)].append(dict(timing=timing,memory=memory))
        medians={}
        for n, captures in runs.items():
            medians[n]={k:statistics.median(r['timing'][k] for r in captures) for k in ('p50_ns','p95_ns','p99_ns','throughput_per_second','load_ns')}
            medians[n]['max_sampled_rss_bytes']=max(r['memory']['sampled_peak_rss_bytes'] for r in captures)
            peak=[r['memory']['sampled_windows_peak_working_set_bytes'] for r in captures if r['memory']['sampled_windows_peak_working_set_bytes'] is not None]
            medians[n]['max_sampled_windows_peak_working_set_bytes']=max(peak) if peak else None
        for n,value in medians.items():
            value['speedup_vs_one_worker']=value['throughput_per_second']/medians['1']['throughput_per_second']
        results[width]=dict(bundle_sha256=pins[bundle],parity=parity,runs=runs,medians=medians)
        for workers in ('0','17','-1'):
            invalid=subprocess.run(args+['--bench-threads',workers],input='',text=True,capture_output=True,timeout=30)
            if invalid.returncode==0: raise ValueError('invalid worker count accepted')
    if verify(ROOT)!=verified or any(sha(p.read_bytes())!=d for p,d in pins.items()) or report_path.read_bytes()!=report_bytes or quant_path.read_bytes()!=quant_bytes:
        raise ValueError('source drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,
                host=platform.platform(),processor=platform.processor(),logical_cpus=os.cpu_count(),physical_cpus=psutil.cpu_count(logical=False),psutil_version=psutil.__version__,
                reference_sha256=pins[reference],binary_sha256=pins[binary],binary_bytes=binary.stat().st_size,prior_report_sha256=sha(report_bytes),script_sha256=sha(Path(__file__).read_bytes()),
                rounds=ROUNDS,workers=WORKERS,sample_interval_seconds=SAMPLE_INTERVAL_SECONDS,
                limitations=['Shared immutable model; fixed 5500 predictions per run; per-prediction timing excludes correctness comparison; wall throughput includes comparison and worker joins.', 'RSS is sampled for the whole benchmark process and may miss transient peaks; includes buffers and input, not model-only heap.', 'Local host, reused development validation; no production or scientific qualification.'],variants=results)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('binary','reference','out'): parser.add_argument('--'+name,type=Path,required=True)
    args=parser.parse_args()
    if args.out.exists(): parser.error('report exists')
    report=run(args.binary,args.reference)
    with args.out.open('x',encoding='utf8') as stream:
        json.dump(report,stream,indent=2,sort_keys=True,allow_nan=False);stream.write('\n')
    print(json.dumps({k:v['medians'] for k,v in report['variants'].items()}))
