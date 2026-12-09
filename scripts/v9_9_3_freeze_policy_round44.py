#!/usr/bin/env python3
"""Independent-of-predictions policy applicability development controls."""
import json
from pathlib import Path

from v9_9_3_eval_mixed_typed_score_boolean_round38 import case, record
from v9_9_3_eval_decisions_research import sha256_file


def inventory():
    rows=[]
    frames=[
        ('aquarium','Filter vessel 7275', ['The volume of Filter vessel 7275 is below 10 liters','The volume of Filter vessel 7275 is at least 10 liters'],['The volume of Filter vessel 7275 is 8 liters.','The volume of Filter vessel 7275 is 12 liters.'], ['replace the cartridge','inspect the outlet'],False),
        ('cold_storage','Lift 8192',['The duration of Lift 8192 is below 10 seconds','The duration of Lift 8192 is at least 10 seconds'],['The duration of Lift 8192 is 8 seconds.','The duration of Lift 8192 is 12 seconds.'],['complete inspection','request inspection'],False),
        ('weaving','Loom 6231',['Loom 6231 has a tension sensor','Loom 6231 has no tension sensor'],['Loom 6231 has a tension sensor.','Loom 6231 has no tension sensor.'],['read the gauge','request calibration'],False),
        ('storage','Caixa 1826',['A tampa da Caixa 1826 está aberta','A tampa da Caixa 1826 está fechada'],['A tampa da Caixa 1826 está aberta.','A tampa da Caixa 1826 está fechada.'],['inspecionar a caixa','registrar a caixa'],True),
        ('instrument','Medidor 9103',['O Medidor 9103 está ativo','O Medidor 9103 está inativo'],['O Medidor 9103 está ativo.','O Medidor 9103 está inativo.'],['medir o sinal','verificar a alimentação'],True),
        ('timing','Bomba 4538',['O tempo da Bomba 4538 é menor que 10 segundos','O tempo da Bomba 4538 é pelo menos 10 segundos'],['O tempo da Bomba 4538 é 8 segundos.','O tempo da Bomba 4538 é 12 segundos.'],['registrar o ciclo','inspecionar o ciclo'],True),
    ]
    for domain,subject,conditions,facts,actions,pt in frames:
        # The action is a caller-provided alternative, never a fact observed in
        # a record. The gold is the independently observed antecedent.
        options=[f'Se {conditions[0]}, então {actions[0]}' if pt else f'If {conditions[0]}, then {actions[0]}',f'{actions[1]} quando {conditions[1]}' if pt else f'{actions[1]} when {conditions[1]}']
        choices=dict(a=options[0],b=options[1]);rubric=dict(min=0,max=10,levels=[dict(description=options[0],value=0),dict(description=options[1],value=10)])
        scenarios=[('first',[record('obs',facts[0])],0,('obs',)),('second',[record('obs',facts[1])],1,('obs',)),('rule_only',[record('rule',options[0]+'.')],None,()),('foreign',[record('obs',facts[0],scope='foreign')],None,()),('stale',[record('obs',facts[0],scope='stale')],None,()),('conflict',[record('a',facts[0]),record('b',facts[1])],None,())]
        for name,records,idx,support in scenarios:
            for kind in ('choice','score'):
                value=None if idx is None else ('ab'[idx] if kind=='choice' else idx*10)
                row=case(domain,kind+'_'+name,subject,choices if kind=='choice' else rubric,records,value,kind=kind,supporting=support,decisive=support,conflict=name=='conflict',rationale='The observed antecedent, not the imperative, determines applicability.')
                row['expected_joint_premises']=[]
                if pt:
                    prompt='Selecione a alternativa aplicável aos fatos observados; não execute ações. Se a condição não for comprovada, abstenha-se.'
                    row['request']['decisionPrompt']=prompt;row['request']['questions']['choice']['instructions']=prompt
                rows.append(row)
    return rows


if __name__=='__main__':
    out=Path('target/round44/policy.json')
    rows=inventory()
    with out.open('x',encoding='utf-8',newline='\n') as f:json.dump(rows,f,ensure_ascii=False,sort_keys=True)
    print('frozen',len(rows),sha256_file(out))
