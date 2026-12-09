#!/usr/bin/env python3
"""Pre-implementation natural event inventory for shared Noul/Choice/Score proofs."""
import itertools
import json
from pathlib import Path

from v9_9_3_eval_mixed_typed_score_boolean_round38 import case, record
from v9_9_3_eval_decisions_research import sha256_file


def inventory():
    domains=[
        ("archive_transfer","Folder 7342",
         "The archivist sent the folder 7342 to Clara","The archivist did not send the folder 7342 to Clara",
         "The folder 7342 was sent to Clara by the archivist","The folder 7342 was not sent to Clara by the archivist",
         "The registrar inspected the folder 7342","The registrar did not inspect the folder 7342",
         "The folder 7342 was inspected by the registrar","The folder 7342 was not inspected by the registrar",
         "Clara sent the folder 7342 to the archivist","The archivist might have sent the folder 7342 to Clara"," and "),
        ("museum_handling","Vaso 4398",
         "A restauradora reparou o vaso 4398","A restauradora não reparou o vaso 4398",
         "O vaso 4398 foi reparado pela restauradora","O vaso 4398 não foi reparado pela restauradora",
         "O curador inspecionou o vaso 4398","O curador não inspecionou o vaso 4398",
         "O vaso 4398 foi inspecionado pelo curador","O vaso 4398 não foi inspecionado pelo curador",
         "O vaso 4398 reparou a restauradora","A restauradora talvez tenha reparado o vaso 4398"," e "),
    ]
    rows=[]
    for domain,subject,a,na,pa,pna,b,nb,pb,pnb,reverse,modal,join in domains:
        worlds=list(itertools.product((False,True),repeat=2))
        desc=[join.join((a if x else na,b if y else nb)) for x,y in worlds]
        options={f"w{i}":d for i,d in enumerate(desc)}
        anchors=[0,3,7,10]
        rubric=dict(min=0,max=10,levels=[dict(description=d,value=v) for d,v in zip(desc,anchors)])
        scenarios=[]
        for i,(x,y) in enumerate(worlds):
            first=pa if x else pna
            second=pb if y else pnb
            scenarios.extend([
                (f"doc{i}",[record("doc",first+". "+second+".")],i,False,("doc",),("doc",)),
                (f"split{i}",[record("a",first+"."),record("b",second+".")],i,False,(),("a","b")),
            ])
        scenarios.extend([
            ("reverse",[record("a",reverse+"."),record("b",pb+".")],None,False,(),()),
            ("modal",[record("a",modal+"."),record("b",pb+".")],None,False,(),()),
            ("missing",[record("a",pa+".")],None,False,(),()),
            ("stale",[record("a",pa+".",scope="stale"),record("b",pb+".")],None,False,(),()),
            ("foreign",[record("a",pa+".",scope="foreign"),record("b",pb+".")],None,False,(),()),
            ("conflict",[record("a",pa+"."),record("opposite",na+"."),record("b",pb+".")],None,True,(),("a","opposite")),
        ])
        for name,facts,winner,conflict,support,decisive in scenarios:
            for kind in ("choice","score","noul"):
                if kind=="noul":
                    # Query conjunction of the two positive events. A verified
                    # negative operand refutes a conjunction; no missing
                    # operand is interpreted as false.
                    gold=None if winner is None else winner==3
                    qsupport=support if gold is True else ()
                    qdecisive=decisive
                    if gold is False and name.startswith("split"):
                        qdecisive=("a",) if winner in (0,1) else ("b",)
                    row=case(domain,kind+"_"+name,subject,{},facts,gold,kind="choice",
                        supporting=qsupport,decisive=qdecisive,conflict=conflict,
                        rationale="Conjunction is true only if both events are established; one explicit false operand refutes it.")
                    row["request"]["questions"]["choice"]={"type":"noul","proposition":desc[3]}
                    row["request"].pop("decisionPrompt",None)
                    if gold is False:
                        for id in qdecisive:row["gold_polarity"][id]="contradicting"
                        if name=="split0":row["gold_polarity"]["b"]="contradicting"
                    row["expected_joint_premises"]=sorted(decisive) if gold is True and not support else []
                else:
                    gold=None if winner is None else f"w{winner}" if kind=="choice" else anchors[winner]
                    row=case(domain,kind+"_"+name,subject,options if kind=="choice" else rubric,facts,gold,
                        kind=kind,supporting=support,decisive=decisive,conflict=conflict,
                        rationale="Two independently scoped event axes, normalized voice and explicit denial.")
                    row["expected_joint_premises"]=sorted(decisive) if gold is not None and not support else []
                rows.append(row)
    return rows

if __name__=="__main__":
    p=Path("target/round50/event-graph.json")
    rows=inventory()
    with p.open("x",encoding="utf-8",newline="\n") as f:json.dump(rows,f,ensure_ascii=False,sort_keys=True)
    print("frozen",len(rows),sha256_file(p))
