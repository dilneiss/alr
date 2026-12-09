#!/usr/bin/env python3
"""Frozen-model transfer to earlier legal/scientific development documents.

No training or threshold selection. The legal and scientific development
sets were used by earlier rounds, so this is a transfer diagnostic, not
sealed independent qualification. Official external partitions remain shut.
"""
import argparse,collections,json,random,subprocess,tempfile
from pathlib import Path
import torch
from v9_9_3_run_canonical_compiler_round70b import (
    ROOT,EXE,EXE_SHA,WEIGHT,WEIGHT_SHA,TRAIN_SOURCE,BASE_FILES,SEED,checked,sha,build,replay,windows,words,logic_text,number_row,numeric_input,generate,build_candidates,jsonl
)
from v9_9_3_eval_proposition_programs_round60 import CONTROLS,MODEL,MODEL_SHA,run_scenario,research_binding
from v9_9_3_score_canonical_compiler_round70b import grounding
OUT=ROOT/"target/round71"
CORPORA={
    "contract":("target/round48/contractnli","2052a49231e9a2c4186aeba992d1148878dec14f35f745f821ce7bde1a00523d"),
    "science":("target/round45/document","5cc73f54b668813365e65538f5b86372613252340df21d77d764526f63e6e113")
}
def corpus(name):
    folder,digest=CORPORA[name];p=ROOT/folder;m=json.loads(checked(p/"manifest.json",digest))
    rows=[json.loads(l) for l in checked(p/"dev.jsonl",m["artifacts"]["dev"]["sha256"]).splitlines()]
    # FaQuAD rows without a relation annotation are not NLI tasks.
    return [r for r in rows if "relation" in r]
def label(r):
    s=str(r["relation"]).casefold()
    if s in ("support","entailment","entail","entailed","0"):return "true"
    if s in ("contradict","contradiction","contradicted","1"):return "false"
    if s in ("notmentioned","not_mentioned","neutral","unknown","2"):return "unknown"
    raise ValueError("unsupported relation label "+s)
def frames(rows):
    result=[]
    for r in rows:
        sid="document-"+sha(str(r["group"]).encode())[:20]
        req=dict(subject=dict(id=sid),profile="balanced",reference_time="2026-01-01T00:00:00Z",
            evidence=[dict(id="document",subject_id=sid,excerpt=r["document"],trust_tier="verified_internal")],
            questions={"q":dict(type="noul",proposition=r["claim"])})
        result.append(dict(id=r["id"],kind="noul",request=req,question_id="q"))
    return result
def inference(name):
    rows=corpus(name);requests=frames(rows);del rows
    dest=OUT/name;dest.mkdir(parents=True,exist_ok=False)
    freeze=dict(development_only=True,promotion_eligible=False,weights_sha256=WEIGHT_SHA,base_hashes=BASE_FILES,binary_sha256=EXE_SHA,source_sha256=sha(Path(__file__).read_bytes()),training_source_sha256=sha(TRAIN_SOURCE.read_bytes()),corpus_manifest_sha256=CORPORA[name][1],official_external_read=False)
    (dest/"candidate-freeze.json").write_bytes(json.dumps(freeze,sort_keys=True).encode())
    jsonl(dest/"requests.jsonl",requests)
    invs=replay([dict(request=f["request"],question_id="q") for f in requests],True)
    jsonl(dest/"inventories.jsonl",invs)
    texts=[]
    for inv in invs:
        if "sources" not in inv:continue
        for s in inv["sources"]:
            ws=windows(s["excerpt"])
            if ws:texts.extend(logic_text(t) for _,_,t in ws)
        for a in inv["alternatives"]:
            t=a["description"]
            if 1<=len(words(t))<=64:texts.append(logic_text(t))
            inp=numeric_input(number_row(inv["sources"],t))
            if inp:texts.append(inp)
    tok,model=build();adapters=torch.load(WEIGHT,map_location="cpu",weights_only=True);m=model.load_state_dict(adapters,strict=False)
    assert not m.unexpected_keys and set(adapters)=={n for n,p in model.named_parameters() if p.requires_grad}
    model.eval();model.config.use_cache=True
    predictions=generate(tok,model,texts)
    (dest/"decoded.json").write_bytes(json.dumps(predictions,ensure_ascii=False,sort_keys=True).encode())
    results=build_candidates(requests,invs,predictions);payload=[r["payload"] for r in results if "payload" in r]
    jsonl(dest/"proposals.jsonl",payload);replayed=replay(payload);it=iter(replayed)
    for r in results:
        if "payload" not in r:continue
        v=next(it);assert v["semantic_verified"] is False and v["action_authorized"] is False
        r["raw"]=v;r["status"]=v.get("consensus_status",v.get("status"));del r["payload"]
    jsonl(dest/"predictions.jsonl",results)
    return results,requests
