#!/usr/bin/env python3
"""Reconstruct question-local Choice observations from the existing Kit JEV dev corpus.

The original extractor collapsed all questions in a case to the same state.
Some questions contain the actual observation after a blank line in guillemets.
Recover only this explicitly delimited format. Preserve the prefix and original
state as separate records, without rewriting gold labels or claiming independent
review. Never read application holdouts for examples. The new within-dev split
is a research diagnostic, not independent of the frozen model's prior training.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import re
from collections import Counter, defaultdict
from pathlib import Path

PAYLOAD = re.compile(r'(.+?)\n\s*\n([^\n:]{1,80}):\s*«([^«»]+)»\s*', re.S)


def stable_json(value):
    return json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(',', ':'))


def fingerprint(value):
    return hashlib.sha256(stable_json(value).encode('utf-8')).hexdigest()


def is_dev(app_id):
    return int.from_bytes(hashlib.sha256(app_id.encode()).digest()[:8], 'big') % 100 < 60


def split_for(app_id):
    return 'holdout' if int.from_bytes(hashlib.sha256(('c21-holdout:'+app_id).encode()).digest()[:8], 'big') % 100 < 25 else 'train'


def normalized(text):
    # Do not strip accents, punctuation or negation; only whitespace.
    return ' '.join(text.split())


def reconstruct(kit, max_candidates=14):
    rows=[]; counts=Counter(); old=defaultdict(list); groups=defaultdict(list)
    for app in kit['apps']:
        aid=app['id']
        if not is_dev(aid):
            counts['excluded_nondev_apps']+=1
            continue
        counts['dev_apps']+=1
        for ci,case in enumerate(app.get('casos', [])):
            req=case.get('request', {}); gold=case.get('esperado') or {}; state=req.get('state', {})
            state_text=state if isinstance(state,str) else stable_json(state)
            for qid,q in (req.get('questions') or {}).items():
                if q.get('type')!='choice': continue
                counts['choice_seen']+=1
                crit=q.get('criteria'); target=gold.get(qid); ins=q.get('instructions')
                if not isinstance(crit,dict) or not isinstance(target,str) or target not in crit or not 2<=len(crit)<=max_candidates or not all(isinstance(k,str) and k.strip() and isinstance(v,str) and v.strip() for k,v in crit.items()):
                    counts['invalid_or_missing_gold_or_pool']+=1; continue
                if len({normalized(v) for v in crit.values()})!=len(crit):
                    counts['duplicate_candidate_descriptions']+=1; continue
                match=PAYLOAD.fullmatch(ins) if isinstance(ins,str) else None
                if not match:
                    counts['no_explicit_question_payload']+=1; continue
                prefix,title,payload=(x.strip() for x in match.groups())
                if not all((prefix,title,payload)) or len(payload.encode())>16384 or len(prefix.encode())>16384 or len(state_text.encode())>16384:
                    counts['invalid_payload_size']+=1; continue
                identity=f'{aid}:{ci}:{qid}'
                # A question-local quotation is evidence supplied by the source,
                # not a new factual assertion or independently verified record.
                subject='kit-'+hashlib.sha256(identity.encode()).hexdigest()[:20]
                sources=[('observation','document',f'{title}: {payload}'),('instructions','policy_document',prefix)]
                if state_text.strip() and state_text!='{}': sources.append(('context','document',state_text))
                evidence=[dict(id=kind,source_type=source_type,subject_id=subject,trust_tier='unverified',excerpt=text) for kind,source_type,text in sources]
                criteria=dict(sorted(crit.items()))
                request={'reference_time':'2026-12-01T00:00:00Z','profile':'balanced','evidence':evidence,'questions':{'routing':{'type':'choice','instructions':prefix,'criteria':criteria}}}
                row={'id':identity,'family':aid,'language':'pt-BR','split':split_for(aid),'request':request,'gold':target,'source_question_sha256':fingerprint(q),'source_case_sha256':fingerprint(case),'observation_id':'observation'}
                # Cross-question identity ignores question identifiers and labels,
                # but compares the actual expected description. This catches
                # duplicated prompts even when opaque option IDs differ.
                pool=sorted(normalized(v) for v in criteria.values())
                outcome=normalized(criteria[target])
                old_key=fingerprint([normalized(state_text),pool])
                new_key=fingerprint([[(typ,normalized(text)) for _,typ,text in sources],pool])
                old[old_key].append(outcome); groups[new_key].append((row,outcome))
                counts['explicit_payload_candidates']+=1
    for group in groups.values():
        if len({outcome for _,outcome in group})>1:
            counts['quarantined_conflicting_groups']+=1;counts['quarantined_conflicting_rows']+=len(group);continue
        if len({r['family'] for r,_ in group})>1:
            counts['quarantined_cross_family_groups']+=1;counts['quarantined_cross_family_rows']+=len(group);continue
        rows.append(sorted((r for r,_ in group),key=lambda r:r['id'])[0]); counts['redundant_rows']+=len(group)-1
    rows.sort(key=lambda r:r['id'])
    counts['collapsed_state_conflict_groups']=sum(len(set(v))>1 for v in old.values())
    counts['collapsed_state_conflict_rows']=sum(len(v) for v in old.values() if len(set(v))>1)
    train=[r for r in rows if r['split']=='train']; held=[r for r in rows if r['split']=='holdout']
    if {r['family'] for r in train}&{r['family'] for r in held}: raise ValueError('Family overlap')
    return {'schema':1,'development_only':True,'formal_qualification':False,'source':'Existing Kit JEV authored examples, original dev application partition only','counts':dict(counts),'train':train,'holdout':held,'train_inventory_sha256':fingerprint(train),'holdout_inventory_sha256':fingerprint(held),'limitations':['Existing application examples are not independent human-reviewed labels.','Within-dev holdout families may have contributed to the pretrained backbone.','Question instruction prefix is retained as a policy-context record; it may contain examples or more than one rule.','Only explicitly delimited terminal guillemet payloads are reconstructed; no unquoted facts are inferred.']}


def main():
    p=argparse.ArgumentParser(description=__doc__); p.add_argument('--source',type=Path,required=True);p.add_argument('--output',type=Path,required=True);p.add_argument('--max-candidates',type=int,default=14);a=p.parse_args()
    if a.output.exists(): raise ValueError('Refusing overwrite')
    raw=a.source.read_bytes(); result=reconstruct(json.loads(raw),a.max_candidates); result['source_sha256']=hashlib.sha256(raw).hexdigest(); result['extractor_sha256']=hashlib.sha256(Path(__file__).read_bytes()).hexdigest()
    with a.output.open('x',encoding='utf-8') as f: json.dump(result,f,indent=2,ensure_ascii=False); f.write('\n')
    print(json.dumps({'counts':result['counts'],'train':len(result['train']),'holdout':len(result['holdout']),'train_families':len({r['family'] for r in result['train']}),'holdout_families':len({r['family'] for r in result['holdout']})},indent=2))


if __name__=='__main__':main()
