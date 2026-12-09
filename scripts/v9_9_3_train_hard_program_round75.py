#!/usr/bin/env python3
"""Joint tree refinement on actual executable training errors.

No development beam, answer, or support enters optimization. A learned
weight combines normalized generation likelihood and complete-tree score.
All native v2 candidates must have a live dependency DAG.
"""
import argparse,json,random
from pathlib import Path
import numpy as np
import torch
from torch import nn
import v9_9_3_train_joint_numeric_program_round66 as joint
from v9_9_3_train_joint_tree_round74 import JointTree,features,OPS,CONSTANTS,STOP
from v9_9_3_train_program_tree_round67 import gold_program,negatives,resolve_program
from v9_9_3_export_native_graph_round73 import load,MODEL_SHA,MAP_SHA,SPLIT_SHA
from v9_9_3_mine_hard_program_round75 import OUT
SEED=110
INIT_SHA="9febe57f5499af845f3f7bb455600f141f54a714f9572d81a1e014fda777afe5"
GRAPH_SHA="996e163c0d785b835559e20e8edd09b26fc8afd5992e13e0694eeb67fe1d7a29"
class JointRank(JointTree):
    def __init__(self):
        super().__init__()
        self.rank_log_scale=nn.Parameter(torch.tensor(0.))
    def score(self,e,p):
        q,state,base=self.begin(e);n=len(e["row"]["numbers"]);mem=[];lp=0.
        for op,args in p:
            c=self.nodes(base,mem);o=OPS.index(op)
            ix=lambda a:a[1] if a[0]=="pointer" else n+CONSTANTS.index(a[1]) if a[0]=="constant" else len(base)+a[1]
            a,b=map(ix,args)
            lp=lp+self.operation(state).log_softmax(0)[o]+self.left_scores(state,c,o).log_softmax(0)[a]+self.right_scores(state,c,o,c[a]).log_softmax(0)[b]
            state,v=self.step(q,state,o,c[a],c[b]);mem.append(v)
        if p[-1][0]!="greater":lp=lp+self.operation(state).log_softmax(0)[STOP]
        return self.complete(q,state,mem)+self.rank_log_scale.clamp(-4.,2.).exp()*lp/(3*len(p)+1)
def main():
    p=argparse.ArgumentParser();p.add_argument("--steps",type=int,default=480);a=p.parse_args()
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(SEED);random.seed(SEED)
    m=json.loads(joint.checked(joint.DIR/"manifest.json",joint.MANIFEST))
    rows=[r for r in joint.read(joint.DIR/"train-text.jsonl",m["partitions"]["train"]["sha256"]) if r["eligible"] and joint.raw_eligible(r)]
    hard_path=OUT/"hard-negatives.json";hard=json.loads(hard_path.read_bytes());assert [r["id"] for r in rows]==[o["id"] for o in hard["observations"]]
    assert hard["inputs_sha256"]==joint.sha((OUT/"train-raw.jsonl").read_bytes()) and hard["outputs_sha256"]==joint.sha((OUT/"train-outputs.jsonl").read_bytes())
    out=OUT/"joint-hard";out.mkdir(exist_ok=False)
    mapping,graph=load()
    captured=joint.capture(rows,graph,mapping["vocab"]);train=[features(e) for e in captured];del captured
    torch.save([dict(q=e["q"],n=e["n"]) for e in train],out/"train-features.pt")
    pool=[]
    for r,o in zip(rows,hard["observations"],strict=True):
        ps=[]
        for v in o["hard"]:
            try:ps.append(resolve_program(r,v))
            except (KeyError,ValueError,IndexError):continue
        pool.append(ps)
    model=JointRank()
    init=joint.ROOT/"target/round74/weights.pt";joint.checked(init,INIT_SHA)
    state=model.load_state_dict(torch.load(init,map_location="cpu",weights_only=True),strict=False);assert state.missing_keys==["rank_log_scale"] and not state.unexpected_keys
    opt=torch.optim.AdamW(model.parameters(),lr=.0004,weight_decay=.01);rng=np.random.default_rng(SEED)
    hard_count=mutated=0
    for step in range(a.steps):
        model.train();loss=[]
        for i in rng.choice(len(train),12,replace=False):
            e=train[i];gold=gold_program(e["row"],rng);neg=negatives(e["row"],gold,rng)
            h=pool[i]
            # Select the highest current-scoring incorrect derivations rather
            # than using a fixed list of easy mismatches.
            with torch.no_grad():
                ranked=sorted(h,key=lambda p:-float(model.score(e,p)))[:4]
            chosen=[neg[j] for j in rng.choice(len(neg),min(3,len(neg)),replace=False)] if neg else []
            hard_count+=len(ranked);mutated+=len(chosen)
            loss.append(model.loss(e,gold,ranked+chosen))
        v=torch.stack(loss).mean();opt.zero_grad();v.backward();nn.utils.clip_grad_norm_(model.parameters(),2.);opt.step()
        if (step+1)%60==0:print("hard fit",step+1,float(v.detach()),float(model.rank_log_scale.detach()),flush=True)
    model.eval();w=out/"weights.pt";torch.save(model.state_dict(),w)
    model.load_state_dict(torch.load(w,map_location="cpu",weights_only=True))
    tensors={n:dict(shape=list(t.shape),values=t.detach().flatten().tolist()) for n,t in model.state_dict().items()}
    assert all(torch.isfinite(t).all() for t in model.state_dict().values())
    artifact=out/"verifier.json"
    with artifact.open("x",encoding="utf8") as f:json.dump(dict(schema="ALR-NATIVE-PROGRAM-2",graph_sha256=GRAPH_SHA,tensors=tensors),f,sort_keys=True,separators=(",",":"),allow_nan=False)
    report=dict(development_only=True,promotion_eligible=False,train_only=True,official_validation_read=False,official_test_read=False,seed=SEED,steps=a.steps,train_rows=len(rows),source_sha256=joint.sha(Path(__file__).read_bytes()),manifest_sha256=joint.MANIFEST,graph_source_sha256=MODEL_SHA,graph_mapping_sha256=MAP_SHA,qasrl_split_sha256=SPLIT_SHA,initial_sha256=INIT_SHA,hard_negatives_sha256=joint.sha(hard_path.read_bytes()),weights_sha256=joint.sha(w.read_bytes()),export_sha256=joint.sha(artifact.read_bytes()),hard_draws=hard_count,mutation_draws=mutated,rank_log_scale=float(model.rank_log_scale.detach()),limitations=["Wrong-answer executable negatives, not complete human semantic annotation.","Ambiguous same-answer wrong-support derivations are excluded from negatives.","No development data used in fitting or selection; independent gate qualification pending."])
    with (out/"freeze.json").open("x",encoding="utf8") as f:json.dump(report,f,sort_keys=True)
    print(report,flush=True)
if __name__=="__main__":main()
