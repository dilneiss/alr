#!/usr/bin/env python3
"""Learn contextual token and dependency-arc representations from raw token strings.

No ALR encoder vectors, inference-time gold POS, gold heads or lemmas are inputs.
UD syntactic roles are an intermediate diagnostic, not semantic entailment.
Official gold-token boundaries are supplied; raw document segmentation and
portable Rust integration are not established by this experiment.
"""
from __future__ import annotations
import argparse
import collections
import hashlib
import json
import math
from pathlib import Path

import numpy as np
import torch
from torch import nn
from torch.nn import functional as F

from v9_9_3_prepare_ud_roles_round51 import ROOT, OUT, SOURCES, ROLE_LABELS, read, sha

MANIFEST_SHA="87693a650c559a0df61fa13d2603c517931689c1d9ae230f434ea8ed6ac6b0ee"
CHAR_BUCKETS=4096
MAX_GRAMS=20
MAX_LEN=64
SEEDS=(101,104)


def checked(path,expected):
    data=path.read_bytes()
    if sha(data)!=expected:raise ValueError(f"Identity mismatch: {path.name}")
    return data


def grams(word):
    word="<"+word.casefold()+">"
    chunks=[word[i:i+n] for n in (2,3) for i in range(max(0,len(word)-n+1))]
    ids=[1+int.from_bytes(hashlib.blake2s(x.encode(),digest_size=4).digest(),"little")%(CHAR_BUCKETS-1) for x in chunks[:MAX_GRAMS]]
    return ids+[0]*(MAX_GRAMS-len(ids))


class Corpus:
    def __init__(self,rows,vocab,labels,pos):
        self.rows=rows
        n=len(rows)
        self.word=torch.zeros(n,MAX_LEN+1,dtype=torch.long)
        self.char=torch.zeros(n,MAX_LEN+1,MAX_GRAMS,dtype=torch.long)
        self.language=torch.zeros(n,dtype=torch.long)
        self.mask=torch.zeros(n,MAX_LEN+1,dtype=torch.bool)
        self.head=torch.full((n,MAX_LEN+1),-100,dtype=torch.long)
        self.label=torch.full_like(self.head,-100)
        self.pos=torch.full_like(self.head,-100)
        for i,r in enumerate(rows):
            count=len(r["forms"])
            self.language[i]=int(r["language"]=="pt")
            self.mask[i,:count+1]=True
            self.word[i,0]=2
            for j,w in enumerate(r["forms"],1):
                self.word[i,j]=vocab.get(w.casefold(),1)
                self.char[i,j]=torch.tensor(grams(w))
            self.head[i,1:count+1]=torch.tensor(r["heads"])
            self.label[i,1:count+1]=torch.tensor([labels.get(x,0) for x in r["labels"]])
            self.pos[i,1:count+1]=torch.tensor([pos.get(x,0) for x in r["pos"]])
        self.length=self.mask.sum(1)

    def batch(self,ix,device):
        length=int(self.length[ix].max())
        return (self.word[ix,:length].to(device), self.char[ix,:length].to(device),
                self.language[ix].to(device),self.mask[ix,:length].to(device),
                self.head[ix,:length].to(device),self.label[ix,:length].to(device),
                self.pos[ix,:length].to(device))


