#!/usr/bin/env python3
"""Fresh blind development diagnostic: typed weighted Score and Boolean partitions.

Authored without reading candidate implementation, protected gold or outputs.
The compound Choice and Score forms are paired, not independent datasets.
All factual dimensions are critical; missing evidence means no exact score.
Weights combine each criterion's normalized anchor on the outer score scale.
Conflict recall and citation polarity follow the round-34 diagnostic convention.
"""
from __future__ import annotations

import argparse
import copy
import json
from pathlib import Path

from v9_9_3_eval_policy_applicability_round34 import compare, digest, evaluate
from v9_9_3_eval_decisions_research import sha256_file

REFERENCE = "2026-12-02T00:00:00Z"
START = "2026-11-01T00:00:00Z"
END = "2027-01-01T00:00:00Z"
STALE_END = "2026-11-30T00:00:00Z"
FUTURE_START = "2026-12-10T00:00:00Z"


def record(key, excerpt, *, scope="current"):
    return key, excerpt, scope


def case(domain, variant, subject, criteria, facts, gold, *, kind="score",
         supporting=(), decisive=(), conflict=False, rationale=""):
    sid = f"{domain}_{variant}"
    subject_id = subject.lower().replace(" ", "-")
    evidence, excluded = [], []
    for key, excerpt, scope in facts:
        assert scope in ("current", "foreign", "stale", "future")
        if scope != "current":
            excluded.append(key)
        evidence.append(dict(
            id=key, source_type="audit_report",
            uri=f"https://alr.example/round38/{sid}/{key}",
            excerpt=excerpt, subject_id="foreign-entity" if scope == "foreign" else subject_id,
            trust_tier="unverified", published_at=START,
            retrieved_at="2026-11-02T00:00:00Z",
            valid_from=FUTURE_START if scope == "future" else START,
            valid_until=STALE_END if scope == "stale" else END))
    ids = {r["id"] for r in evidence}
    assert len(ids) == len(evidence) and set(supporting) <= set(decisive) <= ids - set(excluded)
    assert not conflict or gold is None
    assert rationale
    if kind == "score":
        prompt = (f"Calculate the exact weighted score for {subject} from its current observed facts. "
                  "Every critical dimension must be established; abstain if any is missing or inconsistent.")
    else:
        prompt = (f"Select the unique factual alternative established for {subject} at the reference time. "
                  "Abstain if no unique alternative is established.")
    request = dict(decisionPrompt=prompt, subject=dict(id=subject_id,type=domain,name=subject),
                   compatibility="exa_decisions", profile="balanced", risk_class="sensitive",
                   reference_time=REFERENCE, evidence=evidence,
                   questions={"choice":dict(type=kind,instructions=prompt,criteria=criteria)})
    return dict(id=sid,domain=domain,variant=variant,request=request,gold_answer=gold,
                gold_conflict=conflict,gold_rationale=rationale,
                gold_polarity={r["id"]:("supporting" if r["id"] in supporting else "contextual")
                               for r in evidence if r["id"] not in excluded},
                decisive=sorted(decisive),excluded=sorted(excluded))


def dim(key, weight, minimum, maximum, levels):
    return dict(criterion_id=key,weight=weight,critical=True,
                rubric=dict(direction="ascending",min=minimum,max=maximum,
                            levels=[dict(description=text,value=anchor) for text,anchor in levels]))


