#!/usr/bin/env python3
"""Pre-implementation natural causal/conditional graph development controls.

Each world and expected truth is authored independently of the main benchmark.
The paired Choice/Score/Noul queries are not independent statistical samples.
"""
import json
from pathlib import Path
from v9_9_3_eval_mixed_typed_score_boolean_round38 import case, record
from v9_9_3_eval_decisions_research import sha256_file


def inventory():
    rows=[]
    domains=[
        ("equipment_recovery","Pump 7632",
         "The mechanic repaired the pump 7632",
         "The inspector inspected the pump 7632",
         "The installer installed the pump 7632",
         "The installer did not install the pump 7632",
         "The mechanic did not repair the pump 7632",
         "The mechanic painted the pump 7632",
         "The mechanic did not paint the pump 7632"," and ","If ",", then "," because "),
        ("conservacao","Módulo 4927",
         "A técnica reparou o módulo 4927",
         "O inspetor inspecionou o módulo 4927",
         "O montador instalou o módulo 4927",
         "O montador não instalou o módulo 4927",
         "A técnica não reparou o módulo 4927",
         "A técnica pintou o módulo 4927",
         "A técnica não pintou o módulo 4927"," e ","Se ",", então "," porque "),
    ]
    for domain,subject,a,b,c,nc,na,d,nd,join,ifword,thenword,because in domains:
        lower=lambda text:text[:1].lower()+text[1:]
        rule=lambda x,y:ifword+lower(x)+thenword+lower(y)
        cause=c+because+lower(a)
        reverse=a+because+lower(c)
        scenarios=[
            ("chain",[record("a",a+"."),record("ab",rule(a,b)+"."),record("bc",rule(b,c)+".")],c,True,False,(),("a","ab","bc")),
            ("chain_denial",[record("a",a+"."),record("ab",rule(a,b)+"."),record("bc",rule(b,nc)+".")],c,False,False,(),("a","ab","bc")),
            ("missing_first",[record("ab",rule(a,b)+"."),record("bc",rule(b,c)+".")],c,None,False,(),()),
            ("not_reverse",[record("ab",rule(a,b)+"."),record("bc",rule(b,c)+"."),record("c",c+".")],a,None,False,(),()),
            ("conflict",[record("a",a+"."),record("ab",rule(a,b)+"."),record("bc",rule(b,c)+"."),record("nc",nc+".")],c,None,True,(),("a","ab","bc","nc")),
            ("independent_conflict",[record("c",c+"."),record("d",d+"."),record("nd",nd+".")],c,True,False,("c",),("c",)),
            ("explicit_cause",[record("doc",cause+".")],cause,True,False,("doc",),("doc",)),
            ("cooccurrence",[record("doc",a+". "+c+".")],cause,None,False,(),()),
            ("reverse_cause",[record("doc",reverse+".")],cause,None,False,(),()),
            ("condition_not_cause",[record("a",a+"."),record("r",rule(a,c)+".")],cause,None,False,(),()),
            ("cause_implies_effect",[record("doc",cause+".")],c,True,False,("doc",),("doc",)),
            ("causal_conflict",[record("doc",cause+"."),record("nc",nc+".")],c,None,True,(),("doc","nc")),
        ]
        for name,facts,claim,truth,conflict,support,decisive in scenarios:
            neg="not ("+claim+")"
            options={"true":claim,"false":neg}
            rubric=dict(min=0,max=10,levels=[dict(description=neg,value=0),dict(description=claim,value=10)])
            for kind in ("choice","score","noul"):
                answer=truth if kind=="noul" else (None if truth is None else ("true" if truth else "false") if kind=="choice" else (10 if truth else 0))
                row=case(domain,kind+"_"+name,subject,options if kind=="choice" else rubric if kind=="score" else {},facts,answer,kind=kind if kind!="noul" else "choice",supporting=support if kind!="noul" or truth is not False else (),decisive=decisive,conflict=conflict,rationale="An explicit implication constrains its operands; a causal assertion is a separate relation, never inferred from co-occurrence.")
                if kind=="noul":
                    row["request"]["questions"]["choice"]={"type":"noul","proposition":claim}
                    row["request"].pop("decisionPrompt",None)
                    if truth is False and support:
                        for key in support:row["gold_polarity"][key]="contradicting"
                row["expected_joint_premises"]=sorted(decisive) if truth is not None and not support else []
                rows.append(row)
    return rows

if __name__=="__main__":
    p=Path("target/round50/causal-chains.json")
    rows=inventory()
    with p.open("x",encoding="utf-8",newline="\n") as f:json.dump(rows,f,ensure_ascii=False,sort_keys=True)
    print("frozen",len(rows),sha256_file(p))
