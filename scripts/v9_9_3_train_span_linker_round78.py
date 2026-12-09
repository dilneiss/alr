#!/usr/bin/env python3
"""Train whole-span identity linking from frozen FOLIO training stories.

The logical compiler stays frozen. Teacher-forced syntax uses predicted
span bindings, so identity supervision observes the actual linker inputs.
Only within-story human symbol identities define positives and negatives.
No development story or primary answer participates in optimization.
"""
import collections,json,random
from pathlib import Path
import numpy as np
import torch
from torch.nn import functional as F
from v9_9_3_train_span_logic_round76 import ROOT,OUT as LOGIC,SpanLogic,IDS,advance,MANIFEST,checked,sha,words
from v9_9_3_train_symbol_linker_round61 import Linker,slot_features,pairs
OUT=ROOT/"target/round78"
SEED=113

@torch.no_grad()
def groups_from_training(model,rows):
    groups=collections.defaultdict(list)
    for i,e in enumerate(rows):
        k,v,state,s=model.begin(e);prev=IDS["bos"];seen={"s":set(),"k":set()};stack=[("f",0)]
        used={"s":set(),"k":set()}
        for t in e["program"]:
            _,state,slot,pointer,_=model.step(prev,state,k,v,s)
            if t in e["slots"] and t not in seen[t[0]]:
                candidates=sorted(range(len(pointer)),key=lambda i:(-float(pointer[i]),i))
                chosen=next((j for j in candidates if tuple(e["pool"][j]) not in used[t[0]]),None)
                if chosen is None:break
                a,b=e["pool"][chosen];used[t[0]].add((a,b))
                surface=" ".join(e["forms"][a:b])
                groups[e["row"]["story"]].append(dict(row=e["row"]["id"],slot=t,symbol=e["slots"][t][1],surface=surface,vector=F.normalize(slot,dim=0).tolist()))
                state=model.bind(torch.cat((state,s[chosen]))).tanh()
            advance(stack,t,seen);prev=IDS[t]
        if i%256==0:print("link capture",i,len(rows),flush=True)
    return groups

def main():
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(SEED);random.seed(SEED)
    f=json.loads((LOGIC/"freeze.json").read_bytes());assert f["manifest_sha256"]==MANIFEST
    checked(LOGIC/"weights.pt",f["weights_sha256"]);checked(LOGIC/"logic.json",f["artifact_sha256"])
    model=SpanLogic();model.load_state_dict(torch.load(LOGIC/"weights.pt",map_location="cpu",weights_only=True));model.eval()
    rows=torch.load(LOGIC/"train-features.pt",map_location="cpu",weights_only=True)
    assert len(rows)==f["train_rows"]
    OUT.mkdir(exist_ok=False)
    groups=groups_from_training(model,rows)
    records=list(pairs(groups));x=torch.tensor(np.stack([slot_features(a,b) for _,a,b,_ in records]));y=torch.tensor([g for *_,g in records],dtype=torch.long)
    torch.save(dict(x=x,y=y),OUT/"train-pairs.pt")
    model=Linker();opt=torch.optim.AdamW(model.parameters(),lr=.001,weight_decay=.01);rng=np.random.default_rng(SEED)
    by=[torch.where(y==i)[0].numpy() for i in range(2)]
    for step in range(500):
        ix=np.concatenate([rng.choice(a,128,replace=len(a)<128) for a in by])
        opt.zero_grad();loss=F.cross_entropy(model(x[ix]),y[ix]);loss.backward();opt.step()
        if (step+1)%100==0:print("link fit",step+1,float(loss.detach()),flush=True)
    model.eval();w=OUT/"weights.pt";torch.save(model.state_dict(),w);model.load_state_dict(torch.load(w,map_location="cpu",weights_only=True))
    tensors={n:dict(shape=list(t.shape),values=t.detach().flatten().tolist()) for n,t in model.state_dict().items()}
    assert all(torch.isfinite(t).all() for t in model.state_dict().values())
    a=OUT/"linker.json"
    with a.open("x",encoding="utf8") as h:json.dump(dict(schema="ALR-NATIVE-LINK-1",logic_sha256=f["artifact_sha256"],tensors=tensors),h,sort_keys=True,separators=(",",":"),allow_nan=False)
    report=dict(development_only=True,promotion_eligible=False,train_only=True,seed=SEED,steps=500,source_sha256=sha(Path(__file__).read_bytes()),manifest_sha256=MANIFEST,logic_sha256=f["artifact_sha256"],train_features_sha256=sha((LOGIC/"train-features.pt").read_bytes()),pairs=len(records),positive=int(y.sum()),negative=len(records)-int(y.sum()),weights_sha256=sha(w.read_bytes()),export_sha256=sha(a.read_bytes()),limitations=["Teacher-forced syntax with predicted spans is not unrestricted inference.","Identity labels are within-story FOLIO symbols; no independent semantic verification."])
    with (OUT/"freeze.json").open("x",encoding="utf8") as h:json.dump(report,h,sort_keys=True)
    print(report,flush=True)
if __name__=="__main__":main()
