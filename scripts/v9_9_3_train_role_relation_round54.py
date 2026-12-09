#!/usr/bin/env python3
"""Round 54: train a role-conditioned token encoder for natural-language relations.

Unlike the rejected round 48/49 residuals this learns the input representation
itself. A shared contextual encoder and soft directed dependency graph are
optimized jointly on human UD syntax and human NLI relation labels. No gold
role tags are inputs to NLI, no ALR frozen vectors or logits are used for fitting.
Only previously frozen training/development inventories are opened.
"""
from __future__ import annotations
import argparse
import collections
import json
import re
from pathlib import Path

import numpy as np
import torch
from torch import nn
from torch.nn import functional as F

from v9_9_3_train_ud_role_parser_round51 import (
    ArcParser, Corpus, OUT, ROOT, MANIFEST_SHA, checked, grams, MAX_GRAMS,
)
from v9_9_3_prepare_ud_roles_round51 import sha
from v9_9_3_relation_round43 import capture, base_logits, BASE

NLI=ROOT/"target/round43"
NLI_MANIFEST="e15b581d4eb1330db497e437787aad3a74265989c74679462dcc46470867bff6"
ROLE_FREEZE="989bb8807b07b5969c79a0a90f43c04c6ae5df5803bd715152061e287c0d463e"
EXTRACTOR_SHA="8f080ff77b39b4f61b7a296a6b5d8180dd617c37d6e012f3ca15f27895edc8b6"
BASE_SHA="5dd2ca84c7b233aa6578b025c9259869f7e79391ce3236106a07fc9e56e261c8"
SEEDS=(101,104)
ROLES=("nsubj","obj","nsubj:pass","obl:agent","iobj")
MAX_LEN=64


def tokens(text):
    return re.findall(r"\w+|[^\w\s]",text,flags=re.UNICODE)


class PairCorpus:
    def __init__(self, rows, vocab):
        self.rows=rows
        n=len(rows)
        self.word=torch.zeros(n,2,MAX_LEN+1,dtype=torch.long)
        self.char=torch.zeros(n,2,MAX_LEN+1,MAX_GRAMS,dtype=torch.long)
        self.mask=torch.zeros(n,2,MAX_LEN+1,dtype=torch.bool)
        self.lang=torch.tensor([int(r["language"]=="pt-BR") for r in rows])
        self.gold=torch.tensor([r["gold"] for r in rows])
        self.eligible=torch.ones(n,dtype=torch.bool)
        for i,r in enumerate(rows):
            if len(r["records"])!=1:raise ValueError("Expected single NLI premise")
            for j,text in enumerate((r["records"][0],r["claim"])):
                words=tokens(text)
                if not 1<=len(words)<=MAX_LEN:
                    self.eligible[i]=False
                    words=words[:MAX_LEN]
                self.word[i,j,0]=2
                self.mask[i,j,:len(words)+1]=True
                for k,w in enumerate(words,1):
                    self.word[i,j,k]=vocab.get(w.casefold(),1)
                    self.char[i,j,k]=torch.tensor(grams(w))

    def batch(self, ix, device):
        length=int(self.mask[ix].sum(-1).max())
        return (self.word[ix,:,:length].to(device),self.char[ix,:,:length].to(device),
                self.lang[ix].to(device),self.mask[ix,:,:length].to(device),
                self.gold[ix].to(device),self.eligible[ix].to(device))


