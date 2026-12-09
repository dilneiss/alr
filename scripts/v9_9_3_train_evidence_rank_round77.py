#!/usr/bin/env python3
"""Expanded FinQA with explicit evidence selection inside every pointer step.

Training only. Retain the previous company partition, cached text features,
human operand alternatives and hard wrong-answer negatives. No primary or
official validation/test data are read.
"""
import argparse,json,random
from pathlib import Path
import numpy as np
import torch
from torch import nn
from torch.nn import functional as F
import v9_9_3_train_joint_numeric_program_round66 as joint
from v9_9_3_train_joint_tree_round74 import features,OPS,CONSTANTS
from v9_9_3_train_hard_program_round75 import JointRank,GRAPH_SHA
from v9_9_3_train_program_tree_round67 import gold_program,negatives,resolve_program
from v9_9_3_export_native_graph_round73 import load,MODEL_SHA,MAP_SHA,SPLIT_SHA
OUT=joint.ROOT/"target/round77"
DATA=OUT/"finqa-expanded-v2"
MANIFEST="2efcd017b9101c94c20b500c820dfd72764cde40b23193304546ea40006d9e89"
INIT="9a458d448ff69185f698a2f531346be03750b3c98252560256bf299dc323c589"
SEED=112
class EvidenceRank(JointRank):
    def __init__(self):
        super().__init__()
        self.evidence_log_scale=nn.Parameter(torch.tensor(0.))
    def prior(self,c):
        return self.evidence_log_scale.clamp(-4.,2.).exp()*self.attention(c).squeeze(-1)
    def left_scores(self,state,c,op):
        return super().left_scores(state,c,op)+self.prior(c)
    def right_scores(self,state,c,op,a):
        return super().right_scores(state,c,op,a)+self.prior(c)
    def evidence_loss(self,e):
        q,state,base=self.begin(e);n=len(e["row"]["numbers"])
        z=self.attention(base[:n]).squeeze(-1)
        positives=sorted({i for s in e["row"]["program"] for a in s["args"] if a["kind"]=="number" for i in a["pointers"]})
        if not positives:return z.sum()*0
        mask=torch.zeros_like(z,dtype=torch.bool);mask[positives]=True
        # Multiple valid pointers remain alternatives; no forced single
        # alignment. Supervise both positive and negative source mass.
        pos=F.softplus(-z[mask]).mean()
        neg=F.softplus(z[~mask]).mean() if (~mask).any() else pos*0
        return pos+neg

