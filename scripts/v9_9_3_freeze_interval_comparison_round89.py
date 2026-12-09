#!/usr/bin/env python3
"""Development-only comparison of independently bounded measurements.

No prior benchmark rows, model outputs or reserved labels are used.
Intervals are mathematically evaluated with rational endpoints and explicit
open/closed boundaries. Human-independent review is not claimed.
"""
import hashlib,json
from pathlib import Path
from v9_9_3_eval_mixed_typed_score_boolean_round38 import case,record

def inventory():
    rows=[]
    for domain,s,p1,p2,unit in [
        ("optics","Assembly 6384","entrance width","exit width","mm"),
        ("fluidics","Loop 7521","supply volume","return volume","liters"),
    ]:
        a=f"The {p1} of {s}";b=f"The {p2} of {s}"
        opts=[f"{a} is less than {b[0].lower()+b[1:]}",f"{a} is equal to {b[0].lower()+b[1:]}",f"{a} is greater than {b[0].lower()+b[1:]}"]
        def r(k,path,value,**kw):return record(k,f"{path} is {value} {unit}.",**kw)
        # Possible order sets: negative/zero/positive. Every admissible
        # valuation must satisfy the conclusion before a Boolean is emitted.
        scenarios=[
            ("disjoint_open",[r("a",a,"at least 20"),r("b",b,"below 20")],{2},False),
            ("disjoint_reverse",[r("a",a,"below 20"),r("b",b,"at least 20")],{0},False),
            ("overlap",[r("a",a,"at least 10 and below 30"),r("b",b,"at least 20 and below 40")],{0,1,2},False),
            ("touching",[r("a",a,"at least 20"),r("b",b,"20")],{1,2},False),
            ("no_greater",[r("a",a,"below 20"),r("b",b,"20")],{0},False),
            ("combined",[r("a",a,"at least 15"),r("c",a,"below 18"),r("b",b,"19")],{0},False),
            ("exact_in_range",[r("a",a,"at least 10 and below 30"),r("c",a,"20"),r("b",b,"20")],{1},False),
            ("contradiction",[r("a",a,"at least 20"),r("c",a,"below 20"),r("b",b,"25")],set(),True),
            ("conflicting_values",[r("a",a,"15"),r("c",a,"25"),r("b",b,"20")],set(),True),
            ("missing",[r("a",a,"at least 20")],{0,1,2},False),
            ("conditional",[record("a",f"If the pump is active, {a.lower()} is at least 20 {unit}."),r("b",b,"below 20")],{0,1,2},False),
            ("expired",[r("a",a,"at least 20"),r("b",b,"below 20",scope="stale")],{0,1,2},False),
        ]
        for name,facts,possible,conflict in scenarios:
            for kind in ("choice","score","noul"):
                winner=next(iter(possible)) if len(possible)==1 else None
                anchors=[0,4,10]
                crit={f"c{i}":x for i,x in enumerate(opts)} if kind=="choice" else {"min":0,"max":10,"levels":[dict(description=x,value=anchors[i]) for i,x in enumerate(opts)]}
                gold=(None if winner is None else f"c{winner}" if kind=="choice" else anchors[winner]) if kind!="noul" else (True if possible=={2} else False if possible and 2 not in possible else None)
                decisive=tuple(x[0] for x in facts) if gold is not None else ("a","c") if conflict else ()
                row=case(domain,kind+"_"+name,s,crit,facts,gold,kind="choice" if kind=="noul" else kind,decisive=decisive,conflict=conflict,rationale=f"Independent interval order constraints; possible order indices: {sorted(possible)}.")
                if kind=="noul":
                    row["request"]["questions"]["choice"]={"type":"noul","proposition":opts[2]}
                    row["request"].pop("decisionPrompt",None)
                # Redundant bounds may be removed from the joint certificate.
                # For the two cases below, c/b alone establish the conclusion.
                row["expected_joint_premises"]=(["b","c"] if name in ("combined","exact_in_range") else sorted(x[0] for x in facts)) if gold is not None else []
                rows.append(row)
    return rows
if __name__=="__main__":
    dest=Path("target/round89/interval-comparison.json");dest.parent.mkdir(exist_ok=True)
    raw=json.dumps(inventory(),sort_keys=True,ensure_ascii=False).encode()
    with dest.open("xb") as f:f.write(raw)
    print(len(inventory()),hashlib.sha256(raw).hexdigest())
