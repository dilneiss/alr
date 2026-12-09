#!/usr/bin/env python3
"""New frozen developer controls for single-source weighted dimensions."""
import json
from pathlib import Path

from v9_9_3_eval_mixed_typed_score_boolean_round38 import case, record, dim
from v9_9_3_eval_decisions_research import sha256_file


def inventory():
    rows = []
    for domain, entity, pt in [('hydraulics','Reservoir 5812',False), ('marine','Ballast 1827',False), ('storage','Tanque 2534',True), ('processing','Reator 2941',True)]:
        def v(value):
            return f'O volume de {entity} é {value}' if pt else f'The volume of {entity} is {value}'
        def c(value):
            return f'A tampa de {entity} está {value}' if pt else f'The cover of {entity} is {value}'
        below, above = ('menor que 1000 litros','pelo menos 1000 litros') if pt else ('below 1000 liters','at least 1000 liters')
        opened, closed = ('aberta','fechada') if pt else ('open','closed')
        rubric = dict(min=10,max=110,criteria=[dim('amount',3,0,10,[(v(below),1),(v(above),9)]),dim('cover',2,0,10,[(c(opened),2),(c(closed),7)])])
        pairs = [('high_closed',v('2 m³')+'. '+c(closed)+'.',92.0),('low_open',v('800 litros' if pt else '800 liters')+'. '+c(opened)+'.',24.0),('missing',v('2 m³')+'.',None),('conflict',v('2 m³')+'. '+c(opened)+'. '+c(closed)+'.',None),('hypothesis',v('2 m³')+'. '+('Talvez ' if pt else 'Possibly ')+c(closed)+'.',None),('expired',v('2 m³')+'. '+c(closed)+'.',None)]
        for variant,excerpt,gold in pairs:
            facts=[record('doc',excerpt,scope='stale' if variant=='expired' else 'current')]
            item=case(domain,variant,entity,rubric,facts,gold,kind='score',supporting=('doc',) if gold is not None else (),decisive=('doc',) if gold is not None else (),conflict=variant=='conflict',rationale='Exact volume conversion and weighted normalized criterion anchors on the requested scale.')
            item['expected_joint_premises']=[]
            rows.append(item)
    return rows


if __name__ == '__main__':
    path=Path('target/round45/multicriteria-45b-frozen.json')
    with path.open('x',encoding='utf-8',newline='\n') as f:
        json.dump(inventory(),f,ensure_ascii=False,sort_keys=True)
    print('frozen',len(inventory()),sha256_file(path))
