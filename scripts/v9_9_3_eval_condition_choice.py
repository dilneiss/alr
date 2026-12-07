#!/usr/bin/env python3
"""C37: compare condition-to-fact ranking with whole-context ranking.

No fitting or gate changes. The same fixed rule is used for the frozen base
and C23. All scores are diagnostic, not calibrated decisions.
"""
import argparse
import collections
import json
import math
import subprocess
import tempfile
from pathlib import Path

from v9_9_2_eval_decisions import MANIFESTS, load_inventory
from v9_9_3_build_evidence import source_snapshot
from v9_9_3_eval_choice_document_windows import digest, top_label, validate_rankings
from v9_9_3_train_choice_window_aggregator import inventory
from v9_9_3_reconstruct_kit_choice import fingerprint


def check_conditions(row, labels):
    by={r['label']:r for r in row['condition_rows']}
    if len(by)!=len(row['condition_rows']) or set(by)!=set(labels):raise ValueError('Incomplete condition inventory')
    docs={r['evidence_id']:r for r in row['documents']}
    ranking=[];supported=[]
    for label,c in by.items():
        seen=set();s=[];n=[];states=[]
        for r in c['relations']:
            ident=r['evidence_id'];p=r['relation']
            if ident in seen or ident not in docs or docs[ident]['source_type']=='policy_document' or docs[ident]['truncated']:raise ValueError('Ineligible condition premise')
            seen.add(ident)
            if len(p)!=3 or not all(math.isfinite(x) and 0<=x<=1 for x in p) or abs(sum(p)-1)>1e-5:raise ValueError('Invalid relation probabilities')
            s.append(p[0]);n.append(p[2]);states.append(r['structural_state'])
        if abs(c['max_support']-max(s,default=0))>1e-9 or abs(c['max_contradiction']-max(n,default=0))>1e-9:raise ValueError('Relation aggregation mismatch')
        if s:ranking.append((label,max(s)-max(n)))
        if 'affirmative' in states and not {'negative','conflicting'}.intersection(states):supported.append(label)
    if len(ranking)!=len(labels):ranking=[]
    ranking.sort(key=lambda r:(-r[1],r[0]));actual=row['condition_ranking']
    if len(ranking)!=len(actual) or any(a[0]!=b[0] or abs(a[1]-b[1])>1e-9 for a,b in zip(ranking,actual)):raise ValueError('Condition ranking mismatch')
    return top_label(ranking),supported[0] if len(supported)==1 else None