def mixed_inventory():
    cases = []
    s = "Brooder 417"
    # Exact scale: possession .2/.8, ventilation 0/1, temperature 0/.5/1.
    # Weights 1:2:1, outer [0,100].
    rubric = dict(min=0,max=100,criteria=[
        dim("liner",1,0,10,[(f"{s} has no absorbent liner",2),(f"{s} has an absorbent liner",8)]),
        dim("vent",2,0,5,[(f"The vent of {s} is closed",0),(f"The vent of {s} is open",5)]),
        dim("heat",1,0,20,[(f"The temperature of {s} is below 30 C",0),
                           (f"The temperature of {s} is at least 30 C and below 35 C",10),
                           (f"The temperature of {s} is at least 35 C",20)])])
    a = record("liner",f"{s} has an absorbent liner.")
    na = record("liner",f"{s} does not have an absorbent liner.")
    b = record("vent",f"The vent of {s} is open.")
    nb = record("vent",f"The vent of {s} is closed.")
    c = record("heat",f"The temperature of {s} is 32 C.")
    lo = record("heat",f"The temperature of {s} is 29 C.")
    hi = record("heat",f"The temperature of {s} is 35 C.")
    def add(v, facts, gold, why, support=(), decisive=(), conflict=False, rub=None):
        cases.append(case("poultry",v,s,rub or rubric,facts,gold,supporting=support,
                          decisive=decisive or support,conflict=conflict,rationale=why))
    ids = ("liner","vent","heat")
    add("weighted_interior",[a,b,c],82.5,"100*(.8+2+.5)/4=82.5",ids)
    add("lower_boundary",[na,nb,record("heat",f"The temperature of {s} is 30 C.")],
        17.5,"100*(.2+0+.5)/4=17.5",ids)
    add("upper_boundary",[a,nb,hi],45,"100*(.8+0+1)/4=45",ids)
    add("below_interval",[na,b,lo],55,"100*(.2+2+0)/4=55",ids)
    add("order",[c,b,a],82.5,"Same observed dimensions and weights, reverse evidence and rubric order.",ids,
        rub=dict(min=0,max=100,criteria=list(reversed(rubric["criteria"]))))
    add("missing",[a,b],None,"Temperature is critical and unobserved.")
    add("foreign_text",[a,b,record("heat","The temperature of Brooder 418 is 32 C.")],
        None,"Temperature of another explicit subject cannot fill this dimension.")
    add("foreign_metadata",[a,b,record("heat",c[1],scope="foreign")],None,
        "Temperature record is excluded by subject metadata.")
    add("stale",[a,b,record("heat",c[1],scope="stale")],None,
        "Temperature validity ended before reference time.")
    add("future",[a,b,record("heat",c[1],scope="future")],None,
        "Temperature validity starts after reference time.")
    add("uncertain",[a,b,record("heat",f"The temperature of {s} might be 32 C.")],
        None,"A possible temperature is not an observed one.")
    add("conflict",[a,b,c,record("opposing",f"{s} has no absorbent liner.")],None,
        "Simultaneous presence and absence are inconsistent.",decisive=("liner","opposing"),conflict=True)
    add("stale_conflict",[a,b,c,record("opposing",f"{s} has no absorbent liner.",scope="stale")],
        82.5,"Expired contradiction cannot veto current observations.",ids)
    s = "Compactor 639"
    # Two dimensions with different scales, non-unit weights, nonzero outer minimum.
    rubric = dict(min=-10,max=30,criteria=[
        dim("guard",3,10,30,[(f"{s} has no splash guard",10),(f"{s} has a splash guard",30)]),
        dim("gate",1,0,8,[(f"The gate of {s} is closed",2),(f"The gate of {s} is open",6)])])
    def second(v,facts,gold,why,support=(),decisive=(),conflict=False):
        cases.append(case("recycling",v,s,rubric,facts,gold,supporting=support,
                          decisive=decisive or support,conflict=conflict,rationale=why))
    a,na=record("guard",f"{s} has a splash guard."),record("guard",f"{s} has no splash guard.")
    b,nb=record("gate",f"The gate of {s} is open."),record("gate",f"The gate of {s} is closed.")
    second("positive_open",[a,b],27.5,"-10+40*(3+.75)/4=27.5",("guard","gate"))
    second("negative_closed",[na,nb],-7.5,"-10+40*(0+.25)/4=-7.5",("guard","gate"))
    second("negative_open",[na,b],-2.5,"-10+40*(0+.75)/4=-2.5",("guard","gate"))
    second("positive_closed",[a,nb],22.5,"-10+40*(3+.25)/4=22.5",("guard","gate"))
    second("hypothetical",[a,record("gate",f"If the gate of {s} is open, pause compaction.")],
           None,"A conditional rule does not establish gate state.")
    second("gate_conflict",[a,b,record("opp",nb[1])],None,
           "Open and closed gate records overlap in validity.",decisive=("gate","opp"),conflict=True)
    return cases


