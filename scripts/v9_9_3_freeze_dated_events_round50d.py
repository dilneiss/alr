#!/usr/bin/env python3
"""Frozen development controls for exact calendar-scoped events.

Dates, roles and truth conditions are constructed independently of the
main Decisions benchmark. Paired primitive queries share the same worlds.
"""
import json
from pathlib import Path
from v9_9_3_eval_mixed_typed_score_boolean_round38 import case, record
from v9_9_3_eval_decisions_research import sha256_file

def inventory():
    rows=[]
    domains=[
        ("ceramic_transport","Tray 8472",
         "The courier sent the tray 8472 to Clara",
         "The courier did not send the tray 8472 to Clara",
         "The tray 8472 was sent to Clara by the courier",
         "The tray 8472 was not sent to Clara by the courier",
         "Clara sent the tray 8472 to the courier",
         "The courier might have sent the tray 8472 to Clara"," on "),
        ("manutencao","Sensor 3658",
         "A técnica reparou o sensor 3658",
         "A técnica não reparou o sensor 3658",
         "O sensor 3658 foi reparado pela técnica",
         "O sensor 3658 não foi reparado pela técnica",
         "O sensor 3658 reparou a técnica",
         "A técnica talvez tenha reparado o sensor 3658"," em "),
    ]
    for domain,subject,pos,neg,passive,pneg,reverse,modal,sep in domains:
        d="2026-10-14"
        prior="2026-10-13"
        later="2026-10-15"
        p=pos+sep+d; n=neg+sep+d
        options={"affirmed":p,"denied":n}
        rubric={"min":0,"max":10,"levels":[{"description":n,"value":0},{"description":p,"value":10}]}
        scenarios=[
            ("affirmed",[record("doc",passive+sep+d+".")],True,False,("doc",)),
            ("denied",[record("doc",pneg+sep+d+".")],False,False,("doc",)),
            ("past_only",[record("doc",passive+sep+prior+".")],None,False,()),
            ("later_only",[record("doc",passive+sep+later+".")],None,False,()),
            ("undated",[record("doc",passive+".")],None,False,()),
            ("role_reverse",[record("doc",reverse+sep+d+".")],None,False,()),
            ("modal",[record("doc",modal+sep+d+".")],None,False,()),
            ("invalid_calendar",[record("doc",passive+sep+"2026-02-29.")],None,False,()),
            ("different_dates",[record("a",passive+sep+d+"."),record("b",pneg+sep+prior+".")],True,False,("a",)),
            ("same_date_conflict",[record("a",passive+sep+d+"."),record("b",pneg+sep+d+".")],None,True,("a","b")),
            ("future_record",[record("doc",passive+sep+d+".",scope="future")],None,False,()),
            ("stale_record",[record("doc",passive+sep+d+".",scope="stale")],None,False,()),
        ]
        for name,facts,truth,conflict,decisive in scenarios:
            for kind in ("noul","choice","score"):
                expected=truth if kind=="noul" else (None if truth is None else ("affirmed" if truth else "denied") if kind=="choice" else (10 if truth else 0))
                support=decisive if truth is not None and (kind!="noul" or truth) else ()
                row=case(domain,kind+"_"+name,subject,options if kind=="choice" else rubric if kind=="score" else {},facts,expected,kind=kind if kind!="noul" else "choice",supporting=support,decisive=decisive,conflict=conflict,rationale="Only the same explicitly dated event and participants establish the requested occurrence.")
                if kind=="noul":
                    row["request"]["questions"]["choice"]={"type":"noul","proposition":p}
                    row["request"].pop("decisionPrompt",None)
                    if truth is False:
                        for key in decisive:row["gold_polarity"][key]="contradicting"
                row["expected_joint_premises"]=[]
                rows.append(row)
    return rows
if __name__=="__main__":
    p=Path("target/round50/dated-events.json")
    rows=inventory()
    with p.open("x",encoding="utf-8",newline="\n") as f:json.dump(rows,f,ensure_ascii=False,sort_keys=True)
    print("frozen",len(rows),sha256_file(p))
