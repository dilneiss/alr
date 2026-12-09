#!/usr/bin/env python3
"""Frozen before runtime predictions, developer-authored typed document controls.

These complement external human annotations; they are not independent human
qualification. Gold is computed from exact quantities and explicit states.
"""
import json
from pathlib import Path
from v9_9_3_eval_mixed_typed_score_boolean_round38 import case,record,dim
from v9_9_3_eval_decisions_research import sha256_file

def inventory():
    rows=[]
    frames=[('winery','Vat 6714','Tank',False),('pharmacy','Vessel 8327','Container',False),('irrigation','Cisterna 4198','Tanque',True),('laboratory','Frasco 9621','Recipiente',True)]
    for domain,s,other,pt in frames:
        kind,number=s.rsplit(' ',1)
        def volume(entity,value):return f'O volume de {entity} é {value}' if pt else f'The volume of {entity} is {value}'
        def state(entity,value):return f'A válvula de {entity} está {value}' if pt else f'The valve of {entity} is {value}'
        threshold='2 litros' if pt else '2 liters'
        levels=[volume(s,('menor que ' if pt else 'below ')+threshold),volume(s,('pelo menos ' if pt else 'at least ')+threshold)]
        other_claim=volume(s,'2500 ml' if pt else '2500 mL')
        low=volume(s,'1500 ml' if pt else '1500 mL');high=other_claim
        opened=state(s,'aberta' if pt else 'open');closed=state(s,'fechada' if pt else 'closed')
        distractors=[volume(f'{kind} {int(number)+i}',f'{i+3} '+('litros' if pt else 'liters'))+'.' for i in range(1,10)]
        doc=' '.join(distractors)
        choices={'lo':levels[0],'hi':levels[1]}
        rubric=dict(min=0,max=10,levels=[dict(description=levels[0],value=2),dict(description=levels[1],value=9)])
        policy=[(f'Se {c}, então '+a if pt else f'If {c}, then '+a) for c,a in zip(levels,(['registrar o resultado','realizar inspeção'] if pt else ['record the reading','inspect the container']))]
        policy_choice={'lo':policy[0],'hi':policy[1]};policy_rubric=dict(min=0,max=10,levels=[dict(description=policy[0],value=2),dict(description=policy[1],value=9)])
        scenarios=[('late_high',[record('doc',doc+' '+high+'.')],1,False),('late_low',[record('doc',doc+' '+low+'.')],0,False),('wrong_entity',[record('doc',doc)],None,False),('same_doc_conflict',[record('doc',doc+' '+high+'. '+low+'.')],None,True),('late_hypothesis',[record('doc',doc+' '+('Talvez ' if pt else 'Possibly ')+high+'.')],None,False),('two_records_conflict',[record('a',doc+' '+high+'.'),record('b',low+'.')],None,True),('wrong_dimension',[record('doc',doc+' '+volume(s,'2 kg')+'.')],None,False),('expired',[record('doc',doc+' '+high+'.',scope='stale')],None,False)]
        for scenario,facts,gold,conflict in scenarios:
            for primitive in ('noul','choice','score','policy_choice','policy_score'):
                k='choice' if primitive=='noul' or primitive.endswith('choice') else 'score'
                options=policy_choice if primitive=='policy_choice' else policy_rubric if primitive=='policy_score' else choices if k=='choice' else rubric
                answer=None if gold is None else (bool(gold) if primitive=='noul' else ('hi' if gold else 'lo') if k=='choice' else [2,9][gold])
                support=('doc',) if gold is not None and (primitive!='noul' or gold==1) else ()
                decisive=('doc',) if gold is not None or scenario=='same_doc_conflict' else ('a','b') if conflict else ()
                r=case(domain,primitive+'_'+scenario,s,options,facts,answer,kind=k,supporting=support,decisive=decisive,conflict=conflict,rationale='Exact typed volume observation after unrelated canonical IDs; conflict or absent observation cannot determine the answer.')
                r['expected_joint_premises']=[]
                if primitive=='noul':
                    r['request']['questions']['choice']={'type':'noul','proposition':levels[1]};r['request'].pop('decisionPrompt',None)
                    if gold==0:r['gold_polarity']['doc']='contradicting'
                    if scenario=='same_doc_conflict':r['gold_polarity']['doc']='conflicting'
                    if scenario=='two_records_conflict':r['gold_polarity'].update(a='supporting',b='contradicting')
                rows.append(r)
        # Two independent dimensions in the same long source. Every criterion
        # has an explicit property identity and a nonuniform numeric anchor.
        multi=dict(min=0,max=100,criteria=[dim('volume',2,0,10,[(levels[0],2),(levels[1],9)]),dim('valve',1,0,5,[(closed,0),(opened,5)])])
        for scenario,facts,answer,conflict in [('both',[record('doc',doc+' '+high+'. '+opened+'.')],93.333,False),('separate',[record('a',doc+' '+low+'.'),record('b',opened+'.')],46.667,False),('missing',[record('doc',doc+' '+high+'.')],None,False),('conflict',[record('doc',doc+' '+high+'. '+opened+'. '+closed+'.')],None,True)]:
            ids=tuple(x[0] for x in facts) if answer is not None else ()
            r=case(domain,'multi_'+scenario,s,multi,facts,answer,kind='score',supporting=ids,decisive=ids,conflict=conflict,rationale='Weighted independent typed dimensions: normalized anchor values with weights 2:1, rounded to three decimals.')
            r['expected_joint_premises']=[];rows.append(r)
    return rows

if __name__=='__main__':
    out=Path('target/round45/runtime.json');rows=inventory()
    with out.open('x',encoding='utf-8',newline='\n') as f:json.dump(rows,f,ensure_ascii=False,sort_keys=True)
    print('frozen',len(rows),sha256_file(out))