def main():
    p=argparse.ArgumentParser();p.add_argument("--steps",type=int,default=1000);a=p.parse_args()
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(SEED);random.seed(SEED)
    manifest=json.loads(joint.checked(DATA/"manifest.json",MANIFEST))
    rows=[r for r in joint.read(DATA/"train.jsonl",manifest["partitions"]["train"]["sha256"]) if r["eligible"] and joint.raw_eligible(r)]
    old=json.loads(joint.checked(joint.DIR/"manifest.json",joint.MANIFEST))
    prev=[r for r in joint.read(joint.DIR/"train-text.jsonl",old["partitions"]["train"]["sha256"]) if r["eligible"] and joint.raw_eligible(r)]
    prev_cache=joint.ROOT/"target/round75/joint-hard/train-features.pt"
    prior=torch.load(prev_cache,map_location="cpu",weights_only=True)
    assert len(prior)==len(prev)
    cached={r["id"]:dict(row=r,q=e["q"],n=e["n"]) for r,e in zip(prev,prior,strict=True)}
    out=OUT/"evidence-rank";out.mkdir(exist_ok=False)
    mapping,graph=load()
    new=[r for r in rows if r["id"] not in cached]
    chunks=[]
    for i in range(0,len(new),128):
        cap=joint.capture(new[i:i+128],graph,mapping["vocab"])
        es=[features(e) for e in cap];del cap
        dst=out/f"capture-{i:05}.pt"
        torch.save(es,dst)
        chunks.append(dict(path=dst.name,sha256=joint.sha(dst.read_bytes()),rows=len(es)))
        cached.update({e["row"]["id"]:e for e in es})
        print("capture new",min(i+128,len(new)),len(new),flush=True)
    train=[cached[r["id"]] for r in rows]
    assert all(e["row"]["id"]==r["id"] and len(e["n"])==len(r["numbers"]) for r,e in zip(rows,train,strict=True))
    (out/"capture-manifest.json").write_text(json.dumps(dict(train_ids=[r["id"] for r in rows],reused_rows=len(rows)-len(new),reused_cache_sha256=joint.sha(prev_cache.read_bytes()),chunks=chunks),sort_keys=True),encoding="utf8")
    hard_path=joint.ROOT/"target/round75/hard-negatives.json"
    hard=json.loads(joint.checked(hard_path,"cdb4617c9a63365f96edf356c07da362e6377dd2aa3b524dc36ba227fd75f4cf"))
    prior_hard={o["id"]:o["hard"] for o in hard["observations"]}
    pool=[]
    for r in rows:
        ps=[]
        for v in prior_hard.get(r["id"],[]):
            try:ps.append(resolve_program(r,v))
            except (KeyError,ValueError,IndexError):continue
        pool.append(ps)
    model=EvidenceRank()
    init=joint.ROOT/"target/round75/joint-hard/weights.pt";joint.checked(init,INIT)
    s=model.load_state_dict(torch.load(init,map_location="cpu",weights_only=True),strict=False)
    assert s.missing_keys==["evidence_log_scale"] and not s.unexpected_keys
    opt=torch.optim.AdamW(model.parameters(),lr=.0005,weight_decay=.01);rng=np.random.default_rng(SEED)
    for step in range(a.steps):
        loss=[];model.train()
        for i in rng.choice(len(train),12,replace=False):
            e=train[i];g=gold_program(e["row"],rng);ng=negatives(e["row"],g,rng)
            chosen=[ng[j] for j in rng.choice(len(ng),min(5,len(ng)),replace=False)] if ng else []
            with torch.no_grad():h=sorted(pool[i],key=lambda p:-float(model.score(e,p)))[:3]
            loss.append(model.loss(e,g,h+chosen)+.5*model.evidence_loss(e))
        v=torch.stack(loss).mean();opt.zero_grad();v.backward();nn.utils.clip_grad_norm_(model.parameters(),2.);opt.step()
        if (step+1)%100==0:
            print("evidence fit",step+1,float(v.detach()),flush=True)
            torch.save(dict(model=model.state_dict(),optimizer=opt.state_dict(),rng=rng.bit_generator.state,torch_rng=torch.get_rng_state(),step=step+1),out/f"checkpoint-{step+1}.pt")
    model.eval();w=out/"weights.pt";torch.save(model.state_dict(),w);model.load_state_dict(torch.load(w,map_location="cpu",weights_only=True))
    tensors={n:dict(shape=list(t.shape),values=t.detach().flatten().tolist()) for n,t in model.state_dict().items()}
    assert all(torch.isfinite(t).all() for t in model.state_dict().values())
    artifact=out/"verifier.json"
    with artifact.open("x",encoding="utf8") as f:json.dump(dict(schema="ALR-NATIVE-PROGRAM-3",graph_sha256=GRAPH_SHA,tensors=tensors),f,sort_keys=True,separators=(",",":"),allow_nan=False)
    report=dict(development_only=True,promotion_eligible=False,train_only=True,official_validation_read=False,official_test_read=False,seed=SEED,steps=a.steps,train_rows=len(rows),source_sha256=joint.sha(Path(__file__).read_bytes()),manifest_sha256=MANIFEST,graph_source_sha256=MODEL_SHA,graph_mapping_sha256=MAP_SHA,qasrl_split_sha256=SPLIT_SHA,initial_sha256=INIT,weights_sha256=joint.sha(w.read_bytes()),export_sha256=joint.sha(artifact.read_bytes()),capture_manifest_sha256=joint.sha((out/"capture-manifest.json").read_bytes()),limitations=["FinQA processed table cells, not original PDF layout.","Human answer and supporting records provide weak alternative operand labels.","Correct arithmetic is not semantic verification."])
    with (out/"freeze.json").open("x",encoding="utf8") as f:json.dump(report,f,sort_keys=True)
    print(report,flush=True)
if __name__=="__main__":main()
