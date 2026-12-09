#!/usr/bin/env python3
"""Train query-conditioned document inference with actual neutral labels.

The immutable encoder runs in Rust. Offline heads use all available windows,
directional relation features, source-position information and span supervision.
No external partition is encoded before head selection and freezing.
"""
from __future__ import annotations

import argparse
import collections
import json
import math
from pathlib import Path

import numpy as np
import torch
from torch import nn
from torch.nn import functional as F

from v9_9_3_relation_round43 import BASE, ROOT, SEEDS, checked, json_bytes, read_jsonl, sha
from v9_9_3_train_document_round45 import capture, covered

DATA = ROOT/"target/round48/contractnli"
EXPECTED = "2052a49231e9a2c4186aeba992d1148878dec14f35f745f821ce7bde1a00523d"
EXTRACTOR_SHA = "1f7399aa65902918b86cbf3a94047849cf2476a7fffa82a29acbe781e5e6a59e"
LABELS = ("Entailment","NotMentioned","Contradiction")
torch.set_num_threads(4)


class Corpus:
    def __init__(self, rows, observations):
        if len(rows) != len(observations) or any(r["id"] != o["id"] for r,o in zip(rows,observations)):
            raise ValueError("Capture inventory mismatch")
        self.rows, self.obs = rows, observations
        n, width = len(rows), max(1,max(len(o["windows"]) for o in observations))
        self.query = torch.tensor([o["claim_vector"] for o in observations],dtype=torch.float32)
        self.win = torch.zeros(n,width,self.query.shape[-1])
        self.pair = torch.zeros(n,width,8)
        self.mask = torch.zeros(n,width,dtype=torch.bool)
        self.span = torch.zeros(n,width)
        self.native = torch.full((n,3),1/3)
        self.label = torch.tensor([LABELS.index(r["relation"]) for r in rows])
        self.eligible = torch.tensor([o["complete"] and not o["claim_truncated"] and bool(o["windows"]) for o in observations])
        for i,(r,o) in enumerate(zip(rows,observations,strict=True)):
            length=len(r["document"].encode())
            ws=o["windows"]
            for j,w in enumerate(ws):
                lo,hi=w["start"],w["end"]
                if not 0<=lo<hi<=length:
                    raise ValueError("Invalid source range")
                self.win[i,j]=torch.tensor(w["vector"])
                self.pair[i,j]=torch.tensor(w["base"]+w["relation"]+[lo/length,hi/length])
                self.mask[i,j]=True
                if r["spans"]:
                    # Human annotation supervision, not a semantic label
                    # for an individual window. A spanning rationale may
                    # require multiple overlapping windows.
                    self.span[i,j]=max(max(0,min(hi,b)-max(lo,a))/(b-a) for a,b in r["spans"])
            if ws:
                best=max(range(len(ws)),key=lambda j:(.5*ws[j]["base"][0]+.5*ws[j]["base"][2],-j))
                self.native[i]=torch.tensor(ws[best]["relation"])
            else:
                self.mask[i,0]=True  # inert padding, never eligible
        if not all(torch.isfinite(x).all() for x in (self.query,self.win,self.pair,self.native)):
            raise ValueError("Non-finite features")

    def batch(self, ix, device):
        return tuple(x[ix].to(device) for x in (self.query,self.win,self.pair,self.mask,
                    self.span,self.native,self.label,self.eligible))


class DocumentHead(nn.Module):
    def __init__(self, dim, ordered):
        super().__init__()
        width=64
        self.query=nn.Linear(dim,width)
        self.window=nn.Linear(dim,width)
        self.interaction=nn.Sequential(nn.Linear(width*4+8,width),nn.GELU(),nn.LayerNorm(width))
        self.ordered=ordered
        if ordered:
            self.context=nn.TransformerEncoderLayer(width,4,128,dropout=.05,batch_first=True,norm_first=True)
        self.evidence=nn.Linear(width,1)
        self.facets=nn.Linear(width,width*4)
        self.attention=nn.MultiheadAttention(width,4,dropout=.05,batch_first=True)
        self.classifier=nn.Sequential(nn.Linear(width*5+12,96),nn.GELU(),nn.Dropout(.05),nn.Linear(96,3))
        nn.init.zeros_(self.classifier[-1].weight)
        nn.init.zeros_(self.classifier[-1].bias)

    def forward(self,q,w,pair,mask,native):
        q=self.query(q)
        w=self.window(w)
        a=q[:,None,:].expand_as(w)
        x=self.interaction(torch.cat((a,w,a-w,a*w,pair),dim=-1))
        if self.ordered:
            x=self.context(x,src_key_padding_mask=~mask)
        evidence=self.evidence(x).squeeze(-1).masked_fill(~mask,-1e4)
        facets=self.facets(q).reshape(q.shape[0],4,-1)
        context,_=self.attention(facets,x,x,key_padding_mask=~mask,need_weights=False)
        # Both supporting and contradicting relation extrema survive pooling.
        p=pair[:,:,:6]
        max_p=p.masked_fill(~mask[:,:,None],-1e4).max(1).values
        mean_p=(p*mask[:,:,None]).sum(1)/mask.sum(1,keepdim=True)
        residual=3*torch.tanh(self.classifier(torch.cat((q,context.flatten(1),max_p,mean_p),dim=-1)))
        logits=native.clamp_min(1e-6).log()+residual
        return logits,evidence


