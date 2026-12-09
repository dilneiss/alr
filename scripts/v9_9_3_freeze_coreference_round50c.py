#!/usr/bin/env python3
"""Developer-authored explicit same-entity reference controls, frozen before implementation."""
import json
from pathlib import Path

from v9_9_3_eval_mixed_typed_score_boolean_round38 import case, record
from v9_9_3_eval_decisions_research import sha256_file


def inventory():
    rows = []
    for domain, subject, first, second, denial, linked, linked_denial, other, modal, join in [
        ('workshop', 'Motor 5864', 'The technician repaired the motor 5864',
         'The inspector inspected the motor 5864', 'The inspector did not inspect the motor 5864',
         'The inspector inspected the same motor', 'The inspector did not inspect the same motor',
         'The technician repaired the motor 5865', 'The inspector might have inspected the same motor', ' and '),
        ('biblioteca', 'Livro 2973', 'O bibliotecário examinou o livro 2973',
         'O técnico reparou o livro 2973', 'O técnico não reparou o livro 2973',
         'O técnico reparou o mesmo livro', 'O técnico não reparou o mesmo livro',
         'O bibliotecário examinou o livro 2974', 'O técnico talvez tenha reparado o mesmo livro', ' e '),
    ]:
        positive = first + join + second
        negative = first + join + denial
        options = {'yes': positive, 'no': negative}
        rubric = dict(min=0, max=10, levels=[dict(description=negative, value=0), dict(description=positive, value=10)])
        # Two complementary Noul alternatives are queried directly; Choice/Score
        # use an exhaustive pair over the second event (not over first-event truth).
        options = {'yes': second, 'no': denial}
        rubric = dict(min=0, max=10, levels=[dict(description=denial, value=0), dict(description=second, value=10)])
        scenarios = [
            ('linked', [record('doc', first+'. '+linked+'.')], True, False),
            ('denied', [record('doc', first+'. '+linked_denial+'.')], False, False),
            ('explicit', [record('doc', first+'. '+second+'.')], True, False),
            ('ambiguous', [record('doc', first+'. '+other+'. '+linked+'.')], None, False),
            ('absent', [record('doc', linked+'.')], None, False),
            ('separate', [record('a', first+'.'), record('b', linked+'.')], None, False),
            ('modal', [record('doc', first+'. '+modal+'.')], None, False),
            ('conflict', [record('doc', first+'. '+linked+'. '+linked_denial+'.')], None, True),
        ]
        for name, facts, truth, conflict in scenarios:
            for kind in ('choice', 'score', 'noul'):
                gold = truth if kind=='noul' else (None if truth is None else ('yes' if truth else 'no') if kind=='choice' else (10 if truth else 0))
                support = ('doc',) if truth is not None and (kind!='noul' or truth) else ()
                decisive = ('doc',) if truth is not None or conflict else ()
                row = case(domain, kind+'_'+name, subject, options if kind=='choice' else rubric if kind=='score' else {},
                           facts, gold, kind=kind if kind!='noul' else 'choice', supporting=support, decisive=decisive,
                           conflict=conflict, rationale='Explicit same-kind reference requires exactly one earlier identified participant in the same record.')
                if kind=='noul':
                    row['request']['questions']['choice']={'type':'noul','proposition':second}
                    row['request'].pop('decisionPrompt',None)
                    if truth is False: row['gold_polarity']['doc']='contradicting'
                row['expected_joint_premises']=[]
                rows.append(row)
    return rows


if __name__=='__main__':
    p=Path('target/round50/coreference.json')
    rows=inventory()
    with p.open('x',encoding='utf-8',newline='\n') as f:
        json.dump(rows,f,ensure_ascii=False,sort_keys=True)
    print('frozen',len(rows),sha256_file(p))