def score(name,results,requests):
    rows=corpus(name);assert [r["id"] for r in rows]==[x["id"] for x in results]
    obs=[]
    for r,o in zip(rows,results,strict=True):
        raw=o.get("raw",{});i=raw.get("consensus_option")
        state="true" if i==0 else "false" if i==1 else "unknown" if raw.get("hypotheses") and all(h["alternatives"][0]["state"]=="unknown" for h in raw["hypotheses"]) else o["status"]
        gold=label(r)
        obs.append(dict(id=r["id"],gold=gold,state=state,correct=state==gold,grounded_bindings=grounding(o),native_agreement=raw.get("native_agreement",False)))
    metrics=dict(rows=len(obs),correct=sum(o["correct"] for o in obs),decisive_correct=sum(o["correct"] and o["state"] in ("true","false") for o in obs),wrong_decisive=sum(not o["correct"] and o["state"] in ("true","false") for o in obs),native_agreement=sum(o["native_agreement"] for o in obs),grounded_bindings=sum(o["grounded_bindings"] for o in obs),states=dict(collections.Counter(o["state"] for o in obs)))
    dest=OUT/name
    report=dict(development_only=True,promotion_eligible=False,prediction_sha256=sha((dest/"predictions.jsonl").read_bytes()),metrics=metrics,observations=obs)
    with (dest/"results.json").open("x",encoding="utf8") as f:json.dump(report,f,sort_keys=True,ensure_ascii=False)
    print(name,metrics,flush=True)
    for key,(rel,digest) in CONTROLS.items():
        binary=ROOT/rel;checked(binary,digest);checked(MODEL,MODEL_SHA);control=[]
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)/"request.json"
            for r,f in zip(rows,requests,strict=True):
                path.write_text(json.dumps(f["request"],ensure_ascii=False),encoding="utf8")
                v=run_scenario(binary,dict(id=r["id"],path=path),MODEL)
                if not v["ok"]:state="invalid_request"
                else:
                    ok,why=research_binding(v["response"],MODEL_SHA,f["request"]["questions"])
                    if not ok:raise ValueError(why)
                    state=v["response"]["answers"]["q"].get("state","UNKNOWN").lower()
                g=label(r);control.append(dict(id=r["id"],state=state,gold=g,correct=state==g))
        c=dict(rows=len(control),correct=sum(o["correct"] for o in control),decisive_correct=sum(o["correct"] and o["state"] in ("true","false") for o in control),wrong_decisive=sum(not o["correct"] and o["state"] in ("true","false") for o in control),learned_gains=sum(o["correct"] and not b["correct"] for o,b in zip(obs,control,strict=True)),learned_losses=sum(b["correct"] and not o["correct"] for o,b in zip(obs,control,strict=True)),states=dict(collections.Counter(o["state"] for o in control)))
        with (dest/(key+"-native.json")).open("x",encoding="utf8") as f:json.dump(dict(metrics=c,binary_sha256=digest,model_sha256=MODEL_SHA,observations=control),f,sort_keys=True,ensure_ascii=False)
        print(name,key,c,flush=True)
def main():
    p=argparse.ArgumentParser();p.add_argument("--corpus",choices=tuple(CORPORA),required=True);a=p.parse_args()
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(SEED);random.seed(SEED)
    checked(EXE,EXE_SHA);checked(WEIGHT,WEIGHT_SHA)
    # Only raw document/claim fields are passed to inference; labels are used for scoring.
    result,requests=inference(a.corpus);score(a.corpus,result,requests)
if __name__=="__main__":main()