class ArcParser(nn.Module):
    def __init__(self,vocab,labels,pos):
        super().__init__()
        self.word=nn.Embedding(vocab,48,padding_idx=0)
        self.char=nn.Embedding(CHAR_BUCKETS,32,padding_idx=0)
        self.language=nn.Embedding(2,8)
        self.context=nn.GRU(88,64,num_layers=2,dropout=.12,batch_first=True,bidirectional=True)
        self.dep=nn.Sequential(nn.Linear(128,64),nn.GELU())
        self.gov=nn.Sequential(nn.Linear(128,64),nn.GELU())
        self.arc=nn.Parameter(torch.empty(64,64))
        nn.init.xavier_uniform_(self.arc)
        self.root_bias=nn.Linear(64,1)
        self.label=nn.Sequential(nn.Linear(64*4,96),nn.GELU(),nn.Linear(96,labels))
        self.pos=nn.Linear(128,pos)
        self.drop=nn.Dropout(.15)

    def forward(self,w,c,language,mask,heads=None):
        chars=self.char(c).sum(2)/(c!=0).sum(2,keepdim=True).clamp_min(1)
        lang=self.language(language)[:,None,:].expand(-1,w.size(1),-1)
        words=self.word(w)
        if self.training:
            # Word dropout forces subword contextual generalization.
            words=words.masked_fill((torch.rand(w.shape,device=w.device)<.12)[:,:,None],0)
        x=self.drop(torch.cat((words,chars,lang),-1))
        packed=nn.utils.rnn.pack_padded_sequence(x,mask.sum(1).cpu(),batch_first=True,enforce_sorted=False)
        h,_=self.context(packed)
        h,_=nn.utils.rnn.pad_packed_sequence(h,batch_first=True,total_length=w.size(1))
        d,g=self.dep(h),self.gov(h)
        scores=(d@self.arc)@g.transpose(1,2)+self.root_bias(g).transpose(1,2)
        scores=scores.masked_fill(~mask[:,None,:],-1e4)
        scores=scores.masked_fill(torch.eye(w.size(1),device=w.device,dtype=torch.bool)[None],-1e4)
        selected=scores.argmax(-1) if heads is None else heads.clamp_min(0)
        parent=g.gather(1,selected[:,:,None].expand(-1,-1,g.size(-1)))
        label=self.label(torch.cat((d,parent,d-parent,d*parent),-1))
        return scores,label,self.pos(h)


def batches(data,seed,batch):
    rng=np.random.default_rng(seed)
    order=rng.permutation(len(data.rows))
    # Length grouping reduces padding without mixing dataset partitions.
    buckets=[]
    for start in range(0,len(order),batch*16):
        block=sorted(order[start:start+batch*16],key=lambda i:int(data.length[i]))
        buckets.extend(block[i:i+batch] for i in range(0,len(block),batch))
    rng.shuffle(buckets)
    return [torch.tensor(x) for x in buckets]


def fit(data,model,device,seed,epochs,batch):
    model.to(device)
    optimizer=torch.optim.AdamW(model.parameters(),lr=.002,weight_decay=.01)
    for epoch in range(epochs):
        model.train()
        losses=[]
        for ix in batches(data,seed+epoch,batch):
            w,c,lang,mask,head,label,pos=data.batch(ix,device)
            arc,rel,tag=model(w,c,lang,mask,head)
            loss=F.cross_entropy(arc.transpose(1,2),head)+F.cross_entropy(rel.transpose(1,2),label)+.3*F.cross_entropy(tag.transpose(1,2),pos)
            optimizer.zero_grad()
            loss.backward()
            nn.utils.clip_grad_norm_(model.parameters(),2.)
            optimizer.step()
            losses.append(float(loss.detach()))
        print("epoch",seed,epoch+1,"loss",round(sum(losses)/len(losses),4),flush=True)
    return model.cpu()


def metric(rows,withheld):
    total=correct_head=correct_label=gold_roles=pred_roles=matched=unseen_n=unseen_hit=0
    detail=collections.defaultdict(lambda:[0,0,0])
    for r in rows:
        for i,(h,l,p,pl) in enumerate(zip(r["gold_heads"],r["gold_labels"],r["heads"],r["labels"],strict=True)):
            total+=1;correct_head+=h==p;correct_label+=h==p and l==pl
            if l in ROLE_LABELS:
                gold_roles+=1;detail[l][0]+=1
                if h>0 and r["lemmas"][h-1] in withheld:
                    unseen_n+=1;unseen_hit+=h==p and l==pl
            if pl in ROLE_LABELS:pred_roles+=1;detail[pl][1]+=1
            if l in ROLE_LABELS and h==p and l==pl:matched+=1;detail[l][2]+=1
    return dict(tokens=total,uas=correct_head/total,las=correct_label/total,
                gold_roles=gold_roles,pred_roles=pred_roles,correct_roles=matched,
                role_precision=matched/max(1,pred_roles),role_recall=matched/max(1,gold_roles),
                role_f1=2*matched/max(1,pred_roles+gold_roles),
                unseen_head_gold_roles=unseen_n,unseen_head_correct_roles=unseen_hit,
                unseen_head_recall=unseen_hit/max(1,unseen_n),
                per_role={k:dict(gold=v[0],predicted=v[1],correct=v[2]) for k,v in sorted(detail.items())})


