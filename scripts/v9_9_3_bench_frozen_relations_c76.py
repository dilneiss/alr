#!/usr/bin/env python3
"""Read-only frozen NLI diagnosis on predeclared development-fit samples.

No tuning, training, selection/holdout scoring, or export of publisher text.
Each memory mode runs in a separate process. Raw probabilities stay local.
"""
import argparse
import collections
import hashlib
import json
import math
import platform
import subprocess
import tempfile
import time
from pathlib import Path

import psutil
from v9_9_3_build_evidence import source_snapshot
from v9_9_3_reconstruct_kit_choice import fingerprint

ROOT = Path(__file__).resolve().parents[1]
AUDIT = ROOT/'data/audit/v9/v9.9.3'
BASE_SHA = '5dd2ca84c7b233aa6578b025c9259869f7e79391ce3236106a07fc9e56e261c8'
LABELS = ('entailment','neutral','contradiction')


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def require(ok, message):
    if not ok:
        raise ValueError(message)


def read(path, pin=None):
    raw = path.read_bytes()
    require(pin is None or sha(raw) == pin, f'Changed input: {path.name}')
    return json.loads(raw), sha(raw)


def inventory():
    c64, c64_sha = read(AUDIT/'publisher-protocol-c64.json')
    protocol, protocol_sha = read(ROOT/'data/datasets/dev_export/snli/c64-publisher-protocol.json', c64['protocol_sha256'])
    snli, snli_sha = read(ROOT/'data/datasets/dev_export/snli/c61-corpus.json', c64['source_payload_sha256'])
    require(not protocol['training_approved'] and not snli['training_approved'], 'Unexpected corpus scope')
    # Only the already frozen C64 fit inventory can enter the probe.
    fit_ids = set(protocol['parts']['fit'])
    fit = [r for r in snli['parts']['fit'] if r['id'] in fit_ids]
    require([r['id'] for r in fit] == protocol['parts']['fit'] and fingerprint(fit) == protocol['partition_sha256']['fit'], 'C64 fit binding mismatch')
    groups = collections.defaultdict(list)
    for row in fit:
        groups[row['group']].append(row)
    selected = sorted(groups, key=lambda g: sha(('c76-fixed-fit:'+g).encode()))[:60]
    require(len(selected)==60, 'Insufficient SNLI groups')
    rows = []
    for group in selected:
        part = groups[group]
        require(len(part)==3 and {r['annotated_relation'] for r in part}==set(LABELS), 'Incomplete group')
        rows.extend(dict(id=r['id'],premise=r['premise'],hypothesis=r['hypothesis'],gold=r['annotated_relation'],source='snli',group=group) for r in part)
    c60,c60_sha=read(AUDIT/'natural-relation-corpus-c60.json')
    assin,assin_sha=read(ROOT/'data/datasets/dev_export/assin2/c60-relation-corpus.json',c60['local_payload_sha256'])
    require(not assin['training_approved'] and not assin['redistribution_allowed'], 'Unexpected ASSIN2 scope')
    for target in (0,1):
        part=sorted((r for r in assin['parts']['fit'] if r['entailment_target']==target),key=lambda r:sha(('c76-fixed-fit:'+r['id']).encode()))[:60]
        require(len(part)==60,'Insufficient ASSIN2 pairs')
        rows.extend(dict(id=r['id'],premise=r['premise'],hypothesis=r['hypothesis'],gold='entailment' if target else 'non_entailment',source='assin2',group=None) for r in part)
    require(len(rows)==300 and len({r['id'] for r in rows})==300,'Invalid inventory')
    return rows,dict(c64_audit=c64_sha,c64_protocol=protocol_sha,snli_payload=snli_sha,c60_audit=c60_sha,assin2_payload=assin_sha)


def capture(binary, base, request, mode, source, ids):
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        started=time.perf_counter()
        proc=subprocess.Popen([str(binary),str(base),str(request),mode],stdout=out,stderr=err)
        peak=None
        try:
            watch=psutil.Process(proc.pid)
            while proc.poll() is None:
                if time.perf_counter()-started>300: raise TimeoutError('Probe timeout')
                try:
                    m=watch.memory_info();peak=max(peak or 0,getattr(m,'peak_wset',m.rss))
                except psutil.NoSuchProcess: break
                time.sleep(.005)
            proc.wait(timeout=5)
        finally:
            if proc.poll() is None: proc.kill();proc.wait()
        if proc.returncode:
            err.seek(0);raise RuntimeError(err.read()[-1500:].decode(errors='replace'))
        out.seek(0);raw=out.read();result=json.loads(raw)
    require(result['source_snapshot']==source and result['candidate_sha256']==BASE_SHA and result['inventory_sha256']==sha(request.read_bytes()) and result['mode']==mode,'Probe binding mismatch')
    require(result['research_only'] and not result['formal_qualification'] and not result['action_authorized'] and tuple(result['label_order'])==LABELS,'Invalid scope or label order')
    require([r['id'] for r in result['rows']]==ids,'Probe inventory mismatch')
    for r in result['rows']:
        if 'excluded' in r: require(r['excluded']=='empty_or_over_budget','Invalid exclusion');continue
        for k in ('probs','legacy'):
            v=r[k];require(len(v)==3 and all(math.isfinite(x) and 0<=x<=1 for x in v) and abs(sum(v)-1)<1e-5,'Invalid probability vector')
    return result,dict(wall_ms=(time.perf_counter()-started)*1000,peak_working_set_bytes=peak,response_sha256=sha(raw))