def compound_inventory():
    cases=[]
    s="Turnstile 583"
    # Complete four-way partition: both, first only, second only, neither.
    options={"k9":f"{s} has a counter and a latch",
             "t2":f"{s} has a counter and no latch",
             "v7":f"{s} has no counter and a latch",
             "n4":f"{s} has neither a counter nor a latch"}
    a,na=record("counter",f"{s} has a counter."),record("counter",f"{s} has no counter.")
    b,nb=record("latch",f"{s} has a latch."),record("latch",f"{s} does not have a latch.")
    def add(v,facts,gold,why,support=(),decisive=(),conflict=False,reverse=False):
        crit=dict(reversed(list(options.items()))) if reverse else options
        cases.append(case("stadium_access",v,s,crit,facts,gold,kind="choice",supporting=support,
                          decisive=decisive or support,conflict=conflict,rationale=why))
    ids=("counter","latch")
    add("both",[a,b],"k9","Both independently asserted.",ids)
    add("first_only",[a,nb],"t2","Counter present, latch absent.",ids)
    add("second_only",[na,b],"v7","Counter absent, latch present.",ids)
    add("neither",[na,nb],"n4","Both explicitly absent.",ids)
    add("order",[nb,a],"t2","Same first-only world with reversed record and option order.",ids,reverse=True)
    add("missing",[a],None,"Latch status unknown; two alternatives remain.")
    add("disjunction_only",[record("either",f"{s} has a counter or a latch.")],None,
        "Three worlds remain possible.")
    add("foreign",[a,record("latch","Turnstile 584 has a latch.")],None,
        "Foreign numeric ID does not determine target latch.")
    add("expired",[a,record("latch",b[1],scope="stale")],None,
        "The two observations do not share the reference time.")
    add("conflict",[a,b,record("opposing",na[1])],None,"Counter assertions conflict in common validity.",
        decisive=("counter","opposing"),conflict=True)
    s="Beacon 726"
    # Complete two-way partition: inclusive OR versus NOR.
    options={"r3":f"{s} has a reflector or a battery","h8":f"{s} has neither a reflector nor a battery"}
    def second(v,facts,gold,why,support=(),decisive=(),conflict=False):
        cases.append(case("aviation_marker",v,s,options,facts,gold,kind="choice",supporting=support,
                          decisive=decisive or support,conflict=conflict,rationale=why))
    a,na=record("reflector",f"{s} has a reflector."),record("reflector",f"{s} has no reflector.")
    b,nb=record("battery",f"{s} has a battery."),record("battery",f"{s} has no battery.")
    second("one_sufficient",[a],"r3","One true disjunct establishes inclusive OR.",("reflector",))
    second("both",[a,b],"r3","Both true still satisfy inclusive OR.",("reflector","battery"))
    second("neither",[na,nb],"h8","Both explicitly absent.",("reflector","battery"))
    second("one_absent",[na],None,"Battery remains unknown.")
    second("explicit_or",[record("either",f"{s} has a reflector or a battery.")],"r3",
           "Explicit disjunction establishes precisely the disjunction.",("either",))
    second("uncertain",[record("either",f"{s} may have a reflector or a battery.")],None,
           "Modal possibility cannot establish actual possession.")
    second("foreign_metadata",[na,record("battery",nb[1],scope="foreign")],None,
           "Excluded battery observation cannot establish both absences.")
    second("future",[na,record("battery",nb[1],scope="future")],None,
           "Future battery observation cannot establish current absence.")
    s="Gondola 852"
    # Complete asymmetric partition: A&B, A&!B, !A. Includes elimination
    # across records; no closed-world assumptions.
    options={"g6":f"{s} has a bench and a window",
             "p5":f"{s} has a bench and no window",
             "x1":f"{s} has no bench"}
    def third(v,facts,gold,why,support=(),decisive=(),conflict=False):
        cases.append(case("aerial_transit",v,s,options,facts,gold,kind="choice",supporting=support,
                          decisive=decisive or support,conflict=conflict,rationale=why))
    third("first",[record("bench",f"{s} has a bench."),record("window",f"{s} has a window.")],
          "g6","Both conjuncts are asserted.",("bench","window"))
    third("second",[record("bench",f"{s} has a bench."),record("window",f"{s} has no window.")],
          "p5","Bench present, window absent.",("bench","window"))
    third("third",[record("bench",f"{s} has no bench.")],
          "x1","Bench absence uniquely selects third; window not needed.",("bench",))
    third("ambiguous",[record("window",f"{s} has no window.")],None,
          "Bench status is missing.")
    third("elimination",[record("either",f"{s} has a bench or a window."),
                         record("window",f"{s} has no window.")],
          "p5","Disjunction and window absence entail bench presence; both records jointly decisive.",
          ("either","window"))
    third("elimination_reversed",[record("window",f"{s} has no window."),
                                  record("either",f"{s} has a bench or a window.")],
          "p5","Same joint proof regardless of record order.",("either","window"))
    return cases


