#!/usr/bin/env python3
"""Transfer human span graph supervision into executable formula decoding.

The frozen span extractor creates directed role edges from raw tokens only.
A trainable graph message-passing adapter feeds the formula compiler; this
is not a document classifier. FOLIO development has been exposed in prior
rounds, so selection here cannot establish independent generalization.
"""
import argparse,collections,hashlib,json,random,subprocess
from pathlib import Path
import numpy as np
import torch
from torch import nn
from v9_9_3_train_proposition_compiler_round59 import (
    Compiler,ArcParser,ROOT,DIR,MANIFEST,ROLE_FREEZE,checked,sha,words,grams,MAX_GRAMS,load,make_examples,fit,metrics
)
from v9_9_3_train_span_graph_round63 import SpanGraph,spans,NROLE
from v9_9_3_train_symbol_linker_round61 import parse_slots
SPAN_MANIFEST="5eacc71e4b4f0bee18ffb448bc412719427c6d50a5359f1a436e0f60d9e2c176"
PREVIOUS="60c38b85c36f10405d9b4261f39556cd3a2aa7db01780ddfc6ad709120178bec"
OUT=ROOT/"target/round64"
SEED=104

class GraphCompiler(Compiler):
    def __init__(self,parser,graph):
        super().__init__(parser,"abstract")
        self.graph=graph
        for p in self.graph.parameters():p.requires_grad_(False)
        self.graph.eval()
        self.role=nn.Embedding(2*NROLE,24)
        self.message=nn.Sequential(nn.Linear(96+24,96),nn.GELU(),nn.Linear(96,96))
        self.combine=nn.Sequential(nn.Linear(192,96),nn.GELU(),nn.Linear(96,96))
        self.graph_key=nn.Linear(96,96)
        self.graph_state=nn.Linear(96,96)
        self.cache={}
    @torch.no_grad()
    def get_edges(self,w,c,m):
        keys=[]
        for i in range(len(w)):
            n=int(m[i].sum())
            keys.append(hashlib.sha256(w[i,:n].numpy().tobytes()+c[i,:n].numpy().tobytes()).hexdigest())
        missing=[i for i,k in enumerate(keys) if k not in self.cache]
        if missing:
            self.graph.eval()
            h=self.graph.encode(w[missing],c[missing],m[missing])
            for j,i in enumerate(missing):
                n=int(m[i].sum())-1;hs=h[j,:n]
                ps=torch.where(self.graph.pred(hs).squeeze(-1)>0)[0];edges=[]
                if len(ps):
                    st=spans(n);z=self.graph.score(hs,ps,st);counts=self.graph.count(hs[ps]).argmax(-1)
                    for k,p in enumerate(ps.tolist()):
                        valid=~((st[:,0]<=p)&(p<st[:,1]));count=min(int(counts[k]),int(valid.sum())*NROLE)
                        for ix in z[k].masked_fill(~valid[:,None],-1e4).flatten().topk(count).indices.tolist():
                            a,b=st[ix//NROLE].tolist();edges.append((p,a,b,ix%NROLE))
                self.cache[keys[i]]=edges
        return [self.cache[k] for k in keys]
    def encode(self,w,c,m):
        key,value,mask,state=super().encode(w,c,m)
        edges=self.get_edges(w,c,m)
        updates=[]
        for j,es in enumerate(edges):
            n=value.shape[1];messages=[];indices=[]
            # Pool the entire argument; messages encode direction and role,
            # never conflate two predicates merely because they share a word.
            for p,a,b,r in es:
                role=self.role(torch.tensor([r,r+NROLE]))
                arg=value[j,a:b].mean(0);pred=value[j,p]
                msg=self.message(torch.cat((torch.stack((arg,pred)),role),-1))
                messages.append(msg[:1]);indices.append(p)
                messages.append(msg[1:].expand(b-a,-1));indices.extend(range(a,b))
            if messages:
                ix=torch.tensor(indices,dtype=torch.long)
                agg=torch.zeros_like(value[j]).index_add(0,ix,torch.cat(messages))
                count=torch.zeros(n).index_add(0,ix,torch.ones(len(ix)))
                agg=agg/count[:,None].clamp_min(1)
            else:agg=torch.zeros_like(value[j])
            updates.append(agg)
        delta=self.combine(torch.cat((value,torch.stack(updates)),-1))
        value=value+delta
        key=key+self.graph_key(delta)
        state=(state+self.graph_state((delta*mask[:,:,None]).sum(1)/mask.sum(1,keepdim=True).clamp_min(1))).tanh()
        return key,value,mask,state

def main():
    p=argparse.ArgumentParser();p.add_argument("--kind",choices=("control","graph"),required=True);p.add_argument("--epochs",type=int,default=6);args=p.parse_args()
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(SEED);random.seed(SEED)
    manifest=json.loads(checked(DIR/"manifest.json",MANIFEST));prev=json.loads(checked(ROOT/"target/round59/abstract-104/results.json",PREVIOUS))
    role=ROOT/"target/round51/role-heads";frozen=json.loads(checked(role/"frozen.json",ROLE_FREEZE));mapping=json.loads(checked(role/"mapping.json",prev["mapping_sha256"]))
    def parser():return ArcParser(len(mapping["vocab"])+3,len(mapping["labels"]),len(mapping["pos"]))
    state=torch.load(ROOT/"target/round59/abstract-104/weights.pt",map_location="cpu",weights_only=True)
    checked(ROOT/"target/round59/abstract-104/weights.pt",prev["weights_sha256"])
    span_dir=ROOT/"target/round63/whole"
    span_report=json.loads((span_dir/"results.json").read_bytes())
    assert span_report["manifest_sha256"]==SPAN_MANIFEST and span_report["mapping_sha256"]==prev["mapping_sha256"]
    checked(span_dir/"weights.pt",span_report["weights_sha256"])
    graph=SpanGraph(parser(),"whole");graph.load_state_dict(torch.load(span_dir/"weights.pt",map_location="cpu",weights_only=True))
    model=GraphCompiler(parser(),graph) if args.kind=="graph" else Compiler(parser(),"abstract")
    result=model.load_state_dict(state,strict=args.kind=="control")
    if args.kind=="graph":assert not result.unexpected_keys and all(k.startswith(("graph.","role.","message.","combine.","graph_key.","graph_state.")) for k in result.missing_keys)
    train=make_examples(load("train",manifest),"abstract",mapping["vocab"]);dev=load("dev",manifest)
    model=fit(model,train,SEED,args.epochs,"cpu")
    out=OUT/args.kind;out.mkdir(parents=True,exist_ok=False)
    weight=out/"weights.pt";torch.save(model.state_dict(),weight)
    model.load_state_dict(torch.load(weight,map_location="cpu",weights_only=True));assert all(torch.isfinite(v).all().item() for v in model.state_dict().values())
    score,obs=metrics(dev,model,mapping["vocab"],"cpu")
    old=prev["observations"];assert [r["id"] for r in obs]==[r["id"] for r in old]
    for field in ("abstract_correct","anchored_correct"):
        score[field+"_recovered"]=sum(r[field] and not b[field] for r,b in zip(obs,old))
        score[field+"_regressed"]=sum(b[field] and not r[field] for r,b in zip(obs,old))
    report=dict(development_only=True,official_validation_read=False,promotion_eligible=False,kind=args.kind,seed=SEED,epochs=args.epochs,device="cpu",torch_version=torch.__version__,training_examples=len(train),manifest_sha256=MANIFEST,span_manifest_sha256=SPAN_MANIFEST,span_report_sha256=sha((span_dir/"results.json").read_bytes()),span_weight_sha256=span_report["weights_sha256"],previous_report_sha256=PREVIOUS,weights_sha256=sha(weight.read_bytes()),source_sha256=sha(Path(__file__).read_bytes()),metrics=score,observations=obs,limitations=["Previously exposed FOLIO dev; no independent qualification.","Frozen QA-SRL span graph uses coarse question roles, not truth or factuality.","Exact shape is not semantic verification."])
    if args.kind=="graph":report["graph_cache"]=dict(sentences=len(model.cache),edges=sum(len(v) for v in model.cache.values()))
    dest=out/"results.json"
    with dest.open("x",encoding="utf8") as f:json.dump(report,f,ensure_ascii=False,sort_keys=True)
    print(args.kind,score,sha(dest.read_bytes()),flush=True)
if __name__=="__main__":main()