def summary(rows):
    n=len(rows)
    if not n:raise ValueError('Empty diagnostic inventory')
    out={'questions':n,'explicit_condition_all_candidates':sum(r['explicit_all'] for r in rows),'baseline_answers_correct':sum(r['baseline_answer']==r['gold'] for r in rows),'policy_premises_excluded':sum(r['policy_documents'] for r in rows)}
    for name in ('joined','condition','structural'):
        out[name]={'coverage':sum(r[name] is not None for r in rows),'correct':sum(r[name] is not None and r[name]==r['gold'] for r in rows)}
    out['paired_condition_transitions']=dict(collections.Counter(('correct' if r['joined']==r['gold'] else 'incorrect')+'_to_'+('correct' if r['condition']==r['gold'] else 'incorrect') for r in rows))
    return out


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('probe','base','specialist','control','output'):p.add_argument('--'+name,type=Path,required=True)
    a=p.parse_args()
    if a.output.exists():raise ValueError('Refusing overwrite')
    paths={k:getattr(a,k).resolve() for k in ('probe','base','specialist','control')};hashes={k:digest(v) for k,v in paths.items()};source=source_snapshot()
    control=json.loads(paths['control'].read_bytes());part=control['partitions']['regression']
    if control['candidate']['sha256']!=hashes['base'] or not part['candidate_binding_verified']:raise ValueError('Invalid control')
    refs={(r['scenario_id'],r['question_id']):r for r in part['observations']['D01'] if r['primitive']=='choice'}
    # Reuse the fixed C20 synthetic holdout without any fitting or adaptation.
    synthetic=inventory('holdout');outputs={}
    def capture(candidate,request_path,qid,ident,gold,labels,ref=None):
        res=json.loads(subprocess.check_output([str(paths['probe']),str(paths[candidate]),str(request_path)],encoding='utf8',timeout=120));result=res['result']
        if res['candidate_sha256']!=hashes[candidate] or res['request_sha256']!=digest(request_path) or not result['research_only'] or result['formal_qualification'] or result['action_authorized']:raise ValueError('Probe binding mismatch')
        row=result['questions'][qid];validate_rankings(row,labels);condition,structural=check_conditions(row,labels)
        if ref is not None and candidate=='base' and (row['baseline_answer']!=ref['answer'] or row['baseline_status']!=ref['status']):raise ValueError('Control replay drift')
        return dict(id=ident,gold=gold,joined=top_label([(r['label'],r['raw_logit']) for r in row['joined']['ranking']]),condition=condition,structural=structural,baseline_answer=row['baseline_answer'],baseline_status=row['baseline_status'],explicit_all=all(r['explicit_condition'] for r in row['condition_rows']),policy_documents=sum(r['source_type']=='policy_document' for r in row['documents']),request_sha256=res['request_sha256'],condition_rows=row['condition_rows'],condition_ranking=row['condition_ranking'])
    for candidate in ('base','specialist'):
        reg=[];held=[];policy_only=[]
        for scenario in load_inventory('regression',MANIFESTS['regression']):
            path=Path(scenario['path']).resolve()
            for qid,q in scenario['questions'].items():
                if q['type']!='choice':continue
                ref=refs[scenario['id'],qid];criteria=q['criteria'];labels=list(criteria) if isinstance(criteria,dict) else [v if isinstance(v,str) else v.get('label',v.get('id',f'option_{i}')) for i,v in enumerate(criteria)]
                reg.append(capture(candidate,path,qid,ref['id'],ref['gold_answer'],labels,ref))
        with tempfile.TemporaryDirectory(prefix='alr-condition-choice-') as tmp:
            path=Path(tmp)/'request.json'
            for item in synthetic:
                request=item['request'];labels=list(request['questions']['routing']['criteria']);path.write_text(json.dumps(request,ensure_ascii=False),encoding='utf8')
                held.append(capture(candidate,path,'routing',item['id'],item['gold'],labels))
                only={**request,'evidence':[r for r in request['evidence'] if r['source_type']=='policy_document']};path.write_text(json.dumps(only,ensure_ascii=False),encoding='utf8')
                result=capture(candidate,path,'routing',item['id']+':policy_only',None,labels)
                if result['condition'] is not None or result['structural'] is not None or any(r['relations'] for r in result['condition_rows']):raise ValueError('Policy-only evidence manufactured a factual rank')
                policy_only.append(result)
        if len(reg)!=len(refs) or len({r['id'] for r in reg})!=len(refs):raise ValueError('Incomplete regression inventory')
        outputs[candidate]={'regression':{'summary':summary(reg),'observations':reg},'synthetic_holdout':{'summary':summary(held),'observations':held},'policy_only':{'count':len(policy_only),'condition_rank_emitted':sum(r['condition'] is not None for r in policy_only),'observations':policy_only}}
        print(candidate,{k:v['summary'] for k,v in outputs[candidate].items() if 'summary' in v},flush=True)
    if any(digest(v)!=hashes[k] for k,v in paths.items()) or source_snapshot()!=source:raise ValueError('Inputs changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,diagnostic_only=True,input_sha256=hashes,source_snapshot_sha256=source,synthetic_inventory_sha256=fingerprint(synthetic),outputs=outputs,limitations=['Existing C20 synthetic holdout and repeatedly used regression suite are not independent evaluation.','Condition extraction handles simple trailing markers only; whole-description fallback is a hypothesis, not a factual assertion.','Max support minus max contradiction is a diagnostic heuristic; independent documents may concern different entities, times or states. Structural unique support does not prove exhaustive mutually exclusive options.','Policy-only abstention applies only to the diagnostic rank, not the existing serving decision.','No new calibration, acceptance, production weights or authority.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,ensure_ascii=False,indent=2);f.write('\n')


if __name__=='__main__':main()
