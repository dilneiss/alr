#!/usr/bin/env python3
"""Versioned training-only supervision repair. Never rewrite the legacy cache.

Recover explicit question-local Score observations from Kit JEV dev. Keep
boolean task answers in a separate inventory: a false answer to a policy or
classification question is not necessarily a factual NLI contradiction.
Select a strictly source-allowlisted factual NLI subset from ASSIN2 training.
Neither reconstructed task labels nor the old backbone qualify independently.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from collections import Counter, defaultdict
from pathlib import Path

from v9_9_3_reconstruct_kit_choice import PAYLOAD, fingerprint, is_dev, normalized, stable_json
from v9_9_3_score_training_data import clean_score_rows


def legacy_state(state):
    """Match the historical compact_jev_state exactly for lineage, not training."""
    if isinstance(state, str): return state.strip()
    if not isinstance(state, dict): return str(state).strip()
    preferred, other = [], []
    for k,v in state.items():
        if k == 'contexto' and len(state)>1: continue
        if isinstance(v,(str,int,float,bool)):
            val=str(v).strip()
            if not val: continue
            if k.lower() in ('texto','mensagem','entrada','pedido','pergunta','query','input'): preferred.append(val)
            else: other.append(f'{k}: {val}')
        elif isinstance(v,dict):
            sub=[f'{sk}: {sv}' for sk,sv in v.items() if isinstance(sv,(str,int,float,bool)) and str(sv).strip()]
            if sub: other.append(f'{k} ('+', '.join(sub[:6])+')')
    parts=preferred+other
    if not parts and 'contexto' in state: return json.dumps(state['contexto'],ensure_ascii=False)[:220]
    return '; '.join(parts)[:320].strip()


def score_key(row):
    return row['text'],tuple(row['levels'])


def reconstruct(kit,bundle):
    counts=Counter(); legacy_keys=set(); recovered=[]; boolean=[]
    for app in kit['apps']:
        aid=app['id']
        if not is_dev(aid): continue
        for ci,case in enumerate(app.get('casos',[])):
            req=case.get('request',{}); state=req.get('state',{}); gold=case.get('esperado') or {}
            for qid,q in (req.get('questions') or {}).items():
                typ=q.get('type'); y=gold.get(qid); levels=q.get('criteria'); ins=q.get('instructions')
                if typ not in ('score','noul'): continue
                counts[typ+'_seen']+=1
                valid_score=isinstance(levels,list) and len(levels)>=2 and all(isinstance(v,str) and v.strip() for v in levels) and type(y) is int and 0<=y<len(levels)
                if typ=='score' and isinstance(levels,list) and all(isinstance(v,str) for v in levels):
                    # Remove historical Kit inputs even when their label is
                    # unusable; provenance is absent from old score rows.
                    legacy_keys.add((legacy_state(state),tuple(v.strip() for v in levels)))
                if (typ=='score' and not valid_score) or (typ=='noul' and type(y) is not bool):
                    counts[typ+'_unsupported_gold']+=1; continue
                match=PAYLOAD.fullmatch(ins) if isinstance(ins,str) else None
                if not match:
                    counts[typ+'_missing_explicit_observation']+=1;continue
                prefix,title,payload=(s.strip() for s in match.groups())
                if not all((prefix,title,payload)):
                    counts[typ+'_empty_observation']+=1;continue
                text=f'{title}: {payload}'
                provenance={'id':f'{aid}:{ci}:{qid}','family':aid,'source_question_sha256':fingerprint(q),'source_case_sha256':fingerprint(case),'instruction_prefix':prefix,'original_state':state,'observation':text}
                if typ=='score':
                    lv=[s.strip() for s in levels]
                    if len({normalized(s) for s in lv})!=len(lv): counts['score_duplicate_levels']+=1;continue
                    recovered.append({'text':text,'levels':lv,'gold_level':y,'norm_score':y/(len(lv)-1),'abstain':False,'language':'pt-BR','source':'kit_jev_reconstructed_question_observation','provenance':provenance})
                else:
                    boolean.append({'observation':text,'question':prefix,'expected_answer':y,'supervision_type':'task_boolean_not_factual_nli','provenance':provenance})
    original=bundle['score_train']
    retained=[]; excluded=[]
    for row in original:
        if score_key(row) in legacy_keys: excluded.append(row)
        else: retained.append(row)
    # The existing Score interface only sees evidence + rubric, not question
    # instructions. Group by this actual model input before using any labels.
    clean,conflicts,redundant=clean_score_rows(retained+recovered)
    counts.update({'legacy_score_rows':len(original),'legacy_kit_score_rows_removed':len(excluded),'other_legacy_score_rows':len(retained),'reconstructed_score_rows':len(recovered),'usable_score_rows':len(clean),'score_conflict_rows':sum(r['rows'] for r in conflicts),'score_conflict_groups':len(conflicts),'score_redundant_rows':redundant,'boolean_task_rows':len(boolean)})
    # Quarantine exact contradictory boolean task inputs without mapping them
    # to entailment/contradiction. Preserve the records for human review.
    bool_groups=defaultdict(list)
    for row in boolean: bool_groups[fingerprint([normalized(row['observation']),normalized(row['question']),row['provenance']['original_state']])].append(row)
    bool_clean=[];bool_conflicts=[]
    for key,rows in bool_groups.items():
        if len({r['expected_answer'] for r in rows})>1: bool_conflicts.append({'input_sha256':key,'rows':rows})
        else: bool_clean.append(rows[0])
    counts['boolean_conflict_rows']=sum(len(r['rows']) for r in bool_conflicts);counts['boolean_unique_rows']=len(bool_clean)
    # A source allowlist is intentionally stricter than a heuristic blacklist.
    # Do not infer factual labels from rubric extremes or action-class mismatch.
    nli_groups=defaultdict(list);excluded_sources=Counter()
    for r in bundle['noul_train']:
        if r.get('source') not in ('assin2_tr','assin2_tr_full') or r.get('gold_relation') not in ('ENTAILMENT','NEUTRAL'):
            excluded_sources[r.get('source','unknown')]+=1;continue
        nli_groups[(r['state'],r['proposition'])].append(r)
    factual=[];nli_conflicts=[]
    for key,rows in nli_groups.items():
        if len({r['gold_relation'] for r in rows})!=1:nli_conflicts.append({'input_sha256':fingerprint(key),'rows':len(rows)})
        else:
            r=rows[0]; factual.append({k:r[k] for k in ('state','proposition','gold_relation','language','source')})
    counts.update({'legacy_nli_rows':len(bundle['noul_train']),'nli_excluded_by_source':sum(excluded_sources.values()),'factual_nli_unique_rows':len(factual),'nli_conflict_rows':sum(r['rows'] for r in nli_conflicts)})
    return {'schema':1,'development_only':True,'formal_qualification':False,'counts':dict(counts),'score_train':clean,'score_inventory_sha256':fingerprint(clean),'score_reconstructed':recovered,'legacy_kit_score_excluded_sha256':fingerprint(excluded),'score_conflicts':conflicts,'boolean_tasks':bool_clean,'boolean_conflicts':bool_conflicts,'factual_nli_train':factual,'factual_nli_inventory_sha256':fingerprint(factual),'nli_excluded_sources':dict(excluded_sources),'nli_conflicts':nli_conflicts,'limitations':['Score uses explicit observation text as the existing evidence-only interface; full instructions and state are retained in provenance, not silently asserted as facts.','Historical Kit rows identified by exact compact-state/rubric match; any coincident non-Kit row is conservatively excluded.','Boolean tasks are not converted to NLI. ASSIN2 allowlist has no contradiction class and is not a complete relation training set.','The frozen backbone may already have seen these development examples. No independent human review or gate evidence.','This is a versioned supervision manifest, not a replacement embedding cache.']}


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('kit','legacy-bundle','output'):p.add_argument('--'+name,type=Path,required=True)
    a=p.parse_args()
    if a.output.exists():raise ValueError('Refusing overwrite')
    kit=a.kit.read_bytes();bundle=a.legacy_bundle.read_bytes();result=reconstruct(json.loads(kit),json.loads(bundle))
    result.update(kit_sha256=hashlib.sha256(kit).hexdigest(),legacy_bundle_sha256=hashlib.sha256(bundle).hexdigest(),extractor_sha256=hashlib.sha256(Path(__file__).read_bytes()).hexdigest())
    with a.output.open('x',encoding='utf8') as f:json.dump(result,f,indent=2,ensure_ascii=False);f.write('\n')
    print(json.dumps(result['counts'],indent=2));print('excluded NLI sources',result['nli_excluded_sources'])


if __name__=='__main__':main()
