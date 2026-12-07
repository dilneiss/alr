"""Count exact raw-text reuse opportunities without retaining or exporting text."""
import argparse
import json
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify
from v9_9_3_verify_paired_benchmark import strict_json


def inventory(pairs):
    if not pairs or any(not isinstance(a,str) or not isinstance(b,str) for a,b in pairs):
        raise ValueError('invalid text inventory')
    occurrences = 2*len(pairs)
    unique = len({text for pair in pairs for text in pair})
    result = dict(rows=len(pairs), unique_pairs=len(set(pairs)), text_occurrences=occurrences,
                  unique_raw_texts=unique, full_partition_repeat_occurrences=occurrences-unique,
                  batch_sizes={})
    for size in (64,256):
        batches = [pairs[i:i+size] for i in range(0,len(pairs),size)]
        shared = sum(2*len(b)-len({t for pair in b for t in pair}) for b in batches)
        by_worker = {}
        for workers in (4,16):
            local = premise = hypothesis = 0
            for batch in batches:
                step=(len(batch)+workers-1)//workers
                for i in range(0,len(batch),step):
                    chunk=batch[i:i+step]
                    local+=2*len(chunk)-len({t for pair in chunk for t in pair})
                    premise+=len(chunk)-len({a for a,b in chunk})
                    hypothesis+=len(chunk)-len({b for a,b in chunk})
            if not 0 <= premise+hypothesis <= local <= shared <= occurrences-unique:
                raise ValueError('reuse count inconsistency')
            by_worker[str(workers)] = dict(worker_local_repeat_occurrences=local,premise_repeat_occurrences=premise,
                                          hypothesis_repeat_occurrences=hypothesis,cross_worker_additional_repeat_occurrences=shared-local)
        result['batch_sizes'][str(size)] = dict(batch_shared_repeat_occurrences=shared,workers=by_worker)
    return result


def run():
    pin_path=ROOT/'data/audit/v9/v9.9.3/assin2-quantization-v1.json';pin_raw=pin_path.read_bytes();pin=strict_json(pin_raw)
    verified=verify(ROOT)
    if verified['manifest_sha256']!=pin['source_manifest_sha256']: raise ValueError('development inventory drift')
    roles={}; pins={}
    for role in ('calibration','validation'):
        path=ROOT/'data/datasets/dev_export'/VERSION/f'{role}.jsonl';raw=path.read_bytes();pins[path]=sha(raw)
        if pins[path]!=pin['partition_sha256'][role]: raise ValueError('partition drift')
        records=[strict_json(line) for line in raw.splitlines() if line.strip()]
        pairs=[(r['premise'],r['hypothesis']) for r in records]
        roles[role]=dict(partition_sha256=pins[path],**inventory(pairs))
    if verify(ROOT)!=verified or pin_path.read_bytes()!=pin_raw or any(sha(p.read_bytes())!=d for p,d in pins.items()):
        raise ValueError('source drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,
                runtime_artifact=False,reused_validation=True,prior_report_sha256=sha(pin_raw),
                script_sha256=sha(Path(__file__).read_bytes()),scope='exact raw-text occurrences only; cold cache within each batch or contiguous worker chunk; no timing or achieved cache hit claim',roles=roles)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--out',type=Path,required=True)
    args=parser.parse_args()
    if args.out.exists(): parser.error('report exists')
    result=run();raw=(json.dumps(result,indent=2,sort_keys=True,allow_nan=False)+'\n').encode('utf8')
    with args.out.open('xb') as stream:stream.write(raw)
    print(json.dumps(result,sort_keys=True))
