#!/usr/bin/env python3
"""Raw canonical requests -> learned typed hypotheses -> Rust replay.

Candidate and protocol are frozen before loading the primary requests.
This script deliberately never opens any primary gold file or sealed data.
All learned results remain conditional; no answer or production override.
"""
import argparse,collections,json,os,random,re,subprocess
from pathlib import Path
import torch
from v9_9_3_train_multitask_compiler_round69 import (
    ROOT,BASE_FILES,FMANIFEST,NMANIFEST,SMANIFEST,MAX_INPUT,SEED,checked,sha,build,marked,words,
    numeric_input,numeric_decode,logic_decode,spans
)
OUT=ROOT/"target/round70"
EXE=ROOT/"target/round68/compositional-question-v3.exe"
EXE_SHA="894c18d6a8f1be6267e32e3e582911a93ff1723e0cc75c7745d6ce86c8a97c56"
WEIGHT=ROOT/"target/round69/joint-107/adapters.pt"
WEIGHT_SHA="3c7568a2a3d312a36c6409644c5cbdc5f889ac6cb8bd93d0e5644cd15f89dc04"
TRAIN_SOURCE=ROOT/"scripts/v9_9_3_train_multitask_compiler_round69.py"
# Original exact-commit request bytes from the isolated worktree.
PUBLISHED=ROOT/"target/round59/baseline-worktree"
MANIFEST=PUBLISHED/"data/audit/v9/v9.9-decisions-corpus.json"
def jsonl(path,rows):
    with path.open("xb") as f:
        for r in rows:f.write(json.dumps(r,ensure_ascii=False,sort_keys=True).encode()+b"\n")
def replay(rows,prepare=False):
    raw="".join(json.dumps(r,ensure_ascii=False)+"\n" for r in rows).encode()
    p=subprocess.run([str(EXE)]+(["--prepare"] if prepare else []),input=raw,capture_output=True,check=True)
    result=[json.loads(l) for l in p.stdout.splitlines()]
    assert len(result)==len(rows)
    return result
def ranges(text):
    offsets=[0]
    for c in text:offsets.append(offsets[-1]+len(c.encode()))
    return [[offsets[a],offsets[b]] for _,a,b in words(text)]
def windows(text):
    # Non-overlapping complete byte coverage; never select windows by gold
    # or omit a potential contradictory sentence. A too-long sentence fails.
    if 1<=len(words(text))<=64:return [(0,len(text.encode()),text)]
    ends=[m.end() for m in re.finditer(r"(?<=[.!?])\s+",text)]+[len(text)]
    out=[];begin=0;last=0
    for end in ends:
        if len(words(text[begin:end]))>64:
            if last==begin:return None
            chunk=text[begin:last]
            out.append((len(text[:begin].encode()),len(text[:last].encode()),chunk));begin=last
            if len(words(text[begin:end]))>64:return None
        last=end
    if begin<len(text):out.append((len(text[:begin].encode()),len(text.encode()),text[begin:]))
    if not out or len(out)>16 or any(not 1<=len(words(t))<=64 for _,_,t in out):return None
    return out
def logic_text(text):return "logic program: "+marked([w[0] for w in words(text)])
def number_row(records,description):
    rec=[dict(id=s["evidence_id"],text=s["excerpt"],sha256=s["sha256"]) for s in records]
    name="question"
    ids={r["id"] for r in rec}
    while name in ids:name+="_"
    rec.append(dict(id=name,text=description,sha256=sha(description.encode())))
    nums=[]
    for i,r in enumerate(rec):
        nums.extend(dict(record=i,**n) for n in spans(r["text"]))
    return dict(question=description,records=rec,numbers=nums)
