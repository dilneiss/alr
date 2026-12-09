#!/usr/bin/env python3
"""Frozen developer-authored comparative controls; not training or holdout gold."""
import json, hashlib
from pathlib import Path
from v9_9_3_eval_mixed_typed_score_boolean_round38 import case,record

def inventory():
    rows=[]
    for domain,subject,property_a,property_b,va,vb,eq,low,high in [
        ("materials","Batch 8316","input mass","output mass","2 kg","1800 grams","2000 grams","1700 grams","2200 grams"),
        ("hydrology","Reservoir 9163","inlet volume","outlet volume","3 liters","2500 ml","3000 ml","2400 ml","3500 ml"),
    ]:
        left=f"The {property_a} of {subject}";right=f"the {property_b} of {subject}"
        options=[f"{left} is less than {right}",f"{left} is equal to {right}",f"{left} is greater than {right}"]
        a=record("a",f"{left} is {va}.")
        b=lambda v:record("b",f"{right.capitalize()} is {v}.")
        # capitalize() would lower the case of the entity; construct exact text.
        b=lambda v:record("b",f"The {property_b} of {subject} is {v}.")
        for name,facts,winner,single in [
            ("greater",[a,b(vb)],2,False),
            ("equal",[a,b(eq)],1,False),
            ("less",[a,b(high)],0,False),
            ("reordered",[b(low),a],2,False),
            ("whole",[record("doc",a[1]+" "+b(vb)[1])],2,True),
            ("missing",[a],None,False),
            ("modal",[a,record("b",f"The {property_b} of {subject} might be {vb}.")],None,False),
            ("different_unit",[a,b("9 seconds")],None,False),
            ("conflicting",[a,b(vb),record("c",f"The {property_b} of {subject} is {high}.")],None,False),
            ("foreign",[a,record("b",b(vb)[1],scope="foreign")],None,False),
            ("stale",[a,record("b",b(vb)[1],scope="stale")],None,False),
            ("reported",[a,record("b",f"The inspector said the {property_b} of {subject} is {vb}.")],None,False),
        ]:
            for kind in ("choice","score","noul"):
                anchors=[0,3,10]
                criteria={f"c{i}":v for i,v in enumerate(options)} if kind=="choice" else {"min":0,"max":10,"levels":[dict(description=v,value=anchors[i]) for i,v in enumerate(options)]}
                gold=None if winner is None else (f"c{winner}" if kind=="choice" else anchors[winner] if kind=="score" else winner==2)
                row=case(domain,kind+"_"+name,subject,criteria,facts,gold,kind="choice" if kind=="noul" else kind,supporting=("doc",) if single and gold is not False else (),decisive=tuple(f[0] for f in facts) if winner is not None else (),rationale="Exact common-unit comparison of two distinct property paths; no decision from absent, incompatible or unasserted operands.")
                if kind=="noul":
                    row["request"]["questions"]["choice"]={"type":"noul","proposition":options[2]}
                    row["request"].pop("decisionPrompt",None)
                row["expected_joint_premises"]=sorted(f[0] for f in facts) if winner is not None and not single else []
                rows.append(row)
    return rows

if __name__=="__main__":
    dest=Path("target/round87/comparison.json")
    dest.parent.mkdir(exist_ok=False)
    raw=json.dumps(inventory(),ensure_ascii=False,sort_keys=True).encode()
    with dest.open("xb") as f:f.write(raw)
    print(len(inventory()),hashlib.sha256(raw).hexdigest())
