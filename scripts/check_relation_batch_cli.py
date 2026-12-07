"""Exercise research batch CLI using a synthetic model, with no private assets."""
import argparse
import hashlib
import json
import math
import struct
import subprocess
import tempfile
from pathlib import Path


def fixture(bits):
    def head(n):
        weights = [0]*n
        weights[0] = 2
        if n > 13:
            weights[13] = 3
            weights[14] = -2
        return b'ALRQCF01'+struct.pack('<IIIdf',bits,n,256,0.,1.)+struct.pack('<'+('b' if bits==8 else 'h')*n,*weights)
    vocab = b'ALRTFI01'+b''.join(struct.pack('<IHd',1,len(t),1.)+t for t in (b'aa',b'aaa'))
    config = json.dumps(dict(scaler=dict(mean=[0.]*13,scale=[1.]*13),policy=dict(weight=1.,guard=0.,positive=.9,negative=.9))).encode()
    sections = (head(13),head(23),vocab,config)
    return b'ALRREL01'+b''.join(struct.pack('<I',len(p))+hashlib.sha256(p).digest() for p in sections)+b''.join(sections)


def replay(args,payload):
    result=subprocess.run(args,input=payload,text=True,encoding='utf8',capture_output=True,timeout=30,check=True)
    return [json.loads(line) for line in result.stdout.splitlines()]


def run(binary):
    pairs=[dict(premise=a,hypothesis=b) for a,b in [('aa','aa'),('aa','zz'),('aa aa','aaa'),('aaa','aa aa'),('ação','aa'),('aa','ação')]]
    payload=''.join(json.dumps(row)+'\n' for row in pairs)
    batches=json.dumps(pairs[:4])+'\n'+json.dumps(pairs[4:])+'\n'
    cases=0
    with tempfile.TemporaryDirectory() as temp:
        for bits in (8,16):
            raw=fixture(bits); bundle=Path(temp)/f'fixture-{bits}.alrrel';bundle.write_bytes(raw)
            args=[str(binary.resolve()),str(bundle),hashlib.sha256(raw).hexdigest()]
            for profile in ('compact','short-hash','performance'):
                suffix=['--profile',profile]
                expected=replay(args+suffix,payload)
                if len(expected)!=len(pairs) or len({r['lexical_probability'] for r in expected})<2:
                    raise ValueError('invalid synthetic scalar reference')
                for mode in ('--batch-pool','--batch-shared','--batch-prepared','--batch-balanced','--batch-adaptive'):
                    actual=replay(args+[mode,'4']+suffix,batches)
                    if [len(batch) for batch in actual]!=[4,2] or [r for batch in actual for r in batch]!=expected:
                        raise ValueError('ordered batch CLI parity failure')
                    cases+=1
                for mode in ('pool','shared','prepared','balanced','adaptive'):
                    result=replay(args+['--bench-batch',mode,'4','4']+suffix,payload)
                    if len(result)!=1: raise ValueError('benchmark output inventory mismatch')
                    r=result[0]
                    fields=dict(mode=mode,batch_size=4,workers=4,rows=6,iterations=60,batches=20,exact_predictions=60)
                    if any(type(r.get(k)) is not type(v) or r[k]!=v for k,v in fields.items()): raise ValueError('benchmark inventory mismatch')
                    if not 0<r['batch_p50_ns']<=r['batch_p95_ns']<=r['batch_p99_ns']<=r['elapsed_ns'] or not math.isclose(r['throughput_per_second'],60e9/r['elapsed_ns'],rel_tol=1e-12):
                        raise ValueError('benchmark timing mismatch')
                    cases+=1
                    profiled=replay(args+['--profile-batch',mode,'4','4']+suffix,payload)
                    if len(profiled)!=1 or profiled[0]['exact_predictions']!=60 or len(profiled[0]['samples'])!=20:
                        raise ValueError('profile output inventory mismatch')
                    for i,sample in enumerate(profiled[0]['samples']):
                        n=4 if i%2==0 else 2
                        if sample['rows']!=n or sample['active_workers']!=n or sample['worker_compute_max_ns']>sample['total_ns']:
                            raise ValueError('profile chunk mismatch')
                        phases=('validate_ns','cache_count_ns','cache_prepare_ns','dispatch_ns','collect_ns','assemble_ns')
                        if sum(sample[k] for k in phases)>sample['total_ns']:
                            raise ValueError('profile phase mismatch')
                        # First chunk repeats aa, aa aa, and aaa; second repeats aa and ação.
                        expected_entries=3 if i%2==0 else 2
                        if sample['cache_entries']!=(expected_entries if mode in ('shared','prepared') else 0):
                            raise ValueError('profile cache admission mismatch')
                        if mode=='adaptive':
                            if sample.get('adaptive_balanced') is not False:raise ValueError('small batch must use contiguous scheduling')
                        elif 'adaptive_balanced' in sample:raise ValueError('legacy metrics schema changed')
                    cases+=1
                invalid=subprocess.run(args+['--batch-shared','4']+suffix,input=json.dumps([pairs[0],dict(premise='',hypothesis='')])+'\n',text=True,encoding='utf8',capture_output=True,timeout=30)
                if invalid.returncode==0 or invalid.stdout.strip():raise ValueError('invalid frame emitted results')
                cases+=1
    if cases!=96:raise ValueError('incomplete synthetic test inventory')
    print(f'OK: {cases} synthetic batch CLI checks across both widths and all profiles')


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary',type=Path,required=True)
    run(parser.parse_args().binary)