class RoleRelation(nn.Module):
    def __init__(self, parser, labels):
        super().__init__()
        self.parser=parser
        self.roles=[labels[r] for r in ROLES]
        self.compare=nn.Sequential(nn.Linear(128*4+2,96),nn.GELU(),nn.LayerNorm(96))
        self.classify=nn.Sequential(nn.Linear(2*(len(ROLES)+2)*96,128),nn.GELU(),
                                    nn.Dropout(.15),nn.Linear(128,3))

    def encode(self,w,c,language,mask):
        p=self.parser
        chars=p.char(c).sum(2)/(c!=0).sum(2,keepdim=True).clamp_min(1)
        lang=p.language(language)[:,None,:].expand(-1,w.size(1),-1)
        words=p.word(w)
        if self.training:
            words=words.masked_fill((torch.rand(w.shape,device=w.device)<.12)[:,:,None],0)
        x=p.drop(torch.cat((words,chars,lang),-1))
        packed=nn.utils.rnn.pack_padded_sequence(x,mask.sum(1).cpu(),batch_first=True,enforce_sorted=False)
        h,_=p.context(packed)
        h,_=nn.utils.rnn.pad_packed_sequence(h,batch_first=True,total_length=w.size(1))
        d,g=p.dep(h),p.gov(h)
        scores=(d@p.arc)@g.transpose(1,2)+p.root_bias(g).transpose(1,2)
        scores=scores.masked_fill(~mask[:,None,:],-1e4)
        scores=scores.masked_fill(torch.eye(w.size(1),device=w.device,dtype=torch.bool)[None],-1e4)
        # Soft directed head alignment allows relation gradients to improve
        # the token/argument representation, not just a frozen classifier.
        parent=scores.softmax(-1)@g
        rel=p.label(torch.cat((d,parent,d-parent,d*parent),-1)).softmax(-1)
        return h,rel[:,:,self.roles]

    def directional(self,a,b,wa,wb,ra,ma,mb):
        similarity=F.normalize(a,dim=-1)@F.normalize(b,dim=-1).transpose(1,2)
        exact=(wa[:,:,None]==wb[:,None,:])&(wa[:,:,None]>2)&(wb[:,None,:]>2)
        logits=(4*similarity+2*exact.float()).masked_fill(~mb[:,None,:],-1e4)
        align=logits.softmax(-1)@b
        best=similarity.masked_fill(~mb[:,None,:],-1).max(-1).values
        match=exact.any(-1).float()
        x=self.compare(torch.cat((a,align,a-align,a*align,best[:,:,None],match[:,:,None]),-1))
        mean=(x*ma[:,:,None]).sum(1)/ma.sum(1,keepdim=True).clamp_min(1)
        maximum=x.masked_fill(~ma[:,:,None],-1e4).max(1).values
        weight=ra*ma[:,:,None]
        role_pools=torch.einsum("bnr,bnd->brd",weight,x)/weight.sum(1)[:,:,None].clamp_min(1e-4)
        return torch.cat((mean,maximum,role_pools.flatten(1)),-1)

    def forward(self,w,c,lang,mask):
        a,ra=self.encode(w[:,0],c[:,0],lang,mask[:,0])
        b,rb=self.encode(w[:,1],c[:,1],lang,mask[:,1])
        ma,mb=mask[:,0].clone(),mask[:,1].clone()
        ma[:,0]=False;mb[:,0]=False
        left=self.directional(a,b,w[:,0],w[:,1],ra,ma,mb)
        right=self.directional(b,a,w[:,1],w[:,0],rb,mb,ma)
        return self.classify(torch.cat((left,right),-1))


def fit(model,train,syntax,device,seed,steps):
    model.to(device)
    opt=torch.optim.AdamW(model.parameters(),lr=.001,weight_decay=.02)
    rng=np.random.default_rng(seed)
    buckets=[torch.where(train.eligible&(train.lang==lang)&(train.gold==label))[0].numpy()
             for lang in range(2) for label in range(3)]
    if any(len(b)==0 for b in buckets):raise ValueError("Empty language/relation stratum")
    for step in range(steps):
        model.train()
        ix=torch.tensor(np.concatenate([rng.choice(b,8,replace=len(b)<8) for b in buckets]))
        w,c,lang,mask,y,_=train.batch(ix,device)
        logits=model(w,c,lang,mask)
        loss=F.cross_entropy(logits,y)
        # Joint syntax supervision is training-only. There is no gold
        # dependency input in relation inference.
        ui=torch.tensor(rng.choice(len(syntax.rows),48,replace=False))
        uw,uc,ul,um,uh,ur,up=syntax.batch(ui,device)
        arc,rel,pos=model.parser(uw,uc,ul,um,uh)
        aux=F.cross_entropy(arc.transpose(1,2),uh)+F.cross_entropy(rel.transpose(1,2),ur)+.3*F.cross_entropy(pos.transpose(1,2),up)
        opt.zero_grad();(loss+.35*aux).backward()
        nn.utils.clip_grad_norm_(model.parameters(),2.)
        opt.step()
        if (step+1)%50==0:print("step",seed,step+1,"relation_loss",round(float(loss.detach()),4),"syntax_loss",round(float(aux.detach()),4),flush=True)
    return model.cpu()


@torch.no_grad()
def infer(model,data,device):
    model.to(device).eval()
    probabilities=[None]*len(data.rows)
    indices=torch.where(data.eligible)[0]
    for start in range(0,len(indices),48):
        ix=indices[start:start+48]
        w,c,lang,mask,_,_=data.batch(ix,device)
        probs=model(w,c,lang,mask).softmax(-1).cpu().tolist()
        for i,p in zip(ix.tolist(),probs,strict=True):probabilities[i]=p
    model.cpu()
    return probabilities


