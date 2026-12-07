#!/usr/bin/env python3
"""Paired encoder profiling; exact per-mode output digest, no fitting."""
import argparse
import json
import statistics
import tempfile
from pathlib import Path

from v9_9_3_bench_frozen_relations_c76 import BASE_SHA, capture, inventory, require, sha
from v9_9_3_build_evidence import source_snapshot


STAGES=('tokenize_ns','emb_conv_ns','bigru_ffn_ns','pool_proj_ns')


def summarize(result, process):
    rows=result['rows']; prof=result['encoder_profile']
    require(prof['encode_calls']==2*len([r for r in rows if 'excluded' not in r]),'Profile count mismatch')
    require(all(isinstance(prof[k],int) and prof[k]>=0 for k in STAGES),'Invalid stage timings')
    for row in rows:
        if 'excluded' not in row:
            require(len(row['encoding_sha256'])==2 and all(len(s)==64 for s in row['encoding_sha256']),'Invalid encoding digest')
    # Entire ordered output (every vector bit pattern, probabilities and token
    # counts); no per-row scores or hashes need be published.
    output_sha=sha(json.dumps(rows,sort_keys=True,separators=(',',':')).encode())
    total=sum(prof[k] for k in STAGES)
    require(total>0,'Empty stage profile')
    return dict(output_sha256=output_sha,profile=prof,stage_fraction={k:prof[k]/total for k in STAGES},uncached_encode_pair=result['uncached_encode_pair'],preencoded_relation=result['preencoded_relation'],immediate_repeat_pair=result['immediate_repeat_pair'],cache=result['cache'],dequant_matrix_bytes=result['dequant_matrix_bytes'],peak_working_set_bytes=process['peak_working_set_bytes'])


def compare(baseline,candidate):
    require(len(baseline)==len(candidate)>0,'Unequal sample counts')
    require(len({r['output_sha256'] for r in baseline+candidate})==1,'Encoder or relation output changed')
    for key in ('cache','dequant_matrix_bytes'):
        require(all(r[key]==baseline[0][key] for r in baseline+candidate),'Cache or matrix accounting changed')
    def med(rows,key):return statistics.median(r['uncached_encode_pair'][key] for r in rows)
    before,after=med(baseline,'p50_us'),med(candidate,'p50_us')
    return dict(bitwise_output_parity=True,baseline_p50_us=before,candidate_p50_us=after,speedup=before/after,baseline_p95_us=med(baseline,'p95_us'),candidate_p95_us=med(candidate,'p95_us'),baseline_peak_bytes=max(r['peak_working_set_bytes'] or 0 for r in baseline),candidate_peak_bytes=max(r['peak_working_set_bytes'] or 0 for r in candidate))


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('baseline','baseline-source','base','output'):p.add_argument('--'+name,type=Path,required=True)
    p.add_argument('--candidate',type=Path);p.add_argument('--rounds',type=int,default=3)
    a=p.parse_args();require(1<=a.rounds<=8 and not a.output.exists(),'Invalid rounds or output exists')
    base=a.base.resolve();require(sha(base.read_bytes())==BASE_SHA,'Wrong artifact')
    source=source_snapshot();binaries={'baseline':(a.baseline.resolve(),a.baseline_source.read_text().strip())}
    if a.candidate:binaries['candidate']=(a.candidate.resolve(),source)
    pins={k:sha(v[0].read_bytes()) for k,v in binaries.items()};rows,corpus=inventory();result={}
    with tempfile.TemporaryDirectory(prefix='alr-c77-') as folder:
        request=Path(folder)/'pairs.json';request.write_bytes(json.dumps([{k:r[k] for k in ('id','premise','hypothesis')} for r in rows],ensure_ascii=False,separators=(',',':')).encode());request_sha=sha(request.read_bytes())
        for mode in ('f32','int8'):
            samples={k:[] for k in binaries}
            for i in range(a.rounds):
                order=list(binaries) if i%2==0 else list(reversed(binaries))
                for k in order:
                    binary,src=binaries[k];raw,proc=capture(binary,base,request,mode,src,[r['id'] for r in rows]);s=summarize(raw,proc);samples[k].append(s)
                    print(mode,k,i,s['uncached_encode_pair']['p50_us'],s['stage_fraction'],flush=True)
            result[mode]={'runs':samples,'comparison':compare(samples['baseline'],samples['candidate']) if a.candidate else None}
    require(source_snapshot()==source and sha(base.read_bytes())==BASE_SHA and all(sha(v[0].read_bytes())==pins[k] for k,v in binaries.items()),'Input changed')
    _,current=inventory();require(current==corpus,'Corpus changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,training_performed=False,source_snapshot_sha256=source,base_sha256=BASE_SHA,binary_sha256=pins,binary_source={k:v[1] for k,v in binaries.items()},script_sha256=sha(Path(__file__).read_bytes()),input_sha256=request_sha,corpus_pins=corpus,rounds=a.rounds,modes=result,limitations=['Independent process per run, alternating order; optimized research profile, not release LTO or HTTP.','300 fixed development-fit pairs; no selection or holdout scored; no training.','Profiled uncached timing includes instrumentation overhead; memory is sampled process working set.','Exact parity on this host and inventory is not proof across all architectures or arbitrary inputs.'])
    with a.output.open('x',encoding='utf8') as out:json.dump(report,out,indent=2);out.write('\n')


if __name__=='__main__':main()