def fit(train,device,seed,ordered,steps):
    torch.manual_seed(seed)
    rng=np.random.default_rng(seed)
    model=DocumentHead(train.query.shape[-1],ordered).to(device)
    opt=torch.optim.AdamW(model.parameters(),lr=.001,weight_decay=.02)
    buckets=[torch.where(train.eligible & (train.label==i))[0].numpy() for i in range(3)]
    if any(len(x)==0 for x in buckets):
        raise ValueError("Missing complete training class")
    for step in range(steps):
        ix=torch.tensor(np.concatenate([rng.choice(b,8,replace=len(b)<8) for b in buckets]))
        q,w,p,m,g,n,y,_=train.batch(ix,device)
        model.train()
        z,ev=model(q,w,p,m,n)
        loss=F.cross_entropy(z,y)
        # Annotated evidence overlap is a separate retrieval objective. The
        # neutral relation is supervised only at complete document level.
        nonneutral=y!=1
        if nonneutral.any():
            mask=m & nonneutral[:,None]
            loss=loss+.6*F.binary_cross_entropy_with_logits(ev[mask],g[mask])
        good=n.argmax(1)==y
        if good.any():
            loss=loss+.5*F.kl_div(z[good].log_softmax(1),n[good],reduction="batchmean")
            other=z[good].masked_fill(F.one_hot(y[good],3).bool(),-1e4).max(1).values
            correct=z[good].gather(1,y[good,None]).squeeze(1)
            loss=loss+F.relu(.1-correct+other).mean()
        opt.zero_grad();loss.backward()
        torch.nn.utils.clip_grad_norm_(model.parameters(),1.)
        opt.step()
    return model.cpu()


@torch.no_grad()
def evaluate(data, model=None):
    records=[]
    if model is not None:
        model.eval()
    for start in range(0,len(data.rows),16):
        ix=slice(start,start+16)
        q,w,p,m,g,n,y,eligible=data.batch(ix,"cpu")
        if model is None:
            z=n.clamp_min(1e-6).log()
            ev=(.5*p[:,:,0]+.5*p[:,:,2]).masked_fill(~m,-1e4)
        else:
            z,ev=model(q,w,p,m,n)
        prob=z.softmax(1)
        ranks=ev.argsort(dim=1,descending=True,stable=True)
        for j,(_,obs) in enumerate(zip(data.rows[ix],data.obs[ix],strict=True)):
            row=data.rows[start+j]
            rank=[int(i) for i in ranks[j] if int(i)<len(obs["windows"])]
            prediction=int(prob[j].argmax()) if eligible[j] else None
            hits=covered([obs["windows"][k] for k in rank[:6]],row["spans"])
            all_spans=bool(eligible[j]) and bool(row["spans"]) and hits==len(row["spans"])
            records.append(dict(id=row["id"],gold=int(y[j]),predicted=prediction,
                probabilities=prob[j].tolist() if eligible[j] else [],
                correct=prediction==int(y[j]),complete=bool(eligible[j]),
                top6=rank[:6],span_count=len(row["spans"]),spans_covered=hits,
                all_spans=all_spans,joint_correct=all_spans and prediction==int(y[j]),
                window_count=len(rank)))
    return records


def summary(rows,baseline):
    if [r["id"] for r in rows]!=[r["id"] for r in baseline]:
        raise ValueError("Paired inventory mismatch")
    return dict(n=len(rows),complete=sum(r["complete"] for r in rows),
        correct=sum(r["correct"] for r in rows),
        recovered=sum(r["correct"] and not b["correct"] for r,b in zip(rows,baseline)),
        regressed=sum(b["correct"] and not r["correct"] for r,b in zip(rows,baseline)),
        all_spans=sum(r["all_spans"] for r in rows),
        joint_correct=sum(r["joint_correct"] for r in rows),
        joint_regressed=sum(b["joint_correct"] and not r["joint_correct"] for r,b in zip(rows,baseline)),
        confusion=[[sum(r["gold"]==i and r["predicted"]==j for r in rows) for j in (0,1,2,None)] for i in range(3)])


