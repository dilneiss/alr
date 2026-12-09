#!/usr/bin/env python3
"""Evaluate executable compiler theories with complete argument spans.

Span candidates derive from independently trained QA-SRL graph extraction.
An ambiguous argument is not arbitrarily expanded. Evaluate singleton and
whole-span hypotheses separately and require agreement for a conditional
consensus. All outputs remain unverified interpretations.
"""
import argparse,collections,json,subprocess
from pathlib import Path
import torch
from v9_9_3_train_proposition_compiler_round59 import ArcParser,ROOT,DIR,MANIFEST,ROLE_FREEZE,checked,sha,words,grams,MAX_GRAMS,load
from v9_9_3_train_span_graph_round63 import SpanGraph,spans,NROLE
from v9_9_3_train_graph_compiler_round64 import SPAN_MANIFEST,PREVIOUS
from v9_9_3_train_symbol_linker_round61 import GOLD
OUT=ROOT/"target/round64/program-evaluation"
EXE=ROOT/"target/round63/proposition-program-v3.exe"

@torch.no_grad()
def graph_edges(model,text,vocab):
    ts=words(text);n=len(ts)
    if not 1<=n<=64:return []
    w=torch.tensor([[2]+[vocab.get(t[0].casefold(),1) for t in ts]])
    c=torch.tensor([[[0]*MAX_GRAMS]+[grams(t[0]) for t in ts]])
    h=model.encode(w,c,torch.ones_like(w,dtype=torch.bool))[0]
    ps=torch.where(model.pred(h).squeeze(-1)>0)[0];st=spans(n);out=[]
    if len(ps):
        z=model.score(h,ps,st);counts=model.count(h[ps]).argmax(-1)
        for k,p in enumerate(ps.tolist()):
            valid=~((st[:,0]<=p)&(p<st[:,1]));count=min(int(counts[k]),int(valid.sum())*NROLE)
            for ix in z[k].masked_fill(~valid[:,None],-1e4).flatten().topk(count).indices.tolist():
                a,b=st[ix//NROLE].tolist();out.append((p,a,b,ix%NROLE))
    return out

def expand(pred,edges,text):
    if not pred:return None,None,0
    p=pred["program"];bindings=pred["bindings"];ts=words(text);n=len(ts);table=collections.defaultdict(set)
    def parse(i):
        t=p[i];i+=1
        if t in ("all","some","not"):return parse(i)
        if t in ("and","or","xor","imp","iff"):return parse(parse(i))
        if t not in ("a1","a2","a3"):raise ValueError("opcode")
        arity=int(t[1]);predicate=p[i];i+=1
        pi=bindings[predicate]["token"]
        for arg in p[i:i+arity]:
            if arg.startswith("k"):
                ai=bindings[arg]["token"]
                for head,a,b,role in edges:
                    if head==pi and a<=ai<b:
                        # Full range with alphanumeric boundary tokens,
                        # do not silently trim a qualifier or punctuation.
                        if ts[a][0].replace("_","").isalnum() and ts[b-1][0].replace("_","").isalnum():
                            table[arg].add((a,b))
        return i+arity
    try:
        if parse(0)!=len(p):return None,None,0
    except (IndexError,KeyError,ValueError):return None,None,0
    singleton={k:(v["token"],v["token"]+1) for k,v in bindings.items()}
    expanded=singleton.copy();changed=0
    for k,options in table.items():
        if len(options)==1:
            pair=next(iter(options))
            if pair!=singleton[k]:expanded[k]=pair;changed+=1
        elif len(options)>1:
            # Explicitly unhandled ambiguity; no arbitrary full-span program.
            return pred["executable"],None,0
    def program(bound):
        for role in ("s","k"):
            values=[" ".join(ts[i][0].casefold() for i in range(a,b)) for k,(a,b) in bound.items() if k.startswith(role)]
            if len(set(values))!=len(values):return None
        return [
            (f"p{bound[t][0]}" if bound[t][1]==bound[t][0]+1 else f"p{bound[t][0]}-{bound[t][1]}") if t in bound else t for t in p]
    return program(singleton),program(expanded),changed

def summary(rows):
    return dict(n=len(rows),correct=sum(x["correct"] for x in rows),decisive_correct=sum(x["correct"] and x["state"] in ("true","false") for x in rows),
        wrong_decisive=sum(not x["correct"] and x["state"] in ("true","false") for x in rows),states=dict(collections.Counter(x["state"] for x in rows)))

def main():
    p=argparse.ArgumentParser();p.add_argument("--kind",choices=("original","control","graph"),required=True);a=p.parse_args()
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True)
    manifest=json.loads(checked(DIR/"manifest.json",MANIFEST))
    role=ROOT/"target/round51/role-heads";frozen=json.loads(checked(role/"frozen.json",ROLE_FREEZE));mapping=json.loads(checked(role/"mapping.json",frozen["mapping_sha256"]))
    path=ROOT/"target/round63/whole"
    sr=json.loads((path/"results.json").read_bytes());assert sr["manifest_sha256"]==SPAN_MANIFEST
    model=SpanGraph(ArcParser(len(mapping["vocab"])+3,len(mapping["labels"]),len(mapping["pos"])),"whole")
    checked(path/"weights.pt",sr["weights_sha256"]);model.load_state_dict(torch.load(path/"weights.pt",map_location="cpu",weights_only=True));model.eval()
    report=ROOT/"target/round59/abstract-104/results.json" if a.kind=="original" else ROOT/"target/round64"/a.kind/"results.json"
    raw=report.read_bytes()
    if a.kind=="original":assert sha(raw)==PREVIOUS
    r=json.loads(raw);obs={o["id"]:o for o in r["observations"]}
    dev={r["id"]:r for r in load("dev",manifest)};assert set(obs)==set(dev)
    programs={};details=[]
    for k,row in dev.items():
        edges=graph_edges(model,row["text"],mapping["vocab"])
        base,expanded,changed=expand(obs[k]["prediction"],edges,row["text"])
        programs[k]={"singleton":base,"whole_span":expanded}
        details.append(dict(id=k,edges=edges,singleton=base,whole_span=expanded,changed=changed))
    cases=[json.loads(l) for l in checked(DIR/"dev-cases.jsonl",manifest["partitions"]["dev-cases"]["sha256"]).splitlines()]
    dest=OUT/a.kind;dest.mkdir(parents=True,exist_ok=False)
    results={}
    for kind in ("singleton","whole_span"):
        rows=[];payload=[];positions=[]
        for c in cases:
            rows.append(dict(id=c["id"],gold=GOLD[c["gold"]],state="missing_program",correct=False))
            keys=c["premises"]+[c["claim"]]
            if any(not programs[k][kind] for k in keys):continue
            records=[]
            for j,k in enumerate(keys):
                text=dev[k]["text"];records.append(dict(id=f"r{j}",text=text,sha256=sha(text.encode()),program=programs[k][kind]))
            payload.append(dict(mode="source",primitive="noul",premises=records[:-1],claims=records[-1:]));positions.append(len(rows)-1)
        inp="".join(json.dumps(v,ensure_ascii=False)+"\n" for v in payload).encode()
        (dest/(kind+"-inputs.jsonl")).write_bytes(inp)
        proc=subprocess.run([str(EXE)],input=inp,capture_output=True,check=True)
        replay=[json.loads(l) for l in proc.stdout.splitlines()];assert len(replay)==len(positions)
        for pos,out in zip(positions,replay,strict=True):
            assert out["semantic_verified"] is False and out["action_authorized"] is False
            state=out.get("states",[out["status"]])[0];rows[pos].update(state=state,correct=state==rows[pos]["gold"],raw=out)
        results[kind]=rows
    results["agreement"]=[dict(id=x["id"],gold=x["gold"],state=x["state"] if x["state"]==y["state"] else "hypothesis_disagreement",correct=x["correct"] and y["correct"]) for x,y in zip(results["singleton"],results["whole_span"],strict=True)]
    native=json.loads((ROOT/"target/round59/program-evaluation/56a-native.json").read_bytes())["observations"]
    metrics={}
    for k,v in results.items():
        assert [x["id"] for x in v]==[x["id"] for x in native]
        metrics[k]=summary(v)
        metrics[k]["recovered_vs56a"]=sum(x["correct"] and not y["correct"] for x,y in zip(v,native))
        metrics[k]["regressed_vs56a"]=sum(y["correct"] and not x["correct"] for x,y in zip(v,native))
    result=dict(development_only=True,official_validation_read=False,promotion_eligible=False,manifest_sha256=MANIFEST,compiler_report_sha256=sha(raw),span_report_sha256=sha((path/"results.json").read_bytes()),exe_sha256=sha(EXE.read_bytes()),changed_arguments=sum(x["changed"] for x in details),metrics=metrics,programs=details,observations=results,limitations=["Whole-span attachment remains a learned hypothesis.","No new independent validation; FOLIO development is previously exposed.","No semantic authorization even on agreement."])
    with (dest/"results.json").open("x",encoding="utf8") as f:json.dump(result,f,ensure_ascii=False,sort_keys=True)
    print(a.kind,result["changed_arguments"],metrics,sha((dest/"results.json").read_bytes()),flush=True)
if __name__=="__main__":main()