@torch.no_grad()
def evaluate(data,model,labels,device,batch):
    model.to(device).eval()
    names={v:k for k,v in labels.items()}
    out=[]
    for start in range(0,len(data.rows),batch):
        ix=slice(start,start+batch)
        w,c,lang,mask,_,_,_=data.batch(ix,device)
        arc,rel,_=model(w,c,lang,mask)
        heads=arc.argmax(-1).cpu().tolist()
        kinds=rel.argmax(-1).cpu().tolist()
        for i,r in enumerate(data.rows[ix]):
            n=len(r["forms"])
            out.append(dict(id=r["id"],language=r["language"],forms=r["forms"],lemmas=r["lemmas"],
                        gold_heads=r["heads"],gold_labels=r["labels"],
                        heads=heads[i][1:n+1],labels=[names.get(k,"UNKNOWN") for k in kinds[i][1:n+1]]))
    model.cpu()
    return out


def main():
    p=argparse.ArgumentParser()
    p.add_argument("--epochs",type=int,default=4)
    p.add_argument("--batch",type=int,default=64)
    p.add_argument("--device",choices=("auto","cpu","cuda"),default="auto")
    args=p.parse_args()
    if not 1<=args.epochs<=12 or not 8<=args.batch<=128:raise ValueError("Invalid training budget")
    torch.set_num_threads(4)
    device=("cuda" if torch.cuda.is_available() else "cpu") if args.device=="auto" else args.device
    manifest=json.loads(checked(OUT/"manifest.json",MANIFEST_SHA))
    data={}
    for lang in SOURCES:
        for part in ("train","dev_seen","dev_unseen"):
            k=lang+"_"+part
            data[k]=[json.loads(x) for x in checked(OUT/f"{lang}-{part}.jsonl",manifest["partitions"][k]["sha256"]).splitlines()]
    train=data["en_train"]+data["pt_train"]
    words=collections.Counter(w.casefold() for r in train for w in r["forms"])
    vocab={w:i+3 for i,(w,_) in enumerate(words.most_common(18000))}
    labels={"UNKNOWN":0,**{l:i+1 for i,l in enumerate(sorted({l for r in train for l in r["labels"]}))}}
    pos={"UNKNOWN":0,**{l:i+1 for i,l in enumerate(sorted({l for r in train for l in r["pos"]}))}}
    corp=Corpus(train,vocab,labels,pos)
    dev={k:Corpus(v,vocab,labels,pos) for k,v in data.items() if "dev" in k}
    out=ROOT/"target/round51/role-heads"
    out.mkdir(parents=True,exist_ok=False)
    metrics={}
    weights={}
    observations={}
    for seed in SEEDS:
        torch.manual_seed(seed)
        if torch.cuda.is_available():torch.cuda.manual_seed_all(seed)
        model=fit(corp,ArcParser(len(vocab)+3,len(labels),len(pos)),device,seed,args.epochs,args.batch)
        key=str(seed);metrics[key]={};observations[key]={}
        for name,part in dev.items():
            rows=evaluate(part,model,labels,device,args.batch)
            lang=name[:2]
            metrics[key][name]=metric(rows,set(manifest["partitions"][lang+"_withheld_lemmas"]))
            observations[key][name]=rows
            print(key,name,{k:v for k,v in metrics[key][name].items() if k!="per_role"},flush=True)
        weight=out/f"seed-{seed}.pt"
        torch.save(model.state_dict(),weight)
        weights[key]=sha(weight.read_bytes())
    selected=max(metrics,key=lambda k:sum(metrics[k][s]["role_f1"] for s in dev)/len(dev))
    mapping=dict(vocab=vocab,labels=labels,pos=pos)
    mapping_path=out/"mapping.json"
    mapping_path.write_text(json.dumps(mapping,sort_keys=True,ensure_ascii=False),encoding="utf-8")
    frozen=dict(selected=selected,selection="mean role F1 over the four development splits",
        source_sha256=sha(Path(__file__).read_bytes()),inventory_sha256=MANIFEST_SHA,
        weights=weights,mapping_sha256=sha(mapping_path.read_bytes()),seeds=SEEDS,
        epochs=args.epochs,batch=args.batch,device=device,metrics=metrics,
        development_only=True,promotion_eligible=False,official_test_read=False)
    freeze_path=out/"frozen.json"
    freeze_path.write_text(json.dumps(frozen,sort_keys=True,indent=2),encoding="utf-8")
    with (out/"observations.json").open("x",encoding="utf-8") as f:json.dump(observations,f,ensure_ascii=False)
    print("frozen",selected,sha(freeze_path.read_bytes()),flush=True)

if __name__=="__main__":main()
