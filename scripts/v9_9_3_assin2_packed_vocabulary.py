"""Audit packed resident vocabulary storage and exact frozen-model replay.

The debug binaries share the same model bytes. RSS is a diagnostic of the
whole process, not an allocation counter or release performance claim.
"""
import argparse
import json
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_compact_vocabulary import read_vocab, unpack_bundle
from v9_9_3_assin2_parallel_benchmark import measured_process
from v9_9_3_assin2_rust_bundle import prediction_error, replay
from v9_9_3_assin2_fresh_baselines import labels
from v9_9_3_assin2_selective_fusion import summarize
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify


def check_storage(records, groups):
    if len(records) != 1 or not isinstance(records[0], list) or len(records[0]) != 2:
        raise ValueError('invalid storage inventory')
    result = []
    for record, terms in zip(records[0], groups):
        n = len(terms)
        size = sum(len(t) for t, _ in terms)
        expected = dict(terms=n, term_bytes=size, offset_bytes=4*(n+1),
                        idf_index_bytes=2*n, idf_table_bytes=8*len({idf for _,idf in terms}),
                        slot_bytes=2*(1 << (2*n-1).bit_length()))
        # Reference executable and candidate are built on the same 64-bit host.
        expected['previous_payload_lower_bound'] = size+40*n
        if record != expected or any(type(v) is not int for v in record.values()):
            raise ValueError('resident array size mismatch')
        total = sum(expected[k] for k in ('term_bytes','offset_bytes','idf_index_bytes','idf_table_bytes','slot_bytes'))
        result.append(dict(**expected, packed_payload_bytes=total))
    return result


def run(baseline, candidate):
    audit=ROOT/'data/audit/v9/v9.9.3'; report_path=audit/'assin2-compact-vocab-v1.json';quant_path=audit/'assin2-quantization-v1.json'
    raw_report,raw_quant=report_path.read_bytes(),quant_path.read_bytes();prior,quant=json.loads(raw_report),json.loads(raw_quant)
    verified=verify(ROOT)
    if verified['manifest_sha256']!=quant['source_manifest_sha256']: raise ValueError('dataset drift')
    pins={baseline:sha(baseline.read_bytes()),candidate:sha(candidate.read_bytes())}
    if pins[baseline]!=prior['binary_sha256'] or pins[baseline]==pins[candidate]: raise ValueError('binary identity mismatch')
    variants={};storage=None
    for width in ('int8','int16'):
        paths={'original':ROOT/f'target/assin2-bundle-replay-v1/relation-{width}.alrrel','compact':ROOT/f'target/assin2-compact-vocab-v1/relation-{width}.alrrel'}
        commands={}
        for layout,path in paths.items():
            pins[path]=sha(path.read_bytes())
            if pins[path]!=prior['variants'][width][layout+'_sha256']: raise ValueError('bundle identity mismatch')
            commands[layout]=[str(candidate.resolve()),str(path.resolve()),pins[path]]
        groups=read_vocab(unpack_bundle(paths['compact'].read_bytes())[2],True)
        for layout,args in commands.items():
            measured=check_storage(replay(args+['--vocab-storage'],''),groups)
            if storage is not None and measured!=storage: raise ValueError('storage differs across layouts or widths')
            storage=measured
        reference=[str(baseline.resolve()),str(paths['compact'].resolve()),pins[paths['compact']]]
        result={'roles':{}}
        for role in ('calibration','validation'):
            path=ROOT/'data/datasets/dev_export'/VERSION/f'{role}.jsonl';data=path.read_bytes();pins[path]=sha(data)
            if pins[path]!=quant['partition_sha256'][role]: raise ValueError('partition mismatch')
            rows=[json.loads(line) for line in data.splitlines() if line.strip()]
            payload=''.join(json.dumps({k:r[k] for k in ('premise','hypothesis')},ensure_ascii=True)+'\n' for r in rows)
            expected=replay(reference,payload)
            for layout,args in commands.items():
                actual=replay(args,payload);error=prediction_error(expected,actual,len(rows));metrics=summarize(labels(rows),[r['decision'] for r in actual])
                if error!=0 or metrics!=prior['variants'][width]['roles'][role]['metrics']: raise ValueError('frozen replay mismatch')
                result['roles'].setdefault(role,{})[layout]=dict(rows=len(rows),max_probability_error=error,changed_decisions=0,metrics=metrics)
            if role=='validation':
                # Measure the same 550-row replay with sampled live RSS; no timing comparison.
                captures={k:[] for k in ('baseline','candidate')}
                for i in range(3):
                    for version in (('baseline','candidate') if i%2==0 else ('candidate','baseline')):
                        args=reference if version=='baseline' else commands['compact']
                        actual,memory=measured_process(args,payload)
                        if prediction_error(expected,actual,len(rows))!=0: raise ValueError('sampled replay mismatch')
                        captures[version].append(memory)
                result['rss_samples']=captures
                result['max_sampled_rss_bytes']={k:max(m['sampled_peak_rss_bytes'] for m in values) for k,values in captures.items()}
        variants[width]=result
    if verify(ROOT)!=verified or any(sha(p.read_bytes())!=d for p,d in pins.items()) or report_path.read_bytes()!=raw_report or quant_path.read_bytes()!=raw_quant: raise ValueError('source drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,debug_replay=True,
                prior_report_sha256=sha(raw_report),baseline_sha256=pins[baseline],candidate_sha256=pins[candidate],script_sha256=sha(Path(__file__).read_bytes()),
                storage=storage,packed_payload_bytes=sum(v['packed_payload_bytes'] for v in storage),previous_payload_lower_bound=sum(v['previous_payload_lower_bound'] for v in storage),
                rss_scope='three paired 550-row debug replays per width, sampled whole-process RSS, no release latency or allocator claim',variants=variants)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('baseline','candidate','out'): parser.add_argument('--'+name,type=Path,required=True)
    args=parser.parse_args()
    if args.out.exists(): parser.error('report exists')
    report=run(args.baseline,args.candidate)
    with args.out.open('x',encoding='utf8') as stream:json.dump(report,stream,indent=2,sort_keys=True,allow_nan=False);stream.write('\n')
    print(json.dumps({k:report[k] for k in ('storage','packed_payload_bytes','previous_payload_lower_bound')}))
    print(json.dumps({k:v['max_sampled_rss_bytes'] for k,v in report['variants'].items()}))
