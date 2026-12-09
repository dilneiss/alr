#!/usr/bin/env python3
"""Independent authored finite-cardinality controls, frozen before 47b outputs."""
import itertools
import json
from pathlib import Path

from v9_9_3_eval_mixed_typed_score_boolean_round38 import case, record
from v9_9_3_eval_decisions_research import sha256_file


def inventory():
    rows=[]
    for domain,subject,pt in [
        ("textile","Dryer 9342",False),
        ("brewing","Kettle 6835",False),
        ("dairy","Tanque 8263",True),
        ("sanitation","Reservatório 6725",True),
    ]:
        if pt:
            a=f"A tampa de {subject} está fechada"
            na=f"A tampa de {subject} está aberta"
            b=f"O volume de {subject} é pelo menos 15 litros"
            nb=f"O volume de {subject} é 9 litros"
            tb=f"O volume de {subject} é 20 litros"
            c=f"A temperatura de {subject} é pelo menos 30 C"
            nc=f"A temperatura de {subject} é 25 C"
            tc=f"A temperatura de {subject} é 35 C"
            count="exatamente {} de "
            implication=f"se ({a}), então ({b})"
        else:
            a=f"The cover of {subject} is closed"
            na=f"The cover of {subject} is open"
            b=f"The volume of {subject} is at least 15 liters"
            nb=f"The volume of {subject} is 9 liters"
            tb=f"The volume of {subject} is 20 liters"
            c=f"The temperature of {subject} is at least 30 C"
            nc=f"The temperature of {subject} is 25 C"
            tc=f"The temperature of {subject} is 35 C"
            count="exactly {} of "
            implication=f"if ({a}), then ({b})"
        desc=[count.format(k)+", ".join(f"({p})" for p in (a,b,c)) for k in range(4)]
        options={f"n{i}":v for i,v in enumerate(desc)}
        anchors=(0,2,8,10)
        rubric=dict(min=0,max=10,levels=[dict(description=d,value=v) for d,v in zip(desc,anchors)])
        scenarios=[]
        for bits in itertools.product((False,True),repeat=3):
            facts=[x if yes else y for yes,x,y in zip(bits,(a,tb,tc),(na,nb,nc))]
            world="".join(str(int(x)) for x in bits)
            scenarios.append(("document_"+world,[record("doc",". ".join(facts)+".")],sum(bits),False,("doc",),("doc",)))
        scenarios += [
            ("split",[record("a",a+"."),record("b",tb+"."),record("c",nc+".")],2,False,(),("a","b","c")),
            ("inferred",[record("a",a+"."),record("rule",implication+"."),record("c",nc+".")],2,False,(),("a","c","rule")),
            ("no_reverse",[record("rule",implication+"."),record("b",tb+"."),record("c",nc+".")],None,False,(),()),
            ("missing",[record("a",a+"."),record("b",tb+".")],None,False,(),()),
            ("rule_conflict",[record("a",a+"."),record("rule",implication+"."),record("b",nb+".")],None,True,(),("a","b","rule")),
            ("stale_rule",[record("a",a+"."),record("rule",implication+".",scope="stale"),record("c",nc+".")],None,False,(),()),
            ("modal_rule",[record("a",a+"."),record("rule",("Talvez " if pt else "Possibly ")+implication+"."),record("c",nc+".")],None,False,(),()),
        ]
        for name,facts,winner,conflict,support,decisive in scenarios:
            for kind in ("choice","score"):
                expected=None if winner is None else f"n{winner}" if kind=="choice" else anchors[winner]
                row=case(domain,kind+"_"+name,subject,options if kind=="choice" else rubric,
                         facts,expected,kind=kind,supporting=support,decisive=decisive,conflict=conflict,
                         rationale="Count only distinct explicitly scoped predicates; implications do not assert either operand.")
                row["expected_joint_premises"]=sorted(decisive) if winner is not None and not support else []
                rows.append(row)
    return rows


if __name__=="__main__":
    path=Path("target/round47/cardinality.json")
    rows=inventory()
    with path.open("x",encoding="utf-8",newline="\n") as out:
        json.dump(rows,out,ensure_ascii=False,sort_keys=True)
    print("frozen",len(rows),sha256_file(path))
