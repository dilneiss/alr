#!/usr/bin/env python3
"""Training-only numerical parity audit of the new joint action runtime.

Known annotated programs are used ONLY to compare Python and Rust scoring;
raw benchmark inference never receives them. The training subset is fixed
by hashing IDs, independent of model outcomes.
"""
import collections,json,subprocess
from pathlib import Path
import numpy as np
import torch
from v9_9_3_train_joint_pair_round80 import OUT,JointPair,load_training
from v9_9_3_train_program_tree_round67 import gold_program,negatives,resolve_program
from v9_9_3_eval_native_program_round74 import ROOT,GRAPH,GRAPH_SHA,sha,checked,write_json,write_lines
def source_program(row,p):
    def operand(a):
        k,v=a
        if k=="pointer":
            n=row["numbers"][v];return dict(kind="source",record=n["record"],start=n["start"],end=n["end"])
        if k=="constant":return dict(kind="constant",value=v)
        return dict(kind="step",index=v)
    return [dict(op=o,args=[operand(a) for a in args]) for o,args in p]
def main():
    torch.set_num_threads(4)
    f=json.loads((OUT/"freeze.json").read_bytes());assert f["train_only"]
    w=OUT/"weights.pt";checked(w,f["weights_sha256"]);checked(OUT/"verifier.json",f["export_sha256"])
    exe=OUT/"native-program-v4.exe";checked(GRAPH,GRAPH_SHA)
    data=sorted(load_training(),key=lambda e:sha(("parity:"+e["row"]["id"]).encode()))[:48]
    model=JointPair();model.load_state_dict(torch.load(w,map_location="cpu",weights_only=True));model.eval()
    rng=np.random.default_rng(114)
    out=OUT/"training-parity";out.mkdir(exist_ok=False)
    requests=[];programs=[]
    for e in data:
        r=e["row"];records=[{k:v for k,v in x.items() if k in ("id","text","sha256")} for x in r["records"]]
        g=gold_program(r,rng);ng=negatives(r,g,rng)
        selected=[g]+ng[:5]
        p=[source_program(r,t) for t in selected]
        programs.append(p)
        requests.extend([dict(kind="features",question=r["question"],records=records),dict(kind="raw",question=r["question"],records=records,programs=p)])
    write_lines(out/"inputs.jsonl",requests)
    with (out/"inputs.jsonl").open("rb") as i,(out/"outputs.jsonl").open("xb") as o,(out/"stderr.txt").open("xb") as err:
        subprocess.run([str(exe),str(GRAPH),GRAPH_SHA,str(OUT/"verifier.json"),f["export_sha256"]],stdin=i,stdout=o,stderr=err,check=True)
    rs=[json.loads(l) for l in (out/"outputs.jsonl").read_bytes().splitlines()];assert len(rs)==2*len(data)
    obs=[]
    with torch.no_grad():
        for j,e in enumerate(data):
            feature=rs[2*j].get("features");v=rs[2*j+1];row=e["row"]
            record=dict(id=row["id"],expected_mentions=len(e["n"]),actual_mentions=len(feature["n"]) if feature else None,feature_error=rs[2*j].get("error"),rank_error=v.get("error"),max_feature_diff=None,max_score_diff=None,compared=0)
            if feature and len(feature["n"])==len(e["n"]):
                q=torch.tensor(feature["q"]);n=torch.tensor(feature["n"])
                record["max_feature_diff"]=max(float((q-e["q"]).abs().max()),float((n-e["n"]).abs().max()))
                # Score on the same native features, separating encoder and
                # decoder drift. Exact native provenance filters remain active.
                en=dict(row=row,q=q,n=n);enc=model.begin(en);diff=[]
                for candidate in v.get("candidates",[]):
                    p=resolve_program(row,candidate["proposal"]["program"])
                    expected=float(model.tree_score(en,enc,p))
                    diff.append(abs(expected-candidate["proposal"]["score"]))
                record["compared"]=len(diff);record["max_score_diff"]=max(diff) if diff else None
            obs.append(record)
    summary=dict(rows=len(obs),same_inventory=sum(o["actual_mentions"]==o["expected_mentions"] for o in obs),feature_parity_1e_4=sum(o["max_feature_diff"] is not None and o["max_feature_diff"]<1e-4 for o in obs),max_feature_diff=max((o["max_feature_diff"] for o in obs if o["max_feature_diff"] is not None),default=None),compared_programs=sum(o["compared"] for o in obs),max_score_diff=max((o["max_score_diff"] for o in obs if o["max_score_diff"] is not None),default=None))
    write_json(out/"results.json",dict(metrics=summary,observations=obs,train_only=True,promotion_eligible=False,binary_sha256=sha(exe.read_bytes()),weights_sha256=f["weights_sha256"],source_sha256=sha(Path(__file__).read_bytes())))
    print(summary,flush=True)
if __name__=="__main__":main()
