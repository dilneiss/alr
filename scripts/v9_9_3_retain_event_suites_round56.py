#!/usr/bin/env python3
"""Paired development retention against frozen 50f and earlier controls."""
import argparse
import json
from pathlib import Path
from v9_9_3_eval_composition_round44 import evaluate
from v9_9_3_retain_round47_suites_round50 import checked, paired, ROOT
from v9_9_3_eval_decisions_research import sha256_file
from v9_9_3_compare_event_candidates_round50e import DIR, MODEL, MODEL_SHA, CONTROLS, SUITES

def main():
    p=argparse.ArgumentParser();p.add_argument('--binary',type=Path,required=True);p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    assert sha256_file(MODEL)==MODEL_SHA
    previous=checked(DIR/'source-50f/manifest.json','a4e4d81f47a102ae10ce47654fc4bdbee494c1ab3121f8abaeba954d8a72d201')
    earlier=checked(DIR/'source-50e/manifest.json','f8ec27c49bd6645c8d7a78a4f53825470a2bd83cca452b51bd75799111e12134')
    def saved(rel,manifest):
        path=DIR/rel
        return checked(path,manifest['artifacts'][path.relative_to(ROOT).as_posix()]['sha256'])
    a.output.mkdir(parents=True,exist_ok=False);summary={};digest=sha256_file(a.binary)
    for name,(inventory,expected) in SUITES.items():
        rows=checked(DIR/inventory,expected)
        prior=saved(f'retention-events-50f/{name}.json',previous)['candidate']
        assert prior['binary_sha256']=='2732201547dc93bfd1ea68688afebd9e46fd6da4184591bafc95b63e90d08015' and prior['model_sha256']==MODEL_SHA
        after=evaluate(rows,a.binary,MODEL);assert after['binary_sha256']==digest
        comparisons={'50f':paired(prior['rows'],after['rows'])}
        for label,(_,control_sha) in CONTROLS.items():
            old=saved(f'control-comparison-50e/{name}-{label}.json',earlier)['before']
            assert old['binary_sha256']==control_sha and old['model_sha256']==MODEL_SHA
            comparisons[label]=paired(old['rows'],after['rows'])
        result=dict(development_only=True,inventory_sha256=expected,candidate=after,comparisons=comparisons)
        (a.output/f'{name}.json').write_text(json.dumps(result,ensure_ascii=False,sort_keys=True),encoding='utf8')
        summary[name]={k:{kk:vv for kk,vv in v.items() if kk!='details'} for k,v in comparisons.items()}
        print(name,summary[name],flush=True)
    (a.output/'summary.json').write_text(json.dumps(dict(development_only=True,binary_sha256=digest,model_sha256=MODEL_SHA,results=summary),indent=2,sort_keys=True),encoding='utf8')

if __name__=='__main__':main()