def metric(rows,probs,base):
    pred=[max(range(3),key=lambda j:p[j]) if p is not None else None for p in probs]
    prior=[max(range(3),key=lambda j:p[j]) for p in base]
    gold=[r["gold"] for r in rows]
    return dict(count=len(rows),eligible=sum(p is not None for p in probs),correct=sum(p==g for p,g in zip(pred,gold)),
        recovered=sum(p==g and b!=g for p,b,g in zip(pred,prior,gold)),
        regressed=sum(p!=g and b==g for p,b,g in zip(pred,prior,gold)),
        confusion=[[sum(g==i and p==j for g,p in zip(gold,pred)) for j in (0,1,2,None)] for i in range(3)])


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--steps",type=int,default=300)
    p.add_argument("--device",choices=("auto","cpu","cuda"),default="auto")
    args=p.parse_args()
    if not 50<=args.steps<=800:raise ValueError("Invalid training budget")
    torch.set_num_threads(4)
    device=("cuda" if torch.cuda.is_available() else "cpu") if args.device=="auto" else args.device
    ud=json.loads(checked(OUT/"manifest.json",MANIFEST_SHA))
    nli=json.loads(checked(NLI/"manifest.json",NLI_MANIFEST))
    role_dir=ROOT/"target/round51/role-heads"
    frozen=json.loads(checked(role_dir/"frozen.json",ROLE_FREEZE))
    mapping=json.loads(checked(role_dir/"mapping.json",frozen["mapping_sha256"]))
    weight=role_dir/f"seed-{frozen['selected']}.pt"
    checked(weight,frozen["weights"][frozen["selected"]])
    def read_rows(path,expected):
        return [json.loads(line) for line in checked(path,expected).splitlines()]
    training=read_rows(NLI/"nli_train.jsonl",nli["artifacts"]["nli_train"]["sha256"])
    development=read_rows(NLI/"nli_dev.jsonl",nli["artifacts"]["nli_dev"]["sha256"])
    syntax_rows=[]
    for lang in ("en","pt"):
        rows=read_rows(OUT/f"{lang}-train.jsonl",ud["partitions"][lang+"_train"]["sha256"])
        withheld=set(ud["partitions"][lang+"_withheld_lemmas"])
        if any(set(r["verb_lemmas"])&withheld for r in rows):raise ValueError("Reserved verb leakage")
        syntax_rows.extend(rows)
    syntax=Corpus(syntax_rows,mapping["vocab"],mapping["labels"],mapping["pos"])
    train=PairCorpus(training,mapping["vocab"]);dev=PairCorpus(development,mapping["vocab"])
    output=ROOT/"target/round54/role-relation"
    output.mkdir(parents=True,exist_ok=False)
    extractor=ROOT/"target/research/examples/criterion_relation_features.exe"
    checked(extractor,EXTRACTOR_SHA);checked(BASE,BASE_SHA)
    captured,request_hashes=capture(development,extractor)
    base=base_logits(torch.stack([x[0,0] for x in captured])).softmax(1).tolist()
    baseline=metric(development,base,base)
    print("native",baseline,flush=True)
    metrics={};weights={};observations={"native":base}
    for seed in SEEDS:
        torch.manual_seed(seed)
        if torch.cuda.is_available():torch.cuda.manual_seed_all(seed)
        parser=ArcParser(len(mapping["vocab"])+3,len(mapping["labels"]),len(mapping["pos"]))
        parser.load_state_dict(torch.load(weight,map_location="cpu",weights_only=True))
        model=fit(RoleRelation(parser,mapping["labels"]),train,syntax,device,seed,args.steps)
        probs=infer(model,dev,device)
        key=str(seed)
        metrics[key]=metric(development,probs,base)
        observations[key]=probs
        path=output/f"seed-{seed}.pt";torch.save(model.state_dict(),path);weights[key]=sha(path.read_bytes())
        print(key,metrics[key],flush=True)
    eligible=[k for k,m in metrics.items() if m["regressed"]==0 and m["recovered"]>0
              and all(m["confusion"][i][i]>0 for i in range(3))]
    selected=max(eligible,key=lambda k:metrics[k]["correct"]) if eligible else None
    report=dict(development_only=True,promotion_eligible=False,external_read=False,
        source_sha256=sha(Path(__file__).read_bytes()),nli_manifest_sha256=NLI_MANIFEST,ud_manifest_sha256=MANIFEST_SHA,
        init_role_freeze_sha256=ROLE_FREEZE,init_role_weight_sha256=frozen["weights"][frozen["selected"]],
        mapping_sha256=frozen["mapping_sha256"],native_model_sha256=BASE_SHA,extractor_sha256=EXTRACTOR_SHA,
        native_request_hashes=request_hashes,device=device,seeds=SEEDS,steps=args.steps,
        train_rows=len(training),eligible_train=int(train.eligible.sum()),syntax_rows=len(syntax_rows),
        native=baseline,metrics=metrics,weights=weights,selected=selected,
        observations=[dict(id=r["id"],language=r["language"],gold=r["gold"],eligible=bool(dev.eligible[i]),
                           probabilities={k:v[i] for k,v in observations.items()}) for i,r in enumerate(development)],
        limitations=["Previously exposed NLI development partition; no independent evaluation.",
        "Syntax is an auxiliary signal, not semantic proof. No portable Rust weights or integration.",
        "Exact retention enforced for selection, no threshold adjustment."])
    path=output/"results.json"
    with path.open("x",encoding="utf-8") as f:json.dump(report,f,ensure_ascii=False,sort_keys=True)
    print("results",selected,sha(path.read_bytes()),flush=True)

if __name__=="__main__":main()
