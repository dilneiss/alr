"""Exact development replay for explicit lookup profiles, with frozen assets."""
import argparse
import json
import struct
import subprocess
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_compact_vocabulary import read_vocab, unpack_bundle
from v9_9_3_assin2_packed_vocabulary import check_storage
from v9_9_3_assin2_rust_bundle import prediction_error, replay
from v9_9_3_assin2_fresh_baselines import labels
from v9_9_3_assin2_selective_fusion import summarize
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify

PROFILES = ('compact', 'short-hash', 'performance')


def check_profile_storage(records, groups, profile):
    if profile in ('compact','short-hash'):
        return check_storage(records,groups)
    if profile != 'performance' or struct.calcsize('P') != 8:
        raise ValueError('unsupported storage audit profile or host')
    expected = []
    for entries in groups:
        n = len(entries); size = sum(len(t) for t,_ in entries); lower = size + 40*n
        expected.append(dict(terms=n,term_bytes=size,offset_bytes=0,idf_index_bytes=0,idf_table_bytes=0,slot_bytes=0,
                             previous_payload_lower_bound=lower,hashmap_payload_lower_bound=lower))
    if records != [expected] or any(type(v) is not int for row in records[0] for v in row.values()):
        raise ValueError('performance profile storage mismatch')
    return expected


def run(binary, reference):
    audit = ROOT/'data/audit/v9/v9.9.3'
    paths = [audit/n for n in ('assin2-short-hash-v1.json','assin2-compact-vocab-v1.json','assin2-quantization-v1.json')]
    snapshots = {p:p.read_bytes() for p in paths}
    prior, compact, quant = (json.loads(snapshots[p]) for p in paths)
    verified = verify(ROOT)
    if verified['manifest_sha256'] != quant['source_manifest_sha256']:
        raise ValueError('development inventory drift')
    pins = {binary:sha(binary.read_bytes()),reference:sha(reference.read_bytes())}
    if pins[reference] != prior['candidate_sha256'] or pins[binary] == pins[reference]:
        raise ValueError('binary identity mismatch')
    variants = {}; comparisons = 0
    for width in ('int8','int16'):
        bundles = {'original':ROOT/f'target/assin2-bundle-replay-v1/relation-{width}.alrrel',
                   'compact':ROOT/f'target/assin2-compact-vocab-v1/relation-{width}.alrrel'}
        layouts = {}; storage = {}
        for layout,path in bundles.items():
            raw = path.read_bytes(); pins[path] = sha(raw)
            if pins[path] != compact['variants'][width][layout+'_sha256']:
                raise ValueError('bundle identity mismatch')
            groups = read_vocab(unpack_bundle(raw)[2],layout=='compact')
            base = [str(binary.resolve()),str(path.resolve()),pins[path]]
            for profile in PROFILES:
                stats = check_profile_storage(replay(base+['--vocab-storage','--profile',profile],''),groups,profile)
                if profile in storage and stats != storage[profile]:
                    raise ValueError('layout storage drift')
                storage[profile] = stats
            roles = {}
            for role in ('calibration','validation'):
                source = ROOT/'data/datasets/dev_export'/VERSION/f'{role}.jsonl'
                data = source.read_bytes(); pins[source] = sha(data)
                if pins[source] != quant['partition_sha256'][role]: raise ValueError('partition drift')
                rows = [json.loads(line) for line in data.splitlines() if line.strip()]
                payload = ''.join(json.dumps({k:r[k] for k in ('premise','hypothesis')},ensure_ascii=True)+'\n' for r in rows)
                ref = replay([str(reference.resolve()),str(path.resolve()),pins[path]],payload)
                for profile in PROFILES:
                    actual = replay(base+['--profile',profile],payload)
                    error = prediction_error(ref,actual,len(rows));metrics = summarize(labels(rows),[r['decision'] for r in actual])
                    if error != 0 or metrics != prior['variants'][width]['parity'][role]['metrics']:
                        raise ValueError('profile parity failure')
                    comparisons += len(rows)
                    roles.setdefault(role,{})[profile] = dict(rows=len(rows),changed_decisions=0,max_probability_error=error,metrics=metrics)
                if prediction_error(ref,replay(base,payload),len(rows))!=0: raise ValueError('implicit default parity failure')
            invalid = subprocess.run(base+['--profile','invalid'],input='',text=True,capture_output=True,timeout=30)
            if invalid.returncode == 0: raise ValueError('unknown profile accepted')
            layouts[layout] = dict(bundle_sha256=pins[path],roles=roles)
        variants[width] = dict(layouts=layouts,storage=storage)
    if verify(ROOT)!=verified or any(sha(p.read_bytes())!=d for p,d in pins.items()) or any(p.read_bytes()!=v for p,v in snapshots.items()):
        raise ValueError('input drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,debug_replay=True,
                profiles=PROFILES,default_profile='compact',explicit_decision_comparisons=comparisons,explicit_probability_comparisons=2*comparisons,
                binary_sha256=pins[binary],reference_sha256=pins[reference],prior_report_sha256=sha(snapshots[paths[0]]),script_sha256=sha(Path(__file__).read_bytes()),variants=variants)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('binary','reference','out'): parser.add_argument('--'+name,type=Path,required=True)
    args=parser.parse_args()
    if args.out.exists(): parser.error('report exists')
    report=run(args.binary,args.reference)
    with args.out.open('x',encoding='utf8') as f:
        json.dump(report,f,indent=2,sort_keys=True,allow_nan=False);f.write('\n')
    print(json.dumps({k:report[k] for k in ('explicit_decision_comparisons','explicit_probability_comparisons','default_profile')}))
