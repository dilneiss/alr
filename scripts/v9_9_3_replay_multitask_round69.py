#!/usr/bin/env python3
"""Reproduce executable development metrics from frozen round-69 predictions."""
import collections,json,re
import v9_9_3_train_joint_numeric_program_round66 as n
import v9_9_3_eval_canonical_composition_round68 as c
from v9_9_3_run_canonical_compiler_round70b import EXE,EXE_SHA

def main():
    out=n.ROOT/'target/round69/program-evaluation-replay';out.mkdir(exist_ok=False)
    r=json.loads(n.checked(n.ROOT/'target/round69/joint-107/results.json','fb4d04b677fbc4dbf7e0e464a20086134d3fde1b4ed4bf3f9ee444c1ab080e2a'));obs=r['observations']
    m=json.loads(n.checked(n.DIR/'manifest.json',n.MANIFEST));rows=[json.loads(l) for l in n.checked(n.DIR/'dev-text.jsonl',m['partitions']['dev']['sha256']).splitlines()];assert [x['id'] for x in rows]==[x['id'] for x in obs['numeric']]
    n.OUT=out;n.checked(n.EXE,'211c837622de78974a8ccd60846ece0b8e511a97cd6095cd5bb81d64fd869ef6');stats,items=n.replay(rows,[[dict(program=x['program'],score=0)] if x['program'] else [] for x in obs['numeric']],'numeric');(out/'numeric.json').write_text(json.dumps(dict(metrics=stats,observations=items),sort_keys=True,ensure_ascii=False),encoding='utf8');print('numeric',stats,flush=True)
    c.OUT=out;c.EXE=EXE;c.checked(EXE,EXE_SHA);cases,_=c.folio();programs={x['id']:x['program'] for x in obs['logic']}
    def make(case,inv):
        p=c.logical_hypothesis(inv,{f'e{i}':programs.get(k) for i,k in enumerate(case['keys'])},programs.get(case['claim']));return [p] if p else []
    c.evaluate(cases,'folio',make)
    sdir=n.ROOT/'target/round63b/qasrl';sm=json.loads(n.checked(sdir/'manifest.json','d19cb83f3f08cc2bfca7e1ebf1efec75faf6e850e5e44c4df15bb769aa8e98fc'));rows=[json.loads(l) for l in n.checked(sdir/'dev.jsonl',sm['partitions']['dev']['sha256']).splitlines()];assert [x['id'] for x in rows]==[x['id'] for x in obs['span']]
    tot=collections.Counter();details=[]
    for x,y in zip(rows,obs['span'],strict=True):
        gold={tuple(e) for e in x['edges']};pred=set();s=y['prediction'] or '';valid=True
        for part in s.split(';'):
            a=re.fullmatch(r'\s*(who|what|when|where|why|how|other)\s*<extra_id_(\d+)>\s*<extra_id_(\d+)>\s*<extra_id_(\d+)>\s*',part)
            if not a:valid=False;break
            role,p,l,h=a.groups();p,l,h=map(int,(p,l,h))
            if not(0<=p<len(x['forms']) and 0<=l<h<=len(x['forms'])):valid=False;break
            pred.add((p,l,h,role))
        if not valid:pred=set()
        tot.update(rows=1,valid=int(valid),pred=len(pred),gold=len(gold),tp=len(pred&gold),exact=int(valid and pred==gold));details.append(dict(id=x['id'],valid=valid,predicted=sorted(pred),gold=sorted(gold)))
    (out/'span.json').write_text(json.dumps(dict(metrics=dict(tot),observations=details),sort_keys=True),encoding='utf8');print('span',dict(tot),flush=True)
    for name in ('numeric','folio','span'):
        prior=json.loads((n.ROOT/'target/round69/program-evaluation'/f'{name}.json').read_bytes());now=json.loads((out/f'{name}.json').read_bytes())
        assert prior==now,name
    print('All three executable development reports reproduced',flush=True)
if __name__=='__main__':main()