def syntax(p,forms):
    if p is None:return False
    def node(i,depth,vars):
        if depth>16 or i>=len(p):raise ValueError()
        op=p[i];i+=1
        if op in ("not","all","some"):
            if op!="not":vars+=1
            if vars>3:raise ValueError()
            return node(i,depth+1,vars)
        if op in ("and","or","xor","imp","iff"):return node(node(i,depth+1,vars),depth+1,vars)
        if op not in ("a1","a2","a3"):raise ValueError()
        for j in range(1+int(op[1])):
            t=p[i];i+=1
            if t.startswith("v") and j>0:
                if int(t[1:])>=vars:raise ValueError()
            elif t.startswith("p") and t[1:].isdigit():
                k=int(t[1:])
                if k>=len(forms) or not all(c.isalnum() or c=="_" for c in forms[k]):raise ValueError()
            else:raise ValueError()
        return i
    try:return node(0,0,0)==len(p)
    except (ValueError,IndexError):return False

def request_frames():
    manifest=json.loads(MANIFEST.read_bytes())
    assert manifest["counts"]["scenarios"]==48 and manifest["counts"]["questions"]==240
    result=[]
    for e in manifest["scenarios"]:
        p=(PUBLISHED/e["request"]).resolve()
        assert p.is_relative_to(PUBLISHED.resolve())
        req=json.loads(checked(p,e["request_sha256"]))
        for qid,q in req["questions"].items():
            result.append(dict(id=e["scenario_id"]+"/"+qid,scenario=e["scenario_id"],kind=q["type"],request=req,question_id=qid))
    assert len(result)==240
    return result

@torch.no_grad()
def generate(tok,model,texts):
    unique=sorted(set(texts));results={}
    for i in range(0,len(unique),8):
        batch=unique[i:i+8];ids=[tok(t,add_special_tokens=True,truncation=False).input_ids for t in batch]
        eligible=[(t,a) for t,a in zip(batch,ids) if len(a)<=MAX_INPUT]
        if not eligible:continue
        n=max(len(a) for _,a in eligible);w=torch.zeros(len(eligible),n,dtype=torch.long);m=torch.zeros_like(w)
        for j,(_,a) in enumerate(eligible):w[j,:len(a)]=torch.tensor(a);m[j,:len(a)]=1
        z=model.generate(input_ids=w,attention_mask=m,max_new_tokens=96,num_beams=1,do_sample=False)
        for (t,_),value in zip(eligible,tok.batch_decode(z,skip_special_tokens=False),strict=True):
            results[t]=value.replace("<pad>","").replace("</s>","").strip()
        if i%128==0:print("decode",i,len(unique),flush=True)
    return results

def build_candidates(frames,invs,predictions):
    output=[]
    for frame,inv in zip(frames,invs,strict=True):
        row=dict(id=frame["id"],kind=frame["kind"],status=inv.get("status","missing_program"),inventory=inv)
        output.append(row)
        if "sources" not in inv:continue
        sources=inv["sources"];alts=inv["alternatives"];hypotheses=[]
        logical_sources=[]
        for s in sources:
            ws=windows(s["excerpt"])
            if not ws:break
            source=dict(evidence_id=s["evidence_id"]);compiled=[]
            for a,b,t in ws:
                forms=[w[0] for w in words(t)]
                p=logic_decode(predictions.get(logic_text(t),""),forms)
                if not syntax(p,forms):break
                compiled.append(dict(utf8_range=[a,b],sha256=sha(t.encode()),token_ranges=ranges(t),program=p))
            if len(compiled)!=len(ws):break
            if len(ws)==1:
                source.update(token_ranges=compiled[0]["token_ranges"],program=compiled[0]["program"])
            else:source["windows"]=compiled
            logical_sources.append(source)
        if len(logical_sources)==len(sources):
            alternatives=[]
            for a in alts:
                t=a["description"];forms=[w[0] for w in words(t)]
                p=logic_decode(predictions.get(logic_text(t),""),forms) if 1<=len(forms)<=64 else None
                if not syntax(p,forms):break
                alternatives.append(dict(description_sha256=a["description_sha256"],expression=dict(kind="logic",token_ranges=ranges(t),program=p)))
            if len(alternatives)==len(alts):
                hypotheses.append(dict(mode="source",logical_sources=logical_sources,alternatives=alternatives))
        numeric_alternatives=[]
        for a in alts:
            r=number_row(sources,a["description"]);inp=numeric_input(r)
            p=numeric_decode(predictions.get(inp,""),r) if inp else None
            if not p or p[-1]["op"]!="greater":break
            numeric_alternatives.append(dict(description_sha256=a["description_sha256"],expression=dict(kind="numeric",program=p)))
        if len(numeric_alternatives)==len(alts):
            hypotheses.append(dict(mode="source",logical_sources=[],alternatives=numeric_alternatives))
        row["hypotheses_generated"]=len(hypotheses)
        if not hypotheses:continue
        row["payload"]=dict(request=frame["request"],question_id=frame["question_id"],sources=[dict(evidence_id=s["evidence_id"],sha256=s["sha256"]) for s in sources],hypotheses=hypotheses)
    return output