def predicted(probs):
    return LABELS[max(range(3),key=probs.__getitem__)]


def metrics(rows, observations, branch):
    summary={}
    for source in ('snli','assin2'):
        pairs=[(r,p) for r,p in zip(rows,observations) if r['source']==source]
        labels=LABELS if source=='snli' else ('entailment','non_entailment')
        matrix={g:{p:0 for p in (*labels,'excluded')} for g in labels}
        group_correct=collections.defaultdict(list)
        for row,ob in pairs:
            pred='excluded' if 'excluded' in ob else predicted(ob[branch])
            if source=='assin2' and pred in ('neutral','contradiction'): pred='non_entailment'
            matrix[row['gold']][pred]+=1
            if row['group'] is not None: group_correct[row['group']].append(pred==row['gold'])
        summary[source]=dict(rows=len(pairs),correct=sum(matrix[g][g] for g in labels),excluded=sum(matrix[g]['excluded'] for g in labels),confusion=matrix,complete_groups=sum(len(v)==3 and all(v) for v in group_correct.values()),total_groups=len(group_correct))
    return summary


def parity(a,b):
    max_diff=0.; flips=0; usable=0; excluded=0
    for x,y in zip(a,b):
        require(x['id']==y['id'] and x.get('excluded')==y.get('excluded'),'Mode inventory differs')
        if 'excluded' in x: excluded+=1;continue
        usable+=1
        for k in ('probs','legacy'):
            max_diff=max(max_diff,max(abs(p-q) for p,q in zip(x[k],y[k])))
        flips+=predicted(x['probs'])!=predicted(y['probs'])
    return dict(usable=usable,excluded=excluded,max_probability_delta=max_diff,factual_argmax_changes=flips)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('binary','base','output'):p.add_argument('--'+name,type=Path,required=True)
    args=p.parse_args();binary=args.binary.resolve();base=args.base.resolve()
    require(not args.output.exists(),'Refuse overwrite');require(sha(base.read_bytes())==BASE_SHA,'Wrong frozen artifact')
    pin=sha(binary.read_bytes());source=source_snapshot();rows,pins=inventory();results={};summaries={}
    with tempfile.TemporaryDirectory(prefix='alr-c76-') as folder:
        path=Path(folder)/'pairs.json';path.write_bytes(json.dumps([{k:r[k] for k in ('id','premise','hypothesis')} for r in rows],ensure_ascii=False,separators=(',',':')).encode())
        request_sha=sha(path.read_bytes())
        for mode in ('f32','int8'):
            result,process=capture(binary,base,path,mode,source,[r['id'] for r in rows]);results[mode]=result['rows']
            summaries[mode]={k:v for k,v in result.items() if k!='rows'};summaries[mode].update(process=process,factual=metrics(rows,results[mode],'probs'),legacy=metrics(rows,results[mode],'legacy'))
            print(mode,json.dumps({k:summaries[mode][k] for k in ('uncached_encode_pair','preencoded_relation','immediate_repeat_pair','factual','process')},separators=(',',':')),flush=True)
    require(sha(binary.read_bytes())==pin and sha(base.read_bytes())==BASE_SHA and source_snapshot()==source,'Inputs changed during benchmark')
    _,now=inventory();require(now==pins,'Corpus changed during benchmark')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,training_performed=False,source_snapshot_sha256=source,base_sha256=BASE_SHA,binary_sha256=pin,binary_bytes=binary.stat().st_size,script_sha256=sha(Path(__file__).read_bytes()),input_sha256=request_sha,source_pins=pins,host=platform.platform(),logical_cpus=psutil.cpu_count(),profile='research',modes=summaries,parity=parity(results['f32'],results['int8']),limitations=['Fit-only deterministic balanced samples: 60 SNLI three-way groups, 60 positive and 60 negative ASSIN2 pairs. No selection/holdout predictions; no weights trained.','ASSIN2 non-entailment is not a neutral/contradiction annotation.','Research optimized binary, not release LTO or HTTP. Timing is per pair; uncached encoding includes two encodes, warm pair includes lookup and relation. No server RSS claim.','OS peak sampled during child lifetime; raw probabilities/text not exported. No independent exclusion or publisher training approval; no qualification.'])
    with args.output.open('x',encoding='utf8') as out:json.dump(report,out,indent=2);out.write('\n')
    print('parity',report['parity'],flush=True)


if __name__=='__main__':main()