def main():
    p=argparse.ArgumentParser()
    p.add_argument("--extractor",type=Path,required=True)
    p.add_argument("--steps",type=int,default=300)
    p.add_argument("--device",choices=("auto","cpu","cuda"),default="auto")
    p.add_argument("--resume-verified-capture",action="store_true")
    args=p.parse_args()
    if not 50<=args.steps<=1000:
        raise ValueError("Invalid step count")
    device="cuda" if args.device=="auto" and torch.cuda.is_available() else "cpu" if args.device=="auto" else args.device
    extractor=checked(args.extractor.resolve(),EXTRACTOR_SHA)
    manifest=json.loads(checked(DATA/"manifest.json",EXPECTED).read_bytes())
    original=ROOT/"target/round48/document-heads"
    out=ROOT/"target/round48/document-heads-resumed" if args.resume_verified_capture else original
    out.mkdir(parents=True,exist_ok=False)
    caps={}
    def load(name):
        rows=read_jsonl(checked(DATA/(name+".jsonl"),manifest["artifacts"][name]["sha256"]))
        print("capturing",name,len(rows),flush=True)
        previous={"train":"62af42d1af3e5bea562be275b614ca0259c9e71ee563267183639efc333b931b",
                  "dev":"e4879810b4b2deaf97f78e359ef46fb48e1e6e0d1d5c35694cb31f4dd17a8591"}
        if args.resume_verified_capture and name in previous:
            path=checked(original/(name+"-capture.jsonl"),previous[name])
            original_trainer=checked(original/"trainer-original.py","322ced4863884e85b73ca6ff980d86ae8a412ef7df858451d69b03f119169012")
            obs=read_jsonl(path)
            meta=dict(sha256=sha(path),rows=len(obs),reused_verified_capture=True,
                      original_trainer_sha256=sha(original_trainer),
                      requests=[__import__("hashlib").sha256(json_bytes([dict(document=r["document"],claim=r["claim"]) for r in rows[i:i+32]])).hexdigest() for i in range(0,len(rows),32)])
        else:
            obs,meta=capture(rows,extractor,out/(name+"-capture.jsonl"))
        caps[name]=meta
        data=Corpus(rows,obs)
        print("captured",name,"eligible",int(data.eligible.sum()),"windows",int(data.mask.sum()),flush=True)
        return data
    train,dev=load("train"),load("dev")
    base=evaluate(dev)
    scores={"native":summary(base,base)}
    observations={"native":base}
    print("native dev",scores["native"],flush=True)
    models={}
    heads={}
    for ordered in (False,True):
        for seed in SEEDS:
            name=("ordered" if ordered else "set")+f"-{seed}"
            model=fit(train,device,seed,ordered,args.steps)
            rows=evaluate(dev,model)
            scores[name]=summary(rows,base)
            observations[name]=rows
            weight=out/(name+".json")
            weight.write_bytes(json_bytes(dict(ordered=ordered,seed=seed,
                weights={k:v.tolist() for k,v in model.state_dict().items()}))+b"\n")
            heads[name]=dict(sha256=sha(weight),dev=scores[name])
            models[name]=model
            print(name,scores[name],flush=True)
    selected=min(heads,key=lambda k:(scores[k]["regressed"],scores[k]["joint_regressed"],
                                    -scores[k]["correct"],-scores[k]["joint_correct"]))
    freeze=dict(source_sha256=sha(Path(__file__)),inventory_sha256=EXPECTED,
                extractor_sha256=EXTRACTOR_SHA,model_sha256=sha(BASE),steps=args.steps,
                device=device,heads=heads,selected=selected,captures=caps.copy(),
                selection="minimize development answer losses, joint losses; maximize answers and joint correct")
    fp=out/"frozen-heads.json"
    fp.write_bytes(json_bytes(freeze)+b"\n")
    print("frozen",selected,sha(fp),flush=True)
    # No external prediction participates in fitting or selection.
    external=load("external")
    extbase=evaluate(external)
    ext={"native":extbase,selected:evaluate(external,models[selected])}
    extmetrics={k:summary(v,extbase) for k,v in ext.items()}
    print("external",extmetrics,flush=True)
    report=dict(**freeze,frozen_sha256=sha(fp),captures_all=caps,
                dev_metrics=scores,dev_observations=observations,
                external_metrics=extmetrics,external_observations=ext,
                development_only=True,promotion_eligible=False,
                limitations=["Document relation diagnostic, not end-to-end Decisions.",
                "Uncalibrated head, no production activation, no four-state conflict labels.",
                "English domain only; no historical backbone contamination guarantee."])
    rp=out/"results.json"
    rp.write_bytes(json_bytes(report)+b"\n")
    print("results",sha(rp),flush=True)


if __name__=="__main__":
    main()