def main():
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(SEED);random.seed(SEED)
    checked(EXE,EXE_SHA);checked(WEIGHT,WEIGHT_SHA)
    OUT.mkdir(parents=True,exist_ok=False)
    freeze=dict(development_only=True,promotion_eligible=False,base_hashes=BASE_FILES,weights_sha256=WEIGHT_SHA,binary_sha256=EXE_SHA,training_source_sha256=sha(TRAIN_SOURCE.read_bytes()),source_sha256=sha(Path(__file__).read_bytes()),folio_manifest_sha256=FMANIFEST,finqa_manifest_sha256=NMANIFEST,qasrl_manifest_sha256=SMANIFEST,decode="greedy, max 96 output tokens; complete inventories only",selection="all generated complete hypotheses must agree; never override production",primary_gold_read=False,official_heldout_read=False)
    (OUT/"candidate-freeze.json").write_bytes(json.dumps(freeze,sort_keys=True,indent=2).encode())
    # No primary labels in memory during any inference or hypothesis generation.
    frames=request_frames();jsonl(OUT/"requests.jsonl",frames)
    invs=replay([dict(request=f["request"],question_id=f["question_id"]) for f in frames],True)
    jsonl(OUT/"inventories.jsonl",invs)
    texts=[]
    for inv in invs:
        if "sources" not in inv:continue
        for s in inv["sources"]:
            ws=windows(s["excerpt"])
            if ws:texts.extend(logic_text(t) for _,_,t in ws)
        for a in inv["alternatives"]:
            t=a["description"]
            if 1<=len(words(t))<=64:texts.append(logic_text(t))
            r=number_row(inv["sources"],t);inp=numeric_input(r)
            if inp:texts.append(inp)
    tok,model=build();adapters=torch.load(WEIGHT,map_location="cpu",weights_only=True)
    missing=model.load_state_dict(adapters,strict=False)
    assert not missing.unexpected_keys and set(adapters)=={n for n,p in model.named_parameters() if p.requires_grad}
    assert all(torch.isfinite(v).all().item() for v in adapters.values());model.eval();model.config.use_cache=True
    predictions=generate(tok,model,texts)
    (OUT/"decoded.json").write_bytes(json.dumps(predictions,ensure_ascii=False,sort_keys=True).encode())
    rows=build_candidates(frames,invs,predictions);payload=[r["payload"] for r in rows if "payload" in r]
    jsonl(OUT/"proposals.jsonl",payload)
    results=replay(payload);i=0
    for r in rows:
        if "payload" not in r:continue
        result=results[i];i+=1
        assert result["semantic_verified"] is False and result["action_authorized"] is False
        r["raw"]=result;r["status"]=result.get("consensus_status",result.get("status","invalid"))
        del r["payload"]
    assert i==len(results)
    dest=OUT/"primary-predictions.jsonl";jsonl(dest,rows)
    print("primary raw inference",len(rows),"valid inventory",sum("sources" in x for x in invs),"hypotheses",len(payload),"status",dict(collections.Counter(r["status"] for r in rows)),"prediction sha",sha(dest.read_bytes()),flush=True)
if __name__=="__main__":main()