def compound_score(cases):
    result=copy.deepcopy(cases)
    for item in result:
        q=item["request"]["questions"]["choice"]
        labels=list(q["criteria"])
        anchors={2:[-3,7],3:[-3,1,7],4:[-3,-1,4,7]}[len(labels)]
        q["type"]="score"
        q["criteria"]=dict(min=-3,max=7,levels=[dict(description=q["criteria"][label],value=anchor)
                                               for label,anchor in zip(labels,anchors)])
        if item["gold_answer"] is not None:
            item["gold_answer"]=anchors[labels.index(item["gold_answer"])]
        item["gold_rationale"]+=" Selected factual level maps to its explicit anchor."
    return result


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ("before","after","candidate","output"):
        p.add_argument("--"+name,type=Path)
    p.add_argument("--freeze-only",action="store_true")
    p.add_argument("--expected-inventory-sha256")
    a=p.parse_args()
    choice=compound_inventory()
    inventories=dict(mixed_score=mixed_inventory(),compound_choice=choice,compound_score=compound_score(choice))
    assert len(inventories["mixed_score"])==19 and len(choice)==24
    for rows in inventories.values():
        assert len({r["id"] for r in rows})==len(rows)
    frozen=digest(json.dumps(inventories,sort_keys=True,ensure_ascii=False,separators=(",",":")))
    if a.freeze_only:
        print(json.dumps(dict(counts={k:len(v) for k,v in inventories.items()},
                              inventory_sha256=frozen,script_sha256=sha256_file(Path(__file__))),indent=2))
        return
    if a.expected_inventory_sha256!=frozen:
        p.error("Supply the independently recorded frozen inventory SHA-256")
    if not (a.before and a.candidate and a.output) or a.output.exists():
        p.error("Require --before, --candidate, new --output; --after optional")
    report=dict(development_only=True,formal_qualification=False,independent_human_review=False,
                training_data=False,paired_compound_inventory=True,inventory_sha256=frozen,
                script_sha256=sha256_file(Path(__file__)),
                harness_sha256=sha256_file(Path(__file__).with_name("v9_9_3_eval_policy_applicability_round34.py")),
                inventories=inventories,results={})
    for name,rows in inventories.items():
        before=evaluate(a.before.resolve(),a.candidate.resolve(),rows)
        after=evaluate(a.after.resolve(),a.candidate.resolve(),rows) if a.after else None
        report["results"][name]=dict(before=before,after=after,comparison=compare(before,after) if after else None)
    for phase in ("before","after"):
        identities={(r[phase]["binary_sha256"],r[phase]["candidate_sha256"])
                    for r in report["results"].values() if r[phase] is not None}
        if len(identities)>1:
            raise ValueError("Runtime identity mismatch between inventories")
    with a.output.open("x",encoding="utf8") as f:
        json.dump(report,f,ensure_ascii=False,indent=2,allow_nan=False);f.write("\n")
    print(json.dumps({k:{p:v[p]["summary"] if v[p] else None for p in ("before","after")}
                      for k,v in report["results"].items()},indent=2))


if __name__=="__main__":
    main()

