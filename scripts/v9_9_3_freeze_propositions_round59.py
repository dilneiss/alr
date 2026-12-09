#!/usr/bin/env python3
"""Freeze FOLIO v2 human-written formula supervision, split by whole story.

Only public training is read. The official validation file is not downloaded.
Annotation-to-token anchoring is weak supervision, NOT an equivalence proof.
Unanchorable or collapsed symbols are excluded from the pointer target only.
"""
import collections
import hashlib
import json
import re
from pathlib import Path

ROOT=Path(__file__).resolve().parents[1]
DIR=ROOT/"target/round59/folio"
SOURCE_SHA="6155d4a859fbc367530f2c355032e42b9c6d4e435337890feb6e948331fc79a9"
REVISION="295b95fb4fe9be4ff3f933b73142d142cf6b2c97"
OPS={"↔":("iff",1),"→":("imp",2),"∨":("or",3),"⊕":("xor",3),"∧":("and",4)}
MAX_WORDS=64
STOP=set("a an the is are was were be been being has have had of to in on at by for as with and or not no all some every only can do does did that this who which it they he she from if than".split())

def sha(b):return hashlib.sha256(b).hexdigest()
def norm(text):return " ".join(text.casefold().split())
def words(text):
    offsets=[0]
    for c in text: offsets.append(offsets[-1]+len(c.encode()))
    return [(m.group(),offsets[m.start()],offsets[m.end()]) for m in re.finditer(r"\w+|[^\w\s]",text)]
def parse(form):
    form=form.strip().replace("->","→").replace("<->","↔").replace("⇒","→").replace("⇔","↔")
    ts=re.findall(r"[∀∃¬∧∨⊕→↔(),]|[^\W\d]\w*",form)
    if "".join(ts)!=re.sub(r"\s+","",form):raise ValueError("unsupported symbol")
    i=0
    def take():
        nonlocal i
        if i>=len(ts):raise ValueError("unexpected end")
        x=ts[i];i+=1;return x
    def require(t):
        if take()!=t:raise ValueError("unexpected token")
    def unary(env):
        t=take()
        if t=="¬":return ["not",unary(env)]
        if t in ("∀","∃"):
            name=take()
            if not re.fullmatch(r"[a-z]\w*",name) or name in env or len(env)>=3:raise ValueError("variable")
            return ["all" if t=="∀" else "some",expr(env+[name],1) if i<len(ts) and ts[i]!="(" else unary(env+[name])]
        if t=="(":
            f=expr(env,1);require(")");return f
        if not re.fullmatch(r"[^\W\d]\w*",t):raise ValueError("predicate")
        require("(");args=[]
        while True:
            a=take()
            if not re.fullmatch(r"[^\W\d]\w*",a):raise ValueError("term")
            if a in env:args.append(["v",env.index(a)])
            elif a in ("x","y","z","w","u","v"):raise ValueError("free variable")
            else:args.append(["c",a])
            sep=take()
            if sep==")":break
            if sep!=",":raise ValueError("separator")
        if not 1<=len(args)<=3:raise ValueError("arity")
        return ["atom",t,args]
    def expr(env,minprec):
        nonlocal i
        left=unary(env)
        while i<len(ts) and ts[i] in OPS and OPS[ts[i]][1]>=minprec:
            name,prec=OPS[take()]
            right=expr(env,prec if name=="imp" else prec+1)
            left=[name,left,right]
        return left
    f=expr([],1)
    if i!=len(ts):raise ValueError("trailing")
    return f

def anchors(f,tokens):
    bindings={}
    occupied={}
    def anchor(name,kind):
        key=(kind,name)
        if key in bindings:return bindings[key]
        parts=[p.casefold() for p in re.findall(r"[A-Z]+(?=[A-Z][a-z]|\b)|[A-Z]?[a-z]+|\d+",name.replace("_"," ")) if p.casefold() not in STOP]
        exact=name.casefold().replace("_","")
        if kind=="c":
            hits=[(3,i) for i,(t,*_) in enumerate(tokens) if t.casefold()==exact]
        else:
            hits=[]
            for i,(t,*_) in enumerate(tokens):
                t=t.casefold()
                if t in STOP or not t.isalnum():continue
                scores=[]
                for p in parts:
                    if t==p:scores.append((3,len(p)))
                    elif len(p)>=4 and len(t)>=4 and (p.startswith(t) or t.startswith(p)) and abs(len(p)-len(t))<=3:scores.append((2,min(len(p),len(t))))
                if scores:hits.append((max(scores),i))
        if not hits:raise ValueError("unanchorable")
        best=max(score for score,_ in hits)
        indices=[i for score,i in hits if score==best]
        if len({tokens[i][0].casefold() for i in indices})!=1:raise ValueError("ambiguous anchor")
        i=indices[0];surface=tokens[i][0].casefold()
        if (kind,surface) in occupied and occupied[(kind,surface)]!=name:raise ValueError("collapsed identities")
        occupied[(kind,surface)]=name;bindings[key]=i
        return i
    def walk(node,depth=0):
        if depth>16:raise ValueError("depth")
        op=node[0]
        if op=="atom":
            args=node[2];return [f"a{len(args)}",f"p{anchor(node[1],'p')}"]+[f"v{a[1]}" if a[0]=="v" else f"p{anchor(a[1],'c')}" for a in args]
        return [op]+[t for child in node[1:] for t in walk(child,depth+1)]
    seq=walk(f)
    if len(seq)>64:raise ValueError("formula budget")
    return seq,[dict(kind=k[0],symbol=k[1],token=i,anchor=tokens[i][0].casefold()) for k,i in sorted(bindings.items())]

