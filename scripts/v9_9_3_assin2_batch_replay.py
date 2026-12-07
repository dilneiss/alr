"""Verify ordered bounded batch inference against the pinned scalar release."""
import argparse
import json
import subprocess
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_lookup_profiles import PROFILES
from v9_9_3_assin2_rust_bundle import prediction_error, replay
from v9_9_3_assin2_fresh_baselines import labels
from v9_9_3_assin2_selective_fusion import summarize
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify

BATCH_SIZES = (1, 16, 64, 256)
MAX_ROWS = 256
MAX_TEXT_BYTES = 1024 * 1024


def encode_batches(rows, size):
    if type(size) is not int or not 1 <= size <= MAX_ROWS:
        raise ValueError('invalid batch size')
    batches, current, used = [], [], 0
    for row in rows:
        pair = {k:row[k] for k in ('premise','hypothesis')}
        count = sum(len(s.encode('utf8')) for s in pair.values())
        if count > MAX_TEXT_BYTES:
            raise ValueError('pair exceeds batch byte budget')
        if current and (len(current) == size or used + count > MAX_TEXT_BYTES):
            batches.append(current); current = []; used = 0
        current.append(pair); used += count
    if current: batches.append(current)
    return ''.join(json.dumps(b,ensure_ascii=True)+'\n' for b in batches), [len(b) for b in batches]


def flatten_batches(records, counts):
    if len(records) != len(counts): raise ValueError('batch output inventory mismatch')
    flat = []
    for batch, count in zip(records, counts):
        if not isinstance(batch, list) or len(batch) != count or not 1 <= count <= MAX_ROWS:
            raise ValueError('batch output count mismatch')
        flat.extend(batch)
    return flat


def rejection_controls(args):
    valid={'premise':'aa','hypothesis':'aaa'}
    cases={
        'empty':[], 'too_many':[valid]*(MAX_ROWS+1),
        'invalid_second':[valid,dict(valid,premise='')],
        'oversized_text':[valid,dict(valid,premise='a'*(16*1024+1))],
        'total_text_budget':[dict(valid,premise='a'*(16*1024),hypothesis='b'*(16*1024))]*33,
        'unknown_field':[dict(valid,extra=True)],
        'unsupported_unicode':[valid,dict(valid,premise='東京')],
        'not_an_array':valid,
    }
    payloads={k:json.dumps(v,ensure_ascii=True)+'\n' for k,v in cases.items()}
    payloads['malformed_json']='[{"premise":"aa"\n'
    payloads['oversized_frame']=' '*(6*MAX_TEXT_BYTES+64*MAX_ROWS+1)+'\n'
    for name,payload in payloads.items():
        result=subprocess.run(args,input=payload,text=True,encoding='utf8',capture_output=True,timeout=30)
        if result.returncode==0 or result.stdout.strip():
            raise ValueError('invalid batch accepted or partial output: '+name)
    return sorted(payloads)


def run(binary, reference):
    audit=ROOT/'data/audit/v9/v9.9.3'
    paths=[audit/n for n in ('assin2-profile-release-v1.json','assin2-lookup-profiles-v1.json','assin2-quantization-v1.json')]
    snapshots={p:p.read_bytes() for p in paths};prior,profiles,quant=(json.loads(snapshots[p]) for p in paths)
    verified=verify(ROOT)
    if verified['manifest_sha256']!=quant['source_manifest_sha256']: raise ValueError('dataset drift')
    pins={binary:sha(binary.read_bytes()),reference:sha(reference.read_bytes())}
    if pins[reference]!=prior['binary_sha256'] or pins[binary]==pins[reference]: raise ValueError('binary mismatch')
    comparisons=0; default_comparisons=0; variants={}; rejected=0
    for width in ('int8','int16'):
        bundle=ROOT/f'target/assin2-compact-vocab-v1/relation-{width}.alrrel';pins[bundle]=sha(bundle.read_bytes())
        if pins[bundle]!=prior['variants'][width]['bundle_sha256']: raise ValueError('bundle mismatch')
        args=[str(binary.resolve()),str(bundle.resolve()),pins[bundle]]
        ref_args=[str(reference.resolve()),str(bundle.resolve()),pins[bundle]]
        result={'bundle_sha256':pins[bundle],'roles':{},'rejected_controls':{}}
        for role in ('calibration','validation'):
            path=ROOT/'data/datasets/dev_export'/VERSION/f'{role}.jsonl';raw=path.read_bytes();pins[path]=sha(raw)
            if pins[path]!=quant['partition_sha256'][role]: raise ValueError('partition drift')
            rows=[json.loads(line) for line in raw.splitlines() if line.strip()]
            payload=''.join(json.dumps({k:r[k] for k in ('premise','hypothesis')},ensure_ascii=True)+'\n' for r in rows)
            by_profile={}
            for profile in PROFILES:
                expected=replay(ref_args+['--profile',profile],payload)
                metrics=summarize(labels(rows),[r['decision'] for r in expected])
                if metrics!=profiles['variants'][width]['layouts']['compact']['roles'][role][profile]['metrics']: raise ValueError('reference metrics drift')
                batches={}
                for size in BATCH_SIZES:
                    encoded,counts=encode_batches(rows,size)
                    actual=flatten_batches(replay(args+['--batch','--profile',profile],encoded),counts)
                    error=prediction_error(expected,actual,len(rows))
                    if error!=0: raise ValueError('batch probability mismatch')
                    comparisons+=len(rows)
                    batches[str(size)]=dict(rows=len(rows),frames=len(counts),max_frame_rows=max(counts),changed_decisions=0,max_probability_error=error)
                    if profile=='compact' and size==64:
                        implicit=flatten_batches(replay(args+['--batch'],encoded),counts)
                        if prediction_error(expected,implicit,len(rows))!=0: raise ValueError('default profile mismatch')
                        default_comparisons+=len(rows)
                by_profile[profile]=dict(metrics=metrics,batches=batches)
            result['roles'][role]=by_profile
        for profile in PROFILES:
            controls=rejection_controls(args+['--batch','--profile',profile])
            rejected+=len(controls);result['rejected_controls'][profile]=controls
        variants[width]=result
    if verify(ROOT)!=verified or any(sha(p.read_bytes())!=d for p,d in pins.items()) or any(p.read_bytes()!=v for p,v in snapshots.items()): raise ValueError('source drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,debug_replay=True,
                profiles=PROFILES,batch_sizes=BATCH_SIZES,explicit_decision_comparisons=comparisons,explicit_probability_comparisons=2*comparisons,
                default_decision_comparisons=default_comparisons,rejected_controls=rejected,binary_sha256=pins[binary],reference_sha256=pins[reference],
                prior_report_sha256=sha(snapshots[paths[0]]),script_sha256=sha(Path(__file__).read_bytes()),variants=variants)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('binary','reference','out'): parser.add_argument('--'+name,type=Path,required=True)
    args=parser.parse_args()
    if args.out.exists(): parser.error('report exists')
    result=run(args.binary,args.reference)
    with args.out.open('x',encoding='utf8') as f: json.dump(result,f,indent=2,sort_keys=True,allow_nan=False);f.write('\n')
    print(json.dumps({k:result[k] for k in ('explicit_decision_comparisons','explicit_probability_comparisons','default_decision_comparisons','rejected_controls')}))