def main():
    raw=(DIR/"train-v2-tasksource.jsonl").read_bytes()
    assert sha(raw)==SOURCE_SHA
    rows=[json.loads(l) for l in raw.splitlines()]
    groups=collections.defaultdict(list);malformed=[]
    for r in rows:
        if len(r["premises"].splitlines())!=len(r["premises-FOL"].splitlines()):
            malformed.append(str(r["example_id"]));continue
        groups[r["story_id"]].append(r)
    # Split whole stories before any model fitting. Remove exact NL overlaps
    # from training (including conclusions), rather than allow memorization.
    dev_ids={i for i in groups if int(sha(f"folio-v2-story:{i}".encode())[:8],16)%5==0}
    def sentences(r):return list(zip(r["premises"].splitlines(),r["premises-FOL"].splitlines(),strict=True))+[(r["conclusion"],r["conclusion-FOL"])]
    dev_text={norm(t) for i in dev_ids for r in groups[i] for t,_ in sentences(r)}
    train_ids={i for i in groups if i not in dev_ids and not any(norm(t) in dev_text for r in groups[i] for t,_ in sentences(r))}
    manifest={"source_sha256":SOURCE_SHA,"revision":REVISION,"source":"https://huggingface.co/datasets/tasksource/folio","license":"CC BY-SA 4.0 per original repository; mirror metadata may differ","official_validation_read":False,"split":"story hash modulo five; remove entire overlapping training stories","malformed_example_ids":malformed,"partitions":{}}
    for split,ids in [("train",train_ids),("dev",dev_ids)]:
        unique={};cases=[];reject=collections.Counter()
        for i in sorted(ids):
            for r in groups[i]:
                case=[]
                for text,formula in sentences(r):
                    text=text.strip();key=sha((str(i)+"\0"+text+"\0"+formula).encode())
                    if key not in unique:
                        ts=words(text);record=dict(id=key,story=i,text=text,formula=formula,tokens=ts,program=None,bindings=[])
                        try:
                            if not 1<=len(ts)<=MAX_WORDS:raise ValueError("source length")
                            ast=parse(formula);record["ast"]=ast
                            record["program"],record["bindings"]=anchors(ast,ts)
                        except ValueError as e:reject[str(e)]+=1
                        unique[key]=record
                    case.append(key)
                cases.append(dict(id=str(r["example_id"]),story=i,premises=case[:-1],claim=case[-1],gold=r["label"]))
        # Verify exact source and formula consistency, keep only fully anchored
        # stories for whole-theory oracle, not for individual parsing metrics.
        for c in cases:
            rs=[unique[k] for k in c["premises"]+[c["claim"]]]
            table=collections.defaultdict(set);reverse=collections.defaultdict(set)
            for r in rs:
                for b in r["bindings"]:
                    table[(b["kind"],b["symbol"])].add(b["anchor"])
                    reverse[(b["kind"],b["anchor"])].add(b["symbol"])
            c["oracle_anchored"]=all(r["program"] is not None for r in rs) and all(len(v)==1 for v in table.values()) and all(len(v)==1 for v in reverse.values())
        for name,items in [(split+"-sentences",list(unique.values())),(split+"-cases",cases)]:
            p=DIR/(name+".jsonl")
            with p.open("xb") as f:
                for r in items:f.write(json.dumps(r,ensure_ascii=False,sort_keys=True).encode()+b"\n")
            manifest["partitions"][name]=dict(rows=len(items),sha256=sha(p.read_bytes()))
        manifest["partitions"][split]=dict(stories=len(ids),sentences=len(unique),anchored=sum(r["program"] is not None for r in unique.values()),anchored_cases=sum(c["oracle_anchored"] for c in cases),rejected=dict(reject))
    p=DIR/"manifest.json"
    with p.open("x",encoding="utf8") as f:json.dump(manifest,f,ensure_ascii=False,sort_keys=True,indent=2)
    print(json.dumps(manifest,indent=2),flush=True)
    print("manifest",sha(p.read_bytes()),flush=True)
if __name__=="__main__":main()
